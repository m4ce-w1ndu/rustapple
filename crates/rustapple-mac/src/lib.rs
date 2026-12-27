//! The emulation core for Macintosh computers with a 68k processor.
//!
//! Like the Apple II core, this crate emulates the machine and nothing else. It
//! does not open windows, read files, play sound or look at the clock
//! (REQ-PLAT-001). The first machine is the Macintosh Plus.

// The workspace only denies unsafe code. The core never needs an exception
// (REQ-MAINT-003).
#![forbid(unsafe_code)]

pub mod clock;
pub mod cpu;
pub mod keyboard;
pub mod mouse;
pub mod serial;
pub mod via;
