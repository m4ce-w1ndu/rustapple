//! The black and white screen of the compact Macintosh (REQ-MAC-007).

/// Pixels in a line.
pub const WIDTH: usize = 512;
/// Visible lines.
pub const HEIGHT: usize = 342;
/// Bytes in a line, with eight pixels each.
const LINE_BYTES: usize = WIDTH / 8;

/// Processor cycles in a line, including the way back of the beam.
pub const CYCLES_PER_LINE: u32 = 352;
/// Lines in a frame, including the invisible ones.
pub const LINES_PER_FRAME: u32 = 370;
/// Processor cycles in a second.
pub const CYCLES_PER_SECOND: u32 = 7_833_600;

/// How far the picture starts below the end of memory.
pub(crate) const MAIN_SCREEN: usize = 0x5900;
/// How far below the main picture the second one is.
const SECOND_SCREEN: usize = 0x8000;

/// A finished picture (REQ-MAC-007).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The pixels from the upper left, with a set bit for black.
    bits: Vec<u8>,
}

impl Default for Frame {
    /// Returns a white picture (REQ-MAC-007).
    fn default() -> Self {
        Self {
            bits: vec![0; LINE_BYTES * HEIGHT],
        }
    }
}

impl Frame {
    /// Copies a line from memory, where the picture is a part of the RAM
    /// (REQ-MAC-007).
    pub(crate) fn draw_line(&mut self, ram: &[u8], is_main: bool, line: usize) {
        let below = if is_main { 0 } else { SECOND_SCREEN };
        let start = ram.len() - MAIN_SCREEN - below + line * LINE_BYTES;
        self.bits[line * LINE_BYTES..][..LINE_BYTES]
            .copy_from_slice(&ram[start..start + LINE_BYTES]);
    }

    /// Says whether a pixel is black (REQ-MAC-007).
    pub fn is_black(&self, x: usize, y: usize) -> bool {
        self.bits[y * LINE_BYTES + x / 8] & 0x80 >> (x % 8) != 0
    }

    /// Returns the picture as red, green, blue and opacity (REQ-MAC-007).
    pub fn to_rgba(&self) -> Vec<u8> {
        self.bits
            .iter()
            .flat_map(|byte| (0..8).map(move |bit| byte & 0x80 >> bit != 0))
            .flat_map(|is_black| {
                let level = if is_black { 0x00 } else { 0xFF };
                [level, level, level, 0xFF]
            })
            .collect()
    }
}
