//! RAM and ROM storage.
//!
//! This module holds the bytes behind the processor's address space. The input
//! and output range from `$C000` to `$CFFF` is not memory and is handled by the
//! system bus.

use crate::banking::Bank;
use crate::rom::SystemRom;

/// Size of one RAM bank in bytes.
///
/// The machine shows 48K of it directly. The top 16K belongs to the language
/// card.
const BANK_SIZE: usize = 0x1_0000;

/// First address of the input and output range, just past visible RAM.
const IO_START: u16 = 0xC000;

/// First address of system ROM.
const ROM_START: u16 = 0xD000;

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
    /// The main bank followed by the auxiliary bank, which models before the
    /// IIe never select.
    ram: Box<[u8]>,
    rom: SystemRom,
    card: LanguageCard,
}

impl Memory {
    /// Creates memory with the given ROM and all RAM set to zero
    /// (REQ-CORE-004, REQ-CORE-005).
    ///
    /// Real RAM powers up with unpredictable contents. Zeros keep every run
    /// identical, as REQ-CORE-008 asks.
    pub fn new(rom: SystemRom) -> Self {
        Self {
            ram: vec![0; BANK_SIZE * 2].into_boxed_slice(),
            rom,
            card: LanguageCard::default(),
        }
    }

    /// Reads the byte at `address`, taking RAM from the given bank
    /// (REQ-CORE-004, REQ-CORE-006).
    ///
    /// Addresses with nothing behind them read as zero. The real machine would
    /// return whatever the video circuit had last put on the bus.
    pub fn read(&self, bank: Bank, address: u16) -> u8 {
        match address {
            0..IO_START => self.ram[bank_start(bank) + usize::from(address)],
            ROM_START.. if self.card.read_ram => {
                self.ram[bank_start(bank) + self.card.ram_index(address)]
            }
            ROM_START.. => self.rom.read(address),
            _ => 0,
        }
    }

    /// Writes `value` to `address` in the given bank if RAM can be written
    /// there (REQ-CORE-004, REQ-CORE-006).
    ///
    /// Writes to any other address are ignored. The language card can accept
    /// writes while reads still come from ROM, which programs use to copy the
    /// ROM into RAM.
    pub fn write(&mut self, bank: Bank, address: u16, value: u8) {
        match address {
            0..IO_START => self.ram[bank_start(bank) + usize::from(address)] = value,
            ROM_START.. if self.card.write_ram => {
                self.ram[bank_start(bank) + self.card.ram_index(address)] = value;
            }
            _ => {}
        }
    }

    /// Returns the language card switches to their power-on state
    /// (REQ-CORE-003, REQ-CORE-006).
    pub fn reset_language_card(&mut self) {
        self.card = LanguageCard::default();
    }

    /// Says whether bank 2 of the language card is selected (REQ-CORE-006).
    pub fn card_bank2(&self) -> bool {
        self.card.bank2
    }

    /// Says whether the language card shows RAM instead of ROM
    /// (REQ-CORE-006).
    pub fn card_reads_ram(&self) -> bool {
        self.card.read_ram
    }

    /// Returns the system ROM (REQ-CORE-004).
    pub fn rom(&self) -> &SystemRom {
        &self.rom
    }

    /// Applies an access to the language card switches at `$C080` to `$C08F`
    /// (REQ-CORE-006, REQ-CORE-007).
    pub fn access_language_card(&mut self, address: u16, is_write: bool) {
        self.card.access(address, is_write);
    }
}

/// Returns where a bank starts in the RAM array (REQ-CORE-006).
fn bank_start(bank: Bank) -> usize {
    match bank {
        Bank::Main => 0,
        Bank::Aux => BANK_SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::MAIN_ROM_SIZE;

    /// Returns memory whose ROM is filled with one value (REQ-MAINT-002).
    fn memory_with_rom(value: u8) -> Memory {
        Memory::new(SystemRom::from_image(&[value; MAIN_ROM_SIZE]).unwrap())
    }

    /// Checks that both ends of visible RAM keep what is written to them
    /// (REQ-CORE-004).
    #[test]
    fn ram_keeps_written_bytes() {
        let mut memory = memory_with_rom(0);
        memory.write(Bank::Main, 0x0000, 0x12);
        memory.write(Bank::Main, 0xBFFF, 0x34);
        assert_eq!(memory.read(Bank::Main, 0x0000), 0x12);
        assert_eq!(memory.read(Bank::Main, 0xBFFF), 0x34);
    }

    /// Checks that ROM fills the top of the address space and ignores writes
    /// (REQ-CORE-004, REQ-CORE-005).
    #[test]
    fn rom_is_mapped_and_read_only() {
        let mut memory = memory_with_rom(0xAA);
        // The language card would accept writes in its power-on state.
        memory.access_language_card(0xC082, false);
        memory.write(Bank::Main, 0xD000, 0x00);
        assert_eq!(memory.read(Bank::Main, 0xD000), 0xAA);
        assert_eq!(memory.read(Bank::Main, 0xFFFF), 0xAA);
    }

    /// Checks that writes need two reads in a row to be enabled
    /// (REQ-CORE-006).
    #[test]
    fn language_card_write_enable_takes_two_reads() {
        let mut memory = memory_with_rom(0);
        memory.access_language_card(0xC080, false);
        memory.access_language_card(0xC083, false);
        memory.write(Bank::Main, 0xE000, 1);
        assert_eq!(memory.read(Bank::Main, 0xE000), 0);

        // A write in between starts the sequence again.
        memory.access_language_card(0xC083, true);
        memory.access_language_card(0xC083, false);
        memory.write(Bank::Main, 0xE000, 1);
        assert_eq!(memory.read(Bank::Main, 0xE000), 0);

        memory.access_language_card(0xC083, false);
        memory.write(Bank::Main, 0xE000, 1);
        assert_eq!(memory.read(Bank::Main, 0xE000), 1);
    }

    /// Checks that the two banks at `$D000` are separate and share the RAM
    /// above them, and that ROM can be shown again (REQ-CORE-006).
    #[test]
    fn language_card_banks() {
        let mut memory = memory_with_rom(0xEE);
        for (switch, value) in [(0xC083, 2), (0xC08B, 1)] {
            memory.access_language_card(switch, false);
            memory.access_language_card(switch, false);
            memory.write(Bank::Main, 0xD000, value);
            memory.write(Bank::Main, 0xFFFF, value);
        }
        assert_eq!(
            (
                memory.read(Bank::Main, 0xD000),
                memory.read(Bank::Main, 0xFFFF)
            ),
            (1, 1)
        );
        memory.access_language_card(0xC080, false);
        assert_eq!(
            (
                memory.read(Bank::Main, 0xD000),
                memory.read(Bank::Main, 0xFFFF)
            ),
            (2, 1)
        );
        memory.access_language_card(0xC082, false);
        assert_eq!(memory.read(Bank::Main, 0xD000), 0xEE);
    }
}
