//! Starts real system ROMs and types a line of BASIC.
//!
//! Apple's ROMs are under copyright and not part of this repository. To run
//! these tests, set `RUSTAPPLE_TEST_ROMS` to a list of ROM files, separated
//! like the entries of `PATH`, and run `cargo test -- --ignored`.

use std::collections::VecDeque;
use std::env;
use std::fs;

use rustapple_core::banking::Bank;
use rustapple_core::host::{AudioOutput, InputSource, InputState, VideoOutput};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::{Model, SystemRom};
use rustapple_core::video::FrameBuffer;

/// A host that types prepared text and ignores picture and sound.
#[derive(Default)]
struct Typist {
    text: VecDeque<u8>,
    frames: u32,
}

impl InputSource for Typist {
    /// Presses a key every eighth frame, so that the ROM can keep up
    /// (REQ-CORE-009).
    fn poll(&mut self) -> InputState {
        self.frames += 1;
        let ready = self.frames.is_multiple_of(8);
        InputState {
            key: if ready { self.text.pop_front() } else { None },
            ..InputState::default()
        }
    }
}

impl VideoOutput for Typist {
    /// Ignores the picture (REQ-MAINT-002).
    fn present(&mut self, _frame: &FrameBuffer) {}
}

impl AudioOutput for Typist {
    /// Ignores the sound (REQ-MAINT-002).
    fn queue_samples(&mut self, _samples: &[f32]) {}
}

/// Types text and runs the machine for some frames (REQ-MAINT-002).
fn run(machine: &mut Machine, text: &str, frames: u32) {
    let mut typist = Typist {
        text: text.bytes().collect(),
        ..Typist::default()
    };
    for _ in 0..frames {
        machine
            .run_frame(&mut typist, &mut Typist::default(), &mut Typist::default())
            .unwrap();
    }
}

/// Returns the rows of the 40 column text screen (REQ-MAINT-002).
fn screen(machine: &Machine) -> Vec<String> {
    (0..24)
        .map(|row| {
            let start = 0x0400 + row % 8 * 0x80 + row / 8 * 40;
            let row: String = (start..start + 40)
                .map(|address| machine.bus.memory.read(Bank::Main, address) & 0x7F)
                .map(char::from)
                .collect();
            row.trim_end().to_owned()
        })
        .collect()
}

/// Starts each ROM without a disk and lets BASIC do a sum (REQ-CORE-005,
/// REQ-CORE-009, REQ-CORE-013).
#[test]
#[ignore = "needs system ROMs"]
fn roms_start_basic() {
    let roms = env::var_os("RUSTAPPLE_TEST_ROMS").expect("the variable should list ROM files");
    for path in env::split_paths(&roms) {
        let rom = SystemRom::from_image(&fs::read(&path).unwrap()).unwrap();
        let mut machine = Machine::new(MachineConfig::default(), rom);
        run(&mut machine, "", 120);
        if machine.model() == Model::AppleII {
            // Control+B starts Integer BASIC from the monitor.
            run(&mut machine, "\u{2}\r", 60);
        }
        run(&mut machine, "PRINT 6*7\r", 200);
        let screen = screen(&machine);
        assert!(
            screen.iter().any(|row| row == "42"),
            "{} did not answer:\n{}",
            path.display(),
            screen.join("\n")
        );
        println!("{}: {}", path.display(), machine.model());
    }
}
