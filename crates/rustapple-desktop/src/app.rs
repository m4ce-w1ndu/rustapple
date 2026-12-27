//! Creates the main window and connects it to the emulator.

use rustapple_core::host::VideoOutput;
use rustapple_core::video::{FrameBuffer, draw_test_pattern};
use slint::ComponentHandle;

use crate::display::FrameImage;

/// The code Slint generates from the files in `ui`.
///
/// This is the only place where unsafe code is accepted (REQ-MAINT-003).
#[allow(missing_docs, unsafe_code)]
mod ui {
    slint::include_modules!();
}

/// Opens the main window and returns when the user closes it (REQ-UI-001).
///
/// # Errors
///
/// Returns an error if the system cannot open a window.
pub fn run() -> Result<(), slint::PlatformError> {
    let window = ui::MainWindow::new()?;

    let mut frame = FrameBuffer::new();
    let mut output = FrameImage::default();
    draw_test_pattern(&mut frame, 0);
    output.present(&frame);
    if let Some(image) = output.take() {
        window.set_frame(image);
    }

    window.run()
}
