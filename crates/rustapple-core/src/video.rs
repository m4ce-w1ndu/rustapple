//! The framebuffer and the code that draws into it.

use crate::display::DisplaySwitches;
use crate::font::{CELL_HEIGHT, CELL_WIDTH, glyph_row};
use crate::memory::Memory;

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

/// Approximate RGB values of the sixteen lo-res colours, in hardware order.
const LORES_COLOURS: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00], // Black
    [0xE3, 0x1E, 0x60], // Magenta
    [0x60, 0x4E, 0xBD], // Dark blue
    [0xFF, 0x44, 0xFD], // Purple
    [0x00, 0xA3, 0x60], // Dark green
    [0x9C, 0x9C, 0x9C], // Grey 1
    [0x14, 0xCF, 0xFD], // Medium blue
    [0xD0, 0xC3, 0xFF], // Light blue
    [0x60, 0x72, 0x03], // Brown
    [0xFF, 0x6A, 0x3C], // Orange
    [0x9C, 0x9C, 0x9C], // Grey 2
    [0xFF, 0xA0, 0xD0], // Pink
    [0x14, 0xF5, 0x3C], // Light green
    [0xD0, 0xDD, 0x8D], // Yellow
    [0x72, 0xFF, 0xD0], // Aqua
    [0xFF, 0xFF, 0xFF], // White
];

/// Draws the test pattern for the given frame number (REQ-VIDEO-002).
///
/// The upper part shows the sixteen lo-res colours. The lower part shows a
/// checkerboard of 280-mode pixels, which turns uneven or blurred if a frontend
/// scales badly. The white bar between them moves with the frame number, so a
/// paused machine is easy to tell from a running one.
pub fn draw_test_pattern(frame: &mut FrameBuffer, frame_number: u64) {
    const BARS_END: usize = 128;
    const MARKER_END: usize = 136;
    const MARKER_WIDTH: usize = 28;

    // The remainder is below 560, so it always fits.
    let marker = (frame_number * 2 % FRAME_WIDTH as u64) as usize;
    for y in 0..FRAME_HEIGHT {
        for x in 0..FRAME_WIDTH {
            let colour = if y < BARS_END {
                LORES_COLOURS[x * LORES_COLOURS.len() / FRAME_WIDTH]
            } else if y < MARKER_END {
                // Measuring the distance with wrap-around lets the marker
                // leave on the right and return on the left.
                let distance = (x + FRAME_WIDTH - marker) % FRAME_WIDTH;
                LORES_COLOURS[if distance < MARKER_WIDTH { 15 } else { 0 }]
            } else {
                // Two columns make one pixel of a 280 pixel mode.
                LORES_COLOURS[if (x / 2 + y) % 2 == 0 { 15 } else { 0 }]
            };
            frame.set_pixel(x, y, colour);
        }
    }
}

/// Bytes of display memory shown on each line.
const COLUMNS: usize = 40;

/// Rows of text on the screen.
const TEXT_ROWS: usize = 24;

/// First of the four rows that show text in mixed mode.
const MIXED_TEXT_START: usize = 20;

/// Position of black in the colour table.
const BLACK: usize = 0;

/// Position of white in the colour table.
const WHITE: usize = 15;

/// Positions in the colour table of the four hi-res colours.
const PURPLE: usize = 3;
const BLUE: usize = 6;
const ORANGE: usize = 9;
const GREEN: usize = 12;

/// Frames between changes of flashing text, about a quarter of a second.
const FLASH_FRAMES: u64 = 16;

/// Draws the screen as the display switches select it (REQ-VIDEO-003).
///
/// `frame_number` controls the flashing characters.
pub fn draw_screen(
    frame: &mut FrameBuffer,
    memory: &Memory,
    switches: DisplaySwitches,
    frame_number: u64,
) {
    let flash = frame_number / FLASH_FRAMES % 2 == 1;
    for row in 0..TEXT_ROWS {
        if switches.text || (switches.mixed && row >= MIXED_TEXT_START) {
            draw_text_row(frame, memory, switches.page2, row, flash);
        } else if switches.hires {
            for y in row * CELL_HEIGHT..(row + 1) * CELL_HEIGHT {
                draw_hires_line(frame, memory, switches.page2, y);
            }
        } else {
            draw_lores_row(frame, memory, switches.page2, row);
        }
    }
}

/// Returns the address of a row of text or lo-res blocks (REQ-VIDEO-003).
///
/// The rows are not in order in memory. Each group of 128 bytes holds three
/// rows that are eight apart on the screen, which made the video circuit
/// simpler.
fn text_row_address(page2: bool, row: usize) -> u16 {
    let base = if page2 { 0x0800 } else { 0x0400 };
    base + (row % 8 * 0x80 + row / 8 * COLUMNS) as u16
}

