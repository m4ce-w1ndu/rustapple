//! Creates the main window and connects it to the emulator.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rfd::AsyncFileDialog;
use rustapple_core::debugger::StopReason;
use rustapple_core::machine::MachineConfig;
use rustapple_core::rom::Model;
use rustapple_core::slots::CardKind;
use rustapple_core::video::Monitor;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};

use crate::audio::Sound;
use crate::disks::{
    CD_DRIVE, DRIVES, DiskHost, DiskStatus, Disks, FLOPPY_DRIVES, create_blank,
    create_blank_macintosh, create_hard_disk, drive_name,
};
use crate::display::FrameImage;
use crate::emulator::{Emulator, RunState};
use crate::fonts::code_font;
use crate::inspector::parse_address;
use crate::keyboard::{KeyQueue, translate};
use crate::launch::{Launched, Started, file_name, profile_for_files};
use crate::launcher::{FileKind, Launcher, show_choices, strings};
use crate::macintosh::{Macintosh, mac_time, read_cd, read_disk};
use crate::media::{Media, read_media};
use crate::meter::SpeedMeter;
use crate::pacer::FramePacer;
use crate::parameter_memory::ParameterMemory;
use crate::profile::Computer;
use crate::profile::{Profile, ProfileStore};
use crate::rom_folder::rom_folder;
use crate::tools::{self, LoadMode, Tools};
use crate::ui::{Drive, LauncherState, MachineState, MainWindow, ToolsState};

/// How often to check whether a frame is due.
///
/// This is shorter than a frame so that frames start close to their proper
/// time (REQ-UI-007).
const TICK_INTERVAL: Duration = Duration::from_millis(5);

/// The file name extensions offered when choosing a disk (REQ-DISK-001).
///
/// Some systems compare them exactly, so both common spellings are listed.
const DISK_EXTENSIONS: [&str; 8] = ["dsk", "do", "po", "nib", "DSK", "DO", "PO", "NIB"];

/// The file name extensions offered when choosing a hard disk (REQ-DISK-005).
const VOLUME_EXTENSIONS: [&str; 6] = ["hdv", "po", "2mg", "HDV", "PO", "2MG"];

/// The monitors in the order of the menu (REQ-UI-011).
const MONITORS: [(Monitor, &str); 4] = [
    (Monitor::Colour, "Colour"),
    (Monitor::White, "White"),
    (Monitor::Green, "Green"),
    (Monitor::Amber, "Amber"),
];

/// Time between two looks at whether disks need saving (REQ-DISK-004).
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// All drives, for actions that concern every disk.
const ALL_DRIVES: [usize; DRIVES] = [0, 1, 2, 3, CD_DRIVE];

/// What to do once the user has decided about unsaved changes (REQ-DISK-004).
#[derive(Debug, Clone)]
enum Pending {
    /// Take a disk out.
    Eject(usize),
    /// Forget a disk that the Macintosh has ejected.
    Ejected(usize),
    /// Put a file into the first or second drive of its kind.
    Load(PathBuf, usize),
    /// Replace the machine by the one in the launcher.
    Launch,
    /// End the program.
    Quit,
}

/// Everything the window's callbacks share.
struct Session {
    /// The Apple II. While a Macintosh is used, an idle one takes its place.
    emulator: Emulator,
    macintosh: Option<Box<Macintosh>>,
    pacer: FramePacer,
    meter: SpeedMeter,
    keys: KeyQueue,
    display: FrameImage,
    audio: Sound,
    disks: Disks,
    /// The settings of the Macintosh as saved.
    parameters: ParameterMemory,
    /// The status of the disks as shown last.
    disk_status: [DiskStatus; DRIVES],
    /// When the disks were last looked at.
    last_save: Option<Instant>,
    /// What waits for an answer, and the drives that it is about.
    pending: Option<(Pending, Vec<usize>)>,
    launcher: Launcher,
    tools: Tools,
    /// Whether a machine has been started from the launcher.
    launched: bool,
    /// Whether to go on when the user returns from the launcher.
    resume: bool,
}

impl Session {
    /// Creates a session that waits for the launcher (REQ-UI-003, REQ-UI-008,
    /// REQ-UI-013).
    ///
    /// The machine behind the launcher is paused and will be replaced.
    fn new(audio: Sound) -> Self {
        Self {
            emulator: idle_emulator(audio.sample_rate()),
            macintosh: None,
            pacer: FramePacer::default(),
            meter: SpeedMeter::default(),
            keys: KeyQueue::default(),
            display: FrameImage::default(),
            audio,
            disks: Disks::default(),
            parameters: ParameterMemory::open(Computer::MacintoshPlus),
            disk_status: Default::default(),
            last_save: None,
            pending: None,
            launcher: Launcher::new(ProfileStore::open(), rom_folder()),
            tools: Tools::default(),
            launched: false,
            resume: false,
        }
    }

    /// Runs the frames that are due and shows the newest one (REQ-CORE-008,
    /// REQ-UI-005, REQ-UI-007).
    fn tick(&mut self, window: &MainWindow, now: Instant) {
        if self.macintosh.is_some() {
            self.tick_macintosh(window, now);
            return;
        }
        let state_before = self.emulator.state();
        let due = self.pacer.frames_due(now);
        for _ in 0..due {
            self.emulator
                .run_frame(&mut self.keys, &mut self.display, &mut self.audio);
        }
        if let Some(image) = self.display.take() {
            window.global::<MachineState>().set_frame(image);
        }
        if state_before == RunState::Running {
            self.show_speed(window, now, self.emulator.cycles(), due);
        }
        let active = self.emulator.active_drive();
        window
            .global::<MachineState>()
            .set_active_drive(active.map_or(-1, |drive| drive as i32));
        // A frame can end in a fault. Checking for a change keeps other
        // messages in the status bar until something happens.
        if self.emulator.state() != state_before {
            self.show_state(window);
        }
        self.check_disks(window, now);
        self.tools
            .tick(now, &self.emulator, &window.global::<ToolsState>());
    }

