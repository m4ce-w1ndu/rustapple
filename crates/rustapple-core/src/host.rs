//! The traits a frontend implements to connect the core to its platform.
//!
//! The machine calls them once per frame. Implementations should return
//! quickly, because the machine waits for them.

use crate::video::FrameBuffer;

/// The state of the host's controls for one frame (REQ-PLAT-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputState {
    /// The ASCII code of a key pressed since the last frame, if any.
    pub key: Option<u8>,
    /// The three push buttons, true while held down.
    pub buttons: [bool; 3],
    /// The four paddle positions, where a joystick uses two for its axes.
    ///
    /// The machine does not read these yet (REQ-CORE-010).
    pub paddles: [u8; 4],
}

impl Default for InputState {
    /// Describes a machine nobody is touching, with paddles centred
    /// (REQ-CORE-010).
    fn default() -> Self {
        Self {
            key: None,
            buttons: [false; 3],
            paddles: [127; 4],
        }
    }
}

/// Supplies keyboard and joystick input (REQ-PLAT-004).
pub trait InputSource {
    /// Returns the input for the frame about to run (REQ-CORE-009,
    /// REQ-CORE-010, REQ-PLAT-004).
    ///
    /// Each key press should be returned once. If several are waiting, the
    /// source should keep the rest for later frames.
    fn poll(&mut self) -> InputState;
}

/// Receives finished pictures (REQ-PLAT-004).
pub trait VideoOutput {
    /// Shows or stores a frame (REQ-VIDEO-001, REQ-PLAT-004).
    fn present(&mut self, frame: &FrameBuffer);
}

/// Receives sound (REQ-PLAT-004).
pub trait AudioOutput {
    /// Takes the mono samples of one frame, each from -1 to 1 (REQ-CORE-011,
    /// REQ-PLAT-004).
    ///
    /// An implementation should copy them to a queue and return without
    /// waiting for them to be played.
    fn queue_samples(&mut self, samples: &[f32]);
}
