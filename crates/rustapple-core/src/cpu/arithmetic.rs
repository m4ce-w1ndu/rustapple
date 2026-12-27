//! Instructions that calculate with A or with memory.

use super::addressing::Mode;
use super::{Bus, Cpu};

impl Cpu {
    /// Combines A with memory using OR (REQ-CORE-001).
    pub(super) fn ora(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.set_a(self.a | value);
        cycles
    }

    /// Combines A with memory using AND (REQ-CORE-001).
    pub(super) fn and(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.set_a(self.a & value);
        cycles
    }

    /// Combines A with memory using exclusive OR (REQ-CORE-001).
    pub(super) fn eor(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.set_a(self.a ^ value);
        cycles
    }

    /// Tests memory without changing A (REQ-CORE-001).
    ///
    /// Only the zero flag depends on A. The other two flags are copies of bits
    /// 7 and 6 of the operand, which is handy for reading soft switches.
    pub(super) fn bit(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.status.zero = self.a & value == 0;
        self.status.negative = value & 0x80 != 0;
        self.status.overflow = value & 0x40 != 0;
        cycles
    }

    /// Compares a register with memory: CMP, CPX and CPY (REQ-CORE-001).
    ///
    /// Carry means that the register is at least as large as the operand.
    pub(super) fn compare(&mut self, bus: &mut impl Bus, mode: Mode, register: u8) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.status.carry = register >= value;
        self.status.set_zero_negative(register.wrapping_sub(value));
        cycles
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::prepare;

    /// Checks the three logic operations in sequence (REQ-CORE-001).
    #[test]
    fn logic_operations() {
        let (mut cpu, mut bus) = prepare(&[0x09, 0xF0, 0x29, 0x3C, 0x49, 0xFF]);
        cpu.a = 0x0F;
        for expected in [0xFF, 0x3C, 0xC3] {
            assert_eq!(cpu.step(&mut bus), Ok(2));
            assert_eq!(cpu.a, expected);
        }
    }

    /// Checks that BIT copies the top bits and keeps A (REQ-CORE-001).
    #[test]
    fn bit_copies_top_bits() {
        let (mut cpu, mut bus) = prepare(&[0x24, 0x10]);
        bus.0[0x10] = 0xC0;
        cpu.a = 0x01;
        assert_eq!(cpu.step(&mut bus), Ok(3));
        assert!(cpu.status.zero && cpu.status.negative && cpu.status.overflow);
        assert_eq!(cpu.a, 0x01);
    }

    /// Checks the flags for larger, equal and smaller registers
    /// (REQ-CORE-001).
    #[test]
    fn compare_sets_flags() {
        for (a, carry, zero, negative) in [
            (0x41, true, false, false),
            (0x40, true, true, false),
            (0x3F, false, false, true),
        ] {
            let (mut cpu, mut bus) = prepare(&[0xC9, 0x40]);
            cpu.a = a;
            cpu.step(&mut bus).unwrap();
            let status = cpu.status;
            assert_eq!(
                (status.carry, status.zero, status.negative),
                (carry, zero, negative)
            );
        }
    }
}
