//! The desktop frontend of RustApple II.
//!
//! The program itself is a thin wrapper around [`app::run`]. Keeping the rest
//! in a library makes it easy to test (REQ-MAINT-002).

pub mod app;
pub mod audio;
pub mod display;
pub mod emulator;
pub mod inspector;
pub mod keyboard;
pub mod launch;
pub mod media;
pub mod meter;
pub mod pacer;
pub mod profile;
pub mod rom_folder;
