//! Numbers with 80 bits and calculations with them (REQ-MAC-017).
//!
//! No type of Rust has the precision of the coprocessor, so everything is done
//! with whole numbers here.

use std::cmp::Ordering;

/// The exponent that stands for one.
const BIAS: i32 = 0x3FFF;

/// The exponent of infinity and of what is not a number.
const LAST: i32 = 0x7FFF;

/// The bit in front of the point.
const ONE: u64 = 1 << 63;

/// How a result that does not fit is changed (REQ-MAC-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Direction {
    #[default]
    Nearest,
    Zero,
    Down,
    Up,
}

/// How many bits a result may have, and what happens to the rest
/// (REQ-MAC-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rounding {
    pub bits: u32,
    pub direction: Direction,
}

/// Things that programs may want to know about a calculation, as in the status
/// register.
pub(super) mod event {
    /// A signalling value that is not a number was used.
    pub const SIGNALLING: u32 = 0x4000;
    /// The operation makes no sense for its operands.
    pub const OPERAND: u32 = 0x2000;
    /// The result is too large.
    pub const OVERFLOW: u32 = 0x1000;
    /// The result is too small for full precision.
    pub const UNDERFLOW: u32 = 0x0800;
    /// Something was divided by zero.
    pub const ZERO_DIVIDE: u32 = 0x0400;
    /// The result was rounded.
    pub const INEXACT: u32 = 0x0200;
}

/// A number with a sign, an exponent and 64 bits of precision
/// (REQ-MAC-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Float {
    pub sign: bool,
    /// The exponent as it is stored.
    pub exponent: i32,
    pub mantissa: u64,
}

/// A calculator that remembers what has happened (REQ-MAC-017).
#[derive(Debug, Clone, Copy)]
pub(super) struct Calculator {
    pub rounding: Rounding,
    /// The events since the start.
    pub events: u32,
}

/// Moves bits down and keeps a trace of those that fall off (REQ-MAC-017).
fn shift_sticky(value: u128, count: u32) -> u128 {
    match count {
        0 => value,
        1..=127 => value >> count | u128::from(value << (128 - count) != 0),
        _ => u128::from(value != 0),
    }
}

impl Float {
    /// The answer to a question without one.
    pub const NAN: Self = Self {
        sign: false,
        exponent: LAST,
        mantissa: u64::MAX,
    };

    /// Zero.
    pub const ZERO: Self = Self {
        sign: false,
        exponent: 0,
        mantissa: 0,
    };

    /// Puts a number together (REQ-MAC-017).
    pub const fn new(sign: bool, exponent: i32, mantissa: u64) -> Self {
        Self {
            sign,
            exponent,
            mantissa,
        }
    }

    /// Returns infinity (REQ-MAC-017).
    pub const fn infinity(sign: bool) -> Self {
        Self::new(sign, LAST, 0)
    }

    /// Says whether this is no number (REQ-MAC-017).
    pub fn is_nan(self) -> bool {
        self.exponent == LAST && self.mantissa << 1 != 0
    }

    /// Says whether this is infinite (REQ-MAC-017).
    pub fn is_infinite(self) -> bool {
        self.exponent == LAST && self.mantissa << 1 == 0
    }

    /// Says whether this is zero (REQ-MAC-017).
    pub fn is_zero(self) -> bool {
        self.exponent != LAST && self.mantissa == 0
    }

    /// Returns the number with another sign (REQ-MAC-017).
    pub fn with_sign(self, sign: bool) -> Self {
        Self { sign, ..self }
    }

    /// Moves the first bit to the front. The exponent can become negative
    /// (REQ-MAC-017).
    fn normalized(self) -> Self {
        let zeros = self.mantissa.leading_zeros();
        if zeros == 0 || zeros == 64 || self.exponent == LAST {
            return self;
        }
        Self::new(
            self.sign,
            self.exponent - zeros as i32,
            self.mantissa << zeros,
        )
    }

    /// Reads the twelve bytes that a number takes in memory (REQ-MAC-017).
    pub fn from_words(words: [u32; 3]) -> Self {
        let exponent = (words[0] >> 16 & 0x7FFF) as i32;
        let mantissa = u64::from(words[1]) << 32 | u64::from(words[2]);
        Self::new(words[0] >> 31 != 0, exponent, mantissa)
    }