    /// Does for the Macintosh what [`Session::tick`] does for the Apple II
    /// (REQ-UI-007, REQ-UI-020).
    fn tick_macintosh(&mut self, window: &MainWindow, now: Instant) {
        let due = self.pacer.frames_due(now);
        let Some(mac) = &mut self.macintosh else {
            return;
        };
        let was_running = mac.is_running();
        for _ in 0..due {
            mac.run_frame(&mut self.display, &mut self.audio);
        }
        let (is_running, cycles) = (mac.is_running(), mac.cycles());
        if let Some(image) = self.display.take() {
            window.global::<MachineState>().set_frame(image);
        }
        if is_running {
            self.show_speed(window, now, cycles, due);
        } else if was_running {
            self.show_state(window);
        }
        let active = self
            .macintosh
            .as_deref()
            .filter(|mac| mac.is_running())
            .and_then(DiskHost::active_drive);
        window
            .global::<MachineState>()
            .set_active_drive(active.map_or(-1, |drive| drive as i32));
        // While a question is open, the next disk has to wait.
        if self.pending.is_none()
            && let Some(drive) = self.macintosh.as_mut().and_then(|mac| mac.ejected_drive())
        {
            self.ask_first(window, &[drive], Pending::Ejected(drive));
        }
        // A CD has no changes, so nothing has to be asked when it is ejected.
        if !self.disks.name(CD_DRIVE).is_empty()
            && self.macintosh.as_mut().is_some_and(|mac| !mac.has_cd())
        {
            self.disks.eject(CD_DRIVE);
            self.show_drives(window);
        }
        self.check_disks(window, now);
    }

    /// Shows the measured speed once a second (REQ-UI-005).
    fn show_speed(&mut self, window: &MainWindow, now: Instant, cycles: u64, frames: u32) {
        if let Some(speed) = self.meter.update(now, cycles, frames) {
            window.global::<MachineState>().set_speed(slint::format!(
                "{:.2} MHz  {:.0} FPS",
                speed.megahertz,
                speed.frames
            ));
        }
    }

    /// Says whether time passes for the machine, whichever it is (REQ-UI-003).
    fn is_running(&self) -> bool {
        match &self.macintosh {
            Some(mac) => mac.is_running(),
            None => self.emulator.state() == RunState::Running,
        }
    }

