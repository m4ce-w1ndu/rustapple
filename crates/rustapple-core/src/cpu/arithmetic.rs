//! Instructions that calculate with A or with memory.

use super::addressing::{Access, Mode};
use super::{Bus, Cpu};

/// The four instructions that move bits sideways (REQ-CORE-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shift {
    /// Left, bringing in zero.
    Asl,
    /// Right, bringing in zero.
    Lsr,
    /// Left, bringing in carry.
    Rol,
    /// Right, bringing in carry.
    Ror,
}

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

    /// Adds memory and carry to A (REQ-CORE-001, REQ-CORE-002).
    pub(super) fn adc(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        if self.status.decimal {
            return cycles + self.add_decimal(value);
        }
        self.add_binary(value);
        cycles
    }

    /// Subtracts memory and borrow from A (REQ-CORE-001, REQ-CORE-002).
    pub(super) fn sbc(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        if self.status.decimal {
            return cycles + self.subtract_decimal(value);
        }
        // In two's complement, subtracting is adding the inverted value plus
        // one. The carry flag supplies the one when there is no borrow.
        self.add_binary(!value);
        cycles
    }

    /// Adds a value and carry to A in binary and sets all arithmetic flags
    /// (REQ-CORE-001).
    fn add_binary(&mut self, value: u8) {
        let sum = u16::from(self.a) + u16::from(value) + u16::from(self.status.carry);
        let result = sum as u8;
        self.status.carry = sum > 0xFF;
        // Overflow means both inputs had the same sign and the result does not.
        self.status.overflow = (self.a ^ result) & (value ^ result) & 0x80 != 0;
        self.set_a(result);
    }

    /// Adds two decimal numbers and returns the extra cycles (REQ-CORE-001,
    /// REQ-CORE-002).
    ///
    /// The NMOS chip sets its flags at odd moments in the calculation: zero
    /// from the binary sum, and negative and overflow before the upper digit is
    /// corrected. The 65C02 spends a cycle to get zero and negative right.
    fn add_decimal(&mut self, value: u8) -> u32 {
        let carry = u16::from(self.status.carry);
        let (a, b) = (u16::from(self.a), u16::from(value));

        let mut low = (a & 0x0F) + (b & 0x0F) + carry;
        if low > 0x09 {
            low = ((low + 0x06) & 0x0F) + 0x10;
        }
        let mut sum = (a & 0xF0) + (b & 0xF0) + low;
        let halfway = sum as u8;
        if sum > 0x9F {
            sum += 0x60;
        }

        self.status.overflow = (self.a ^ halfway) & (value ^ halfway) & 0x80 != 0;
        self.status.carry = sum > 0xFF;
        let binary = (a + b + carry) as u8;
        self.finish_decimal(sum as u8, binary == 0, halfway & 0x80 != 0)
    }

    /// Subtracts two decimal numbers and returns the extra cycles
    /// (REQ-CORE-001, REQ-CORE-002).
    ///
    /// Carry and overflow are the same as in binary on both chips. For digits
    /// above 9 the chips give different answers, because the 65C02 corrects
    /// the whole byte and the NMOS chip corrects each digit.
    fn subtract_decimal(&mut self, value: u8) -> u32 {
        let borrow = i16::from(!self.status.carry);
        let (a, b) = (i16::from(self.a), i16::from(value));
        // This sets carry and overflow. A is replaced below.
        self.add_binary(!value);
        let binary = self.status;

        let low = (a & 0x0F) - (b & 0x0F) - borrow;
        let mut result;
        if self.is_cmos() {
            result = a - b - borrow;
            if result < 0 {
                result -= 0x60;
            }
            if low < 0 {
                result -= 0x06;
            }
        } else {
            let low = if low < 0 {
                ((low - 0x06) & 0x0F) - 0x10
            } else {
                low
            };
            result = (a & 0xF0) - (b & 0xF0) + low;
            if result < 0 {
                result -= 0x60;
            }
        }
        self.finish_decimal(result as u8, binary.zero, binary.negative)
    }

    /// Stores a decimal result, sets zero and negative as the chip does, and
    /// returns the extra cycles (REQ-CORE-001, REQ-CORE-002).
    fn finish_decimal(&mut self, result: u8, nmos_zero: bool, nmos_negative: bool) -> u32 {
        self.set_a(result);
        if self.is_cmos() {
            return 1;
        }
        self.status.zero = nmos_zero;
        self.status.negative = nmos_negative;
        0
    }

    /// Shifts a value by one bit and sets the flags (REQ-CORE-001).
    ///
    /// The bit that falls out goes to carry.
    fn shift_value(&mut self, value: u8, shift: Shift) -> u8 {
        let carry = u8::from(self.status.carry);
        let (result, out) = match shift {
            Shift::Asl => (value << 1, value & 0x80),
            Shift::Rol => (value << 1 | carry, value & 0x80),
            Shift::Lsr => (value >> 1, value & 0x01),
            Shift::Ror => (value >> 1 | carry << 7, value & 0x01),
        };
        self.status.carry = out != 0;
        self.status.set_zero_negative(result);
        result
    }

    /// Shifts A (REQ-CORE-001).
    pub(super) fn shift_a(&mut self, shift: Shift) -> u32 {
        self.a = self.shift_value(self.a, shift);
        2
    }

    /// Shifts a byte in memory (REQ-CORE-001, REQ-CORE-002).
    pub(super) fn shift(&mut self, bus: &mut impl Bus, mode: Mode, shift: Shift) -> u32 {
        // The 65C02 saves a cycle on indexed shifts that stay on one page, but
        // not on INC and DEC.
        let access = if self.is_cmos() {
            Access::Read
        } else {
            Access::Write
        };
        self.modify(bus, mode, access, |cpu, value| {
            cpu.shift_value(value, shift)
        })
    }

    /// Adds a constant to a byte in memory: INC with 1 and DEC with `$FF`
    /// (REQ-CORE-001).
    pub(super) fn add_to_memory(&mut self, bus: &mut impl Bus, mode: Mode, amount: u8) -> u32 {
        self.modify(bus, mode, Access::Write, |cpu, value| {
            let result = value.wrapping_add(amount);
            cpu.status.set_zero_negative(result);
            result
        })
    }

    /// Reads a byte, changes it and writes it back (REQ-CORE-001,
    /// REQ-CORE-002).
    ///
    /// The chip uses the bus while it calculates. The NMOS version writes the
    /// old value back first, and the 65C02 reads it a second time. Devices see
    /// that extra access.
    pub(super) fn modify(
        &mut self,
        bus: &mut impl Bus,
        mode: Mode,
        access: Access,
        change: impl FnOnce(&mut Self, u8) -> u8,
    ) -> u32 {
        let (address, cycles) = self.operand(bus, mode, access);
        let old = bus.read(address);
        if self.is_cmos() {
            bus.read(address);
        } else {
            bus.write(address, old);
        }
        let new = change(self, old);
        bus.write(address, new);
        cycles + 2
    }
}

