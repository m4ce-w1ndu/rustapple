//! Creates the main window and connects it to the emulator.

use slint::ComponentHandle;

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
    ui::MainWindow::new()?.run()
}
