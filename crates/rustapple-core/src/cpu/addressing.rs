//! The ways an instruction can name its operand.

use super::{Bus, Cpu};

/// An addressing mode (REQ-CORE-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// The operand is the next byte of the program.
    Immediate,
    /// An address in page zero.
    ZeroPage,
    /// An address in page zero plus X, wrapping within the page.
    ZeroPageX,
    /// An address in page zero plus Y, wrapping within the page.
    ZeroPageY,
    /// A full 16-bit address.
    Absolute,
    /// A 16-bit address plus X.
    AbsoluteX,
    /// A 16-bit address plus Y.
    AbsoluteY,
    /// A pointer in page zero, found by adding X first. Written `(zp,X)`.
    IndexedIndirect,
    /// A pointer in page zero, with Y added afterwards. Written `(zp),Y`.
    IndirectIndexed,
    /// A pointer in page zero without an index. Written `(zp)`, 65C02 only.
    ZeroPageIndirect,
}

/// What an instruction does with its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    /// Only reads it.
    Read,
    /// Writes it, with or without reading it first.
    Write,
}

impl Cpu {
    /// Works out the operand's address and the cycles the instruction takes
    /// (REQ-CORE-001, REQ-CORE-002).
    ///
    /// The cycle count covers a complete load or store. Instructions that
    /// modify memory add their own extra cycles.
    pub(super) fn operand(&mut self, bus: &mut impl Bus, mode: Mode, access: Access) -> (u16, u32) {
        match mode {
            Mode::Immediate => {
                let address = self.pc;
                self.pc = self.pc.wrapping_add(1);
                (address, 2)
            }
            Mode::ZeroPage => (u16::from(self.fetch_byte(bus)), 3),
            Mode::ZeroPageX => (u16::from(self.fetch_byte(bus).wrapping_add(self.x)), 4),
            Mode::ZeroPageY => (u16::from(self.fetch_byte(bus).wrapping_add(self.y)), 4),
            Mode::Absolute => (self.fetch_word(bus), 4),
            Mode::AbsoluteX => {
                let base = self.fetch_word(bus);
                let (address, extra) = self.index(bus, base, self.x, access);
                (address, 4 + extra)
            }
            Mode::AbsoluteY => {
                let base = self.fetch_word(bus);
                let (address, extra) = self.index(bus, base, self.y, access);
                (address, 4 + extra)
            }
            Mode::IndexedIndirect => {
                let pointer = self.fetch_byte(bus).wrapping_add(self.x);
                (read_zero_page_word(bus, pointer), 6)
            }
            Mode::IndirectIndexed => {
                let pointer = self.fetch_byte(bus);
                let base = read_zero_page_word(bus, pointer);
                let (address, extra) = self.index(bus, base, self.y, access);
                (address, 5 + extra)
            }
            Mode::ZeroPageIndirect => {
                let pointer = self.fetch_byte(bus);
                (read_zero_page_word(bus, pointer), 5)
            }
        }
    }

    /// Adds an index to a 16-bit address and returns the result with the extra
    /// cycles (REQ-CORE-001, REQ-CORE-002).
    ///
    /// The chip adds the low byte first and starts a read before it knows
    /// whether the high byte must change. A load uses that read if the guess
    /// was right. A store cannot take the risk and always spends the cycle.
    /// The early read is visible on the bus, where it can move a soft switch.
    fn index(&self, bus: &mut impl Bus, base: u16, index: u8, access: Access) -> (u16, u32) {
        let address = base.wrapping_add(u16::from(index));
        let guess = (base & 0xFF00) | (address & 0x00FF);
        if guess == address && access == Access::Read {
            return (address, 0);
        }
        // The 65C02 was changed so that it no longer reads a wrong address.
        if guess == address || !self.is_cmos() {
            bus.read(guess);
        }
        (address, 1)
    }
}

/// Reads a pointer from page zero (REQ-CORE-001).
///
/// A pointer that starts at `$FF` takes its high byte from `$00`, because the
/// chip never leaves page zero here.
fn read_zero_page_word(bus: &mut impl Bus, pointer: u8) -> u16 {
    let low = bus.read(u16::from(pointer));
    let high = bus.read(u16::from(pointer.wrapping_add(1)));
    u16::from_le_bytes([low, high])
}
