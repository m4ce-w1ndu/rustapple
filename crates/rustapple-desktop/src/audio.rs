//! Sound output.

use std::collections::VecDeque;

use rustapple_core::host::AudioOutput;

/// Samples on their way from the emulator to the sound device (REQ-UI-008).
///
/// The emulator delivers a frame's worth at a time and the device takes them in
/// blocks of its own size, so some have to wait here.
#[derive(Debug)]
pub struct SampleQueue {
    samples: VecDeque<f32>,
    /// Samples to collect before playing starts.
    start_level: usize,
    playing: bool,
    /// The last input and output of the filter in [`SampleQueue::push`].
    previous_input: f32,
    previous_output: f32,
}

/// How much of the filter's output carries over to the next sample.
///
/// At common sample rates this removes only what is below about 35 Hz.
const FILTER_DECAY: f32 = 0.995;

impl SampleQueue {
    /// Creates an empty queue for a device with the given rate (REQ-UI-008).
    ///
    /// Playing starts once 50 ms are waiting. That is three frames, which is
    /// enough to cover an unevenly timed one.
    pub fn new(sample_rate: u32) -> Self {
        Self {
            samples: VecDeque::new(),
            start_level: sample_rate as usize / 20,
            playing: false,
            previous_input: 0.0,
            previous_output: 0.0,
        }
    }

    /// Adds samples from the emulator (REQ-UI-008).
    ///
    /// The speaker rests at one of its two ends, which would be a constant
    /// offset in the signal and a click whenever sound starts or stops. A
    /// high-pass filter lets it settle to zero, as a real speaker does.
    ///
    /// The emulator and the sound device follow different clocks. If the
    /// emulator is ahead, the oldest samples are dropped so that the delay
    /// does not grow.
    pub fn push(&mut self, samples: &[f32]) {
        for input in samples {
            let output = input - self.previous_input + FILTER_DECAY * self.previous_output;
            self.previous_input = *input;
            self.previous_output = output;
            self.samples.push_back(output);
        }
        let excess = self.samples.len().saturating_sub(self.start_level * 3);
        self.samples.drain(..excess);
    }

    /// Takes the next sample for the device (REQ-UI-008).
    ///
    /// Returns silence if nothing is waiting, and then waits for the queue to
    /// fill up again. Otherwise every later sample would come at the last
    /// moment and the sound would crackle.
    pub fn next_sample(&mut self) -> f32 {
        if !self.playing && self.samples.len() < self.start_level {
            return 0.0;
        }
        let sample = self.samples.pop_front();
        self.playing = sample.is_some();
        sample.unwrap_or(0.0)
    }
}

/// An audio output that plays nothing.
#[derive(Debug, Default)]
pub struct SilentAudio;

impl AudioOutput for SilentAudio {
    /// Discards the samples (REQ-PLAT-004).
    fn queue_samples(&mut self, _samples: &[f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that playing waits for the start level, both at first and after
    /// running dry (REQ-UI-008).
    #[test]
    fn queue_fills_before_playing() {
        let mut queue = SampleQueue::new(1_000);
        queue.push(&[1.0; 49]);
        assert_eq!(queue.next_sample(), 0.0);
        queue.push(&[1.0]);
        assert_eq!(queue.next_sample(), 1.0);
        for _ in 0..50 {
            queue.next_sample();
        }
        queue.push(&[-1.0]);
        assert_eq!(queue.next_sample(), 0.0);
    }

    /// Checks that a speaker at rest becomes silent (REQ-UI-008).
    #[test]
    fn constant_level_fades_out() {
        let mut queue = SampleQueue::new(1_000);
        queue.push(&[0.25; 5_000]);
        assert!(queue.samples.iter().all(|sample| sample.abs() < 0.001));
    }

    /// Checks that the delay stays bounded (REQ-UI-008).
    #[test]
    fn old_samples_are_dropped() {
        let mut queue = SampleQueue::new(1_000);
        queue.push(&[0.0; 5_000]);
        assert_eq!(queue.samples.len(), 150);
    }
}
