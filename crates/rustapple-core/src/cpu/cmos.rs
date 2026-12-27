//! Instructions that only the 65C02 has.
//!
//! The Apple IIe uses a 65C02 without the bit instructions that Rockwell added,
//! so those opcodes do nothing here.

use super::addressing::{Access, Mode};
use super::{Bus, Cpu};

impl Cpu {
    /// Executes an opcode added by the 65C02 and returns its cycles, or
    /// nothing on the NMOS chip (REQ-CORE-001, REQ-CORE-002, REQ-CORE-012).
    pub(super) fn step_cmos(&mut self, bus: &mut impl Bus, opcode: u8) -> Option<u32> {
        if !self.is_cmos() {
            return None;
        }
        let cycles = match opcode {
            // The familiar instructions with a plain page zero pointer
            0x12 => self.ora(bus, Mode::ZeroPageIndirect),
            0x32 => self.and(bus, Mode::ZeroPageIndirect),
            0x52 => self.eor(bus, Mode::ZeroPageIndirect),
            0x72 => self.adc(bus, Mode::ZeroPageIndirect),
            0x92 => self.store(bus, Mode::ZeroPageIndirect, self.a),
            0xB2 => self.lda(bus, Mode::ZeroPageIndirect),
            0xD2 => self.compare(bus, Mode::ZeroPageIndirect, self.a),
            0xF2 => self.sbc(bus, Mode::ZeroPageIndirect),
            // BIT. The immediate form has no memory to copy flags from.
            0x34 => self.bit(bus, Mode::ZeroPageX),
            0x3C => self.bit(bus, Mode::AbsoluteX),
            0x89 => {
                let (value, cycles) = self.load(bus, Mode::Immediate);
                self.status.zero = self.a & value == 0;
                cycles
            }
            // INC A and DEC A
            0x1A => self.set_a(self.a.wrapping_add(1)),
            0x3A => self.set_a(self.a.wrapping_sub(1)),
            // STZ
            0x64 => self.store(bus, Mode::ZeroPage, 0),
            0x74 => self.store(bus, Mode::ZeroPageX, 0),
            0x9C => self.store(bus, Mode::Absolute, 0),
            0x9E => self.store(bus, Mode::AbsoluteX, 0),
            // TSB and TRB
            0x04 => self.test_and_change(bus, Mode::ZeroPage, true),
            0x0C => self.test_and_change(bus, Mode::Absolute, true),
            0x14 => self.test_and_change(bus, Mode::ZeroPage, false),
            0x1C => self.test_and_change(bus, Mode::Absolute, false),
            // PHX, PHY, PLX and PLY
            0xDA => {
                self.push(bus, self.x);
                3
            }
            0x5A => {
                self.push(bus, self.y);
                3
            }
            0xFA => {
                let value = self.pull(bus);
                self.set_x(value) + 2
            }
            0x7A => {
                let value = self.pull(bus);
                self.set_y(value) + 2
            }
            // BRA
            0x80 => self.branch(bus, true),
            // JMP (abs,X)
            0x7C => {
                let pointer = self.fetch_word(bus).wrapping_add(u16::from(self.x));
                self.pc = bus.read_word(pointer);
                6
            }
            _ => self.reserved_nop(opcode),
        };
        Some(cycles)
    }

    /// Sets or clears the bits of A in memory: TSB and TRB (REQ-CORE-001).
    ///
    /// The zero flag tells whether any of those bits were set before.
    fn test_and_change(&mut self, bus: &mut impl Bus, mode: Mode, set: bool) -> u32 {
        self.modify(bus, mode, Access::Write, |cpu, value| {
            cpu.status.zero = cpu.a & value == 0;
            if set { value | cpu.a } else { value & !cpu.a }
        })
    }

    /// Skips a reserved opcode (REQ-CORE-001, REQ-CORE-002).
    ///
    /// The 65C02 defines all of these as doing nothing, but they differ in
    /// length and time.
    fn reserved_nop(&mut self, opcode: u8) -> u32 {
        let (operand_bytes, cycles) = match opcode {
            0x44 => (1, 3),
            0x54 | 0xD4 | 0xF4 => (1, 4),
            0x5C => (2, 8),
            0xDC | 0xFC => (2, 4),
            _ if opcode & 0x0F == 0x02 => (1, 2),
            _ => (0, 1),
        };
        self.pc = self.pc.wrapping_add(operand_bytes);
        cycles
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{FlatBus, prepare};
    use super::super::{Cpu, CpuVariant};

    /// Returns a 65C02 about to run `program` (REQ-MAINT-002).
    fn prepare_cmos(program: &[u8]) -> (Cpu, FlatBus) {
        let (mut cpu, bus) = prepare(program);
        cpu.variant = CpuVariant::Cmos65C02;
        (cpu, bus)
    }

    /// Checks that TSB and TRB test the old value and change the right bits
    /// (REQ-CORE-001).
    #[test]
    fn test_and_change_bits() {
        let (mut cpu, mut bus) = prepare_cmos(&[0x04, 0x10, 0x14, 0x10]);
        cpu.a = 0x0F;
        bus.0[0x10] = 0xF0;
        assert_eq!(cpu.step(&mut bus), Ok(5));
        assert_eq!((bus.0[0x10], cpu.status.zero), (0xFF, true));
        assert_eq!(cpu.step(&mut bus), Ok(5));
        assert_eq!((bus.0[0x10], cpu.status.zero), (0xF0, false));
    }

    /// Checks that every opcode runs on the 65C02, and that the NMOS chip
    /// refuses the ones it does not have (REQ-CORE-001, REQ-CORE-012).
    #[test]
    fn opcode_coverage() {
        let supported = |variant| {
            (0..=0xFF)
                .filter(|opcode| {
                    let (mut cpu, mut bus) = prepare(&[*opcode]);
                    cpu.variant = variant;
                    cpu.step(&mut bus).is_ok()
                })
                .count()
        };
        assert_eq!(supported(CpuVariant::Cmos65C02), 256);
        assert_eq!(supported(CpuVariant::Nmos6502), 151);
    }
}
