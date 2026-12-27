//! The system ROM of the Macintosh.

use std::error::Error;
use std::fmt;

/// The size of the Macintosh Plus ROM.
pub const ROM_SIZE: usize = 0x2_0000;

/// The version that the ROM of the Macintosh Plus gives itself.
const PLUS_VERSION: u16 = 0x0075;

/// Why a file cannot be used as a ROM (REQ-MAC-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomError {
    /// It does not have 128 KB.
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
            Self::Size(size) => write!(f, "a Macintosh Plus ROM has 128 KB, not {size} bytes"),
            Self::Checksum => f.write_str("the ROM is damaged, because its checksum is wrong"),
            Self::Version(version) => {
                write!(
                    f,
                    "the ROM has version ${version:04X} and is not from a Macintosh Plus"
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
        if data.len() != ROM_SIZE {
            return Err(RomError::Size(data.len()));
        }
        let expected = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        if checksum(&data) != expected {
            return Err(RomError::Checksum);
        }
        let version = u16::from_be_bytes([data[8], data[9]]);
        if version != PLUS_VERSION {
            return Err(RomError::Version(version));
        }
        Ok(Self(data))
    }

    /// Returns a byte. The address wraps at the end (REQ-MAC-003).
    pub fn read(&self, address: u32) -> u8 {
        self.0[address as usize % ROM_SIZE]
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
    let mut data = vec![0; ROM_SIZE];
    data[4..10].copy_from_slice(&[0x00, 0x40, 0x00, 0x2A, 0x00, 0x75]);
    for (index, word) in program.iter().enumerate() {
        data[0x2A + index * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let sum = checksum(&data);
    data[..4].copy_from_slice(&sum.to_be_bytes());
    Rom::from_image(data).unwrap()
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
