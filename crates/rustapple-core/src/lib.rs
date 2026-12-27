//! The Apple II emulation core.
//!
//! This crate emulates the machine and nothing else. It does not open windows,
//! read files, play sound or look at the clock (REQ-PLAT-001). A frontend
//! supplies those services and drives the core one video frame at a time.

pub mod bus;
pub mod cpu;
pub mod diagnostic;
pub mod disk;
pub mod display;
pub mod host;
pub mod input;
pub mod machine;
pub mod memory;
pub mod speaker;
pub mod timing;
pub mod video;