#[cfg(test)]
mod tests {
    use super::super::CpuVariant;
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

    /// Checks carry and overflow in binary addition (REQ-CORE-001).
    #[test]
    fn binary_addition_flags() {
        for (a, value, result, carry, overflow) in [
            (0x50, 0x50, 0xA0, false, true),
            (0xFF, 0x02, 0x01, true, false),
            (0x80, 0x80, 0x00, true, true),
        ] {
            let (mut cpu, mut bus) = prepare(&[0x69, value]);
            cpu.a = a;
            cpu.step(&mut bus).unwrap();
            assert_eq!(
                (cpu.a, cpu.status.carry, cpu.status.overflow),
                (result, carry, overflow)
            );
        }
    }

    /// Checks decimal addition and subtraction of every pair of two-digit
    /// numbers on both chips (REQ-CORE-001).
    #[test]
    fn decimal_arithmetic_is_right_for_all_digits() {
        /// Converts a number below 100 to decimal digits (REQ-MAINT-002).
        fn digits(number: u8) -> u8 {
            (number / 10) << 4 | (number % 10)
        }

        for variant in [CpuVariant::Nmos6502, CpuVariant::Cmos65C02] {
            let extra = u32::from(variant == CpuVariant::Cmos65C02);
            for left in 0..100 {
                for right in 0..100 {
                    let (mut cpu, mut bus) = prepare(&[0x69, digits(right), 0xE9, digits(right)]);
                    cpu.variant = variant;
                    cpu.status.decimal = true;
                    cpu.a = digits(left);

                    assert_eq!(cpu.step(&mut bus), Ok(2 + extra));
                    let sum = left + right;
                    assert_eq!(cpu.a, digits(sum % 100));
                    assert_eq!(cpu.status.carry, sum > 99);

                    cpu.a = digits(left);
                    cpu.status.carry = true;
                    cpu.step(&mut bus).unwrap();
                    assert_eq!(cpu.a, digits((100 + left - right) % 100));
                    assert_eq!(cpu.status.carry, left >= right);
                }
            }
        }
    }

    /// Checks the result and carry of each shift (REQ-CORE-001).
    #[test]
    fn shifts_move_bits_through_carry() {
        // The input is $81 with carry set.
        for (opcode, result) in [(0x0A, 0x02), (0x2A, 0x03), (0x4A, 0x40), (0x6A, 0xC0)] {
            let (mut cpu, mut bus) = prepare(&[opcode]);
            cpu.a = 0x81;
            cpu.status.carry = true;
            assert_eq!(cpu.step(&mut bus), Ok(2));
            assert_eq!(cpu.a, result);
            assert!(cpu.status.carry);
        }
    }

    /// Checks the timing of indexed changes on both chips (REQ-CORE-002).
    #[test]
    fn indexed_changes_take_the_right_time() {
        for (variant, opcode, cycles) in [
            (CpuVariant::Nmos6502, 0x1E, 7),
            (CpuVariant::Cmos65C02, 0x1E, 6),
            (CpuVariant::Cmos65C02, 0xFE, 7),
        ] {
            let (mut cpu, mut bus) = prepare(&[opcode, 0x00, 0x20]);
            cpu.variant = variant;
            bus.0[0x2000] = 0x01;
            assert_eq!(cpu.step(&mut bus), Ok(cycles));
            assert_eq!(bus.0[0x2000], 0x02);
        }
    }
}
