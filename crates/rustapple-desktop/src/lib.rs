//! The desktop frontend of RustApple.
//!
//! The program itself is a thin wrapper around [`app::run`]. Keeping the rest
//! in a library makes it easy to test (REQ-MAINT-002).

pub mod app;
pub mod audio;
pub mod disks;
pub mod display;
pub mod emulator;
mod fonts;
pub mod inspector;
pub mod keyboard;
pub mod launch;
pub mod launcher;
pub mod macintosh;
pub mod media;
pub mod meter;
pub mod pacer;
pub mod parameter_memory;
pub mod profile;
pub mod rom_folder;
pub mod tools;

/// The code Slint generates from the files in `ui`.
///
/// This is the only place where unsafe code is accepted (REQ-MAINT-003).
#[allow(missing_docs, unsafe_code)]
mod ui {
    slint::include_modules!();
}
