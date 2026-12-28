//! The emulation core for Macintosh computers with a 68k processor.
//!
//! Like the Apple II core, this crate emulates the machine and nothing else. It
//! does not open windows, read files, play sound or look at the clock
//! (REQ-PLAT-001). The first machine is the Macintosh Plus.

// The workspace only denies unsafe code. The core never needs an exception
// (REQ-MAINT-003).
#![forbid(unsafe_code)]

pub mod adb;
pub mod blank_volume;
pub mod bus;
pub mod cd_drive;
pub mod clock;
pub mod cpu;
pub mod dafb;
pub mod disk;
pub mod floppy;
pub mod gcr;
pub mod iici;
pub mod iwm;
pub mod keyboard;
pub mod machine;
pub mod mouse;
pub mod palette;
pub mod quadra;
pub mod rom;
pub mod scsi;
pub mod scsi96;
pub mod serial;
pub mod sound;
pub mod sound_chip;
pub mod via;
pub mod video;
pub mod video_controller;
pub mod volume;
