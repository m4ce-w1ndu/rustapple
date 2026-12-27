//! Sound output.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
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

/// The system's default sound device, or silence if it cannot be used
/// (REQ-UI-008).
pub struct Sound {
    queue: Arc<Mutex<SampleQueue>>,
    sample_rate: u32,
    /// The open connection to the device. Sound stops when it is dropped.
    stream: Option<Stream>,
    muted: bool,
}

impl Sound {
    /// Samples per second when there is no device to ask.
    const DEFAULT_RATE: u32 = 44_100;

    /// Opens the default device and starts playing (REQ-UI-008).
    ///
    /// # Errors
    ///
    /// Returns an error if there is no device or it cannot be opened.
    pub fn open() -> Result<Self, cpal::Error> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or(ErrorKind::DeviceNotAvailable)?;
        let supported = device.default_output_config()?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let sample_rate = config.sample_rate;
        let queue = Arc::new(Mutex::new(SampleQueue::new(sample_rate)));

        let stream = match format {
            SampleFormat::F32 => open_stream::<f32>(&device, config, &queue),
            SampleFormat::I16 => open_stream::<i16>(&device, config, &queue),
            SampleFormat::U16 => open_stream::<u16>(&device, config, &queue),
            SampleFormat::I32 => open_stream::<i32>(&device, config, &queue),
            _ => Err(ErrorKind::UnsupportedConfig.into()),
        }?;
        stream.play()?;
        Ok(Self {
            queue,
            sample_rate,
            stream: Some(stream),
            muted: false,
        })
    }

    /// Creates an output that plays nothing (REQ-UI-008).
    ///
    /// The emulator works without sound, so a missing device is no reason to
    /// stop.
    pub fn silent() -> Self {
        Self {
            queue: Arc::new(Mutex::new(SampleQueue::new(Self::DEFAULT_RATE))),
            sample_rate: Self::DEFAULT_RATE,
            stream: None,
            muted: false,
        }
    }

    /// Returns the rate at which the machine should make samples
    /// (REQ-CORE-011, REQ-UI-008).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Switches the sound on or off (REQ-UI-008).
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }
}

impl AudioOutput for Sound {
    /// Hands the samples to the device's thread (REQ-PLAT-004, REQ-UI-008).
    ///
    /// While muted they are dropped, and the queue runs out into silence.
    fn queue_samples(&mut self, samples: &[f32]) {
        if self.stream.is_some() && !self.muted {
            // The queue stays usable even if the other thread has panicked.
            self.queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(samples);
        }
    }
}

/// Connects the queue to a device that takes samples of type `T`
/// (REQ-UI-008).
///
/// The device calls back on its own thread. The lock is held only while one
/// side copies a few hundred samples, so neither waits for long.
fn open_stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    queue: &Arc<Mutex<SampleQueue>>,
) -> Result<Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let queue = Arc::clone(queue);
    device.build_output_stream(
        config,
        move |output: &mut [T], _| {
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            // The machine has one speaker, so every channel gets the same.
            for frame in output.chunks_mut(channels) {
                frame.fill(T::from_sample(queue.next_sample()));
            }
        },
        |error| eprintln!("sound device: {error}"),
        None,
    )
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