    /// Handles the Run and Pause button (REQ-UI-003).
    fn toggle_pause(&mut self, window: &MainWindow) {
        match &mut self.macintosh {
            Some(mac) => mac.toggle_pause(),
            None => self.emulator.toggle_pause(),
        }
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Lets the debugger move the machine and shows the result
    /// (REQ-DEBUG-004, REQ-UI-016).
    fn debug(&mut self, window: &MainWindow, action: impl FnOnce(&mut Emulator, &mut FrameImage)) {
        action(&mut self.emulator, &mut self.display);
        self.pacer.restart();
        self.meter.restart();
        if let Some(image) = self.display.take() {
            window.global::<MachineState>().set_frame(image);
        }
        self.show_state(window);
        self.show_tools(window);
    }

    /// Assembles the program in the editor and loads it (REQ-UI-018).
    ///
    /// Returns whether it is in memory.
    fn load_source(&mut self, window: &MainWindow, mode: LoadMode) -> bool {
        let state = window.global::<ToolsState>();
        let source = state.get_source();
        let result = tools::load_source(&mut self.emulator, &source, mode);
        let loaded = result.is_ok();
        state.set_assembly_failed(!loaded);
        state.set_assembly_message(result.unwrap_or_else(|mistake| mistake).into());
        self.debug(window, |_, _| {});
        loaded
    }

    /// Goes back to the state before the experiment (REQ-UI-018).
    fn undo_program(&mut self, window: &MainWindow) {
        self.debug(window, |emulator, video| {
            emulator.undo_experiment(video);
        });
        let state = window.global::<ToolsState>();
        state.set_assembly_failed(false);
        state.set_assembly_message("The machine is as it was before your program.".into());
    }

    /// Brings the tools up to date without waiting for the next tick
    /// (REQ-UI-016).
    fn show_tools(&mut self, window: &MainWindow) {
        self.tools
            .show(&self.emulator, &window.global::<ToolsState>());
    }

    /// Handles the Reset button (REQ-UI-003).
    fn reset(&mut self, window: &MainWindow) {
        match &mut self.macintosh {
            Some(mac) => mac.reset(),
            None => self.emulator.reset(),
        }
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Puts a disk in a drive or installs a ROM, after asking about unsaved
    /// changes to the disk that is in the way (REQ-DISK-004, REQ-DISK-005,
    /// REQ-UI-004, REQ-UI-010).
    ///
    /// `unit` is 0 or 1 for the first or second drive of the kind that the file
    /// needs. For a Macintosh it is the number of any drive. Nothing changes if
    /// the file cannot be used.
    fn request_load(&mut self, window: &MainWindow, path: PathBuf, unit: usize) {
        if self.macintosh.is_some() {
            let message = self.insert_macintosh_disk(&path, unit);
            self.show_state(window);
            self.show_message(window, &message.unwrap_or_else(|problem| problem));
            return;
        }
        let drive = match read_media(&path) {
            Ok(media) => drive_for(&media, unit),
            Err(_) => None,
        };
        if let Some(other) = self.disks.drive_with(&path)
            && drive.is_some_and(|drive| drive != other)
        {
            let (name, other) = (file_name(&path), drive_name(other));
            self.show_message(window, &format!("{name} is already in {other}."));
            return;
        }
        let drives: Vec<_> = drive.into_iter().collect();
        self.ask_first(window, &drives, Pending::Load(path, unit));
    }

    /// Puts a disk into the Macintosh and returns what to tell the user
    /// (REQ-MAC-012, REQ-MAC-013).
    fn insert_macintosh_disk(&mut self, path: &Path, unit: usize) -> Result<String, String> {
        let Some(mac) = &mut self.macintosh else {
            return Err("There is no Macintosh.".to_owned());
        };
        if let Some(other) = self.disks.drive_with(path) {
            let (name, other) = (file_name(path), drive_name(other));
            return Err(format!("{name} is already in {other}."));
        }
        let disk = if unit == CD_DRIVE {
            read_cd(path)?
        } else {
            read_disk(path)?
        };
        let drive = mac.insert(disk, unit % FLOPPY_DRIVES)?;
        self.disks.insert(drive, path.to_owned(), mac.as_mut());
        Ok(if drive == CD_DRIVE {
            "CD inserted.".to_owned()
        } else if drive < FLOPPY_DRIVES {
            format!("Disk inserted in drive {}.", drive + 1)
        } else {
            "The hard disk is found the next time the Macintosh starts.".to_owned()
        })
    }

    /// Loads a disk or ROM file and reports the outcome (REQ-DISK-005,
    /// REQ-UI-004, REQ-UI-005, REQ-UI-010).
    fn load_file(&mut self, window: &MainWindow, path: &Path, unit: usize) {
        let message = match read_media(path) {
            Ok(media) => {
                let drive = drive_for(&media, unit);
                let message = self.emulator.load(media, unit);
                if let Some(drive) = drive {
                    self.disks
                        .insert(drive, path.to_owned(), &mut self.emulator);
                }
                message
            }
            Err(error) => format!("Cannot use {}: {error}.", file_name(path)),
        };
        // Loading a ROM restarts the machine and with it the cycle count.
        self.meter.restart();
        self.show_state(window);
        self.show_message(window, &message);
    }

    /// Takes a disk out of its drive (REQ-DISK-005, REQ-UI-004).
    fn eject_disk(&mut self, window: &MainWindow, drive: usize) {
        if let Some(unit) = drive.checked_sub(FLOPPY_DRIVES) {
            self.emulator.disconnect(unit);
        } else {
            self.emulator.eject(drive);
        }
        self.disks.eject(drive);
        self.show_state(window);
        self.show_message(window, &format!("{} is empty.", drive_name(drive)));
    }

    /// Starts a machine from the files named on the command line
    /// (REQ-UI-010).
    ///
    /// If that is not possible, the launcher shows what is missing.
    fn start_files(&mut self, window: &MainWindow, files: &[PathBuf]) {
        match profile_for_files(files) {
            Ok(profile) => {
                self.launcher.edit(profile);
                self.launch(window);
            }
            Err(message) => window.global::<LauncherState>().set_message(message.into()),
        }
    }

    /// Pauses the machine and shows the launcher (REQ-UI-013).
    fn open_launcher(&mut self, window: &MainWindow) {
        self.resume = self.is_running();
        if self.resume {
            self.toggle_pause(window);
        }
        let state = window.global::<LauncherState>();
        state.set_can_resume(self.launched);
        self.launcher.show(&state);
        state.set_visible(true);
    }

    /// Goes back to the machine behind the launcher (REQ-UI-013).
    ///
    /// It continues only if it was running before.
    fn close_launcher(&mut self, window: &MainWindow) {
        if !self.launched {
            return;
        }
        window.global::<LauncherState>().set_visible(false);
        if self.resume && !self.is_running() {
            self.toggle_pause(window);
        }
    }

    /// Handles the Start button of the launcher (REQ-DISK-004, REQ-UI-013).
    ///
    /// The disks of the old machine disappear with it.
    fn request_launch(&mut self, window: &MainWindow) {
        self.ask_first(window, &ALL_DRIVES, Pending::Launch);
    }

    /// Ends the program unless the user wants to stay (REQ-DISK-004,
    /// REQ-UI-015).
    fn request_quit(&mut self, window: &MainWindow) {
        self.ask_first(window, &ALL_DRIVES, Pending::Quit);
    }

    /// Handles the save button of a drive (REQ-DISK-004).
    fn save_disk(&mut self, window: &MainWindow, drive: usize) {
        self.save_disks(window, &[drive]);
    }

    /// Saves every disk with changes (REQ-DISK-004).
    fn save_all(&mut self, window: &MainWindow) {
        let unsaved = self
            .disks
            .unsaved(&ALL_DRIVES, host(&mut self.emulator, &mut self.macintosh));
        self.save_disks(window, &unsaved);
    }

    /// Saves some disks, shows the outcome and says whether all went well
    /// (REQ-DISK-004).
    fn save_disks(&mut self, window: &MainWindow, drives: &[usize]) -> bool {
        let mut message = "No disk has unsaved changes.".to_owned();
        let mut all_saved = true;
        for drive in drives {
            match self
                .disks
                .save(*drive, host(&mut self.emulator, &mut self.macintosh))
            {
                Ok(outcome) if all_saved => message = outcome,
                Ok(_) => {}
                Err(problem) => {
                    message = problem;
                    all_saved = false;
                }
            }
        }
        self.show_state(window);
        self.show_message(window, &message);
        all_saved
    }

    /// Shows a message in the status bar, and in the launcher if that is open
    /// (REQ-UI-005).
    fn show_message(&self, window: &MainWindow, message: &str) {
        window.global::<MachineState>().set_message(message.into());
        window.global::<LauncherState>().set_message(message.into());
    }

    /// Returns the status of all disks (REQ-DISK-004).
    fn drive_status(&mut self) -> [DiskStatus; DRIVES] {
        let machine = host(&mut self.emulator, &mut self.macintosh);
        ALL_DRIVES.map(|drive| machine.disk_status(drive))
    }

    /// Handles the write protection of a drive (REQ-DISK-004).
    fn toggle_protection(&mut self, window: &MainWindow, drive: usize) {
        let machine = host(&mut self.emulator, &mut self.macintosh);
        let protected = !machine.disk_status(drive).is_protected;
        machine.set_protected(drive, protected);
        self.show_state(window);
    }

    /// Does something that takes disks away, after asking about their unsaved
    /// changes (REQ-DISK-004).
    ///
    /// If changes are saved without asking, that happens here at the latest.
    /// The user is asked only if it fails.
    fn ask_first(&mut self, window: &MainWindow, drives: &[usize], action: Pending) {
        let mut unsaved = self
            .disks
            .unsaved(drives, host(&mut self.emulator, &mut self.macintosh));
        if self.disks.saves_by_itself() && self.save_disks(window, &unsaved) {
            unsaved.clear();
        }
        if unsaved.is_empty() {
            self.perform(window, action);
            return;
        }
        let question = self
            .disks
            .question(&unsaved, host(&mut self.emulator, &mut self.macintosh));
        window
            .global::<MachineState>()
            .set_question(question.into());
        self.pending = Some((action, unsaved));
    }

    /// Handles the answer to the question about unsaved changes
    /// (REQ-DISK-004).
    fn answer(&mut self, window: &MainWindow, choice: usize) {
        window
            .global::<MachineState>()
            .set_question(SharedString::new());
        let Some((action, drives)) = self.pending.take() else {
            return;
        };
        let go_on = match choice {
            1 => self.save_disks(window, &drives),
            2 => true,
            _ => false,
        };
        if go_on {
            self.perform(window, action);
        } else if let Pending::Ejected(drive) = action {
            // The changes would have no place otherwise.
            self.with_macintosh(|mac| mac.put_back(drive));
        }
    }

    /// Does what the user has agreed to (REQ-DISK-004).
    fn perform(&mut self, window: &MainWindow, action: Pending) {
        match action {
            Pending::Eject(drive) => self.eject_disk(window, drive),
            Pending::Ejected(drive) => {
                self.with_macintosh(|mac| mac.remove_ejected(drive));
                self.disks.eject(drive);
                self.show_state(window);
                self.show_message(window, &format!("{} is empty.", drive_name(drive)));
            }
            Pending::Load(path, unit) => self.load_file(window, &path, unit),
            Pending::Launch => self.launch(window),
            Pending::Quit => {
                self.save_parameters(window);
                // This fails only when no event loop exists, and then nothing is
                // left to end.
                drop(slint::quit_event_loop());
            }
        }
    }

    /// Saves idle disks if the user wants that, and shows which ones have
    /// changes (REQ-DISK-004, REQ-UI-005).
    fn check_disks(&mut self, window: &MainWindow, now: Instant) {
        let is_due = self
            .last_save
            .is_none_or(|last| now.saturating_duration_since(last) >= SAVE_INTERVAL);
        if !is_due {
            return;
        }
        self.last_save = Some(now);
        let problem = self
            .disks
            .save_idle(host(&mut self.emulator, &mut self.macintosh));
        let status = self.drive_status();
        if status != self.disk_status {
            self.show_drives(window);
        }
        if let Some(problem) = problem {
            self.show_message(window, &problem);
        }
        self.save_parameters(window);
    }

    /// Saves the settings that the battery of the Macintosh keeps
    /// (REQ-MAC-006).
    fn save_parameters(&mut self, window: &MainWindow) {
        let Some(mac) = &self.macintosh else {
            return;
        };
        if let Err(error) = self.parameters.save(mac.settings()) {
            self.show_message(
                window,
                &format!("The settings of the Macintosh could not be saved ({error})."),
            );
        }
    }

    /// Starts the machine that the launcher describes (REQ-UI-013).
    fn launch(&mut self, window: &MainWindow) {
        self.save_parameters(window);
        let sample_rate = self.audio.sample_rate();
        if let Some(started) = self.launcher.start(sample_rate) {
            let (launched, macintosh) = match started {
                Started::AppleII(launched) => (*launched, None),
                Started::Macintosh(mut mac, disks) => {
                    self.parameters = ParameterMemory::open(mac.computer());
                    if let Some(settings) = self.parameters.settings() {
                        mac.set_settings(settings);
                    }
                    let idle = Launched {
                        emulator: idle_emulator(sample_rate),
                        disks,
                    };
                    (idle, Some(mac))
                }
            };
            let Launched {
                mut emulator,
                disks,
            } = launched;
            self.pacer = if let Some(mac) = &macintosh {
                // The tools only know the Apple II.
                window.global::<ToolsState>().set_panel(0);
                let (width, height) = mac.picture_size();
                let state = window.global::<MachineState>();
                state.set_picture_width(width as i32);
                state.set_picture_height(height as i32);
                FramePacer::new(mac.frame_time())
            } else {
                FramePacer::default()
            };
            self.macintosh = macintosh;
            // The monitor belongs to the user's desk and not to the machine.
            emulator.set_monitor(self.emulator.machine().monitor, &mut self.display);
            self.emulator = emulator;
            self.disks = disks;
            self.launched = true;
            self.keys = KeyQueue::default();
            self.pacer.restart();
            self.meter.restart();
            self.show_state(window);
            window.global::<LauncherState>().set_visible(false);
        }
        self.launcher.show(&window.global::<LauncherState>());
    }

    /// Handles the Restart button (REQ-UI-009).
    fn restart(&mut self, window: &MainWindow) {
        match &mut self.macintosh {
            Some(mac) => mac.restart(),
            None => self.emulator.restart(),
        }
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Handles the sound button (REQ-UI-008).
    fn toggle_sound(&mut self, window: &MainWindow) {
        let state = window.global::<MachineState>();
        let on = !state.get_sound_on();
        self.audio.set_muted(!on);
        state.set_sound_on(on);
    }

    /// Handles the choice of a monitor (REQ-UI-011).
    fn select_monitor(&mut self, window: &MainWindow, index: usize) {
        let Some((monitor, _)) = MONITORS.get(index) else {
            return;
        };
        self.emulator.set_monitor(*monitor, &mut self.display);
        let state = window.global::<MachineState>();
        state.set_monitor(index as i32);
        // A paused machine makes no frames, so show this one here.
        if let Some(image) = self.display.take() {
            state.set_frame(image);
        }
    }

    /// Passes a key press to the machine and says whether it was used
    /// (REQ-UI-006).
    ///
    /// On macOS, Slint reports the Command key as `control` and the Control
    /// key as `meta`. Combinations with the system's own shortcut key are left
    /// alone, so that shortcuts such as Command+Q keep working.
    fn press_key(&mut self, text: &str, control: bool, meta: bool) -> bool {
        if let Some(mac) = &mut self.macintosh {
            return !(meta && !cfg!(target_os = "macos")) && mac.change_key(text, true);
        }
        let (control, system) = if cfg!(target_os = "macos") {
            (meta, control)
        } else {
            (control, meta)
        };
        // Keys typed while the machine is stopped would all arrive at once
        // when it continues.
        if system || self.emulator.state() != RunState::Running {
            return false;
        }
        match translate(text, control, self.emulator.model()) {
            Some(code) => {
                self.keys.push(code);
                true
            }
            None => false,
        }
    }

    /// Passes the release of a key to the machine (REQ-MAC-008).
    ///
    /// The Apple II has no use for it.
    fn release_key(&mut self, text: &str) -> bool {
        match &mut self.macintosh {
            Some(mac) => mac.change_key(text, false),
            None => false,
        }
    }

    /// Does something with the Macintosh if there is one (REQ-MAC-008,
    /// REQ-MAC-009).
    fn with_macintosh(&mut self, action: impl FnOnce(&mut Macintosh)) {
        if let Some(mac) = &mut self.macintosh {
            action(mac);
        }
    }

    /// Shows the state of the Macintosh (REQ-UI-003, REQ-UI-005, REQ-UI-020).
    fn show_macintosh(window: &MainWindow, mac: &Macintosh) {
        let shown = window.global::<MachineState>();
        shown.set_running(mac.is_running());
        shown.set_faulted(mac.is_halted());
        let (state, message) = if mac.is_halted() {
            let message = "The processor has stopped after two errors in a row. \
                           Press Reset to start again.";
            ("Halted", message)
        } else if mac.is_running() {
            ("Running", "")
        } else {
            ("Paused", "")
        };
        shown.set_state(state.into());
        shown.set_message(message.into());
        shown.set_model(mac.computer().usual_name().into());
        shown.set_memory(slint::format!("{} MB", mac.megabytes()));
        if !mac.is_running() {
            shown.set_speed(SharedString::new());
        }
    }

    /// Updates the controls and the status bar to match the machine
    /// (REQ-UI-003, REQ-UI-005).
    fn show_state(&mut self, window: &MainWindow) {
        window
            .global::<MachineState>()
            .set_macintosh(self.macintosh.is_some());
        if let Some(mac) = &self.macintosh {
            Self::show_macintosh(window, mac);
            self.show_drives(window);
            return;
        }
        let state = self.emulator.state();
        let shown = window.global::<MachineState>();
        shown.set_running(state == RunState::Running);
        shown.set_faulted(matches!(state, RunState::Faulted(_)));
        shown.set_state(slint::format!("{state}"));
        let message = match self.emulator.stop_reason() {
            Some(StopReason::Breakpoint(address)) => {
                format!("Stopped at breakpoint ${address:04X}.")
            }
            _ => state.explanation(),
        };
        shown.set_message(message.into());
        shown.set_model(self.emulator.model_name().into());
        let bus = &self.emulator.machine().bus;
        shown.set_memory(slint::format!("{} KB", bus.memory.size().kilobytes()));
        if state != RunState::Running {
            shown.set_speed(SharedString::new());
        }
        self.show_drives(window);
    }

    /// Shows what is in the drives (REQ-DISK-004, REQ-UI-005).
    fn show_drives(&mut self, window: &MainWindow) {
        self.disk_status = self.drive_status();
        let computer = self.macintosh.as_ref().map(|mac| mac.computer());
        let slots = self.emulator.machine().bus.slots();
        let drives = ALL_DRIVES.map(|drive| {
            let cd = drive == CD_DRIVE;
            let hard_disk = drive >= FLOPPY_DRIVES && !cd;
            let card = if hard_disk {
                CardKind::HardDisk
            } else {
                CardKind::DiskII
            };
            Drive {
                name: drive_name(drive).into(),
                disk: self.disks.name(drive).into(),
                hard_disk,
                cd,
                connected: match computer {
                    Some(computer) if cd => computer.has_cd(),
                    Some(computer) => hard_disk || computer.has_floppies(),
                    None => !cd && slots.slot_of(card).is_some(),
                },
                can_eject: computer.is_none(),
                changed: self.disk_status[drive].is_changed,
                protected: self.disk_status[drive].is_protected,
            }
        });
        let shown = window.global::<MachineState>();
        shown.set_drives(ModelRc::new(VecModel::from(drives.to_vec())));
    }
}

/// Returns the machine that has the disks (REQ-DISK-004, REQ-UI-020).
///
/// This takes the two fields and not the session, so that the files of the disks
/// can be used at the same time.
fn host<'a>(
    emulator: &'a mut Emulator,
    macintosh: &'a mut Option<Box<Macintosh>>,
) -> &'a mut dyn DiskHost {
    match macintosh {
        Some(mac) => mac.as_mut(),
        None => emulator,
    }
}

/// Creates the paused Apple II that is there while no other one is used
/// (REQ-UI-013, REQ-UI-020).
fn idle_emulator(sample_rate: u32) -> Emulator {
    let config = MachineConfig {
        sample_rate,
        ..MachineConfig::default()
    };
    let mut emulator = Emulator::with_builtin_rom(config, Model::AppleIIPlus);
    emulator.toggle_pause();
    emulator
}

/// Returns the drive that a file goes to, or nothing for a ROM (REQ-DISK-005,
/// REQ-UI-004).
fn drive_for(media: &Media, unit: usize) -> Option<usize> {
    match media {
        Media::Disk(_) => Some(unit),
        Media::Volume(_) => Some(FLOPPY_DRIVES + unit),
        Media::SystemRom(_) | Media::DiskRom(_) => None,
    }
}

/// Turns a session method into a callback for the window or timer
/// (REQ-UI-001).
///
/// The callback holds only a weak reference to the window. A strong one would
/// make the window own itself and never be freed.
fn with_session(
    window: &MainWindow,
    session: &Rc<RefCell<Session>>,
    action: impl Fn(&mut Session, &MainWindow) + 'static,
) -> impl Fn() + 'static {
    let window = window.as_weak();
    let session = Rc::clone(session);
    move || {
        if let Some(window) = window.upgrade() {
            action(&mut session.borrow_mut(), &window);
        }
    }
}