    /// Returns the twelve bytes for memory (REQ-MAC-017).
    pub fn to_words(self) -> [u32; 3] {
        [
            u32::from(self.sign) << 31 | (self.exponent as u32) << 16,
            (self.mantissa >> 32) as u32,
            self.mantissa as u32,
        ]
    }

    /// Converts a whole number, which always fits (REQ-MAC-017).
    pub fn from_integer(value: i32) -> Self {
        let mantissa = u64::from(value.unsigned_abs());
        if mantissa == 0 {
            return Self::ZERO;
        }
        Self::new(value < 0, BIAS + 63, mantissa).normalized()
    }

    /// Converts a number with 32 bits (REQ-MAC-017).
    pub fn from_single(bits: u32) -> Self {
        Self::from_short(u64::from(bits) << 32, 8)
    }

    /// Converts a number with 64 bits (REQ-MAC-017).
    pub fn from_double(bits: u64) -> Self {
        Self::from_short(bits, 11)
    }

    /// Converts a shorter number, of which the sign is at the top and the size
    /// of the exponent is given (REQ-MAC-017).
    fn from_short(bits: u64, exponent_bits: u32) -> Self {
        let sign = bits >> 63 != 0;
        let last = (1 << exponent_bits) - 1;
        let exponent = (bits << 1 >> (64 - exponent_bits)) as i32;
        let fraction = bits << (exponent_bits + 1);
        let offset = BIAS - (last >> 1);
        match exponent {
            0 if fraction == 0 => Self::new(sign, 0, 0),
            0 => Self::new(sign, offset + 1, fraction >> 1).normalized(),
            _ if exponent == last && fraction == 0 => Self::infinity(sign),
            _ if exponent == last => Self::new(sign, LAST, ONE | fraction >> 1),
            _ => Self::new(sign, exponent + offset, ONE | fraction >> 1),
        }
    }

    /// Returns the nearest number with 64 bits, for functions that are
    /// calculated with less precision (REQ-MAC-017).
    pub fn to_f64(self) -> f64 {
        let mut calculator = Calculator::nearest(53);
        f64::from_bits(calculator.shorten(self, 11))
    }

    /// Converts a number of Rust (REQ-MAC-017).
    pub fn from_f64(value: f64) -> Self {
        if value.is_nan() {
            Self::NAN
        } else {
            Self::from_double(value.to_bits())
        }
    }

