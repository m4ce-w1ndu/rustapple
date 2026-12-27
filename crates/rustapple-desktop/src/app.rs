//! Creates the main window and connects it to the emulator.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer, TimerMode};

use crate::audio::SilentAudio;
use crate::display::FrameImage;
use crate::emulator::{Emulator, RunState};
use crate::keyboard::{KeyQueue, translate};
use crate::media::{Media, read_media};
use crate::pacer::FramePacer;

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

/// Everything the window's callbacks share.
struct Session {
    emulator: Emulator,
    pacer: FramePacer,
    keys: KeyQueue,
    display: FrameImage,
    audio: SilentAudio,
}

impl Session {
    /// Creates a session with a running machine (REQ-UI-003).
    fn new() -> Self {
        Self {
            emulator: Emulator::with_diagnostic_rom(),
            pacer: FramePacer::default(),
            keys: KeyQueue::default(),
            display: FrameImage::default(),
            audio: SilentAudio,
        }
    }

    /// Runs the frames that are due and shows the newest one (REQ-CORE-008,
    /// REQ-UI-007).
    fn tick(&mut self, window: &MainWindow, now: Instant) {
        let state_before = self.emulator.state();
        for _ in 0..self.pacer.frames_due(now) {
            self.emulator
                .run_frame(&mut self.keys, &mut self.display, &mut self.audio);
        }
        if let Some(image) = self.display.take() {
            window.set_frame(image);
        }
        // A frame can end in a fault. Checking for a change keeps other
        // messages in the status line until something happens.
        if self.emulator.state() != state_before {
            self.show_state(window);
        }
    }

    /// Handles the Run and Pause button (REQ-UI-003).
    fn toggle_pause(&mut self, window: &MainWindow) {
        self.emulator.toggle_pause();
        self.pacer.restart();
        self.show_state(window);
    }

    /// Handles the Reset button (REQ-UI-003).
    fn reset(&mut self, window: &MainWindow) {
        self.emulator.reset();
        self.pacer.restart();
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
        self.show_state(window);
        window.set_status(message.into());
        is_disk
    }

    /// Loads the files named on the command line (REQ-UI-010).
    ///
    /// The first disk goes in drive 1 and the second in drive 2.
    fn load_arguments(&mut self, window: &MainWindow, paths: impl Iterator<Item = PathBuf>) {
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
        self.show_state(window);
    }

    /// Handles the Load Disk button (REQ-UI-004).
    ///
    /// This is a placeholder. It says so in the status line, so that the
    /// button does not look broken.
    fn load_disk(&mut self, window: &MainWindow) {
        window.set_status("Loading disks is not available yet.".into());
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
        match translate(text, control) {
            Some(code) => {
                self.keys.push(code);
                true
            }
            None => false,
        }
    }

    /// Updates the controls and the status line to match the machine
    /// (REQ-UI-003, REQ-UI-005).
    fn show_state(&self, window: &MainWindow) {
        let state = self.emulator.state();
        window.set_running(state == RunState::Running);
        window.set_can_run(!matches!(state, RunState::Faulted(_)));
        window.set_status(slint::format!("{state}"));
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

/// Opens the main window and returns when the user closes it (REQ-UI-001).
///
/// Everything runs on the user interface thread, so the shared state needs a
/// `RefCell` but no lock.
///
/// # Errors
///
/// Returns an error if the system cannot open a window.
pub fn run() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    let session = Rc::new(RefCell::new(Session::new()));

    session.borrow().show_state(&window);
    session
        .borrow_mut()
        .load_arguments(&window, std::env::args_os().skip(1).map(PathBuf::from));
    window.on_toggle_pause(with_session(&window, &session, Session::toggle_pause));
    window.on_reset(with_session(&window, &session, Session::reset));
    window.on_restart(with_session(&window, &session, Session::restart));
    window.on_load_disk(with_session(&window, &session, Session::load_disk));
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
