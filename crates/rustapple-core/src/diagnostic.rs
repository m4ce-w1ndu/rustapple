//! A small ROM written for this project.
//!
//! It gives the processor something legal to run when the user has not
//! supplied an Apple ROM (REQ-MAINT-004), and shows a test picture
//! (REQ-VIDEO-002).

use crate::rom::{MAIN_ROM_SIZE, SystemRom};
use crate::video::{COLUMNS, MIXED_TEXT_START, text_row_address};

/// A program that copies a screen to text page one and shows it in mixed mode.
const PROGRAM: [u8; 44] = [
    0xA2, 0x00, // D000: LDX #$00
    0xBD, 0x00, 0xD1, // D002: LDA $D100,X
    0x9D, 0x00, 0x04, // D005: STA $0400,X
    0xBD, 0x00, 0xD2, // D008: LDA $D200,X
    0x9D, 0x00, 0x05, // D00B: STA $0500,X
    0xBD, 0x00, 0xD3, // D00E: LDA $D300,X
    0x9D, 0x00, 0x06, // D011: STA $0600,X
    0xBD, 0x00, 0xD4, // D014: LDA $D400,X
    0x9D, 0x00, 0x07, // D017: STA $0700,X
    0xE8, // D01A: INX
    0xD0, 0xE5, // D01B: BNE $D002
    0xAD, 0x50, 0xC0, // D01D: LDA $C050, graphics
    0xAD, 0x53, 0xC0, // D020: LDA $C053, mixed
    0xAD, 0x54, 0xC0, // D023: LDA $C054, page one
    0xAD, 0x56, 0xC0, // D026: LDA $C056, lo-res
    0x4C, 0x29, 0xD0, // D029: JMP $D029
];

/// The message below the colour bars. The first line flashes.
const MESSAGE: [&str; 4] = [
    "RUSTAPPLE II",
    "",
    "NO SYSTEM ROM IS LOADED.",
    "CHOOSE LOAD ROM TO START THE COMPUTER.",
];

/// Offset in the ROM of the screen that the program copies.
const SCREEN_OFFSET: usize = 0x0100;

/// Offset of the reset vector, `$FFFC`, within the ROM.
const RESET_VECTOR_OFFSET: usize = 0x2FFC;

/// Builds the diagnostic ROM (REQ-CORE-005, REQ-MAINT-004,
/// REQ-VIDEO-002).
///
/// # Panics
///
/// Panics if the image has the wrong size, which the tests rule out.
pub fn diagnostic_rom() -> SystemRom {
    let mut rom = vec![0; MAIN_ROM_SIZE];
    rom[..PROGRAM.len()].copy_from_slice(&PROGRAM);
    rom[RESET_VECTOR_OFFSET..RESET_VECTOR_OFFSET + 2].copy_from_slice(&0xD000_u16.to_le_bytes());

    // Each row keeps the offset it will have in text page one.
    let row_offset = |row| {
        SCREEN_OFFSET + usize::from(text_row_address(false, row) - text_row_address(false, 0))
    };
    for row in 0..MIXED_TEXT_START {
        for column in 0..COLUMNS {
            // Both halves of the byte get the same colour, from black on the
            // left to white on the right.
            let colour = (column * 16 / COLUMNS) as u8;
            rom[row_offset(row) + column] = colour << 4 | colour;
        }
    }
    for (index, line) in MESSAGE.iter().enumerate() {
        let start = row_offset(MIXED_TEXT_START + index);
        let text = format!("{line:^COLUMNS$}");
        for (column, character) in text.bytes().enumerate() {
            // Bit 7 selects normal text. Flashing letters use codes $40 to
            // $5F, which are the same as in ASCII. Spaces stay normal, or the
            // whole line would flash.
            let flashing = index == 0 && character.is_ascii_uppercase();
            rom[start + column] = if flashing {
                character
            } else {
                character | 0x80
            };
        }
    }
    SystemRom::from_image(&rom).expect("the image has the size of a system ROM")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::Bus;
    use crate::machine::{Machine, MachineConfig};

    /// Checks that the ROM puts its picture on the screen (REQ-CORE-001,
    /// REQ-VIDEO-002).
    #[test]
    fn diagnostic_rom_shows_its_screen() {
        let mut machine = Machine::new(MachineConfig::default(), diagnostic_rom());
        for _ in 0..5_000 {
            machine.cpu.step(&mut machine.bus).unwrap();
        }
        let display = machine.bus.display;
        assert!(display.mixed && !display.text && !display.hires);
        // White is the last colour bar. The message starts eight columns in.
        assert_eq!(machine.bus.read(0x0427), 0xFF);
        let message = text_row_address(false, 22) + 8;
        assert_eq!(machine.bus.read(message), b'N' | 0x80);
    }
}
