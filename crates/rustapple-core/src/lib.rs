//! The Apple II emulation core.
//!
//! This crate emulates the machine and nothing else. It does not open windows,
//! read files, play sound or look at the clock (REQ-PLAT-001). A frontend
//! supplies those services and drives the core one video frame at a time.

// The workspace only denies unsafe code. The core never needs an exception
// (REQ-MAINT-003).
#![forbid(unsafe_code)]

pub mod assembler;
pub mod banking;
pub mod builtin;
pub mod bus;
pub mod cpu;
pub mod debugger;
pub mod disassembler;
pub mod disk;
pub mod display;
mod font;
pub mod host;
pub mod input;
pub mod instructions;
pub mod lessons;
pub mod machine;
pub mod memory;
pub mod regions;
pub mod rom;
pub mod slots;
pub mod speaker;
pub mod timing;
pub mod video;
