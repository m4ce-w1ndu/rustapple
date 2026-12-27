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
use crate::display::FrameImage;
use crate::emulator::{Emulator, RunState};
use crate::fonts::code_font;
use crate::inspector::parse_address;
use crate::keyboard::{KeyQueue, translate};
use crate::launch::{Launched, file_name, profile_for_files};
use crate::launcher::{FileKind, Launcher, show_choices, strings};
use crate::media::{Media, read_media};
use crate::meter::SpeedMeter;
use crate::pacer::FramePacer;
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

/// The number of floppy drives, which come first in the list of drives.
const FLOPPY_DRIVES: usize = 2;

/// Everything the window's callbacks share.
struct Session {
    emulator: Emulator,
    pacer: FramePacer,
    meter: SpeedMeter,
    keys: KeyQueue,
    display: FrameImage,
    audio: Sound,
    /// The names of the inserted disks, empty for an empty drive. The floppy
    /// drives come before the hard disks.
    disk_names: [String; 4],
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
        let config = MachineConfig {
            sample_rate: audio.sample_rate(),
            ..MachineConfig::default()
        };
        let mut emulator = Emulator::with_builtin_rom(config, Model::AppleIIPlus);
        emulator.toggle_pause();
        Self {
            emulator,
            pacer: FramePacer::default(),
            meter: SpeedMeter::default(),
            keys: KeyQueue::default(),
            display: FrameImage::default(),
            audio,
            disk_names: Default::default(),
            launcher: Launcher::new(ProfileStore::open(), rom_folder()),
            tools: Tools::default(),
            launched: false,
            resume: false,
        }
    }

    /// Runs the frames that are due and shows the newest one (REQ-CORE-008,
    /// REQ-UI-005, REQ-UI-007).
    fn tick(&mut self, window: &MainWindow, now: Instant) {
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
            let speed = self.meter.update(now, self.emulator.cycles(), due);
            if let Some(speed) = speed {
                window.global::<MachineState>().set_speed(slint::format!(
                    "{:.2} MHz  {:.0} FPS",
                    speed.megahertz,
                    speed.frames
                ));
            }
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
        self.tools
            .tick(now, &self.emulator, &window.global::<ToolsState>());
    }

    /// Handles the Run and Pause button (REQ-UI-003).
    fn toggle_pause(&mut self, window: &MainWindow) {
        self.emulator.toggle_pause();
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
        self.emulator.reset();
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Loads a disk or ROM file and reports the outcome (REQ-DISK-005,
    /// REQ-UI-004, REQ-UI-005, REQ-UI-010).
    ///
    /// `unit` is 0 or 1 for the first or second drive of the kind that the file
    /// needs. Returns whether the file was a disk that is now in the drive.
    /// Nothing changes if the file cannot be used.
    fn load_file(&mut self, window: &MainWindow, path: &Path, unit: usize) -> bool {
        let name = file_name(path);
        let (message, drive) = match read_media(path) {
            Ok(media) => {
                let drive = match media {
                    Media::Disk(_) => Some(unit),
                    Media::Volume(_) => Some(FLOPPY_DRIVES + unit),
                    Media::SystemRom(_) | Media::DiskRom(_) => None,
                };
                (self.emulator.load(media, unit), drive)
            }
            Err(error) => (format!("Cannot use {name}: {error}."), None),
        };
        // Loading a ROM restarts the machine and with it the cycle count.
        self.meter.restart();
        if let Some(drive) = drive {
            self.disk_names[drive] = name;
        }
        self.show_state(window);
        window.global::<MachineState>().set_message(message.into());
        drive.is_some()
    }

    /// Handles the eject button of a drive (REQ-DISK-005, REQ-UI-004).
    fn eject_disk(&mut self, window: &MainWindow, drive: usize) {
        if let Some(unit) = drive.checked_sub(FLOPPY_DRIVES) {
            self.emulator.disconnect(unit);
        } else {
            self.emulator.eject(drive);
        }
        self.disk_names[drive].clear();
        self.show_state(window);
        let message = slint::format!("{} is empty.", drive_name(drive));
        window.global::<MachineState>().set_message(message);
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
        self.resume = self.emulator.state() == RunState::Running;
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
        if self.resume && self.emulator.state() == RunState::Paused {
            self.toggle_pause(window);
        }
    }

    /// Starts the machine that the launcher describes (REQ-UI-013).
    fn launch(&mut self, window: &MainWindow) {
        let sample_rate = self.audio.sample_rate();
        if let Some(launched) = self.launcher.start(sample_rate) {
            let Launched {
                mut emulator,
                floppies: [first, second],
                volumes: [third, fourth],
            } = launched;
            // The monitor belongs to the user's desk and not to the machine.
            emulator.set_monitor(self.emulator.machine().monitor, &mut self.display);
            self.emulator = emulator;
            self.disk_names = [first, second, third, fourth];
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
        self.emulator.restart();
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

    /// Updates the controls and the status bar to match the machine
    /// (REQ-UI-003, REQ-UI-005).
    fn show_state(&self, window: &MainWindow) {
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
        let drives = self.disk_names.iter().enumerate().map(|(index, disk)| {
            let hard_disk = index >= FLOPPY_DRIVES;
            let card = if hard_disk {
                CardKind::HardDisk
            } else {
                CardKind::DiskII
            };
            Drive {
                name: drive_name(index),
                disk: disk.into(),
                hard_disk,
                connected: bus.slots().slot_of(card).is_some(),
            }
        });
        shown.set_drives(ModelRc::new(VecModel::from_iter(drives)));
    }
}

/// Returns the name of a drive, counted from 0 (REQ-UI-005).
fn drive_name(drive: usize) -> SharedString {
    match drive.checked_sub(FLOPPY_DRIVES) {
        None => slint::format!("Drive {}", drive + 1),
        Some(unit) => slint::format!("Hard disk {}", unit + 1),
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
            session.borrow_mut().load_file(&window, file.path(), unit);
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
    state.on_launch(with_session(window, session, Session::launch));

    state.on_select_profile(with_launcher(window, session, Launcher::select));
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

/// Shows a file dialog for one of the launcher's files (REQ-UI-013).
fn choose_launcher_file(kind: FileKind, window: Weak<MainWindow>, session: Rc<RefCell<Session>>) {
    let dialog = AsyncFileDialog::new().set_title(kind.title());
    let dialog = match kind {
        FileKind::SystemRom | FileKind::DiskRom => dialog,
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

    session.borrow().show_state(&window);
    if let Some(error) = sound_error {
        state.set_sound_on(false);
        state.set_sound_available(false);
        state.set_message(slint::format!("No sound: {error}"));
    }
    connect_launcher(&window, &session);
    connect_tools(&window, &session);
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
    state.on_eject_disk(with_index(&window, &session, Session::eject_disk));
    state.on_insert_disk({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move |drive| {
            let drive = usize::try_from(drive).unwrap_or_default();
            let dialog =
                AsyncFileDialog::new().set_title(format!("Insert a disk in {}", drive_name(drive)));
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
    window.on_quit(|| {
        // This fails only when no event loop exists, and then nothing is left to
        // end.
        let _ = slint::quit_event_loop();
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