    /// Compares two numbers, or returns nothing if one is none (REQ-MAC-017).
    pub fn compare(self, other: Self) -> Option<Ordering> {
        if self.is_nan() || other.is_nan() {
            return None;
        }
        if self.is_zero() && other.is_zero() {
            return Some(Ordering::Equal);
        }
        if self.is_zero() {
            return Some(if other.sign {
                Ordering::Greater
            } else {
                Ordering::Less
            });
        }
        if other.is_zero() || self.sign != other.sign {
            return Some(if self.sign {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        let key = |value: Self| {
            let value = value.normalized();
            // Infinity can have any bit in front of the point.
            (value.exponent, value.mantissa & !ONE)
        };
        let order = key(self).cmp(&key(other));
        Some(if self.sign { order.reverse() } else { order })
    }
}

impl Calculator {
    /// Creates a calculator that rounds to the nearest number with some bits
    /// (REQ-MAC-017).
    fn nearest(bits: u32) -> Self {
        Self {
            rounding: Rounding {
                bits,
                direction: Direction::Nearest,
            },
            events: 0,
        }
    }

    /// Says whether a magnitude has to be rounded up (REQ-MAC-017).
    ///
    /// `rest` is what falls off, and `half` is the middle of what could.
    fn rounds_up(&self, sign: bool, is_odd: bool, rest: u128, half: u128) -> bool {
        match self.rounding.direction {
            Direction::Nearest => rest > half || rest == half && is_odd,
            Direction::Zero => false,
            Direction::Down => sign && rest != 0,
            Direction::Up => !sign && rest != 0,
        }
    }

    /// Makes a number from an exact result (REQ-MAC-017).
    ///
    /// The point is behind the first of the 128 bits. The last bit can also
    /// stand for smaller ones.
    fn round(&mut self, sign: bool, exponent: i32, value: u128) -> Float {
        if value == 0 {
            return Float::ZERO.with_sign(sign);
        }
        let zeros = value.leading_zeros();
        let (mut exponent, mut value) = (exponent - zeros as i32, value << zeros);
        if exponent < 0 {
            self.events |= event::UNDERFLOW;
            value = shift_sticky(value, exponent.unsigned_abs());
            exponent = 0;
        }
        let dropped = 128 - self.rounding.bits;
        let rest = value & ((1 << dropped) - 1);
        value -= rest;
        if rest != 0 {
            self.events |= event::INEXACT;
        }
        let is_odd = value >> dropped & 1 != 0;
        if self.rounds_up(sign, is_odd, rest, 1 << (dropped - 1)) {
            let (sum, has_carry) = value.overflowing_add(1 << dropped);
            value = sum;
            if has_carry {
                value = 1 << 127;
                exponent += 1;
            }
        }
        if exponent >= LAST {
            self.events |= event::OVERFLOW | event::INEXACT;
            let stays = match self.rounding.direction {
                Direction::Nearest => false,
                Direction::Zero => true,
                Direction::Down => !sign,
                Direction::Up => sign,
            };
            if !stays {
                return Float::infinity(sign);
            }
            let ones = u64::MAX << (64 - self.rounding.bits);
            return Float::new(sign, LAST - 1, ones);
        }
        Float::new(sign, exponent, (value >> 64) as u64)
    }

    /// Rounds a number (REQ-MAC-017).
    pub fn adjust(&mut self, value: Float) -> Float {
        if value.exponent == LAST {
            return self.pass(value);
        }
        self.round(value.sign, value.exponent, u128::from(value.mantissa) << 64)
    }

    /// Lets a value through that is infinite or no number (REQ-MAC-017).
    fn pass(&mut self, value: Float) -> Float {
        if !value.is_nan() {
            return value;
        }
        if value.mantissa & ONE >> 1 == 0 {
            self.events |= event::SIGNALLING;
        }
        Float {
            mantissa: value.mantissa | ONE >> 1,
            ..value
        }
    }

    /// Returns what comes out if an operand is no number. That of the
    /// destination goes first (REQ-MAC-017).
    fn either_nan(&mut self, a: Float, b: Float) -> Option<Float> {
        let (first, second) = (self.pass(a), self.pass(b));
        if first.is_nan() {
            Some(first)
        } else {
            second.is_nan().then_some(second)
        }
    }

    /// Reports an operation without a result (REQ-MAC-017).
    fn invalid(&mut self) -> Float {
        self.events |= event::OPERAND;
        Float::NAN
    }

    /// Adds two numbers (REQ-MAC-017).
    pub fn add(&mut self, a: Float, b: Float) -> Float {
        if let Some(nan) = self.either_nan(a, b) {
            return nan;
        }
        match (a.is_infinite(), b.is_infinite()) {
            (true, true) if a.sign != b.sign => return self.invalid(),
            (true, _) => return a,
            (_, true) => return b,
            _ => {}
        }
        if a.is_zero() && b.is_zero() {
            let sign = if a.sign == b.sign {
                a.sign
            } else {
                self.rounding.direction == Direction::Down
            };
            return Float::ZERO.with_sign(sign);
        }
        if a.is_zero() {
            return self.adjust(b);
        }
        if b.is_zero() {
            return self.adjust(a);
        }
        let (mut a, mut b) = (a.normalized(), b.normalized());
        if (a.exponent, a.mantissa) < (b.exponent, b.mantissa) {
            std::mem::swap(&mut a, &mut b);
        }
        // One bit is kept free for the carry.
        let large = u128::from(a.mantissa) << 63;
        let distance = a.exponent.abs_diff(b.exponent);
        let small = shift_sticky(u128::from(b.mantissa) << 63, distance);
        let sum = if a.sign == b.sign {
            large + small
        } else {
            large - small
        };
        if sum == 0 {
            return Float::ZERO.with_sign(self.rounding.direction == Direction::Down);
        }
        self.round(a.sign, a.exponent + 1, sum)
    }

    /// Multiplies two numbers (REQ-MAC-017).
    pub fn multiply(&mut self, a: Float, b: Float) -> Float {
        if let Some(nan) = self.either_nan(a, b) {
            return nan;
        }
        let sign = a.sign != b.sign;
        if a.is_infinite() || b.is_infinite() {
            if a.is_zero() || b.is_zero() {
                return self.invalid();
            }
            return Float::infinity(sign);
        }
        let (a, b) = (a.normalized(), b.normalized());
        let product = u128::from(a.mantissa) * u128::from(b.mantissa);
        self.round(sign, a.exponent + b.exponent - BIAS + 1, product)
    }

    /// Divides `a` by `b` (REQ-MAC-017).
    pub fn divide(&mut self, a: Float, b: Float) -> Float {
        if let Some(nan) = self.either_nan(a, b) {
            return nan;
        }
        let sign = a.sign != b.sign;
        match (a.is_infinite(), b.is_infinite()) {
            (true, true) => return self.invalid(),
            (true, false) => return Float::infinity(sign),
            (false, true) => return Float::ZERO.with_sign(sign),
            _ => {}
        }
        if b.is_zero() {
            if a.is_zero() {
                return self.invalid();
            }
            self.events |= event::ZERO_DIVIDE;
            return Float::infinity(sign);
        }
        let (a, b) = (a.normalized(), b.normalized());
        let divisor = u128::from(b.mantissa);
        // The division is done in two steps to get enough bits.
        let dividend = u128::from(a.mantissa) << 63;
        let (high, rest) = (dividend / divisor, dividend % divisor);
        let low = (rest << 63) / divisor;
        let is_rest = (rest << 63) % divisor != 0;
        let quotient = high << 63 | low;
        let quotient = quotient << 1 | u128::from(is_rest);
        self.round(sign, a.exponent - b.exponent + BIAS, quotient)
    }

    /// Returns the square root (REQ-MAC-017).
    pub fn square_root(&mut self, value: Float) -> Float {
        if value.is_nan() {
            return self.pass(value);
        }
        if value.is_zero() {
            return value;
        }
        if value.sign {
            return self.invalid();
        }
        if value.is_infinite() {
            return value;
        }
        let value = value.normalized();
        let exponent = value.exponent - BIAS;
        // An even exponent can be halved.
        let shift = if exponent % 2 == 0 { 63 } else { 64 };
        let mut rest = u128::from(value.mantissa) << shift;
        let mut root = rest.isqrt();
        rest -= root * root;
        // Going on by hand gives the bits that rounding needs.
        for _ in 0..4 {
            rest <<= 2;
            root <<= 1;
            if rest > root * 2 {
                rest -= root * 2 + 1;
                root += 1;
            }
        }
        let value = root << (128 - 68) | u128::from(rest != 0);
        self.round(false, exponent.div_euclid(2) + BIAS, value)
    }

    /// Rounds to a whole number (REQ-MAC-017).
    pub fn integer(&mut self, value: Float) -> Float {
        if value.exponent == LAST {
            return self.pass(value);
        }
        if value.is_zero() {
            return value;
        }
        if value.exponent >= BIAS + 63 {
            return self.adjust(value);
        }
        let (magnitude, _) = self.whole(value);
        if magnitude == 0 {
            return Float::ZERO.with_sign(value.sign);
        }
        self.round(value.sign, BIAS + 63, u128::from(magnitude) << 64)
    }

    /// Returns the magnitude of a number below 2^64 as a whole number, and
    /// whether it was one before (REQ-MAC-017).
    fn whole(&mut self, value: Float) -> (u64, bool) {
        let fraction_bits = (BIAS + 63 - value.exponent).clamp(0, 127) as u32;
        let bits = shift_sticky(u128::from(value.mantissa) << 64, fraction_bits);
        let (mut magnitude, rest) = ((bits >> 64) as u64, bits & u128::from(u64::MAX));
        if self.rounds_up(value.sign, magnitude & 1 != 0, rest, 1 << 63) {
            magnitude = magnitude.saturating_add(1);
        }
        if rest != 0 {
            self.events |= event::INEXACT;
        }
        (magnitude, rest == 0)
    }

    /// Converts to a whole number with 8, 16 or 32 bits. If it does not fit, the
    /// closest one is returned (REQ-MAC-017).
    pub fn make_integer(&mut self, value: Float, bits: u32) -> u32 {
        let largest = (1u64 << (bits - 1)) - 1;
        let mask = u32::MAX >> (32 - bits);
        if value.is_nan() {
            self.events |= event::OPERAND;
            return (value.mantissa >> (64 - bits)) as u32 & mask;
        }
        let limit = largest + u64::from(value.sign);
        let magnitude = if value.exponent >= BIAS + 63 {
            u64::MAX
        } else {
            self.whole(value).0
        };
        if magnitude > limit {
            self.events = self.events & !event::INEXACT | event::OPERAND;
        }
        let magnitude = magnitude.min(limit) as u32;
        let result = if value.sign {
            magnitude.wrapping_neg()
        } else {
            magnitude
        };
        result & mask
    }

    /// Converts to a number with 32 bits (REQ-MAC-017).
    pub fn make_single(&mut self, value: Float) -> u32 {
        let bits = std::mem::replace(&mut self.rounding.bits, 24);
        let result = self.shorten(value, 8);
        self.rounding.bits = bits;
        (result >> 32) as u32
    }

    /// Converts to a number with 64 bits (REQ-MAC-017).
    pub fn make_double(&mut self, value: Float) -> u64 {
        let bits = std::mem::replace(&mut self.rounding.bits, 53);
        let result = self.shorten(value, 11);
        self.rounding.bits = bits;
        result
    }

    /// Converts to a shorter number, whose sign is at the top (REQ-MAC-017).
    fn shorten(&mut self, value: Float, exponent_bits: u32) -> u64 {
        let sign = u64::from(value.sign) << 63;
        let last = (1i32 << exponent_bits) - 1;
        let fraction_bits = 63 - exponent_bits;
        let kept_bits = self.rounding.bits;
        let pack = |exponent: i32, mantissa: u64| {
            let fraction = mantissa << 1 >> (exponent_bits + 1);
            let kept = u64::MAX << (fraction_bits + 1 - kept_bits);
            sign | (exponent as u64) << fraction_bits | fraction & kept
        };
        if value.exponent == LAST {
            let value = self.pass(value);
            return pack(last, value.mantissa);
        }
        let value = value.normalized();
        let offset = BIAS - (last >> 1);
        if value.is_zero() {
            return sign;
        }
        if value.exponent > offset {
            let rounded = self.round(value.sign, value.exponent, u128::from(value.mantissa) << 64);
            let exponent = rounded.exponent - offset;
            if exponent < last {
                return pack(exponent, rounded.mantissa);
            }
            self.events |= event::OVERFLOW | event::INEXACT;
            let stays = match self.rounding.direction {
                Direction::Nearest => false,
                Direction::Zero => true,
                Direction::Down => !value.sign,
                Direction::Up => value.sign,
            };
            return if stays {
                pack(last - 1, u64::MAX)
            } else {
                pack(last, 0)
            };
        }
        // The smallest numbers lose bits at the front.
        self.events |= event::UNDERFLOW;
        let shift = (offset + 1 - value.exponent) as u32;
        let bits = shift_sticky(u128::from(value.mantissa) << 64, shift);
        let dropped = 128 - self.rounding.bits;
        let rest = bits & ((1 << dropped) - 1);
        let mut kept = bits >> dropped;
        if rest != 0 {
            self.events |= event::INEXACT;
        }
        if self.rounds_up(value.sign, kept & 1 != 0, rest, 1 << (dropped - 1)) {
            kept += 1;
        }
        // If this fills up, the carry becomes the right exponent.
        sign | (kept as u64) << (fraction_bits + 1 - self.rounding.bits)
    }

    /// Returns the rest of a division and the last seven bits of the quotient
    /// (REQ-MAC-017).
    ///
    /// The quotient is either cut off or rounded to the nearest whole number.
    pub fn remainder(&mut self, a: Float, b: Float, is_nearest: bool) -> (Float, u32) {
        if let Some(nan) = self.either_nan(a, b) {
            return (nan, 0);
        }
        if a.is_infinite() || b.is_zero() {
            return (self.invalid(), 0);
        }
        if a.is_zero() || b.is_infinite() {
            return (self.adjust(a), 0);
        }
        let (a, b) = (a.normalized(), b.normalized());
        let mut quotient = 0u32;
        let divisor = u128::from(b.mantissa);
        let mut rest = u128::from(a.mantissa);
        let mut exponent = a.exponent;
        if exponent >= b.exponent {
            loop {
                quotient <<= 1;
                if rest >= divisor {
                    rest -= divisor;
                    quotient |= 1;
                }
                if exponent == b.exponent {
                    break;
                }
                rest <<= 1;
                exponent -= 1;
            }
        }
        let mut sign = a.sign;
        // Now the rest has the exponent of the divisor or a smaller one.
        if is_nearest && exponent >= b.exponent - 1 {
            let (double, whole) = if exponent == b.exponent {
                (rest * 2, divisor)
            } else {
                (rest, divisor)
            };
            if double > whole || double == whole && quotient & 1 != 0 {
                rest = whole * 2 - double;
                exponent = b.exponent - 1;
                sign = !sign;
                quotient = quotient.wrapping_add(1);
            }
        }
        // The rest needs up to 65 bits and is always exact.
        let result = self.round(sign, exponent + 1, rest << 63);
        (
            if rest == 0 {
                Float::ZERO.with_sign(a.sign)
            } else {
                result
            },
            quotient & 0x7F,
        )
    }

    /// Multiplies by a power of two (REQ-MAC-017).
    pub fn scale(&mut self, value: Float, by: Float) -> Float {
        if let Some(nan) = self.either_nan(value, by) {
            return nan;
        }
        if by.is_infinite() {
            return self.invalid();
        }
        if value.exponent == LAST || value.is_zero() {
            return value;
        }
        let places = if by.exponent > BIAS + 16 {
            0x1_0000
        } else if by.exponent < BIAS {
            0
        } else {
            (by.mantissa >> (BIAS + 63 - by.exponent)) as i32
        };
        let places = if by.sign { -places } else { places };
        self.round(
            value.sign,
            value.exponent + places,
            u128::from(value.mantissa) << 64,
        )
    }

    /// Returns the exponent as a number (REQ-MAC-017).
    pub fn exponent_of(&mut self, value: Float) -> Float {
        match value {
            _ if value.is_nan() => self.pass(value),
            _ if value.is_infinite() => self.invalid(),
            _ if value.is_zero() => value,
            _ => Float::from_integer(value.normalized().exponent - BIAS),
        }
    }

    /// Returns the number with an exponent of zero (REQ-MAC-017).
    pub fn mantissa_of(&mut self, value: Float) -> Float {
        match value {
            _ if value.is_nan() => self.pass(value),
            _ if value.is_infinite() => self.invalid(),
            _ if value.is_zero() => value,
            _ => self.adjust(Float {
                exponent: BIAS,
                ..value.normalized()
            }),
        }
    }

    /// Uses a function of Rust, which has 53 bits of precision
    /// (REQ-MAC-017).
    pub fn apply(&mut self, value: Float, function: impl FnOnce(f64) -> f64) -> Float {
        if value.is_nan() {
            return self.pass(value);
        }
        let result = Float::from_f64(function(value.to_f64()));
        if result.is_nan() {
            return self.invalid();
        }
        if result.is_infinite() && !value.is_infinite() {
            self.events |= if value.is_zero() {
                event::ZERO_DIVIDE
            } else {
                event::OVERFLOW
            };
            return result;
        }
        self.events |= event::INEXACT;
        self.adjust(result)
    }
}

/// Returns a constant from the memory of the coprocessor (REQ-MAC-017).
pub(super) fn constant(number: u16) -> Float {
    let (exponent, mantissa) = match number & 0x7F {
        // Pi, log10(2), e, log2(e) and log10(e)
        0x00 => (0x4000, 0xC90F_DAA2_2168_C235),
        0x0B => (0x3FFD, 0x9A20_9A84_FBCF_F798),
        0x0C => (0x4000, 0xADF8_5458_A2BB_4A9A),
        0x0D => (0x3FFF, 0xB8AA_3B29_5C17_F0BC),
        0x0E => (0x3FFD, 0xDE5B_D8A9_3728_7195),
        // ln(2) and ln(10)
        0x30 => (0x3FFE, 0xB172_17F7_D1CF_79AC),
        0x31 => (0x4000, 0x935D_8DDD_AAA8_AC17),
        // Powers of ten, from 1 to 10^4096
        0x32 => (0x3FFF, 0x8000_0000_0000_0000),
        0x33 => (0x4002, 0xA000_0000_0000_0000),
        0x34 => (0x4005, 0xC800_0000_0000_0000),
        0x35 => (0x400C, 0x9C40_0000_0000_0000),
        0x36 => (0x4019, 0xBEBC_2000_0000_0000),
        0x37 => (0x4034, 0x8E1B_C9BF_0400_0000),
        0x38 => (0x4069, 0x9DC5_ADA8_2B70_B59E),
        0x39 => (0x40D3, 0xC278_1F49_FFCF_A6D5),
        0x3A => (0x41A8, 0x93BA_47C9_80E9_8CE0),
        0x3B => (0x4351, 0xAA7E_EBFB_9DF9_DE8E),
        0x3C => (0x46A3, 0xE319_A0AE_A60E_91C7),
        0x3D => (0x4D48, 0xC976_7586_8175_0C17),
        0x3E => (0x5A92, 0x9E8B_3B5D_C53D_5DE5),
        0x3F => (0x7525, 0xC460_5202_8A20_979B),
        _ => (0, 0),
    };
    Float::new(false, exponent, mantissa)
}
