//! Sound output.

use rustapple_core::host::AudioOutput;

/// An audio output that plays nothing.
///
/// It stands in until a real device is connected (REQ-UI-008). That output will
/// implement the same trait, so only the place that creates it has to change.
#[derive(Debug, Default)]
pub struct SilentAudio;

impl AudioOutput for SilentAudio {
    /// Discards the samples (REQ-PLAT-004).
    fn queue_samples(&mut self, _samples: &[f32]) {}
}
