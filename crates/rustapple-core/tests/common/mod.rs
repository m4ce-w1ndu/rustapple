//! Helpers for tests that run real software.

use std::collections::VecDeque;

use rustapple_core::banking::Bank;
use rustapple_core::host::{AudioOutput, InputSource, InputState, VideoOutput};
use rustapple_core::machine::Machine;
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
pub fn run(machine: &mut Machine, text: &str, frames: u32) {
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
pub fn screen(machine: &Machine) -> Vec<String> {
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