/// Turns a session method with an index into a callback (REQ-UI-001).
///
/// Slint counts with signed numbers. A negative one never comes from a list, so
/// it is ignored.
fn with_index(
    window: &MainWindow,
    session: &Rc<RefCell<Session>>,
    action: impl Fn(&mut Session, &MainWindow, usize) + 'static,
) -> impl Fn(i32) + 'static {
    let window = window.as_weak();
    let session = Rc::clone(session);
    move |index| {
        if let (Some(window), Ok(index)) = (window.upgrade(), usize::try_from(index)) {
            action(&mut session.borrow_mut(), &window, index);
        }
    }
}

/// Shows a file dialog and loads the chosen file (REQ-UI-004, REQ-UI-010).
///
/// The dialog runs as a task on the event loop, so the machine keeps running
/// behind it. If the user cancels, nothing changes.
fn choose_file(
    dialog: AsyncFileDialog,
    window: Weak<MainWindow>,
    session: Rc<RefCell<Session>>,
    unit: usize,
) {
    let task = async move {
        let Some(file) = dialog.pick_file().await else {
            return;
        };
        if let Some(window) = window.upgrade() {
            let path = file.path().to_owned();
            session.borrow_mut().request_load(&window, path, unit);
        }
    };
    // This fails only when no event loop exists, and then there is no window
    // whose button could have been clicked.
    slint::spawn_local(task).expect("the event loop should be running");
}

