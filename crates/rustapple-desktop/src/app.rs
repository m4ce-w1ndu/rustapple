//! Creates the main window and connects it to the emulator.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rfd::AsyncFileDialog;
use rustapple_core::machine::MachineConfig;
use rustapple_core::video::Monitor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};

use crate::audio::Sound;
use crate::display::FrameImage;
use crate::emulator::{Emulator, RunState};
use crate::keyboard::{KeyQueue, translate};
use crate::media::{Media, read_media};
use crate::meter::SpeedMeter;
use crate::pacer::FramePacer;
use crate::rom_folder::{find_roms, rom_folder};

/// The code Slint generates from the files in `ui`.
///
/// This is the only place where unsafe code is accepted (REQ-MAINT-003).
#[allow(missing_docs, unsafe_code)]
mod ui {
    slint::include_modules!();
}

use ui::MainWindow;

/// How often to check whether a frame is due.
///
/// This is shorter than a frame so that frames start close to their proper
/// time (REQ-UI-007).
const TICK_INTERVAL: Duration = Duration::from_millis(5);

/// The file name extensions offered when choosing a disk (REQ-DISK-001).
///
/// Some systems compare them exactly, so both common spellings are listed.
const DISK_EXTENSIONS: [&str; 8] = ["dsk", "do", "po", "nib", "DSK", "DO", "PO", "NIB"];

/// Everything the window's callbacks share.
struct Session {
    emulator: Emulator,
    pacer: FramePacer,
    meter: SpeedMeter,
    keys: KeyQueue,
    display: FrameImage,
    audio: Sound,
    /// The names of the inserted disks, empty for an empty drive.
    disk_names: Rc<VecModel<SharedString>>,
}

impl Session {
    /// Creates a session with a running machine (REQ-UI-003, REQ-UI-008).
    fn new(audio: Sound) -> Self {
        let config = MachineConfig {
            sample_rate: audio.sample_rate(),
            ..MachineConfig::default()
        };
        Self {
            emulator: Emulator::with_builtin_rom(config, rustapple_core::rom::Model::AppleIIPlus),
            pacer: FramePacer::default(),
            meter: SpeedMeter::default(),
            keys: KeyQueue::default(),
            display: FrameImage::default(),
            audio,
            disk_names: Rc::new(VecModel::from(vec![SharedString::new(); 2])),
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
            window.set_frame(image);
        }
        if state_before == RunState::Running {
            let speed = self.meter.update(now, self.emulator.cycles(), due);
            if let Some(speed) = speed {
                window.set_speed(slint::format!(
                    "{:.2} MHz  {:.0} FPS",
                    speed.megahertz,
                    speed.frames
                ));
            }
        }
        let active = self.emulator.active_drive();
        window.set_active_drive(active.map_or(-1, |drive| drive as i32));
        // A frame can end in a fault. Checking for a change keeps other
        // messages in the status bar until something happens.
        if self.emulator.state() != state_before {
            self.show_state(window);
        }
    }

