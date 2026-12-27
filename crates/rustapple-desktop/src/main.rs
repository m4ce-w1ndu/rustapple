//! The RustApple II desktop program.

// Keep Windows from opening a console next to the window. Debug builds leave
// the console in place so that panics can be read.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Starts the desktop frontend (REQ-UI-001).
fn main() -> Result<(), slint::PlatformError> {
    rustapple_desktop::app::run()
}
