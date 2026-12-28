//! The system ROM of the Macintosh.

use std::error::Error;
use std::fmt;

/// The size of the Macintosh Plus ROM.
pub const ROM_SIZE: usize = 0x2_0000;

/// The version that the ROM of the Macintosh Plus gives itself.
const PLUS_VERSION: u16 = 0x0075;

/// The size of the Macintosh IIci ROM.
pub const IICI_ROM_SIZE: usize = 0x8_0000;

/// The version that the ROM of the Macintosh IIci gives itself.
const IICI_VERSION: u16 = 0x067C;

/// The size of the Quadra 800 ROM.
pub const QUADRA_ROM_SIZE: usize = 0x10_0000;

/// Why a file cannot be used as a ROM (REQ-MAC-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomError {
    /// It has another size than the ROM of the computer.
    Size(usize),
    /// Its contents do not add up to the sum at its start.
    Checksum,
    /// It belongs to another model.
    Version(u16),
}

impl fmt::Display for RomError {
    /// Explains the problem to the user (REQ-MAC-003).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(size) => write!(f, "{size} bytes are not the size of its ROM"),
            Self::Checksum => f.write_str("the ROM is damaged, because its checksum is wrong"),
            Self::Version(version) => {
                write!(
                    f,
                    "the ROM has version ${version:04X}, so it belongs to another computer"
                )
            }
        }
    }
}

impl Error for RomError {}

/// The ROM of a Macintosh Plus (REQ-MAC-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rom(Vec<u8>);

impl Rom {
    /// Checks a ROM image (REQ-MAC-003).
    ///
    /// Apple put the sum of all words at the start. A damaged file is noticed
    /// here and not by a sad Macintosh later.
    ///
    /// # Errors
    ///
    /// Returns an error if the size, the sum or the version is wrong.
    pub fn from_image(data: Vec<u8>) -> Result<Self, RomError> {
        Self::check(data, ROM_SIZE, PLUS_VERSION)
    }

    /// Checks the ROM of a Macintosh IIci (REQ-MAC-003, REQ-MAC-018).
    ///
    /// # Errors
    ///
    /// Returns an error if the size, the sum or the version is wrong.
    pub fn iici_from_image(data: Vec<u8>) -> Result<Self, RomError> {
        Self::check(data, IICI_ROM_SIZE, IICI_VERSION)
    }

    /// Checks the ROM of a Quadra 800, which gives itself the same version as
    /// that of the Macintosh IIci (REQ-MAC-003, REQ-MAC-024).
    ///
    /// # Errors
    ///
    /// Returns an error if the size, the sum or the version is wrong.
    pub fn quadra_from_image(data: Vec<u8>) -> Result<Self, RomError> {
        Self::check(data, QUADRA_ROM_SIZE, IICI_VERSION)
    }

    /// Checks the size, the sum and the version of a ROM (REQ-MAC-003).
    fn check(data: Vec<u8>, size: usize, version: u16) -> Result<Self, RomError> {
        if data.len() != size {
            return Err(RomError::Size(data.len()));
        }
        let expected = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        if checksum(&data) != expected {
            return Err(RomError::Checksum);
        }
        let own = u16::from_be_bytes([data[8], data[9]]);
        if own != version {
            return Err(RomError::Version(own));
        }
        Ok(Self(data))
    }

    /// Returns a byte. The address wraps at the end (REQ-MAC-003).
    pub fn read(&self, address: u32) -> u8 {
        self.0[address as usize % self.0.len()]
    }

    /// Returns several bytes at once, unless they cross the end (REQ-MAC-003,
    /// REQ-MAC-018).
    pub fn read_some<const N: usize>(&self, address: u32) -> Option<[u8; N]> {
        // The size is a power of two, which `from_image` has checked.
        let start = address as usize & (self.0.len() - 1);
        self.0[start..].first_chunk().copied()
    }
}

/// Adds up all words behind the checksum itself (REQ-MAC-003).
fn checksum(data: &[u8]) -> u32 {
    data[4..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u32::from(u16::from_be_bytes(*word)))
        .fold(0, u32::wrapping_add)
}

/// Builds a ROM from a short program for tests (REQ-MAINT-002).
///
/// The program starts at `$40002A`. As in a real ROM, the checksum is in the
/// place of the first stack pointer, so the program has to set its own.
#[cfg(test)]
pub(crate) fn test_rom(program: &[u16]) -> Rom {
    let start = [0x00, 0x40, 0x00, 0x2A];
    Rom::from_image(test_image(ROM_SIZE, start, PLUS_VERSION, program)).unwrap()
}

/// Builds a ROM of the Macintosh IIci, where the program starts at `$4080002A`
/// (REQ-MAINT-002).
#[cfg(test)]
pub(crate) fn iici_test_rom(program: &[u16]) -> Rom {
    let start = [0x40, 0x80, 0x00, 0x2A];
    Rom::iici_from_image(test_image(IICI_ROM_SIZE, start, IICI_VERSION, program)).unwrap()
}

/// Builds a ROM of the Quadra 800, where the program starts at `$4080002A`
/// (REQ-MAINT-002).
#[cfg(test)]
pub(crate) fn quadra_test_rom(program: &[u16]) -> Rom {
    let start = [0x40, 0x80, 0x00, 0x2A];
    Rom::quadra_from_image(test_image(QUADRA_ROM_SIZE, start, IICI_VERSION, program)).unwrap()
}

/// Puts a program into a ROM image with the right sum (REQ-MAINT-002).
#[cfg(test)]
fn test_image(size: usize, start: [u8; 4], version: u16, program: &[u16]) -> Vec<u8> {
    let mut data = vec![0; size];
    data[4..8].copy_from_slice(&start);
    data[8..10].copy_from_slice(&version.to_be_bytes());
    for (index, word) in program.iter().enumerate() {
        data[0x2A + index * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let sum = checksum(&data);
    data[..4].copy_from_slice(&sum.to_be_bytes());
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that unsuitable files are refused with the right reason
    /// (REQ-MAC-003).
    #[test]
    fn unsuitable_files_are_refused() {
        assert_eq!(Rom::from_image(vec![0; 100]), Err(RomError::Size(100)));
        assert_eq!(
            Rom::from_image(vec![0; ROM_SIZE]),
            Err(RomError::Version(0))
        );
        let mut data = test_rom(&[]).0;
        data[0x100] ^= 1;
        assert_eq!(Rom::from_image(data), Err(RomError::Checksum));
    }
}
