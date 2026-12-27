//! Pictures with colours (REQ-MAC-018).

/// A finished picture with any size (REQ-MAC-018).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picture {
    /// Pixels in a line.
    pub width: usize,
    /// Lines.
    pub height: usize,
    /// Red, green, blue and opacity of each pixel from the upper left.
    pub rgba: Vec<u8>,
}

/// The table that gives numbers their colours (REQ-MAC-018).
#[derive(Debug, Clone)]
pub struct Palette {
    colours: [[u8; 3]; 256],
    /// The entry that the program changes, and the next part of it.
    entry: u8,
    part: usize,
}

impl Default for Palette {
    /// Starts with everything black (REQ-MAC-018).
    fn default() -> Self {
        Self {
            colours: [[0; 3]; 256],
            entry: 0,
            part: 0,
        }
    }
}

impl Palette {
    /// Chooses the entry to change (REQ-MAC-018).
    pub fn select(&mut self, entry: u8) {
        (self.entry, self.part) = (entry, 0);
    }

    /// Writes the next part of an entry. After blue, the next entry follows
    /// (REQ-MAC-018).
    pub fn write(&mut self, value: u8) {
        self.colours[usize::from(self.entry)][self.part] = value;
        self.advance();
    }

    /// Reads the next part of an entry (REQ-MAC-018).
    pub fn read(&mut self) -> u8 {
        let value = self.colours[usize::from(self.entry)][self.part];
        self.advance();
        value
    }

    /// Goes to the next part or entry (REQ-MAC-018).
    fn advance(&mut self) {
        self.part = (self.part + 1) % 3;
        if self.part == 0 {
            self.entry = self.entry.wrapping_add(1);
        }
    }

    /// Draws lines from memory (REQ-MAC-018).
    ///
    /// `bits` are those of a pixel: 1, 2, 4 or 8. Numbers with fewer bits use the
    /// end of the table.
    pub fn draw(&self, picture: &mut Picture, memory: &[u8], line_bytes: usize, bits: u32) {
        let (width, height) = (picture.width, picture.height);
        picture.rgba.clear();
        picture.rgba.reserve(width * height * 4);
        let used = (1u32 << bits) - 1;
        let first = !(used as u8);
        let count = (8 / bits) as usize;
        for line in 0..height {
            let start = line * line_bytes;
            for byte in &memory[start..start + width / count] {
                for index in 0..count as u32 {
                    let shift = 8 - bits * (index + 1);
                    let number = first | (byte >> shift) & used as u8;
                    let [red, green, blue] = self.colours[usize::from(number)];
                    picture.rgba.extend([red, green, blue, 0xFF]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a few bits choose from the end of the table
    /// (REQ-MAC-018).
    #[test]
    fn numbers_become_colours() {
        let mut palette = Palette::default();
        palette.select(0xFE);
        for value in [1, 2, 3, 4, 5, 6] {
            palette.write(value);
        }
        let mut picture = Picture {
            width: 8,
            height: 1,
            ..Picture::default()
        };
        palette.draw(&mut picture, &[0b0100_0000], 1, 1);
        assert_eq!(
            picture.rgba[..12],
            [1, 2, 3, 255, 4, 5, 6, 255, 1, 2, 3, 255]
        );
        palette.draw(&mut picture, &[0xFF, 0xFE, 0, 0, 0, 0, 0, 0], 8, 8);
        assert_eq!(picture.rgba[..8], [4, 5, 6, 255, 1, 2, 3, 255]);
        palette.select(0xFE);
        assert_eq!([palette.read(), palette.read()], [1, 2]);
    }
}
