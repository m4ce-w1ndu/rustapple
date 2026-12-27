//! The system ROM written for this project.
//!
//! It is assembled from the files in the crate's `rom` folder the first time it
//! is needed. The logo is kept there as a picture made of letters, so that it
//! can be edited with any text editor.

use std::sync::OnceLock;

use crate::assembler::{Program, assemble};
use crate::cpu::CpuVariant;
use crate::rom::{MAIN_ROM_SIZE, Model, SystemRom};

/// The start screen, the screen and keyboard routines, BASIC and the fixed
/// entry points, in the order in which they are assembled.
const SOURCE: &str = concat!(
    include_str!("../rom/system.s"),
    include_str!("../rom/basic.s"),
    include_str!("../rom/entries.s"),
);

/// The logo, with one letter for each hi-res pixel.
const LOGO: &str = include_str!("../rom/logo.txt");

/// Bytes on each line of the logo.
const LOGO_WIDTH: usize = 25;

/// Pixels in a hi-res byte.
const PIXELS: usize = 7;

/// First address of the ROM.
const ROM_START: usize = 0xD000;

/// Size of the area below the ROM that holds the firmware of an Apple IIe.
const FIRMWARE_SIZE: usize = 0x1000;

/// The byte that fills the firmware. It is an RTS, so a program that calls
/// firmware which this ROM does not have simply gets back.
const RTS: u8 = 0x60;

/// Returns the built-in ROM for a model (REQ-CORE-017, REQ-MAINT-005).
///
/// # Panics
///
/// Panics if the source has a mistake, which the tests rule out.
pub fn builtin_rom(model: Model) -> SystemRom {
    static PROGRAM: OnceLock<Program> = OnceLock::new();
    let program = PROGRAM.get_or_init(|| {
        assemble(CpuVariant::Nmos6502, SOURCE).expect("the built-in ROM should assemble")
    });
    let address = |name| {
        let address = program.symbol(name).expect("the ROM should define it");
        usize::from(address) - ROM_START
    };

    let mut main = vec![0; MAIN_ROM_SIZE];
    for segment in &program.segments {
        let start = usize::from(segment.address) - ROM_START;
        main[start..start + segment.bytes.len()].copy_from_slice(&segment.bytes);
    }
    for (line, row) in main[address("LOGO")..]
        .chunks_mut(LOGO_WIDTH)
        .zip(LOGO.lines())
    {
        line.copy_from_slice(&hires_bytes(row));
    }
    // The model is recognised by the same bytes as in Apple's ROMs.
    let (identity, revision) = match model {
        Model::AppleII => (0x38, 0),
        Model::AppleIIPlus => (0xEA, 0xEA),
        Model::AppleIIe => (0x06, 0xEA),
        Model::AppleIIeEnhanced => (0x06, 0xE0),
    };
    main[address("MODEL")] = identity;
    main[0xFBC0 - ROM_START] = revision;

    let mut image = if model.is_iie() {
        vec![RTS; FIRMWARE_SIZE]
    } else {
        Vec::new()
    };
    image.extend(main);
    SystemRom::from_image(&image).expect("the built-in ROM should have the right size")
}

/// Converts one line of the logo to hi-res bytes (REQ-VIDEO-006).
///
/// The letters are W for white, G for green, P for purple, O for orange and B
/// for blue. Anything else is black. A hi-res colour is made by lighting only
/// every second pixel, and bit 7 of each byte chooses between the pairs green
/// and purple or orange and blue. A byte that has both pairs takes the one with
/// more pixels.
fn hires_bytes(row: &str) -> [u8; LOGO_WIDTH] {
    let mut line = [0; LOGO_WIDTH];
    let row = row.as_bytes();
    for (index, (byte, letters)) in line.iter_mut().zip(row.chunks(PIXELS)).enumerate() {
        let count = |pair: &[u8]| letters.iter().filter(|c| pair.contains(c)).count();
        if count(b"OB") > count(b"GP") {
            *byte = 0x80;
        }
        for (pixel, letter) in letters.iter().enumerate() {
            let is_odd = (index * PIXELS + pixel) % 2 == 1;
            let is_lit = match letter {
                b'W' => true,
                b'O' | b'G' => is_odd,
                b'P' | b'B' => !is_odd,
                _ => false,
            };
            *byte |= u8::from(is_lit) << pixel;
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the ROM can be built for every model and is recognised as
    /// such (REQ-CORE-005, REQ-CORE-017).
    #[test]
    fn every_model_has_a_rom() {
        for model in [
            Model::AppleII,
            Model::AppleIIPlus,
            Model::AppleIIe,
            Model::AppleIIeEnhanced,
        ] {
            assert_eq!(builtin_rom(model).model(), model);
        }
    }

    /// Checks that code and logo do not overlap (REQ-CORE-017).
    #[test]
    fn code_ends_before_the_logo() {
        let program = assemble(CpuVariant::Nmos6502, SOURCE).unwrap();
        let logo = program.symbol("LOGO").unwrap();
        let code = &program.segments[0];
        assert!(usize::from(code.address) + code.bytes.len() <= usize::from(logo));
        assert!(usize::from(logo) + LOGO.lines().count() * LOGO_WIDTH <= 0xFBB3);
        assert!(LOGO.lines().all(|row| row.len() <= LOGO_WIDTH * PIXELS));
    }

    /// Checks the pixels and palette bit for each colour (REQ-VIDEO-006).
    #[test]
    fn letters_become_hires_colours() {
        assert_eq!(hires_bytes("WWWWWWWOOOOOOO")[..3], [0x7F, 0xD5, 0]);
        assert_eq!(hires_bytes("GGGGGGGGGGGGGG")[..2], [0x2A, 0x55]);
        assert_eq!(hires_bytes("PPPPPPPBBBBBBB")[..2], [0x55, 0xAA]);
    }
}
