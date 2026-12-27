//! The Apple IIe switches that choose between main and auxiliary memory.
//!
//! The IIe has a second set of 64K beside the main one. Several switches
//! decide, for each part of the address space, which of the two a read or a
//! write reaches.

use crate::display::DisplaySwitches;

/// One of the two 64K halves of an Apple IIe's memory (REQ-CORE-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    /// The memory that every model has.
    Main,
    /// The second half, on a card in the IIe's auxiliary slot.
    Aux,
}

impl Bank {
    /// Returns the auxiliary bank if `aux` is set (REQ-CORE-006).
    fn aux_if(aux: bool) -> Self {
        if aux { Self::Aux } else { Self::Main }
    }
}

/// The memory switches at `$C000` to `$C00B` (REQ-CORE-006, REQ-CORE-007).
///
/// All of them are off after a reset. On models before the IIe they stay off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BankSwitches {
    /// Lets the page two switch choose the bank of display memory, instead of
    /// the page to show. This is how programs reach 80 column memory.
    pub store_80: bool,
    /// Reads of general memory come from the auxiliary bank.
    pub aux_read: bool,
    /// Writes to general memory go to the auxiliary bank.
    pub aux_write: bool,
    /// Built-in firmware replaces the ROMs of all cards.
    pub internal_rom: bool,
    /// Page zero, the stack and the language card use the auxiliary bank.
    pub aux_zero_page: bool,
    /// A card in slot 3 replaces the built-in 80 column firmware.
    pub slot3_rom: bool,
}

impl BankSwitches {
    /// Applies a write to `$C000` to `$C00B` (REQ-CORE-006, REQ-CORE-007).
    ///
    /// Even addresses switch off and odd ones on. Other addresses are ignored.
    pub fn access(&mut self, address: u16) {
        let on = address & 1 != 0;
        match address {
            0xC000 | 0xC001 => self.store_80 = on,
            0xC002 | 0xC003 => self.aux_read = on,
            0xC004 | 0xC005 => self.aux_write = on,
            0xC006 | 0xC007 => self.internal_rom = on,
            0xC008 | 0xC009 => self.aux_zero_page = on,
            0xC00A | 0xC00B => self.slot3_rom = on,
            _ => {}
        }
    }

    /// Returns the bank that a read of `address` reaches (REQ-CORE-006).
    pub fn read_bank(self, address: u16, display: DisplaySwitches) -> Bank {
        Bank::aux_if(self.uses_aux(address, self.aux_read, display))
    }

    /// Returns the bank that a write to `address` reaches (REQ-CORE-006).
    pub fn write_bank(self, address: u16, display: DisplaySwitches) -> Bank {
        Bank::aux_if(self.uses_aux(address, self.aux_write, display))
    }

    /// Decides whether an access goes to the auxiliary bank (REQ-CORE-006).
    ///
    /// `general` is the switch for reads or writes, which applies wherever no
    /// more specific switch does. Display memory has its own rule while
    /// `store_80` is on, and hi-res memory follows it only in hi-res mode.
    fn uses_aux(self, address: u16, general: bool, display: DisplaySwitches) -> bool {
        match address {
            0x0000..=0x01FF | 0xD000.. => self.aux_zero_page,
            0x0400..=0x07FF if self.store_80 => display.page2,
            0x2000..=0x3FFF if self.store_80 && display.hires => display.page2,
            _ => general,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that reads and writes can use different banks and that page zero
    /// has its own switch (REQ-CORE-006).
    #[test]
    fn general_and_zero_page_switches() {
        let mut switches = BankSwitches::default();
        let display = DisplaySwitches::default();
        switches.access(0xC005);
        assert_eq!(switches.read_bank(0x1000, display), Bank::Main);
        assert_eq!(switches.write_bank(0x1000, display), Bank::Aux);
        assert_eq!(switches.write_bank(0x01FF, display), Bank::Main);
        switches.access(0xC009);
        assert_eq!(switches.read_bank(0x01FF, display), Bank::Aux);
        assert_eq!(switches.read_bank(0xE000, display), Bank::Aux);
    }

    /// Checks that page two selects the bank of display memory
    /// (REQ-CORE-006).
    #[test]
    fn display_memory_follows_page_two() {
        let mut switches = BankSwitches::default();
        let mut display = DisplaySwitches::default();
        switches.access(0xC001);
        display.page2 = true;
        assert_eq!(switches.read_bank(0x0400, display), Bank::Aux);
        assert_eq!(switches.read_bank(0x2000, display), Bank::Main);
        display.hires = true;
        assert_eq!(switches.read_bank(0x2000, display), Bank::Aux);
        assert_eq!(switches.read_bank(0x0800, display), Bank::Main);
    }
}