/// Turns a change of the launcher's settings into a callback (REQ-UI-013).
///
/// Every change can affect other settings, so the whole view is brought up to
/// date afterwards.
fn with_launcher(
    window: &MainWindow,
    session: &Rc<RefCell<Session>>,
    change: impl Fn(&mut Launcher, usize) + 'static,
) -> impl Fn(i32) + 'static {
    with_index(window, session, move |session, window, index| {
        change(&mut session.launcher, index);
        session.launcher.show(&window.global::<LauncherState>());
    })
}

/// Connects the launcher view (REQ-UI-013, REQ-UI-014).
fn connect_launcher(window: &MainWindow, session: &Rc<RefCell<Session>>) {
    let state = window.global::<LauncherState>();
    show_choices(&state);
    state.on_open(with_session(window, session, Session::open_launcher));
    state.on_resume(with_session(window, session, Session::close_launcher));
    state.on_launch(with_session(window, session, Session::request_launch));

    state.on_select_profile(with_launcher(window, session, Launcher::select));
    state.on_select_computer(with_launcher(window, session, Launcher::set_computer));
    state.on_select_start(with_launcher(window, session, Launcher::set_start));
    state.on_select_model(with_launcher(window, session, Launcher::set_model));
    state.on_select_memory(with_launcher(window, session, Launcher::set_memory));
    state.on_select_disk_changes(with_launcher(window, session, Launcher::set_disk_changes));
    state.on_select_disk_slot(with_launcher(window, session, |launcher, slot| {
        launcher.place(CardKind::DiskII, slot);
    }));
    state.on_select_hard_disk_slot(with_launcher(window, session, |launcher, slot| {
        launcher.place(CardKind::HardDisk, slot);
    }));
    state.on_clear_file(with_launcher(window, session, |launcher, index| {
        if let Some(kind) = FileKind::ALL.get(index) {
            launcher.set_file(*kind, PathBuf::new());
        }
    }));

    // These have no index, so they get one that nobody looks at.
    let change = |change: fn(&mut Launcher)| {
        let callback = with_launcher(window, session, move |launcher, _| change(launcher));
        move || callback(0)
    };
    state.on_new_profile(change(|launcher| launcher.edit(Profile::default())));
    state.on_save_profile(change(Launcher::save));
    state.on_delete_profile(change(Launcher::delete));
    state.on_rename({
        // The name field already shows the text. Setting it again would move
        // the cursor.
        let session = Rc::clone(session);
        move |name| session.borrow_mut().launcher.rename(&name)
    });
    state.on_choose_file({
        let window = window.as_weak();
        let session = Rc::clone(session);
        move |index| {
            let kind = usize::try_from(index)
                .ok()
                .and_then(|index| FileKind::ALL.get(index));
            if let Some(kind) = kind {
                choose_launcher_file(*kind, window.clone(), Rc::clone(&session));
            }
        }
    });
    state.on_create_file({
        let window = window.as_weak();
        let session = Rc::clone(session);
        move |index| {
            let kind = usize::try_from(index)
                .ok()
                .and_then(|index| FileKind::ALL.get(index));
            if let Some(kind) = kind {
                create_launcher_file(*kind, window.clone(), Rc::clone(&session));
            }
        }
    });
}