/// Draws one row of 40 characters (REQ-VIDEO-003).
fn draw_text_row(frame: &mut FrameBuffer, memory: &Memory, page2: bool, row: usize, flash: bool) {
    let address = text_row_address(page2, row);
    for column in 0..COLUMNS {
        let code = memory.read(address + column as u16);
        let inverse = match code {
            0x00..=0x3F => true,
            0x40..=0x7F => flash,
            0x80.. => false,
        };
        for line in 0..CELL_HEIGHT {
            let bits = glyph_row(code, line);
            for pixel in 0..CELL_WIDTH {
                let lit = bits & (0x40 >> pixel) != 0;
                let colour = if lit != inverse { WHITE } else { BLACK };
                let x = column * CELL_WIDTH + pixel;
                draw_wide_pixel(frame, x, row * CELL_HEIGHT + line, colour);
            }
        }
    }
}

/// Draws one pixel of a 280 pixel mode, which is two frame pixels wide
/// (REQ-VIDEO-001, REQ-VIDEO-003).
fn draw_wide_pixel(frame: &mut FrameBuffer, x: usize, y: usize, colour: usize) {
    frame.set_pixel(x * 2, y, LORES_COLOURS[colour]);
    frame.set_pixel(x * 2 + 1, y, LORES_COLOURS[colour]);
}

/// Draws one row of lo-res blocks (REQ-VIDEO-003).
///
/// Lo-res uses the memory of the text screen. Each byte is two blocks, with
/// the upper block in the low half of the byte.
fn draw_lores_row(frame: &mut FrameBuffer, memory: &Memory, page2: bool, row: usize) {
    let address = text_row_address(page2, row);
    for column in 0..COLUMNS {
        let blocks = memory.read(address + column as u16);
        for line in 0..CELL_HEIGHT {
            let colour = if line < CELL_HEIGHT / 2 {
                blocks & 0x0F
            } else {
                blocks >> 4
            };
            for pixel in 0..CELL_WIDTH {
                let x = column * CELL_WIDTH + pixel;
                draw_wide_pixel(frame, x, row * CELL_HEIGHT + line, usize::from(colour));
            }
        }
    }
}

/// Pixels on a hi-res line.
const HIRES_WIDTH: usize = COLUMNS * CELL_WIDTH;

/// Returns the address of a hi-res line (REQ-VIDEO-003).
///
/// The lines of each group of eight are 1K apart, and the groups are arranged
/// like rows of text.
fn hires_line_address(page2: bool, y: usize) -> u16 {
    let base = if page2 { 0x4000 } else { 0x2000 };
    let row = y / 8;
    base + (y % 8 * 0x400 + row % 8 * 0x80 + row / 8 * COLUMNS) as u16
}

