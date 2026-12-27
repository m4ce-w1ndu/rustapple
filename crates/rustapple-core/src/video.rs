//! The framebuffer and the code that draws into it.

mod scanner;

pub(crate) use scanner::fetch_address;

use crate::banking::Bank;
use crate::display::DisplaySwitches;
use crate::font::{CELL_HEIGHT, CELL_WIDTH, Character};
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

/// Bytes of display memory shown on each line.
pub(crate) const COLUMNS: usize = 40;

/// First of the four rows that show text in mixed mode.
pub(crate) const MIXED_TEXT_START: usize = 20;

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

/// Says whether flashing text is in its light phase (REQ-VIDEO-003).
pub fn flash_phase(frame_number: u64) -> bool {
    frame_number / FLASH_FRAMES % 2 == 1
}

/// The kinds of monitor that can be connected (REQ-VIDEO-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Monitor {
    /// A colour monitor or television.
    #[default]
    Colour,
    /// A monochrome monitor with white dots.
    White,
    /// A monochrome monitor with green dots.
    Green,
    /// A monochrome monitor with amber dots.
    Amber,
}

/// One line of the picture, as each kind of monitor sees it.
///
/// The machine sends a single stream of dots. A monochrome monitor shows them
/// as they are, while a colour monitor reads groups of them as colours.
struct Line {
    dots: [bool; FRAME_WIDTH],
    /// Positions in the colour table.
    colours: [usize; FRAME_WIDTH],
}

impl Line {
    /// Creates a line whose dots look white in colour too, such as text
    /// (REQ-VIDEO-003).
    fn from_dots(dots: [bool; FRAME_WIDTH]) -> Self {
        Self {
            dots,
            colours: dots.map(|lit| if lit { WHITE } else { BLACK }),
        }
    }

    /// Creates a line from solid colours (REQ-VIDEO-003, REQ-VIDEO-005).
    ///
    /// The four bits of a lo-res colour are the dots it consists of, repeated
    /// across the line. Monochrome monitors show them as stripes.
    fn from_colours(colours: [usize; FRAME_WIDTH]) -> Self {
        Self {
            dots: std::array::from_fn(|x| colours[x] >> (x % 4) & 1 != 0),
            colours,
        }
    }

    /// Returns the RGB value of a dot on the given monitor (REQ-VIDEO-005).
    fn pixel(&self, x: usize, monitor: Monitor) -> [u8; 3] {
        let ink = match monitor {
            Monitor::Colour => return LORES_COLOURS[self.colours[x]],
            Monitor::White => [0xF0, 0xF0, 0xF0],
            Monitor::Green => [0x33, 0xFF, 0x66],
            Monitor::Amber => [0xFF, 0xB0, 0x20],
        };
        if self.dots[x] { ink } else { [0, 0, 0] }
    }
}

/// Everything that decides what a line of the picture looks like
/// (REQ-VIDEO-003).
#[derive(Debug, Clone, Copy)]
pub struct Screen<'a> {
    /// The memory that holds the picture.
    pub memory: &'a Memory,
    /// The display switches in effect.
    pub switches: DisplaySwitches,
    /// Whether flashing text is in its light phase.
    pub flash: bool,
    /// The monitor the picture is drawn for.
    pub monitor: Monitor,
}

