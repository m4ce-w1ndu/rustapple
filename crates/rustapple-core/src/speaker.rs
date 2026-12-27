//! The one-bit speaker and its conversion to audio samples.

use crate::timing::CPU_CLOCK_HZ;

/// Loudness of the generated square wave, from 0 to 1.
///
/// This is well below full scale because a square wave sounds loud.
const AMPLITUDE: f32 = 0.25;

/// The most samples kept while nobody collects them.
///
/// This is about a third of a second at common rates. Older sound would be too
/// late to be worth playing.
const MAX_SAMPLES: usize = 16_384;

/// The speaker and the samples it has produced (REQ-CORE-011).
#[derive(Debug, Clone)]
pub struct Speaker {
    sample_rate: u32,
    raised: bool,
    /// Progress towards the next sample, in units of 1 / `CPU_CLOCK_HZ`
    /// samples.
    phase: u32,
    samples: Vec<f32>,
}

impl Speaker {
    /// Creates a silent speaker that makes `sample_rate` samples per second
    /// (REQ-CORE-011).
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            raised: false,
            phase: 0,
            samples: Vec::new(),
        }
    }

    /// Moves the speaker cone to its other position (REQ-CORE-011).
    pub fn toggle(&mut self) {
        self.raised = !self.raised;
    }

    /// Generates the samples for `cycles` processor cycles (REQ-CORE-011).
    ///
    /// The clock is not a multiple of any usual sample rate. Keeping the
    /// remainder as an integer means the sample count never drifts. Samples
    /// beyond a fixed limit are dropped, so memory use stays bounded.
    pub fn advance(&mut self, cycles: u32) {
        let level = if self.raised { AMPLITUDE } else { -AMPLITUDE };
        for _ in 0..cycles {
            self.phase += self.sample_rate;
            if self.phase >= CPU_CLOCK_HZ {
                self.phase -= CPU_CLOCK_HZ;
                if self.samples.len() < MAX_SAMPLES {
                    self.samples.push(level);
                }
            }
        }
    }

    /// Returns the samples produced since the last [`Speaker::clear_samples`]
    /// (REQ-CORE-011).
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Forgets the collected samples and keeps the buffer for reuse
    /// (REQ-CORE-011).
    pub fn clear_samples(&mut self) {
        self.samples.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that one emulated second gives exactly one second of samples
    /// (REQ-CORE-011).
    #[test]
    fn sample_count_matches_the_rate() {
        let mut speaker = Speaker::new(44_100);
        let mut count = 0;
        for _ in 0..4 {
            speaker.advance(CPU_CLOCK_HZ / 4);
            count += speaker.samples().len();
            speaker.clear_samples();
        }
        assert_eq!(count, 44_100);
    }

    /// Checks that a toggle changes the sign of later samples
    /// (REQ-CORE-011).
    #[test]
    fn toggle_flips_the_level() {
        let mut speaker = Speaker::new(44_100);
        speaker.advance(100);
        speaker.toggle();
        speaker.advance(100);
        assert_eq!(speaker.samples().first(), Some(&-AMPLITUDE));
        assert_eq!(speaker.samples().last(), Some(&AMPLITUDE));
    }

    /// Checks that uncollected samples stop growing at the limit
    /// (REQ-CORE-011).
    #[test]
    fn uncollected_samples_are_bounded() {
        let mut speaker = Speaker::new(44_100);
        speaker.advance(CPU_CLOCK_HZ);
        assert_eq!(speaker.samples().len(), MAX_SAMPLES);
    }
}
