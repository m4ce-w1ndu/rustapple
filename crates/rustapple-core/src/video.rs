//! The framebuffer and the code that draws into it.

/// Width of a frame in pixels (REQ-VIDEO-001).
pub const FRAME_WIDTH: usize = 560;

/// Height of a frame in pixels (REQ-VIDEO-001).
pub const FRAME_HEIGHT: usize = 192;

/// Bytes used by one RGBA pixel.
const BYTES_PER_PIXEL: usize = 4;

/// One picture in RGBA order with 8 bits per channel (REQ-VIDEO-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    pixels: Box<[u8]>,
}

impl FrameBuffer {
    /// Creates a black, opaque frame (REQ-VIDEO-001).
    pub fn new() -> Self {
        Self {
            pixels: [0, 0, 0, 0xFF].repeat(FRAME_WIDTH * FRAME_HEIGHT).into(),
        }
    }

    /// Returns all pixels row by row, starting at the top left
    /// (REQ-VIDEO-001).
    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    /// Sets the colour of one pixel and makes it opaque (REQ-VIDEO-001).
    ///
    /// # Panics
    ///
    /// Panics if the position is outside the frame.
    pub fn set_pixel(&mut self, x: usize, y: usize, [red, green, blue]: [u8; 3]) {
        // Without this check a large x would silently land on a later row.
        assert!(x < FRAME_WIDTH && y < FRAME_HEIGHT, "pixel outside frame");
        let start = (y * FRAME_WIDTH + x) * BYTES_PER_PIXEL;
        self.pixels[start..start + BYTES_PER_PIXEL].copy_from_slice(&[red, green, blue, 0xFF]);
    }
}

impl Default for FrameBuffer {
    /// Creates the same black frame as [`FrameBuffer::new`] (REQ-VIDEO-001).
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the size of a frame and where a pixel is stored
    /// (REQ-VIDEO-001).
    #[test]
    fn pixels_are_stored_as_rgba_rows() {
        let mut frame = FrameBuffer::new();
        assert_eq!(frame.as_bytes().len(), 560 * 192 * 4);

        frame.set_pixel(1, 1, [1, 2, 3]);
        let start = (560 + 1) * 4;
        assert_eq!(frame.as_bytes()[start..start + 4], [1, 2, 3, 0xFF]);
    }
}
