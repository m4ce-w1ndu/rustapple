//! Calculations and the flags they set (REQ-MAC-001).

use super::{Cpu, flag};

/// How many bytes an instruction works on (REQ-MAC-001).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Size {
    #[default]
    Byte,
    Word,
    Long,
}

impl Size {
    /// Returns the size that most instructions encode in bits 6 and 7, or
    /// nothing for the fourth combination (REQ-MAC-001).
    pub fn from_bits(bits: u16) -> Option<Self> {
        [Some(Self::Byte), Some(Self::Word), Some(Self::Long), None][usize::from(bits & 3)]
    }

    /// Returns the size in bytes (REQ-MAC-001).
    pub fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }

    /// Returns the size in bits (REQ-MAC-001).
    pub fn bits(self) -> u32 {
        self.bytes() * 8
    }

    /// Returns a value with all bits of this size set (REQ-MAC-001).
    pub fn mask(self) -> u32 {
        u32::MAX >> (32 - self.bits())
    }

    /// Returns the sign bit (REQ-MAC-001).
    pub fn sign(self) -> u32 {
        1 << (self.bits() - 1)
    }

    /// Extends the sign of a value to 32 bits (REQ-MAC-001).
    pub fn extend(self, value: u32) -> u32 {
        let shift = 32 - self.bits();
        ((value << shift) as i32 >> shift) as u32
    }
}

/// The ways to shift and rotate, in the order of their encoding
/// (REQ-MAC-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shift {
    Arithmetic,
    Logical,
    RotateExtended,
    Rotate,
}

impl Shift {
    /// Returns the kind for two bits of an instruction (REQ-MAC-001).
    pub fn from_bits(bits: u16) -> Self {
        [
            Self::Arithmetic,
            Self::Logical,
            Self::RotateExtended,
            Self::Rotate,
        ][usize::from(bits & 3)]
    }
}

impl Cpu {
    /// Says whether some flags are set (REQ-MAC-001).
    pub(super) fn has(&self, flags: u16) -> bool {
        self.sr & flags != 0
    }

    /// Sets or clears some flags (REQ-MAC-001).
    pub(super) fn put(&mut self, flags: u16, on: bool) {
        if on {
            self.sr |= flags;
        } else {
            self.sr &= !flags;
        }
    }

    /// Sets the flags for a value that was moved or combined bit by bit
    /// (REQ-MAC-001).
    pub(super) fn set_logic_flags(&mut self, value: u32, size: Size) {
        self.put(flag::N, value & size.sign() != 0);
        self.put(flag::Z, value & size.mask() == 0);
        self.put(flag::V | flag::C, false);
    }

    /// Adds two values and a carry (REQ-MAC-001).
    pub(super) fn add(&mut self, a: u32, b: u32, carry: bool, size: Size) -> u32 {
        let (a, b) = (a & size.mask(), b & size.mask());
        let sum = u64::from(a) + u64::from(b) + u64::from(carry);
        let result = sum as u32 & size.mask();
        self.put(flag::C | flag::X, sum > u64::from(size.mask()));
        self.put(flag::V, (a ^ result) & (b ^ result) & size.sign() != 0);
        self.put(flag::N, result & size.sign() != 0);
        self.put(flag::Z, result == 0);
        result
    }

    /// Subtracts `b` and a borrow from `a` without changing X, as a comparison
    /// does (REQ-MAC-001).
    pub(super) fn compare(&mut self, a: u32, b: u32, borrow: bool, size: Size) -> u32 {
        let (a, b) = (a & size.mask(), b & size.mask());
        let result = a.wrapping_sub(b).wrapping_sub(u32::from(borrow)) & size.mask();
        let has_borrow = u64::from(b) + u64::from(borrow) > u64::from(a);
        self.put(flag::C, has_borrow);
        self.put(flag::V, (a ^ b) & (a ^ result) & size.sign() != 0);
        self.put(flag::N, result & size.sign() != 0);
        self.put(flag::Z, result == 0);
        result
    }

    /// Subtracts `b` from `a` (REQ-MAC-001).
    pub(super) fn subtract(&mut self, a: u32, b: u32, size: Size) -> u32 {
        let result = self.compare(a, b, false, size);
        self.put(flag::X, self.has(flag::C));
        result
    }

    /// Adds or subtracts one part of a longer number (REQ-MAC-001).
    ///
    /// Z is only ever cleared, so that it is right for the whole number at the
    /// end.
    pub(super) fn chain(&mut self, a: u32, b: u32, size: Size, is_add: bool) -> u32 {
        let was_zero = self.has(flag::Z);
        let extend = self.has(flag::X);
        let result = if is_add {
            self.add(a, b, extend, size)
        } else {
            let result = self.compare(a, b, extend, size);
            self.put(flag::X, self.has(flag::C));
            result
        };
        self.put(flag::Z, was_zero && result == 0);
        result
    }

    /// Adds two bytes that hold two decimal digits each (REQ-MAC-001).
    ///
    /// Motorola left N and V undefined. They are set as the real chip does.
    pub(super) fn add_decimal(&mut self, a: u32, b: u32) -> u32 {
        let extend = u32::from(self.has(flag::X));
        let binary = a + b + extend;
        let mut sum = binary;
        if (a & 0x0F) + (b & 0x0F) + extend > 9 {
            sum += 0x06;
        }
        let carry = sum > 0x9F;
        if carry {
            sum += 0x60;
        }
        self.set_decimal_flags(sum, carry, !binary & sum & 0x80 != 0)
    }

