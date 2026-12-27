//! The shapes of the text characters.
//!
//! The real machine keeps these in a ROM that is under copyright. This set was
//! drawn for the project in the same 5 by 7 grid (REQ-MAINT-004).

/// Height of a character cell in scan lines. The last line is always blank.
pub(crate) const CELL_HEIGHT: usize = 8;

/// Width of a character cell in 280-mode pixels, with a blank column on each
/// side of the shape.
pub(crate) const CELL_WIDTH: usize = 7;

/// One row of five pixels per number, with the leftmost pixel in bit 4.
///
/// The order is that of the screen codes: `@`, the letters and brackets come
/// first, and the space, punctuation and digits follow.
#[rustfmt::skip]
const GLYPHS: [[u8; 7]; 64] = [
    [0b01110, 0b10001, 0b10101, 0b10111, 0b10110, 0b10000, 0b01111], // @
    [0b00100, 0b01010, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001], // A
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110], // B
    [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110], // C
    [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110], // D
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111], // E
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000], // F
    [0b01111, 0b10000, 0b10000, 0b10011, 0b10001, 0b10001, 0b01111], // G
    [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001], // H
    [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110], // I
    [0b00001, 0b00001, 0b00001, 0b00001, 0b00001, 0b10001, 0b01110], // J
    [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001], // K
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111], // L
    [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001], // M
    [0b10001, 0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001], // N
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110], // O
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000], // P
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101], // Q
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001], // R
    [0b01110, 0b10001, 0b10000, 0b01110, 0b00001, 0b10001, 0b01110], // S
    [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100], // T
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110], // U
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100], // V
    [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001], // W
    [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001], // X
    [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100], // Y
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111], // Z
    [0b11111, 0b11000, 0b11000, 0b11000, 0b11000, 0b11000, 0b11111], // [
    [0b00000, 0b10000, 0b01000, 0b00100, 0b00010, 0b00001, 0b00000], // backslash
    [0b11111, 0b00011, 0b00011, 0b00011, 0b00011, 0b00011, 0b11111], // ]
    [0b00000, 0b00000, 0b00100, 0b01010, 0b10001, 0b00000, 0b00000], // ^
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111], // _
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000], // space
    [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100], // !
    [0b01010, 0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000], // "
    [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010], // #
    [0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100], // $
    [0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011], // %
    [0b01000, 0b10100, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101], // &
    [0b00100, 0b00100, 0b00100, 0b00000, 0b00000, 0b00000, 0b00000], // '
    [0b00100, 0b01000, 0b10000, 0b10000, 0b10000, 0b01000, 0b00100], // (
    [0b00100, 0b00010, 0b00001, 0b00001, 0b00001, 0b00010, 0b00100], // )
    [0b00100, 0b10101, 0b01110, 0b00100, 0b01110, 0b10101, 0b00100], // *
    [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000], // +
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000], // ,
    [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000], // -
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100], // .
    [0b00000, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b00000], // /
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110], // 0
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110], // 1
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111], // 2
    [0b11111, 0b00001, 0b00010, 0b00110, 0b00001, 0b10001, 0b01110], // 3
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010], // 4
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110], // 5
    [0b00111, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110], // 6
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000], // 7
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110], // 8
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b11100], // 9
    [0b00000, 0b00000, 0b00100, 0b00000, 0b00100, 0b00000, 0b00000], // :
    [0b00000, 0b00000, 0b00100, 0b00000, 0b00100, 0b00100, 0b01000], // ;
    [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010], // <
    [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000], // =
    [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000], // >
    [0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100], // ?
];