/// Turns an action on an address into a callback that takes text (REQ-UI-016,
/// REQ-UI-017).
///
/// The callback returns whether the text was an address.
fn with_address(
    window: &MainWindow,
    session: &Rc<RefCell<Session>>,
    action: impl Fn(&mut Session, u16) + 'static,
) -> impl Fn(SharedString) -> bool + 'static {
    let window = window.as_weak();
    let session = Rc::clone(session);
    move |text| {
        let (Some(window), Some(address)) = (window.upgrade(), parse_address(&text)) else {
            return false;
        };
        let mut session = session.borrow_mut();
        action(&mut session, address);
        session.show_tools(&window);
        true
    }
}

/// Connects the developer tools (REQ-UI-016, REQ-UI-017, REQ-UI-018).
fn connect_tools(window: &MainWindow, session: &Rc<RefCell<Session>>) {
    let state = window.global::<ToolsState>();
    tools::show_choices(&state);
    state.set_code_font(code_font().into());
    state.on_step_into(with_session(window, session, |session, window| {
        session.debug(window, Emulator::step_into);
    }));
    state.on_step_over(with_session(window, session, |session, window| {
        session.debug(window, Emulator::step_over);
    }));
    state.on_step_out(with_session(window, session, |session, window| {
        session.debug(window, |emulator, _| emulator.step_out());
    }));
    state.on_undo_program(with_session(window, session, Session::undo_program));
    state.on_look_up(|mnemonic| tools::look_up(&mnemonic).into());
    state.on_open_lesson(with_index(window, session, |_, window, index| {
        tools::open_lesson(&window.global::<ToolsState>(), index);
    }));
    state.on_assemble({
        let window = window.as_weak();
        let session = Rc::clone(session);
        move |mode| {
            let mode = match mode {
                0 => LoadMode::Run,
                1 => LoadMode::Step,
                _ => LoadMode::LoadOnly,
            };
            window
                .upgrade()
                .is_some_and(|window| session.borrow_mut().load_source(&window, mode))
        }
    });
    state.on_go_to_region(with_index(window, session, |session, window, index| {
        session.tools.go_to_region(index);
        session.show_tools(window);
    }));
    state.on_scroll_memory({
        let window = window.as_weak();
        let session = Rc::clone(session);
        move |rows| {
            if let Some(window) = window.upgrade() {
                let mut session = session.borrow_mut();
                session.tools.scroll(rows);
                session.show_tools(&window);
            }
        }
    });
    state.on_go_to_address(with_address(window, session, |session, address| {
        session.tools.go_to(address);
    }));
    state.on_toggle_breakpoint(with_address(window, session, |session, address| {
        session.emulator.toggle_breakpoint(address);
    }));
}

