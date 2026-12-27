//! RAM and ROM storage.
//!
//! This module holds the bytes behind the processor's address space. The input
//! and output range from `$C000` to `$CFFF` is not memory and is handled by the
//! system bus.

use crate::banking::Bank;
use crate::rom::{Model, SystemRom};

/// Size of one RAM bank in bytes.
///
/// The machine shows 48K of it directly. The top 16K belongs to the language
/// card.
const BANK_SIZE: usize = 0x1_0000;

/// First address of the input and output range, just past visible RAM.
const IO_START: u16 = 0xC000;

/// First address of system ROM.
const ROM_START: u16 = 0xD000;

/// How much memory a machine has (REQ-CORE-015).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemorySize {
    /// 48K of an Apple II or II Plus without any card.
    K48,
    /// 64K: with a language card, or an Apple IIe without auxiliary memory.
    K64,
    /// 128K of an Apple IIe with the usual auxiliary card.
    K128,
    /// 576K of an Apple IIe, with an auxiliary card of 512K.
    K576,
    /// 1088K of an Apple IIe, with an auxiliary card of 1 MB.
    K1088,
}

impl MemorySize {
    /// Returns the sizes a model can have, smallest first (REQ-CORE-015).
    pub fn choices(model: Model) -> &'static [Self] {
        if model.is_iie() {
            &[Self::K64, Self::K128, Self::K576, Self::K1088]
        } else {
            &[Self::K48, Self::K64]
        }
    }

    /// Returns the size most machines of a model had (REQ-CORE-015).
    pub fn usual(model: Model) -> Self {
        if model.is_iie() {
            Self::K128
        } else {
            Self::K64
        }
    }

    /// Returns this size if the model can have it, or else its usual one
    /// (REQ-CORE-015).
    pub fn fit(self, model: Model) -> Self {
        if Self::choices(model).contains(&self) {
            self
        } else {
            Self::usual(model)
        }
    }

    /// Returns the size in kilobytes (REQ-CORE-015).
    pub fn kilobytes(self) -> u32 {
        match self {
            Self::K48 => 48,
            Self::K64 => 64,
            Self::K128 => 128,
            Self::K576 => 576,
            Self::K1088 => 1088,
        }
    }

    /// Returns the number of auxiliary banks of 64K (REQ-CORE-015).
    fn aux_banks(self) -> usize {
        (self.kilobytes() / 64).saturating_sub(1) as usize
    }
}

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
    size: MemorySize,
    /// The main bank followed by the auxiliary banks.
    ram: Box<[u8]>,
    /// The auxiliary bank that the processor sees, counted from zero.
    aux_bank: usize,
    rom: SystemRom,
    card: LanguageCard,
}

impl Memory {
    /// Creates memory with the given ROM and all RAM set to zero
    /// (REQ-CORE-004, REQ-CORE-005, REQ-CORE-015).
    ///
    /// A size that the ROM's model cannot have is replaced by the usual one.
    ///
    /// Real RAM powers up with unpredictable contents. Zeros keep every run
    /// identical, as REQ-CORE-008 asks.
    pub fn new(rom: SystemRom, size: MemorySize) -> Self {
        let size = size.fit(rom.model());
        Self {
            size,
            ram: vec![0; BANK_SIZE * (1 + size.aux_banks())].into_boxed_slice(),
            aux_bank: 0,
            card: LanguageCard {
                write_ram: size != MemorySize::K48,
                ..LanguageCard::default()
            },
            rom,
        }
    }

    /// Reads the byte at `address`, taking RAM from the given bank
    /// (REQ-CORE-004, REQ-CORE-006).
    ///
    /// Addresses with nothing behind them read as zero, and so does an
    /// auxiliary bank that the machine does not have.
    pub fn read(&self, bank: Bank, address: u16) -> u8 {
        match address {
            0..IO_START => self.ram_byte(bank, usize::from(address)),
            ROM_START.. if self.card.read_ram => self.ram_byte(bank, self.card.ram_index(address)),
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
        let index = match address {
            0..IO_START => usize::from(address),
            ROM_START.. if self.card.write_ram => self.card.ram_index(address),
            _ => return,
        };
        let start = self.bank_start(bank);
        if let Some(byte) = self.ram.get_mut(start + index) {
            *byte = value;
        }
    }

    /// Reads RAM below `$C000` as the video circuit does (REQ-CORE-015,
    /// REQ-VIDEO-003).
    ///
    /// The picture always comes from the first auxiliary bank, whichever one
    /// the processor is using.
    pub fn read_display(&self, bank: Bank, address: u16) -> u8 {
        let start = match bank {
            Bank::Main => 0,
            Bank::Aux => BANK_SIZE,
        };
        let index = start + usize::from(address);
        self.ram.get(index).copied().unwrap_or(0)
    }

    /// Returns how much memory there is (REQ-CORE-015, REQ-UI-005).
    pub fn size(&self) -> MemorySize {
        self.size
    }

    /// Selects an auxiliary bank, as a write to `$C073` does (REQ-CORE-015).
    ///
    /// Numbers beyond the last bank are ignored. Programs find out the size by
    /// checking which banks keep what they store.
    pub fn select_aux_bank(&mut self, bank: u8) {
        let bank = usize::from(bank);
        if bank < self.size.aux_banks() {
            self.aux_bank = bank;
        }
    }

    /// Returns where a bank starts in the RAM array (REQ-CORE-006,
    /// REQ-CORE-015).
    fn bank_start(&self, bank: Bank) -> usize {
        match bank {
            Bank::Main => 0,
            Bank::Aux => BANK_SIZE * (1 + self.aux_bank),
        }
    }

    /// Reads a byte of a bank (REQ-CORE-006).
    fn ram_byte(&self, bank: Bank, index: usize) -> u8 {
        let index = self.bank_start(bank) + index;
        self.ram.get(index).copied().unwrap_or(0)
    }

    /// Returns the language card switches to their power-on state
    /// (REQ-CORE-003, REQ-CORE-006).
    pub fn reset_language_card(&mut self) {
        self.card = LanguageCard::default();
        self.aux_bank = 0;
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
        // An Apple II with 48K has no card that could react.
        if self.size != MemorySize::K48 {
            self.card.access(address, is_write);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::MAIN_ROM_SIZE;

    /// Returns memory whose ROM is filled with one value (REQ-MAINT-002).
    fn memory_with_rom(value: u8) -> Memory {
        let rom = SystemRom::from_image(&[value; MAIN_ROM_SIZE]).unwrap();
        Memory::new(rom, MemorySize::K64)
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

    /// Checks that a 48K machine always shows its ROM and that a size is
    /// adjusted to the model (REQ-CORE-015).
    #[test]
    fn size_decides_about_the_language_card() {
        let rom = SystemRom::from_image(&[7; MAIN_ROM_SIZE]).unwrap();
        let mut memory = Memory::new(rom.clone(), MemorySize::K48);
        memory.access_language_card(0xC083, false);
        memory.access_language_card(0xC083, false);
        memory.write(Bank::Main, 0xE000, 1);
        assert_eq!(memory.read(Bank::Main, 0xE000), 7);
        assert_eq!(Memory::new(rom, MemorySize::K128).size(), MemorySize::K64);
    }
}