impl Screen<'_> {
    /// Draws one line of the picture (REQ-VIDEO-003, REQ-VIDEO-005).
    ///
    /// # Panics
    ///
    /// Panics if `y` is outside the frame.
    pub fn draw_line(&self, frame: &mut FrameBuffer, y: usize) {
        let in_mixed_text = self.switches.mixed && y / CELL_HEIGHT >= MIXED_TEXT_START;
        let line = if self.switches.text || in_mixed_text {
            if self.switches.columns_80 {
                self.text_80_line(y)
            } else {
                self.text_line(y)
            }
        } else {
            // Double resolution needs both switches to be on.
            let double = self.switches.columns_80 && self.switches.double_resolution;
            match (self.switches.hires, double) {
                (true, false) => self.hires_line(y),
                (true, true) => self.double_hires_line(y),
                (false, false) => self.lores_line(y),
                (false, true) => self.double_lores_line(y),
            }
        };
        for x in 0..FRAME_WIDTH {
            frame.set_pixel(x, y, line.pixel(x, self.monitor));
        }
    }

    /// Reads the 40 bytes that one bank holds for a line (REQ-VIDEO-003).
    fn fetch(&self, bank: Bank, address: u16) -> [u8; COLUMNS] {
        let mut bytes = [0; COLUMNS];
        for (byte, address) in bytes.iter_mut().zip(address..) {
            *byte = self.memory.read_display(bank, address);
        }
        bytes
    }

    /// Draws a line of 40 column text (REQ-VIDEO-003).
    fn text_line(&self, y: usize) -> Line {
        let codes = self.fetch(
            Bank::Main,
            text_row_address(self.switches.page2, y / CELL_HEIGHT),
        );
        let mut dots = [false; FRAME_WIDTH];
        for (code, cell) in codes.into_iter().zip(dots.chunks_mut(CELL_WIDTH * 2)) {
            let bits = self.character(code).row(y % CELL_HEIGHT);
            for (pixel, pair) in cell.chunks_mut(2).enumerate() {
                pair.fill(bits & (0x40 >> pixel) != 0);
            }
        }
        Line::from_dots(dots)
    }

    /// Reads the 80 bytes of a line that uses both banks (REQ-CORE-006,
    /// REQ-VIDEO-003).
    ///
    /// The banks share the same addresses, and take turns on the screen with
    /// the auxiliary bank first.
    fn fetch_both(&self, address: u16) -> [u8; COLUMNS * 2] {
        let aux = self.fetch(Bank::Aux, address);
        let main = self.fetch(Bank::Main, address);
        std::array::from_fn(|column| {
            if column % 2 == 0 {
                aux[column / 2]
            } else {
                main[column / 2]
            }
        })
    }

    /// Draws a line of 80 column text (REQ-VIDEO-003).
    fn text_80_line(&self, y: usize) -> Line {
        let codes = self.fetch_both(text_row_address(self.switches.page2, y / CELL_HEIGHT));
        let mut dots = [false; FRAME_WIDTH];
        for (code, cell) in codes.into_iter().zip(dots.chunks_mut(CELL_WIDTH)) {
            let bits = self.character(code).row(y % CELL_HEIGHT);
            for (pixel, dot) in cell.iter_mut().enumerate() {
                *dot = bits & (0x40 >> pixel) != 0;
            }
        }
        Line::from_dots(dots)
    }

    /// Works out the look of a screen code on this model (REQ-VIDEO-003).
    fn character(&self, code: u8) -> Character {
        let is_iie = self.memory.rom().model().is_iie();
        Character::decode(code, is_iie, self.switches.alternate_characters, self.flash)
    }

    /// Draws a line of lo-res blocks (REQ-VIDEO-003).
    ///
    /// Lo-res uses the memory of the text screen. Each byte is two blocks, with
    /// the upper block in the low half of the byte.
    fn lores_line(&self, y: usize) -> Line {
        let bytes = self.fetch(
            Bank::Main,
            text_row_address(self.switches.page2, y / CELL_HEIGHT),
        );
        let mut colours = [BLACK; FRAME_WIDTH];
        for (byte, cell) in bytes.into_iter().zip(colours.chunks_mut(CELL_WIDTH * 2)) {
            cell.fill(block_colour(byte, y));
        }
        Line::from_colours(colours)
    }

    /// Draws a hi-res line (REQ-VIDEO-003).
    ///
    /// Hi-res memory has no colours in it. They come from the way a television
    /// reads the signal: a single lit pixel looks coloured, and its colour
    /// depends on whether its column is even or odd. Bit 7 of a byte delays its
    /// pixels a little, which gives a second pair of colours. Two lit neighbours
    /// look white, and a dark pixel between two lit ones takes on their colour.
    fn hires_line(&self, y: usize) -> Line {
        let bytes = self.fetch(Bank::Main, hires_line_address(self.switches.page2, y));
        // Pixels go from the low bit up, the opposite of text. Positions
        // outside the line count as dark, and -1 wraps to a value that is also
        // outside.
        let lit = |x: usize| x < HIRES_WIDTH && bytes[x / CELL_WIDTH] >> (x % CELL_WIDTH) & 1 != 0;
        let hue = |x: usize| match (bytes[x / CELL_WIDTH] & 0x80 != 0, x.is_multiple_of(2)) {
            (false, true) => PURPLE,
            (false, false) => GREEN,
            (true, true) => BLUE,
            (true, false) => ORANGE,
        };

        let mut colours = [BLACK; FRAME_WIDTH];
        for (x, pair) in colours.chunks_mut(2).enumerate() {
            pair.fill(match (lit(x.wrapping_sub(1)), lit(x), lit(x + 1)) {
                (false, true, false) => hue(x),
                (_, true, _) => WHITE,
                (true, false, true) => hue(x - 1),
                (_, false, _) => BLACK,
            });
        }

        let mut dots = [false; FRAME_WIDTH];
        for x in (0..HIRES_WIDTH).filter(|x| lit(*x)) {
            // The delay from bit 7 is one dot. It can push the last pixel past
            // the edge of the line.
            let start = x * 2 + usize::from(bytes[x / CELL_WIDTH] >> 7);
            let end = (start + 2).min(FRAME_WIDTH);
            dots[start..end].fill(true);
        }
        Line { dots, colours }
    }

    /// Draws a line of double lo-res blocks, 80 across (REQ-VIDEO-003).
    fn double_lores_line(&self, y: usize) -> Line {
        let bytes = self.fetch_both(text_row_address(self.switches.page2, y / CELL_HEIGHT));
        let mut colours = [BLACK; FRAME_WIDTH];
        for (column, cell) in colours.chunks_mut(CELL_WIDTH).enumerate() {
            let colour = block_colour(bytes[column], y);
            // Blocks from the main bank are seven dots further on, which
            // cancels the shift.
            cell.fill(if column % 2 == 0 {
                rotate_colour(colour)
            } else {
                colour
            });
        }
        Line::from_colours(colours)
    }

    /// Draws a double hi-res line (REQ-VIDEO-003).
    ///
    /// All 560 dots are independent. A colour monitor sees each group of four
    /// as one of the sixteen lo-res colours.
    fn double_hires_line(&self, y: usize) -> Line {
        let bytes = self.fetch_both(hires_line_address(self.switches.page2, y));
        // Bit 7 has no meaning in this mode.
        let dots: [bool; FRAME_WIDTH] =
            std::array::from_fn(|x| bytes[x / CELL_WIDTH] >> (x % CELL_WIDTH) & 1 != 0);
        let mut colours = [BLACK; FRAME_WIDTH];
        for (group, dots) in colours.chunks_mut(4).zip(dots.chunks(4)) {
            let bits = dots
                .iter()
                .rev()
                .fold(0, |bits, lit| bits << 1 | usize::from(*lit));
            group.fill(rotate_colour(bits));
        }
        Line { dots, colours }
    }
}