/// Connects the mouse and the release of keys, which only the Macintosh uses
/// (REQ-MAC-008, REQ-MAC-009).
fn connect_macintosh(window: &MainWindow, session: &Rc<RefCell<Session>>) {
    let state = window.global::<MachineState>();
    state.on_key_released({
        let session = Rc::clone(session);
        move |text| session.borrow_mut().release_key(&text)
    });
    state.on_keys_lost(with_session(window, session, |session, _| {
        session.with_macintosh(Macintosh::release_all);
    }));
    state.on_pointer_moved({
        let session = Rc::clone(session);
        move |x, y| {
            // The window keeps both within the picture.
            if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
                session
                    .borrow_mut()
                    .with_macintosh(|mac| mac.point_at(x, y));
            }
        }
    });
    state.on_pointer_button({
        let session = Rc::clone(session);
        move |is_pressed| {
            session
                .borrow_mut()
                .with_macintosh(|mac| mac.change_button(is_pressed));
        }
    });
}

/// Shows a file dialog for one of the launcher's files (REQ-UI-013).
fn choose_launcher_file(kind: FileKind, window: Weak<MainWindow>, session: Rc<RefCell<Session>>) {
    let dialog = AsyncFileDialog::new().set_title(kind.title());
    let dialog = match kind {
        FileKind::SystemRom
        | FileKind::DiskRom
        | FileKind::MacintoshRom
        | FileKind::MacintoshFloppy(_)
        | FileKind::MacintoshDisk(_)
        | FileKind::MacintoshCd => dialog,
        FileKind::Floppy(_) => dialog.add_filter("Disk images", &DISK_EXTENSIONS),
        FileKind::Volume(_) => dialog.add_filter("Hard disk images", &VOLUME_EXTENSIONS),
    };
    let task = async move {
        if let (Some(file), Some(window)) = (dialog.pick_file().await, window.upgrade()) {
            let mut session = session.borrow_mut();
            session.launcher.set_file(kind, file.path().to_owned());
            session.launcher.show(&window.global::<LauncherState>());
        }
    };
    // This fails only when no event loop exists, and then there is no window
    // whose button could have been clicked.
    slint::spawn_local(task).expect("the event loop should be running");
}

