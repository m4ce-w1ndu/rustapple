//! Addressing modes (REQ-MAC-001).

use super::alu::Size;
use super::{Bus, Cpu, Exception, vector};

/// Where an instruction finds a value or puts its result (REQ-MAC-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operand {
    /// A data register.
    Data(usize),
    /// An address register.
    Address(usize),
    /// A place in memory.
    Memory(u32),
    /// A place in memory next to the program.
    Program(u32),
    /// A number in the program.
    Immediate(u32),
}

impl Operand {
    /// Says whether the value is already inside the processor (REQ-MAC-001).
    pub fn is_internal(self) -> bool {
        !matches!(self, Self::Memory(_) | Self::Program(_))
    }
}

/// Sets of addressing modes that an instruction may allow.
///
/// Each mode has a bit: data register, address register, indirect, with
/// increment, with decrement, with displacement, with index, short address, long
/// address, both forms relative to the program counter, and immediate.
pub(super) mod allow {
    /// Every mode.
    pub const ANY: u16 = 0xFFF;
    /// All but address registers.
    pub const DATA: u16 = 0xFFD;
    /// Everything that can be changed.
    pub const ALTERABLE: u16 = 0x1FF;
    /// Everything that can be changed, without address registers.
    pub const DATA_ALTERABLE: u16 = 0x1FD;
    /// Memory that can be changed.
    pub const MEMORY_ALTERABLE: u16 = 0x1FC;
    /// Places with a fixed address.
    pub const CONTROL: u16 = 0x7E4;
    /// Places with a fixed address that can be changed.
    pub const CONTROL_ALTERABLE: u16 = 0x1E4;
    /// The mode that counts upwards.
    pub const INCREMENT: u16 = 0x008;
    /// The mode that counts downwards.
    pub const DECREMENT: u16 = 0x010;
}

impl Cpu {
    /// Refuses the instruction if its addressing mode is not in a set
    /// (REQ-MAC-001, REQ-MAC-002).
    pub(super) fn check_mode(&self, field: u16, allowed: u16) -> Result<(), Exception> {
        let mode = match field >> 3 & 7 {
            7 => 7 + (field & 7),
            mode => mode,
        };
        if allowed >> mode & 1 == 0 {
            return Err(Exception::Refused(vector::ILLEGAL));
        }
        Ok(())
    }

    /// Works out the operand of the usual six-bit field, and changes the
    /// address register if the mode asks for it (REQ-MAC-001).
    pub(super) fn operand(
        &mut self,
        bus: &mut impl Bus,
        field: u16,
        size: Size,
        allowed: u16,
    ) -> Result<Operand, Exception> {
        self.check_mode(field, allowed)?;
        let register = usize::from(field & 7);
        self.fault_offset = match field >> 3 & 7 {
            4 if size != Size::Long => 2,
            5 | 6 => -2_i32 as u32,
            7 if matches!(register, 2 | 3) => -2_i32 as u32,
            _ => 0,
        };
        // The stack pointer stays even, also for bytes.
        let step = if size == Size::Byte && register == 7 {
            2
        } else {
            size.bytes()
        };
        Ok(match field >> 3 & 7 {
            0 => Operand::Data(register),
            1 => Operand::Address(register),
            2 => Operand::Memory(self.a[register]),
            3 => {
                let address = self.a[register];
                // A long access to an odd address fails before the register is
                // changed.
                if size != Size::Long || address.is_multiple_of(2) || self.is_extended() {
                    self.a[register] = address.wrapping_add(step);
                }
                Operand::Memory(address)
            }
            4 => {
                self.idle(2);
                self.a[register] = self.a[register].wrapping_sub(step);
                Operand::Memory(self.a[register])
            }
            7 if register == 4 => Operand::Immediate(match size {
                Size::Long => self.fetch_long(bus)?,
                size => u32::from(self.fetch(bus)?) & size.mask(),
            }),
            7 if matches!(register, 2 | 3) => Operand::Program(self.address(bus, field)?),
            _ => Operand::Memory(self.address(bus, field)?),
        })
    }

    /// Works out the address of a mode with a fixed address (REQ-MAC-001).
    pub(super) fn address(&mut self, bus: &mut impl Bus, field: u16) -> Result<u32, Exception> {
        let register = usize::from(field & 7);
        // Displacements count from the word that holds them.
        let here = self.pc;
        match (field >> 3 & 7, register) {
            (5, _) => self.displaced(bus, self.a[register]),
            (6, _) => self.indexed(bus, self.a[register]),
            (7, 0) => Ok(Size::Word.extend(u32::from(self.fetch(bus)?))),
            (7, 1) => self.fetch_long(bus),
            (7, 2) => self.displaced(bus, here),
            (7, 3) => self.indexed(bus, here),
            _ => Ok(self.a[register]),
        }
    }

    /// Adds a displacement from the program (REQ-MAC-001).
    fn displaced(&mut self, bus: &mut impl Bus, base: u32) -> Result<u32, Exception> {
        let displacement = u32::from(self.fetch(bus)?);
        Ok(base.wrapping_add(Size::Word.extend(displacement)))
    }

    /// Adds an index register and a short displacement (REQ-MAC-001).
    fn indexed(&mut self, bus: &mut impl Bus, base: u32) -> Result<u32, Exception> {
        self.idle(2);
        let extension = self.fetch(bus)?;
        let register = usize::from(extension >> 12 & 7);
        let index = if extension & 0x8000 != 0 {
            self.a[register]
        } else {
            self.d[register]
        };
        let index = if extension & 0x0800 != 0 {
            index
        } else {
            Size::Word.extend(index)
        };
        if self.is_extended() {
            return self.indexed_extended(bus, base, extension, index);
        }
        let displacement = Size::Byte.extend(u32::from(extension));
        Ok(base.wrapping_add(index).wrapping_add(displacement))
    }

    /// Reads an operand (REQ-MAC-001).
    pub(super) fn load(
        &mut self,
        bus: &mut impl Bus,
        operand: Operand,
        size: Size,
    ) -> Result<u32, Exception> {
        match operand {
            Operand::Data(register) => Ok(self.d[register] & size.mask()),
            Operand::Address(register) => Ok(self.a[register] & size.mask()),
            Operand::Memory(address) => self.read(bus, address, size),
            Operand::Program(address) => {
                self.read(bus, address, size)
                    .map_err(|exception| match exception {
                        Exception::Address {
                            address, is_read, ..
                        } => Exception::Address {
                            address,
                            is_read,
                            is_program: true,
                        },
                        other => other,
                    })
            }
            Operand::Immediate(value) => Ok(value),
        }
    }

    /// Writes an operand (REQ-MAC-001).
    ///
    /// The upper part of a data register keeps its value. An address register
    /// always changes as a whole.
    pub(super) fn store(
        &mut self,
        bus: &mut impl Bus,
        operand: Operand,
        size: Size,
        value: u32,
    ) -> Result<(), Exception> {
        match operand {
            Operand::Data(register) => {
                let kept = self.d[register] & !size.mask();
                self.d[register] = kept | value & size.mask();
            }
            Operand::Address(register) => self.a[register] = size.extend(value),
            Operand::Memory(address) => self.write(bus, address, size, value)?,
            // `check_mode` never lets an instruction get here.
            Operand::Program(_) | Operand::Immediate(_) => {
                return Err(Exception::Refused(vector::ILLEGAL));
            }
        }
        Ok(())
    }
}