/// Draws one hi-res line (REQ-VIDEO-003).
///
/// Hi-res memory has no colours in it. They come from the way a television
/// reads the signal: a single lit pixel looks coloured, and its colour depends
/// on whether its column is even or odd. Bit 7 of a byte delays its pixels a
/// little, which gives a second pair of colours. Two lit neighbours look white,
/// and a dark pixel between two lit ones takes on their colour.
fn draw_hires_line(frame: &mut FrameBuffer, memory: &Memory, page2: bool, y: usize) {
    let address = hires_line_address(page2, y);
    let mut bytes = [0; COLUMNS];
    for (byte, address) in bytes.iter_mut().zip(address..) {
        *byte = memory.read(address);
    }
    // Pixels go from the low bit up, the opposite of text. Positions outside
    // the line count as dark, and -1 wraps to a value that is also outside.
    let lit = |x: usize| x < HIRES_WIDTH && bytes[x / CELL_WIDTH] >> (x % CELL_WIDTH) & 1 != 0;
    let hue = |x: usize| match (bytes[x / CELL_WIDTH] & 0x80 != 0, x.is_multiple_of(2)) {
        (false, true) => PURPLE,
        (false, false) => GREEN,
        (true, true) => BLUE,
        (true, false) => ORANGE,
    };

    for x in 0..HIRES_WIDTH {
        let (left, right) = (lit(x.wrapping_sub(1)), lit(x + 1));
        let colour = match (left, lit(x), right) {
            (false, true, false) => hue(x),
            (_, true, _) => WHITE,
            (true, false, true) => hue(x - 1),
            (_, false, _) => BLACK,
        };
        draw_wide_pixel(frame, x, y, colour);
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

    /// Checks that the pattern shows colour and changes between frames
    /// (REQ-VIDEO-002).
    #[test]
    fn test_pattern_has_colour_and_motion() {
        let mut first = FrameBuffer::new();
        draw_test_pattern(&mut first, 0);
        // The second of sixteen bars starts 35 pixels in and is magenta.
        assert_eq!(first.as_bytes()[35 * 4..36 * 4], [0xE3, 0x1E, 0x60, 0xFF]);

        let mut second = first.clone();
        draw_test_pattern(&mut second, 1);
        assert_ne!(first, second);
    }

    /// Returns the position in the colour table of a pixel of a 280 pixel mode
    /// (REQ-MAINT-002).
    fn colour_at(frame: &FrameBuffer, x: usize, y: usize) -> usize {
        let start = (y * FRAME_WIDTH + x * 2) * BYTES_PER_PIXEL;
        let pixel = &frame.as_bytes()[start..start + 3];
        LORES_COLOURS
            .iter()
            .position(|colour| colour == pixel)
            .unwrap()
    }

    /// Checks the interleaved row addresses (REQ-VIDEO-003).
    #[test]
    fn text_rows_are_interleaved() {
        for (row, address) in [(0, 0x0400), (1, 0x0480), (8, 0x0428), (23, 0x07D0)] {
            assert_eq!(text_row_address(false, row), address);
        }
        assert_eq!(text_row_address(true, 0), 0x0800);
    }

    /// Checks normal, inverse and flashing characters (REQ-VIDEO-003).
    #[test]
    fn text_attributes() {
        let mut memory = Memory::new();
        // A normal, an inverse and a flashing space.
        memory.write(0x0400, 0xA0);
        memory.write(0x0401, 0x20);
        memory.write(0x0402, 0x60);
        let mut frame = FrameBuffer::new();
        for (number, flashing) in [(0, BLACK), (FLASH_FRAMES, WHITE)] {
            draw_screen(&mut frame, &memory, DisplaySwitches::default(), number);
            assert_eq!(colour_at(&frame, 0, 0), BLACK);
            assert_eq!(colour_at(&frame, 7, 0), WHITE);
            assert_eq!(colour_at(&frame, 14, 0), flashing);
        }
    }

    /// Checks the order of lo-res blocks and the text below them in mixed mode
    /// (REQ-VIDEO-003).
    #[test]
    fn lores_with_mixed_text() {
        let mut memory = Memory::new();
        memory.write(0x0400, 0x9D);
        memory.write(text_row_address(false, 20), 0x20);
        let switches = DisplaySwitches {
            text: false,
            mixed: true,
            ..DisplaySwitches::default()
        };
        let mut frame = FrameBuffer::new();
        draw_screen(&mut frame, &memory, switches, 0);
        assert_eq!(colour_at(&frame, 0, 3), 0x0D);
        assert_eq!(colour_at(&frame, 0, 4), 0x09);
        assert_eq!(colour_at(&frame, 0, 160), WHITE);
    }

    /// Draws a hi-res screen whose first two bytes are given (REQ-MAINT-002).
    fn hires_frame(first: u8, second: u8) -> FrameBuffer {
        let mut memory = Memory::new();
        memory.write(0x2000, first);
        memory.write(0x2001, second);
        let switches = DisplaySwitches {
            text: false,
            hires: true,
            ..DisplaySwitches::default()
        };
        let mut frame = FrameBuffer::new();
        draw_screen(&mut frame, &memory, switches, 0);
        frame
    }

    /// Checks the interleaved line addresses (REQ-VIDEO-003).
    #[test]
    fn hires_lines_are_interleaved() {
        for (y, address) in [(0, 0x2000), (1, 0x2400), (8, 0x2080), (191, 0x3FD0)] {
            assert_eq!(hires_line_address(false, y), address);
        }
    }

    /// Checks the four colours, including across a byte boundary
    /// (REQ-VIDEO-003).
    #[test]
    fn hires_colours_depend_on_column_and_bit_seven() {
        // Every other pixel is lit. Seven pixels to a byte means that the
        // pattern has to change between bytes to stay in even columns.
        for (first, second, colour) in [
            (0x55, 0x2A, PURPLE),
            (0x2A, 0x55, GREEN),
            (0xD5, 0xAA, BLUE),
            (0xAA, 0xD5, ORANGE),
        ] {
            let frame = hires_frame(first, second);
            assert!((1..13).all(|x| colour_at(&frame, x, 0) == colour));
        }
    }

    /// Checks that adjacent pixels are white and gaps are black
    /// (REQ-VIDEO-003).
    #[test]
    fn hires_white_and_black() {
        let frame = hires_frame(0x03, 0x00);
        let colours: Vec<_> = (0..4).map(|x| colour_at(&frame, x, 0)).collect();
        assert_eq!(colours, [WHITE, WHITE, BLACK, BLACK]);
    }
}