/// Asks for a name, creates an empty hard disk for the Macintosh and chooses it
/// in the launcher (REQ-DISK-006, REQ-MAC-026).
fn create_launcher_file(kind: FileKind, window: Weak<MainWindow>, session: Rc<RefCell<Session>>) {
    let dialog = AsyncFileDialog::new()
        .set_title("Create an empty hard disk with 250 MB")
        .set_file_name("Macintosh HD.hda");
    let task = async move {
        if let (Some(file), Some(window)) = (dialog.save_file().await, window.upgrade()) {
            let mut session = session.borrow_mut();
            match create_hard_disk(file.path(), mac_time()) {
                Ok(path) => session.launcher.set_file(kind, path),
                Err(problem) => session.launcher.say(problem),
            }
            session.launcher.show(&window.global::<LauncherState>());
        }
    };
    // This fails only when no event loop exists, and then there is no window
    // whose button could have been clicked.
    slint::spawn_local(task).expect("the event loop should be running");
}

/// Asks for a name, creates a blank floppy disk and inserts it (REQ-DISK-006).
fn choose_new_disk(window: Weak<MainWindow>, session: Rc<RefCell<Session>>, drive: usize) {
    let dialog = AsyncFileDialog::new()
        .set_title("Create a blank disk")
        .add_filter("Disk images", &DISK_EXTENSIONS)
        .set_file_name("blank.dsk");
    let task = async move {
        if let (Some(file), Some(window)) = (dialog.save_file().await, window.upgrade()) {
            let mut session = session.borrow_mut();
            let created = if session.macintosh.is_some() {
                create_blank_macintosh(file.path())
            } else {
                create_blank(file.path())
            };
            match created {
                Ok(path) => session.request_load(&window, path, drive),
                Err(problem) => session.show_message(&window, &problem),
            }
        }
    };
    // This fails only when no event loop exists, and then there is no window
    // whose menu could have been used.
    slint::spawn_local(task).expect("the event loop should be running");
}

/// Opens the main window and returns when the user closes it (REQ-UI-001,
/// REQ-UI-012).
///
/// Everything runs on the user interface thread, so the shared state needs a
/// `RefCell` but no lock.
///
/// # Errors
///
/// Returns an error if the system cannot open a window.
pub fn run() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    // Wayland finds the window's icon through this name, which has to match the
    // installed desktop file. Slint accepts it only once a window exists, and uses
    // it when the window is shown.
    slint::set_xdg_app_id("rustapple-ii")?;
    let state = window.global::<MachineState>();
    state.set_version(env!("CARGO_PKG_VERSION").into());
    state.set_monitors(strings(MONITORS.map(|(_, name)| name)));
    let (audio, sound_error) = match Sound::open() {
        Ok(audio) => (audio, None),
        Err(error) => (Sound::silent(), Some(error)),
    };
    let session = Rc::new(RefCell::new(Session::new(audio)));

    session.borrow_mut().show_state(&window);
    if let Some(error) = sound_error {
        state.set_sound_on(false);
        state.set_sound_available(false);
        state.set_message(slint::format!("No sound: {error}"));
    }
    connect_launcher(&window, &session);
    connect_tools(&window, &session);
    connect_macintosh(&window, &session);
    session.borrow_mut().open_launcher(&window);
    let files: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if !files.is_empty() {
        session.borrow_mut().start_files(&window, &files);
    }
    state.on_toggle_pause(with_session(&window, &session, Session::toggle_pause));
    state.on_reset(with_session(&window, &session, Session::reset));
    state.on_restart(with_session(&window, &session, Session::restart));
    state.on_toggle_sound(with_session(&window, &session, Session::toggle_sound));
    state.on_select_monitor(with_index(&window, &session, Session::select_monitor));
    state.on_eject_disk(with_index(&window, &session, |session, window, drive| {
        session.ask_first(window, &[drive], Pending::Eject(drive));
    }));
    state.on_save_disk(with_index(&window, &session, Session::save_disk));
    state.on_save_all(with_session(&window, &session, Session::save_all));
    state.on_toggle_protection(with_index(&window, &session, Session::toggle_protection));
    state.on_answer(with_index(&window, &session, Session::answer));
    state.on_new_disk({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move |drive| choose_new_disk(window.clone(), Rc::clone(&session), usize::from(drive != 0))
    });
    state.on_insert_disk({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move |drive| {
            let drive = usize::try_from(drive).unwrap_or_default();
            let dialog =
                AsyncFileDialog::new().set_title(format!("Insert a disk in {}", drive_name(drive)));
            // Images for the Macintosh have many extensions, or none.
            if session.borrow().macintosh.is_some() {
                choose_file(dialog, window.clone(), Rc::clone(&session), drive);
                return;
            }
            let (dialog, unit) = match drive.checked_sub(FLOPPY_DRIVES) {
                None => (dialog.add_filter("Disk images", &DISK_EXTENSIONS), drive),
                Some(unit) => (
                    dialog.add_filter("Hard disk images", &VOLUME_EXTENSIONS),
                    unit,
                ),
            };
            choose_file(dialog, window.clone(), Rc::clone(&session), unit);
        }
    });
    state.on_load_rom({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move || {
            let dialog = AsyncFileDialog::new().set_title("Load a system ROM or Disk II ROM");
            choose_file(dialog, window.clone(), Rc::clone(&session), 0);
        }
    });
    state.on_key_pressed({
        let session = Rc::clone(&session);
        move |text, control, meta| session.borrow_mut().press_key(&text, control, meta)
    });
    window.on_quit(with_session(&window, &session, Session::request_quit));
    window.window().on_close_requested({
        let quit = with_session(&window, &session, Session::request_quit);
        move || {
            // The program ends by itself if nothing has to be asked.
            quit();
            slint::CloseRequestResponse::KeepWindowShown
        }
    });

    // The timer stops when it is dropped, so it has to outlive the event loop.
    let timer = Timer::default();
    timer.start(
        TimerMode::Repeated,
        TICK_INTERVAL,
        with_session(&window, &session, |session, window| {
            session.tick(window, Instant::now());
        }),
    );

    window.run()
}