    /// Handles the Run and Pause button (REQ-UI-003).
    fn toggle_pause(&mut self, window: &MainWindow) {
        self.emulator.toggle_pause();
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Handles the Reset button (REQ-UI-003).
    fn reset(&mut self, window: &MainWindow) {
        self.emulator.reset();
        self.pacer.restart();
        self.meter.restart();
        self.show_state(window);
    }

    /// Loads a disk or ROM file and reports the outcome (REQ-UI-004,
    /// REQ-UI-005, REQ-UI-010).
    ///
    /// Returns whether the file was a disk that is now in the drive. Nothing
    /// changes if the file cannot be used.
    fn load_file(&mut self, window: &MainWindow, path: &Path, drive: usize) -> bool {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        let (message, is_disk) = match read_media(path) {
            Ok(media) => {
                let is_disk = matches!(media, Media::Disk(_));
                (self.emulator.load(media, drive), is_disk)
            }
            Err(error) => (format!("Cannot use {name}: {error}."), false),
        };
        // Loading a ROM restarts the machine and with it the cycle count.
        self.meter.restart();
        if is_disk {
            self.disk_names.set_row_data(drive, name.as_ref().into());
        }
        self.show_state(window);
        window.set_message(message.into());
        is_disk
    }

    /// Handles the eject button of a drive (REQ-UI-004).
    fn eject_disk(&mut self, window: &MainWindow, drive: usize) {
        self.emulator.eject(drive);
        self.disk_names.set_row_data(drive, SharedString::new());
        self.show_state(window);
        window.set_message(slint::format!("Drive {} is empty.", drive + 1));
    }

    /// Loads several files, such as those named on the command line
    /// (REQ-UI-010).
    ///
    /// The first disk goes in drive 1 and the second in drive 2.
    fn load_files(&mut self, window: &MainWindow, paths: impl Iterator<Item = PathBuf>) {
        let mut drive = 0;
        for path in paths {
            if self.load_file(window, &path, drive) {
                drive = 1;
            }
        }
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
        let on = !window.get_sound_on();
        self.audio.set_muted(!on);
        window.set_sound_on(on);
    }

    /// Handles the monitor button (REQ-UI-011).
    fn next_monitor(&mut self, window: &MainWindow) {
        let name = match self.emulator.next_monitor(&mut self.display) {
            Monitor::Colour => "Colour",
            Monitor::White => "White",
            Monitor::Green => "Green",
            Monitor::Amber => "Amber",
        };
        window.set_monitor(name.into());
        // A paused machine makes no frames, so show this one here.
        if let Some(image) = self.display.take() {
            window.set_frame(image);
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
        window.set_running(state == RunState::Running);
        window.set_can_run(!matches!(state, RunState::Faulted(_)));
        window.set_state(slint::format!("{state}"));
        window.set_message(state.explanation().into());
        window.set_model(self.emulator.model_name().into());
        if state != RunState::Running {
            window.set_speed(SharedString::new());
        }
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

/// Shows a file dialog and loads the chosen file (REQ-UI-004, REQ-UI-010).
///
/// The dialog runs as a task on the event loop, so the machine keeps running
/// behind it. If the user cancels, nothing changes.
fn choose_file(
    dialog: AsyncFileDialog,
    window: Weak<MainWindow>,
    session: Rc<RefCell<Session>>,
    drive: usize,
) {
    let task = async move {
        let Some(file) = dialog.pick_file().await else {
            return;
        };
        if let Some(window) = window.upgrade() {
            session.borrow_mut().load_file(&window, file.path(), drive);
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
    window.set_version(env!("CARGO_PKG_VERSION").into());
    let (audio, sound_error) = match Sound::open() {
        Ok(audio) => (audio, None),
        Err(error) => (Sound::silent(), Some(error)),
    };
    let session = Rc::new(RefCell::new(Session::new(audio)));

    session.borrow().show_state(&window);
    if let Some(error) = sound_error {
        window.set_sound_on(false);
        window.set_sound_available(false);
        window.set_message(slint::format!("No sound: {error}"));
    }
    // Files from the command line come last, so that they win over the folder.
    let folder_roms = rom_folder().map_or_else(Vec::new, |folder| find_roms(&folder));
    let arguments = std::env::args_os().skip(1).map(PathBuf::from);
    session
        .borrow_mut()
        .load_files(&window, folder_roms.into_iter().chain(arguments));
    window.on_toggle_pause(with_session(&window, &session, Session::toggle_pause));
    window.on_reset(with_session(&window, &session, Session::reset));
    window.on_restart(with_session(&window, &session, Session::restart));
    window.on_toggle_sound(with_session(&window, &session, Session::toggle_sound));
    window.on_next_monitor(with_session(&window, &session, Session::next_monitor));
    window.set_disks(ModelRc::from(session.borrow().disk_names.clone()));
    window.on_eject_disk({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move |drive| {
            if let Some(window) = window.upgrade() {
                let drive = usize::from(drive != 0);
                session.borrow_mut().eject_disk(&window, drive);
            }
        }
    });
    window.on_load_disk({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move |drive| {
            let dialog = AsyncFileDialog::new()
                .set_title(format!("Insert a disk in drive {}", drive + 1))
                .add_filter("Disk images", &DISK_EXTENSIONS);
            let drive = usize::from(drive != 0);
            choose_file(dialog, window.clone(), Rc::clone(&session), drive);
        }
    });
    window.on_load_rom({
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move || {
            let dialog = AsyncFileDialog::new().set_title("Load a system ROM or Disk II ROM");
            choose_file(dialog, window.clone(), Rc::clone(&session), 0);
        }
    });
    window.on_key_pressed({
        let session = Rc::clone(&session);
        move |text, control, meta| session.borrow_mut().press_key(&text, control, meta)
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
