//! System ROM images and the models they belong to.

use std::error::Error;
use std::fmt;

/// Size in bytes of the ROM at `$D000` to `$FFFF`, which every model has.
pub const MAIN_ROM_SIZE: usize = 0x3000;

/// Size in bytes of the extra firmware that the Apple IIe has at `$C000`.
///
/// The first page lies under the input and output addresses and is never
/// visible.
const FIRMWARE_SIZE: usize = 0x1000;

/// Address of a byte that Apple set aside to tell the models apart.
const MODEL_BYTE: usize = 0xFBB3;

/// Address of a second such byte, which separates the two versions of the IIe.
const REVISION_BYTE: usize = 0xFBC0;

/// The models that the emulator can be (REQ-CORE-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    /// The original Apple II with Integer BASIC.
    AppleII,
    /// The Apple II Plus with Applesoft BASIC.
    AppleIIPlus,
    /// The first Apple IIe, with a 6502.
    AppleIIe,
    /// The enhanced Apple IIe, with a 65C02.
    AppleIIeEnhanced,
}

impl Model {
    /// Says whether this is an Apple IIe, which has more memory, more switches
    /// and lowercase letters (REQ-CORE-005).
    pub fn is_iie(self) -> bool {
        matches!(self, Self::AppleIIe | Self::AppleIIeEnhanced)
    }
}

impl fmt::Display for Model {
    /// Gives the model's name as it is usually written (REQ-UI-005).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AppleII => "Apple II",
            Self::AppleIIPlus => "Apple II Plus",
            Self::AppleIIe => "Apple IIe",
            Self::AppleIIeEnhanced => "Apple IIe Enhanced",
        })
    }
}

/// The reason a ROM image was refused (REQ-CORE-005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomSizeError {
    /// Size of the refused image in bytes.
    pub actual: usize,
}

impl fmt::Display for RomSizeError {
    /// Explains the size mismatch in plain words (REQ-CORE-005).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a system ROM must be {MAIN_ROM_SIZE} or {} bytes, but this image has {}",
            FIRMWARE_SIZE + MAIN_ROM_SIZE,
            self.actual
        )
    }
}

impl Error for RomSizeError {}

/// A system ROM whose size has been checked and whose model is known
/// (REQ-CORE-005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemRom {
    model: Model,
    /// The ROM from `$D000`, after the firmware from `$C000` on an Apple IIe.
    image: Box<[u8]>,
    /// Where `$D000` is in the image.
    main_start: usize,
}

impl SystemRom {
    /// Checks an image and finds out which model it is for (REQ-CORE-005).
    ///
    /// The size separates the Apple IIe from the older models. Within each
    /// group the identification bytes decide. A 12K image without a known byte
    /// is taken for a II Plus, the more capable of the two older models.
    ///
    /// # Errors
    ///
    /// Returns [`RomSizeError`] if the image is neither 12K nor 16K.
    pub fn from_image(image: &[u8]) -> Result<Self, RomSizeError> {
        let main_start = match image.len() {
            MAIN_ROM_SIZE => 0,
            size if size == FIRMWARE_SIZE + MAIN_ROM_SIZE => FIRMWARE_SIZE,
            actual => return Err(RomSizeError { actual }),
        };
        let byte_at = |address: usize| image[main_start + address - 0xD000];
        let model = match (main_start, byte_at(MODEL_BYTE), byte_at(REVISION_BYTE)) {
            (0, 0x38, _) => Model::AppleII,
            (0, _, _) => Model::AppleIIPlus,
            (_, _, 0xE0) => Model::AppleIIeEnhanced,
            _ => Model::AppleIIe,
        };
        Ok(Self {
            model,
            image: image.into(),
            main_start,
        })
    }

    /// Returns the model the ROM is for (REQ-CORE-005).
    pub fn model(&self) -> Model {
        self.model
    }

    /// Reads the Apple IIe firmware at `$C100` to `$CFFF` (REQ-CORE-004).
    ///
    /// # Panics
    ///
    /// Panics on models without firmware and on addresses outside it.
    pub fn read_firmware(&self, address: u16) -> u8 {
        self.image[..self.main_start][usize::from(address) - 0xC000]
    }

    /// Reads the ROM at `$D000` to `$FFFF` (REQ-CORE-004).
    ///
    /// # Panics
    ///
    /// Panics if the address is below `$D000`.
    pub fn read(&self, address: u16) -> u8 {
        self.image[self.main_start + usize::from(address) - 0xD000]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that size and identification bytes select the model
    /// (REQ-CORE-005).
    #[test]
    fn model_is_identified() {
        for (size, model_byte, revision_byte, model) in [
            (0x3000, 0x38, 0x60, Model::AppleII),
            (0x3000, 0xEA, 0xEA, Model::AppleIIPlus),
            (0x4000, 0x06, 0xEA, Model::AppleIIe),
            (0x4000, 0x06, 0xE0, Model::AppleIIeEnhanced),
        ] {
            let mut image = vec![0; size];
            let start = size - 0x3000;
            image[start + 0x2BB3] = model_byte;
            image[start + 0x2BC0] = revision_byte;
            image[start] = 0x4C;
            let rom = SystemRom::from_image(&image).unwrap();
            assert_eq!(rom.model(), model);
            assert_eq!(rom.read(0xD000), 0x4C);
        }
    }

    /// Checks that other sizes are refused with their size (REQ-CORE-005).
    #[test]
    fn wrong_size_is_refused() {
        assert_eq!(
            SystemRom::from_image(&[0; 100]),
            Err(RomSizeError { actual: 100 })
        );
    }
}
