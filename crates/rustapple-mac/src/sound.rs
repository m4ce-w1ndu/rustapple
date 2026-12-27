//! The sound of the compact Macintosh (REQ-MAC-011).

use crate::video::{CYCLES_PER_LINE, CYCLES_PER_SECOND};

/// How far the sound starts below the end of memory.
const MAIN_BUFFER: usize = 0x300;
/// How far below the end of memory the second buffer is.
const SECOND_BUFFER: usize = 0x5F00;

/// Turns the bytes that are played with every line into samples for the host
/// (REQ-MAC-011).
#[derive(Debug, Clone)]
pub struct Sound {
    sample_rate: u32,
    /// The part of the next host sample that has passed.
    phase: u64,
    samples: Vec<f32>,
}

impl Sound {
    /// Creates the sound for a rate of the host (REQ-MAC-011).
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            phase: 0,
            samples: Vec::new(),
        }
    }

    /// Plays the byte that belongs to a line (REQ-MAC-011).
    ///
    /// The buffer has a word for each of the 370 lines, and the sound is in the
    /// upper half. `volume` goes from 0 to 7.
    pub(crate) fn play_line(&mut self, ram: &[u8], is_main: bool, line: u32, volume: u8) {
        let below = if is_main { MAIN_BUFFER } else { SECOND_BUFFER };
        let byte = ram[ram.len() - below + line as usize * 2];
        let level = (f32::from(byte) - 128.0) / 128.0 * f32::from(volume) / 7.0;
        self.phase += u64::from(self.sample_rate) * u64::from(CYCLES_PER_LINE);
        while self.phase >= u64::from(CYCLES_PER_SECOND) {
            self.phase -= u64::from(CYCLES_PER_SECOND);
            self.samples.push(level);
        }
    }

    /// Returns the samples since the last call, each from -1 to 1
    /// (REQ-MAC-011).
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}
