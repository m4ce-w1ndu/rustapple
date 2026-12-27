//! Turns core framebuffers into Slint images.

use rustapple_core::host::VideoOutput;
use rustapple_core::video::{FRAME_HEIGHT, FRAME_WIDTH, FrameBuffer};
use rustapple_mac::video as mac_video;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Holds the newest frame until the window collects it (REQ-PLAT-004).
#[derive(Default)]
pub struct FrameImage {
    latest: Option<Image>,
}

impl FrameImage {
    /// Returns the newest frame, or nothing if it was already taken
    /// (REQ-UI-001).
    pub fn take(&mut self) -> Option<Image> {
        self.latest.take()
    }

    /// Takes a picture of the Macintosh (REQ-MAC-007).
    pub fn show_macintosh(&mut self, frame: &mac_video::Frame) {
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &frame.to_rgba(),
            mac_video::WIDTH as u32,
            mac_video::HEIGHT as u32,
        );
        self.latest = Some(Image::from_rgba8(buffer));
    }
}

impl VideoOutput for FrameImage {
    /// Copies the frame into an image Slint can keep (REQ-VIDEO-001,
    /// REQ-PLAT-004).
    ///
    /// Slint may still be drawing the previous image, so each frame gets its
    /// own buffer. It is about 430 KB, which is cheap to copy 60 times a
    /// second.
    fn present(&mut self, frame: &FrameBuffer) {
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            frame.as_bytes(),
            FRAME_WIDTH as u32,
            FRAME_HEIGHT as u32,
        );
        self.latest = Some(Image::from_rgba8(buffer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that pixels survive the conversion and that a frame is handed
    /// out once (REQ-VIDEO-001, REQ-UI-001).
    #[test]
    fn frame_becomes_an_image() {
        let mut frame = FrameBuffer::new();
        frame.set_pixel(3, 0, [10, 20, 30]);
        let mut output = FrameImage::default();
        output.present(&frame);

        let pixels = output.take().unwrap().to_rgba8().unwrap();
        assert_eq!((pixels.width(), pixels.height()), (560, 192));
        assert_eq!(pixels.as_slice()[3], Rgba8Pixel::new(10, 20, 30, 255));
        assert!(output.take().is_none());
    }
}