/// Moves the bits of a four-bit colour up by one place (REQ-VIDEO-003).
///
/// In the double resolution modes the picture starts seven dots earlier than in
/// the others. A colour depends on where its dots fall relative to the colour
/// signal, so the same bits give a different colour there.
fn rotate_colour(colour: usize) -> usize {
    (colour << 1 | colour >> 3) & 0x0F
}

/// Returns the lo-res colour of a byte on the given line (REQ-VIDEO-003).
fn block_colour(byte: u8, y: usize) -> usize {
    usize::from(if y % CELL_HEIGHT < CELL_HEIGHT / 2 {
        byte & 0x0F
    } else {
        byte >> 4
    })
}

/// Returns the address of a row of text or lo-res blocks (REQ-VIDEO-003).
///
/// The rows are not in order in memory. Each group of 128 bytes holds three
/// rows that are eight apart on the screen, which made the video circuit
/// simpler.
pub(crate) fn text_row_address(page2: bool, row: usize) -> u16 {
    let base = if page2 { 0x0800 } else { 0x0400 };
    base + (row % 8 * 0x80 + row / 8 * COLUMNS) as u16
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemorySize;
    use crate::rom::{MAIN_ROM_SIZE, SystemRom};

    /// Returns memory with an empty ROM (REQ-MAINT-002).
    fn empty_memory() -> Memory {
        let image = vec![0; 0x1000 + MAIN_ROM_SIZE];
        // Any IIe will do, since only it has all modes.
        Memory::new(SystemRom::from_image(&image).unwrap(), MemorySize::K128)
    }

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

    /// Draws every line of a screen on a colour monitor (REQ-MAINT-002).
    fn draw_all(frame: &mut FrameBuffer, memory: &Memory, switches: DisplaySwitches, flash: bool) {
        let screen = Screen {
            memory,
            switches,
            flash,
            monitor: Monitor::Colour,
        };
        for y in 0..FRAME_HEIGHT {
            screen.draw_line(frame, y);
        }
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
        let mut memory = empty_memory();
        // A normal, an inverse and a flashing space.
        memory.write(Bank::Main, 0x0400, 0xA0);
        memory.write(Bank::Main, 0x0401, 0x20);
        memory.write(Bank::Main, 0x0402, 0x60);
        let mut frame = FrameBuffer::new();
        for (flash, flashing) in [(false, BLACK), (true, WHITE)] {
            draw_all(&mut frame, &memory, DisplaySwitches::default(), flash);
            assert_eq!(colour_at(&frame, 0, 0), BLACK);
            assert_eq!(colour_at(&frame, 7, 0), WHITE);
            assert_eq!(colour_at(&frame, 14, 0), flashing);
        }
    }

    /// Checks the order of lo-res blocks and the text below them in mixed mode
    /// (REQ-VIDEO-003).
    #[test]
    fn lores_with_mixed_text() {
        let mut memory = empty_memory();
        memory.write(Bank::Main, 0x0400, 0x9D);
        memory.write(Bank::Main, text_row_address(false, 20), 0x20);
        let switches = DisplaySwitches {
            text: false,
            mixed: true,
            ..DisplaySwitches::default()
        };
        let mut frame = FrameBuffer::new();
        draw_all(&mut frame, &memory, switches, false);
        assert_eq!(colour_at(&frame, 0, 3), 0x0D);
        assert_eq!(colour_at(&frame, 0, 4), 0x09);
        assert_eq!(colour_at(&frame, 0, 160), WHITE);
    }

    /// Draws a hi-res screen whose first two bytes are given (REQ-MAINT-002).
    fn hires_frame(first: u8, second: u8) -> FrameBuffer {
        let mut memory = empty_memory();
        memory.write(Bank::Main, 0x2000, first);
        memory.write(Bank::Main, 0x2001, second);
        let switches = DisplaySwitches {
            text: false,
            hires: true,
            ..DisplaySwitches::default()
        };
        let mut frame = FrameBuffer::new();
        draw_all(&mut frame, &memory, switches, false);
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

    /// Checks that a monochrome monitor shows the dots of a hi-res byte, with
    /// the delay from bit 7, and no colours (REQ-VIDEO-005).
    #[test]
    fn monochrome_shows_single_dots() {
        let mut memory = empty_memory();
        memory.write(Bank::Main, 0x2000, 0x81);
        let screen = Screen {
            memory: &memory,
            switches: DisplaySwitches {
                text: false,
                hires: true,
                ..DisplaySwitches::default()
            },
            flash: false,
            monitor: Monitor::White,
        };
        let mut frame = FrameBuffer::new();
        screen.draw_line(&mut frame, 0);
        let lit: Vec<_> = (0..FRAME_WIDTH)
            .filter(|x| frame.as_bytes()[x * BYTES_PER_PIXEL] != 0)
            .collect();
        assert_eq!(lit, [1, 2]);
    }

    /// Checks that 80 column text takes turns between the banks, starting with
    /// the auxiliary one (REQ-VIDEO-003).
    #[test]
    fn eighty_columns_interleave_the_banks() {
        let mut memory = empty_memory();
        // An inverse space beside a normal one.
        memory.write(Bank::Aux, 0x0400, 0x20);
        memory.write(Bank::Main, 0x0400, 0xA0);
        let switches = DisplaySwitches {
            columns_80: true,
            ..DisplaySwitches::default()
        };
        let mut frame = FrameBuffer::new();
        draw_all(&mut frame, &memory, switches, false);
        let lit = |x: usize| frame.as_bytes()[x * BYTES_PER_PIXEL] != 0;
        assert!((0..7).all(lit));
        assert!(!(7..14).any(lit));
    }

    /// Checks the bytes that Apple documents for solid magenta in double
    /// hi-res, and the matching lo-res colours (REQ-VIDEO-003).
    #[test]
    fn double_resolution_colours() {
        let mut memory = empty_memory();
        for (bank, address, value) in [
            (Bank::Aux, 0x2000, 0x08),
            (Bank::Main, 0x2000, 0x11),
            (Bank::Aux, 0x2001, 0x22),
            (Bank::Main, 0x2001, 0x44),
            (Bank::Aux, 0x0400, 0x08),
            (Bank::Main, 0x0400, 0x01),
        ] {
            memory.write(bank, address, value);
        }
        let mut frame = FrameBuffer::new();
        for hires in [true, false] {
            let switches = DisplaySwitches {
                text: false,
                hires,
                columns_80: true,
                double_resolution: true,
                ..DisplaySwitches::default()
            };
            draw_all(&mut frame, &memory, switches, false);
            assert!((0..7).all(|x| colour_at(&frame, x, 0) == 1));
        }
    }
}