/// The lowercase letters and the symbols that follow them in ASCII, which only
/// the Apple IIe can show. Some of them use the last line of the cell.
#[rustfmt::skip]
const LOWERCASE_GLYPHS: [[u8; CELL_HEIGHT]; 32] = [
    [0b01000, 0b00100, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000], // `
    [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111, 0b00000], // a
    [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110, 0b00000], // b
    [0b00000, 0b00000, 0b01111, 0b10000, 0b10000, 0b10000, 0b01111, 0b00000], // c
    [0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111, 0b00000], // d
    [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01111, 0b00000], // e
    [0b00110, 0b01001, 0b01000, 0b11110, 0b01000, 0b01000, 0b01000, 0b00000], // f
    [0b00000, 0b00000, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110], // g
    [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b00000], // h
    [0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110, 0b00000], // i
    [0b00010, 0b00000, 0b00110, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100], // j
    [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b00000], // k
    [0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110, 0b00000], // l
    [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10101, 0b10001, 0b00000], // m
    [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b00000], // n
    [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110, 0b00000], // o
    [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000], // p
    [0b00000, 0b00000, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001], // q
    [0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000, 0b00000], // r
    [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110, 0b00000], // s
    [0b01000, 0b01000, 0b11110, 0b01000, 0b01000, 0b01001, 0b00110, 0b00000], // t
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101, 0b00000], // u
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100, 0b00000], // v
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010, 0b00000], // w
    [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b00000], // x
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110], // y
    [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111, 0b00000], // z
    [0b00110, 0b01000, 0b01000, 0b10000, 0b01000, 0b01000, 0b00110, 0b00000], // {
    [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100], // |
    [0b01100, 0b00010, 0b00010, 0b00001, 0b00010, 0b00010, 0b01100, 0b00000], // }
    [0b01101, 0b10110, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000], // ~
    [0b01010, 0b10101, 0b01010, 0b10101, 0b01010, 0b10101, 0b01010, 0b00000], // checkerboard, which the IIe uses as its cursor
];

/// The number of the first lowercase shape.
const LOWERCASE_START: u8 = 0x40;

/// How a character looks on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Character {
    /// Number of the shape: 64 capitals and symbols, then 32 lowercase ones.
    shape: u8,
    /// Dark on a light background.
    inverse: bool,
}

impl Character {
    /// Works out the look of a screen code (REQ-VIDEO-003).
    ///
    /// The upper two bits of a code select inverse, flashing or normal text.
    /// The Apple IIe uses some codes that would repeat capitals for lowercase
    /// letters instead. Its alternate set gives up flashing to have them in
    /// inverse too. The enhanced IIe has a set of graphic symbols at `$40` to
    /// `$5F` there, which are shown as inverse capitals for now.
    pub(crate) fn decode(code: u8, is_iie: bool, alternate: bool, flash: bool) -> Self {
        let capital = code & 0x3F;
        let lowercase = LOWERCASE_START + (code & 0x1F);
        let (shape, inverse) = match code {
            0x00..=0x3F => (capital, true),
            0x60..=0x7F if alternate => (lowercase, true),
            0x40..=0x5F if alternate => (capital, true),
            0x40..=0x7F => (capital, flash),
            0xE0..=0xFF if is_iie => (lowercase, false),
            0x80..=0xFF => (capital, false),
        };
        Self { shape, inverse }
    }

    /// Returns one row of the character's cell, with the leftmost pixel in bit
    /// 6 (REQ-VIDEO-003).
    pub(crate) fn row(self, row: usize) -> u8 {
        let bits = match self.shape.checked_sub(LOWERCASE_START) {
            Some(index) => LOWERCASE_GLYPHS[usize::from(index)][row],
            // The capitals leave the last line of the cell blank.
            None => GLYPHS[usize::from(self.shape)]
                .get(row)
                .copied()
                .unwrap_or(0),
        };
        // Shifting by one leaves the blank column on the right.
        let bits = bits << 1;
        if self.inverse { !bits & 0x7F } else { bits }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a row of a character on a II Plus (REQ-MAINT-002).
    fn row(code: u8, row: usize) -> u8 {
        Character::decode(code, false, false, false).row(row)
    }

    /// Checks the order of the table, the blank edges and inverse characters
    /// (REQ-VIDEO-003).
    #[test]
    fn shapes_follow_screen_codes() {
        // The letter L is a vertical bar with a foot.
        assert_eq!(row(0xCC, 0), 0b010_0000);
        assert_eq!(row(0xCC, 6), 0b011_1110);
        assert_eq!(row(0xCC, 7), 0);
        assert_eq!(row(0x0C, 0), 0b101_1111);
        assert!((0..8).all(|line| row(0xA0, line) == 0));
    }

    /// Checks which models and sets have lowercase letters (REQ-VIDEO-003).
    #[test]
    fn lowercase_needs_an_iie() {
        // The letter l, normal and in the alternate set.
        let shape = |code, is_iie, alternate| Character::decode(code, is_iie, alternate, false);
        assert_eq!(shape(0xEC, false, false).shape, 0x2C);
        assert_eq!(shape(0xEC, true, false).shape, 0x4C);
        assert_eq!(shape(0x6C, true, false).shape, 0x2C);
        assert_eq!(
            shape(0x6C, true, true),
            Character {
                shape: 0x4C,
                inverse: true
            }
        );
    }
}
