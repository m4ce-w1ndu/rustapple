//! RAM and ROM storage.
//!
//! This module holds the bytes behind the processor's address space. The input
//! and output range from `$C000` to `$CFFF` is not memory and is handled by the
//! system bus.

use std::error::Error;
use std::fmt;

/// Size of the main RAM bank in bytes.
///
/// The Apple II Plus shows 48K of it directly. The top 16K is what a language
/// card would provide, and is allocated now so that REQ-CORE-006 can use it.
const RAM_SIZE: usize = 0x1_0000;

/// First address of the input and output range, just past visible RAM.
const IO_START: u16 = 0xC000;

/// First address of system ROM.
const ROM_START: u16 = 0xD000;

/// Size in bytes of the system ROM that fills `$D000` to `$FFFF`.
pub const ROM_SIZE: usize = 0x3000;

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
            "the system ROM must be {ROM_SIZE} bytes, but this image has {}",
            self.actual
        )
    }
}

impl Error for RomSizeError {}

/// The RAM and ROM of the emulated machine (REQ-CORE-004).
#[derive(Debug, Clone)]
pub struct Memory {
    ram: Box<[u8]>,
    rom: Box<[u8]>,
}

impl Memory {
    /// Creates memory with RAM and ROM set to zero (REQ-CORE-004).
    ///
    /// Real RAM powers up with unpredictable contents. Zeros keep every run
    /// identical, as REQ-CORE-008 asks.
    pub fn new() -> Self {
        Self {
            ram: vec![0; RAM_SIZE].into_boxed_slice(),
            rom: vec![0; ROM_SIZE].into_boxed_slice(),
        }
    }

    /// Reads the byte at `address` (REQ-CORE-004).
    ///
    /// Addresses with nothing behind them read as zero. The real machine would
    /// return whatever the video circuit had last put on the bus.
    pub fn read(&self, address: u16) -> u8 {
        match address {
            0..IO_START => self.ram[usize::from(address)],
            ROM_START.. => self.rom[usize::from(address - ROM_START)],
            _ => 0,
        }
    }

    /// Writes `value` to `address` if RAM is visible there (REQ-CORE-004).
    ///
    /// Writes to any other address are ignored.
    pub fn write(&mut self, address: u16, value: u8) {
        if address < IO_START {
            self.ram[usize::from(address)] = value;
        }
    }

    /// Replaces the system ROM with an image supplied by the host
    /// (REQ-CORE-005).
    ///
    /// # Errors
    ///
    /// Returns [`RomSizeError`] and keeps the old ROM if the image is not
    /// exactly [`ROM_SIZE`] bytes long.
    pub fn load_rom(&mut self, image: &[u8]) -> Result<(), RomSizeError> {
        if image.len() != ROM_SIZE {
            return Err(RomSizeError {
                actual: image.len(),
            });
        }
        self.rom.copy_from_slice(image);
        Ok(())
    }
}

impl Default for Memory {
    /// Creates the same zeroed memory as [`Memory::new`] (REQ-CORE-004).
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that both ends of visible RAM keep what is written to them
    /// (REQ-CORE-004).
    #[test]
    fn ram_keeps_written_bytes() {
        let mut memory = Memory::new();
        memory.write(0x0000, 0x12);
        memory.write(0xBFFF, 0x34);
        assert_eq!(memory.read(0x0000), 0x12);
        assert_eq!(memory.read(0xBFFF), 0x34);
    }

    /// Checks that ROM fills the top of the address space and ignores writes
    /// (REQ-CORE-004, REQ-CORE-005).
    #[test]
    fn rom_is_mapped_and_read_only() {
        let mut image = vec![0; ROM_SIZE];
        image[0] = 0xAA;
        image[ROM_SIZE - 1] = 0x55;
        let mut memory = Memory::new();
        memory.load_rom(&image).unwrap();

        memory.write(0xD000, 0x00);
        assert_eq!(memory.read(0xD000), 0xAA);
        assert_eq!(memory.read(0xFFFF), 0x55);
    }

    /// Checks that a ROM of the wrong size is refused and reported
    /// (REQ-CORE-005).
    #[test]
    fn wrong_rom_size_is_refused() {
        let error = Memory::new().load_rom(&[0; 100]).unwrap_err();
        assert_eq!(error, RomSizeError { actual: 100 });
    }
}
