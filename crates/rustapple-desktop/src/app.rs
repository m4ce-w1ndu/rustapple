//! Creates the main window and connects it to the emulator.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer, TimerMode};

use crate::audio::SilentAudio;
use crate::display::FrameImage;
use crate::emulator::Emulator;
use crate::keyboard::KeyQueue;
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
        for _ in 0..self.pacer.frames_due(now) {
            self.emulator
                .run_frame(&mut self.keys, &mut self.display, &mut self.audio);
        }
        if let Some(image) = self.display.take() {
            window.set_frame(image);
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

    // The timer stops when it is dropped, so it has to outlive the event loop.
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TICK_INTERVAL, {
        let window = window.as_weak();
        let session = Rc::clone(&session);
        move || {
            if let Some(window) = window.upgrade() {
                session.borrow_mut().tick(&window, Instant::now());
            }
        }
    });

    window.run()
}