    /// Subtracts `b` from `a`, both with two decimal digits (REQ-MAC-001).
    pub(super) fn subtract_decimal(&mut self, a: u32, b: u32) -> u32 {
        let extend = u32::from(self.has(flag::X));
        let binary = a.wrapping_sub(b).wrapping_sub(extend);
        let mut difference = binary;
        if (b & 0x0F) + extend > a & 0x0F {
            difference = difference.wrapping_sub(0x06);
        }
        // A result below zero wraps around and sets the upper bits.
        let borrow = difference > 0xFF;
        if b + extend > a {
            difference = difference.wrapping_sub(0x60);
        }
        self.set_decimal_flags(difference, borrow, binary & !difference & 0x80 != 0)
    }

    /// Sets the flags of a decimal calculation and returns its lower byte
    /// (REQ-MAC-001).
    fn set_decimal_flags(&mut self, value: u32, carry: bool, overflow: bool) -> u32 {
        let result = value & 0xFF;
        self.put(flag::C | flag::X, carry);
        self.put(flag::V, overflow);
        self.put(flag::N, result & 0x80 != 0);
        if result != 0 {
            self.put(flag::Z, false);
        }
        result
    }

    /// Shifts or rotates a value (REQ-MAC-001).
    ///
    /// Going bit by bit takes at most 63 rounds and gets every flag right,
    /// including V, which notices any change of the sign on the way.
    pub(super) fn shift(
        &mut self,
        kind: Shift,
        is_left: bool,
        value: u32,
        count: u32,
        size: Size,
    ) -> u32 {
        let mut value = value & size.mask();
        let mut extend = self.has(flag::X);
        let mut carry = kind == Shift::RotateExtended && extend;
        let mut overflow = false;
        for _ in 0..count {
            let old = value;
            carry = value & if is_left { size.sign() } else { 1 } != 0;
            let incoming = match kind {
                Shift::Arithmetic => !is_left && old & size.sign() != 0,
                Shift::Logical => false,
                Shift::RotateExtended => extend,
                Shift::Rotate => carry,
            };
            value = if is_left {
                value << 1 & size.mask() | u32::from(incoming)
            } else {
                value >> 1 | if incoming { size.sign() } else { 0 }
            };
            if kind != Shift::Rotate {
                extend = carry;
            }
            overflow |= (old ^ value) & size.sign() != 0;
        }
        self.set_logic_flags(value, size);
        self.put(flag::C, carry);
        self.put(flag::X, extend);
        self.put(flag::V, kind == Shift::Arithmetic && overflow);
        value
    }

    /// Multiplies two words (REQ-MAC-001).
    ///
    /// The chip adds once for every bit of the second factor that makes a
    /// difference, so the time depends on it.
    pub(super) fn multiply(&mut self, a: u32, b: u32, is_signed: bool) -> u32 {
        let (result, additions) = if is_signed {
            let result = (Size::Word.extend(a)).wrapping_mul(Size::Word.extend(b));
            let changes = (b ^ b << 1) & 0xFFFF;
            (result, changes.count_ones())
        } else {
            let (a, b) = (a & 0xFFFF, b & 0xFFFF);
            (a * b, b.count_ones())
        };
        self.idle(34 + 2 * additions);
        self.set_logic_flags(result, Size::Long);
        result
    }

    /// Divides a long word by a word that is not zero, and returns the
    /// remainder and the quotient in one long word (REQ-MAC-001).
    ///
    /// Nothing is returned if the quotient needs more than 16 bits.
    pub(super) fn divide(&mut self, a: u32, b: u32, is_signed: bool) -> Option<u32> {
        let b = b & 0xFFFF;
        self.put(flag::C, false);
        let result = if is_signed {
            let (a, b) = (i64::from(a as i32), i64::from(b as u16 as i16));
            self.idle(signed_division_time(a, b));
            i16::try_from(a / b)
                .ok()
                .map(|quotient| ((a % b) as u32) << 16 | u32::from(quotient as u16))
        } else {
            self.idle(unsigned_division_time(a, b));
            u16::try_from(a / b)
                .ok()
                .map(|quotient| (a % b) << 16 | u32::from(quotient))
        };
        match result {
            Some(value) => self.set_logic_flags(value, Size::Word),
            None => {
                self.put(flag::V | flag::N, true);
                self.put(flag::Z, false);
            }
        }
        result
    }
}

/// Returns the cycles that DIVU spends calculating (REQ-MAC-001).
///
/// The chip divides on paper, so to speak: it subtracts the divisor at fifteen
/// places, and a step that needs no subtraction takes longer.
fn unsigned_division_time(dividend: u32, divisor: u32) -> u32 {
    let divisor = divisor << 16;
    if dividend >= divisor {
        return 6;
    }
    let mut cycles = 72;
    let mut rest = dividend;
    for _ in 0..15 {
        let has_top_bit = rest >> 31 != 0;
        rest <<= 1;
        if has_top_bit {
            rest = rest.wrapping_sub(divisor);
        } else if rest >= divisor {
            rest -= divisor;
            cycles += 2;
        } else {
            cycles += 4;
        }
    }
    cycles
}

/// Returns the cycles that DIVS spends calculating (REQ-MAC-001).
///
/// It works with the amounts and fixes the signs afterwards. Every zero among
/// the upper fifteen bits of the quotient costs extra time.
fn signed_division_time(dividend: i64, divisor: i64) -> u32 {
    let start = if dividend < 0 { 10 } else { 8 };
    let (amount, by) = (dividend.unsigned_abs(), divisor.unsigned_abs());
    if amount >> 16 >= by {
        return start + 4;
    }
    let quotient = (amount / by) as u32;
    let zeros = 15 - (quotient >> 1 & 0x7FFF).count_ones();
    let signs = match (divisor < 0, dividend < 0) {
        (true, _) => 0,
        (false, true) => 2,
        (false, false) => -2_i32 as u32,
    };
    (start + 110 + 2 * zeros).wrapping_add(signs)
}
