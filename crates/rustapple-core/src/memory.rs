//! RAM and ROM storage.
//!
//! This module holds the bytes behind the processor's address space. The input
//! and output range from `$C000` to `$CFFF` is not memory and is handled by the
//! system bus.

use std::error::Error;
use std::fmt;

/// Size of the main RAM bank in bytes.
///
/// The Apple II Plus shows 48K of it directly. The top 16K belongs to the
/// language card.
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

/// The switches of the 16K language card (REQ-CORE-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LanguageCard {
    /// Reads from `$D000` up return RAM instead of ROM.
    read_ram: bool,
    /// Writes from `$D000` up change the RAM.
    write_ram: bool,
    /// Selects which 4K bank appears at `$D000`.
    bank2: bool,
    /// The last access was a read of an odd switch address.
    write_armed: bool,
}

impl LanguageCard {
    /// Applies an access to `$C080` to `$C08F` (REQ-CORE-006).
    ///
    /// Enabling writes takes two reads of an odd address in a row, so that a
    /// stray access cannot make the RAM writable. A write access never counts
    /// as one of the two.
    fn access(&mut self, address: u16, is_write: bool) {
        self.bank2 = address & 0x08 == 0;
        // The low bits are 0 and 3 for reading RAM, 1 and 2 for reading ROM.
        self.read_ram = matches!(address & 0x03, 0 | 3);
        if address & 0x01 == 0 {
            self.write_ram = false;
            self.write_armed = false;
        } else if is_write {
            self.write_armed = false;
        } else {
            self.write_ram |= self.write_armed;
            self.write_armed = true;
        }
    }

    /// Finds the place in RAM for an address from `$D000` up (REQ-CORE-006).
    ///
    /// The card has 16K of RAM for a 12K window. The spare 4K is kept in the
    /// part of the array behind the input and output range, which nothing else
    /// uses, and serves as bank 1 at `$D000`.
    fn ram_index(self, address: u16) -> usize {
        let index = usize::from(address);
        if address < 0xE000 && !self.bank2 {
            index - 0x1000
        } else {
            index
        }
    }
}

impl Default for LanguageCard {
    /// Starts with ROM showing and bank 2 writable, as the card powers up
    /// (REQ-CORE-006).
    fn default() -> Self {
        Self {
            read_ram: false,
            write_ram: true,
            bank2: true,
            write_armed: false,
        }
    }
}

/// The RAM and ROM of the emulated machine (REQ-CORE-004, REQ-CORE-006).
#[derive(Debug, Clone)]
pub struct Memory {
    ram: Box<[u8]>,
    rom: Box<[u8]>,
    card: LanguageCard,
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
            card: LanguageCard::default(),
        }
    }

    /// Reads the byte at `address` (REQ-CORE-004, REQ-CORE-006).
    ///
    /// Addresses with nothing behind them read as zero. The real machine would
    /// return whatever the video circuit had last put on the bus.
    pub fn read(&self, address: u16) -> u8 {
        match address {
            0..IO_START => self.ram[usize::from(address)],
            ROM_START.. if self.card.read_ram => self.ram[self.card.ram_index(address)],
            ROM_START.. => self.rom[usize::from(address - ROM_START)],
            _ => 0,
        }
    }

    /// Writes `value` to `address` if RAM can be written there (REQ-CORE-004,
    /// REQ-CORE-006).
    ///
    /// Writes to any other address are ignored. The language card can accept
    /// writes while reads still come from ROM, which programs use to copy the
    /// ROM into RAM.
    pub fn write(&mut self, address: u16, value: u8) {
        match address {
            0..IO_START => self.ram[usize::from(address)] = value,
            ROM_START.. if self.card.write_ram => {
                self.ram[self.card.ram_index(address)] = value;
            }
            _ => {}
        }
    }

    /// Applies an access to the language card switches at `$C080` to `$C08F`
    /// (REQ-CORE-006, REQ-CORE-007).
    pub fn access_language_card(&mut self, address: u16, is_write: bool) {
        self.card.access(address, is_write);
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

    /// Checks that writes need two reads in a row to be enabled
    /// (REQ-CORE-006).
    #[test]
    fn language_card_write_enable_takes_two_reads() {
        let mut memory = Memory::new();
        memory.access_language_card(0xC080, false);
        memory.access_language_card(0xC083, false);
        memory.write(0xE000, 1);
        assert_eq!(memory.read(0xE000), 0);

        // A write in between starts the sequence again.
        memory.access_language_card(0xC083, true);
        memory.access_language_card(0xC083, false);
        memory.write(0xE000, 1);
        assert_eq!(memory.read(0xE000), 0);

        memory.access_language_card(0xC083, false);
        memory.write(0xE000, 1);
        assert_eq!(memory.read(0xE000), 1);
    }

    /// Checks that the two banks at `$D000` are separate and share the RAM
    /// above them, and that ROM can be shown again (REQ-CORE-006).
    #[test]
    fn language_card_banks() {
        let mut memory = Memory::new();
        memory.load_rom(&[0xEE; ROM_SIZE]).unwrap();
        for (switch, value) in [(0xC083, 2), (0xC08B, 1)] {
            memory.access_language_card(switch, false);
            memory.access_language_card(switch, false);
            memory.write(0xD000, value);
            memory.write(0xFFFF, value);
        }
        assert_eq!((memory.read(0xD000), memory.read(0xFFFF)), (1, 1));
        memory.access_language_card(0xC080, false);
        assert_eq!((memory.read(0xD000), memory.read(0xFFFF)), (2, 1));
        memory.access_language_card(0xC082, false);
        assert_eq!(memory.read(0xD000), 0xEE);
    }
}
