//! The instructions of the 68882, the coprocessor for real numbers
//! (REQ-MAC-017).

use std::cmp::Ordering;

use super::alu::Size;
use super::float::{Calculator, Direction, Float, Rounding, constant, event};
use super::operand::{Operand, allow};
use super::{Bus, Cpu, Exception, Model, vector};

/// The answer to an instruction that does not exist.
const UNKNOWN: Exception = Exception::Refused(vector::LINE_F);

/// Bits of the status register for the last result.
mod result {
    pub const NAN: u32 = 1 << 24;
    pub const INFINITE: u32 = 1 << 25;
    pub const ZERO: u32 = 1 << 26;
    pub const NEGATIVE: u32 = 1 << 27;
    pub const ALL: u32 = 0x0F00_0000;
}

/// Splits an operation of the 68040 whose result always has 24 or 53 bits into
/// the usual operation and these bits (REQ-MAC-021).
fn with_precision(operation: u16) -> (u16, Option<u32>) {
    if operation < 0x40 {
        return (operation, None);
    }
    let usual = match operation & !0x44 {
        0x01 => 0x04,
        usual => usual,
    };
    let bits = if operation & 0x04 != 0 { 53 } else { 24 };
    (usual, Some(bits))
}

/// The event that a comparison with something that is no number causes.
const UNORDERED: u32 = 0x8000;

/// The registers of the coprocessor (REQ-MAC-017).
#[derive(Debug, Clone)]
pub(super) struct Coprocessor {
    numbers: [Float; 8],
    control: u32,
    status: u32,
    /// The address of the last instruction, for handlers of exceptions.
    instruction: u32,
    /// Whether it was used since the last reset. Until then, there is nothing to
    /// save.
    is_used: bool,
}

impl Default for Coprocessor {
    /// Creates the registers as they are after a reset (REQ-MAC-017).
    fn default() -> Self {
        Self {
            numbers: [Float::NAN; 8],
            control: 0,
            status: 0,
            instruction: 0,
            is_used: false,
        }
    }
}

impl Coprocessor {
    /// Returns a calculator that follows the control register
    /// (REQ-MAC-017).
    fn calculator(&self) -> Calculator {
        let bits = match self.control >> 6 & 3 {
            1 => 24,
            2 => 53,
            _ => 64,
        };
        let direction = match self.control >> 4 & 3 {
            0 => Direction::Nearest,
            1 => Direction::Zero,
            2 => Direction::Down,
            _ => Direction::Up,
        };
        Calculator {
            rounding: Rounding { bits, direction },
            events: 0,
        }
    }

    /// Describes a result in the status register (REQ-MAC-017).
    fn show(&mut self, value: Float) {
        self.status &= !result::ALL;
        for (is_so, bit) in [
            (value.is_nan(), result::NAN),
            (value.is_infinite(), result::INFINITE),
            (value.is_zero(), result::ZERO),
            (value.sign, result::NEGATIVE),
        ] {
            if is_so {
                self.status |= bit;
            }
        }
    }

    /// Notes what happened in an instruction, and returns the vector if the
    /// program wants to be interrupted by it (REQ-MAC-017).
    fn note(&mut self, events: u32) -> Option<u32> {
        self.status = self.status & !0xFF00 | events;
        // The program can also look at what has happened since it last cleared
        // this.
        for (causes, bit) in [
            (UNORDERED | event::SIGNALLING | event::OPERAND, 0x80),
            (event::OVERFLOW, 0x40),
            (event::ZERO_DIVIDE, 0x10),
            (event::OVERFLOW | event::INEXACT | 0x0100, 0x08),
        ] {
            if events & causes != 0 {
                self.status |= bit;
            }
        }
        if events & event::UNDERFLOW != 0 && events & event::INEXACT != 0 {
            self.status |= 0x20;
        }
        let wanted = events & self.control & 0xFF00;
        [
            (UNORDERED, 48),
            (event::SIGNALLING, 54),
            (event::OPERAND, 52),
            (event::OVERFLOW, 53),
            (event::UNDERFLOW, 51),
            (event::ZERO_DIVIDE, 50),
            (event::INEXACT | 0x0100, 49),
        ]
        .into_iter()
        .find(|(bits, _)| wanted & bits != 0)
        .map(|(_, vector)| vector)
    }

    /// Returns the last result to where conditions look (REQ-MAC-017).
    fn is_met(&self, condition: u16) -> bool {
        let is_nan = self.status & result::NAN != 0;
        let is_zero = self.status & result::ZERO != 0;
        let is_negative = self.status & result::NEGATIVE != 0;
        // The second half of the first sixteen conditions is the opposite of
        // the first half, from the end to the start.
        let is_opposite = condition & 8 != 0;
        let number = if is_opposite { !condition } else { condition } & 7;
        let is_met = match number {
            0 => false,
            1 => is_zero,
            2 => !(is_nan || is_zero || is_negative),
            3 => is_zero || !(is_nan || is_negative),
            4 => is_negative && !(is_nan || is_zero),
            5 => is_zero || is_negative && !is_nan,
            6 => !(is_nan || is_zero),
            _ => !is_nan,
        };
        is_met != is_opposite
    }

    /// Carries out an operation with a value and a register (REQ-MAC-017).
    ///
    /// Returns nothing if the operation does not exist.
    fn calculate(&mut self, operation: u16, value: Float, register: usize) -> Option<u32> {
        let old = self.numbers[register];
        let (operation, bits) = with_precision(operation);
        let mut own = self.calculator();
        own.rounding.bits = bits.unwrap_or(own.rounding.bits);
        let calculator = &mut own;
        // The two operations for short numbers ignore the lower bits.
        let cut = |value: Float| {
            if value.is_nan() {
                return value;
            }
            Float {
                mantissa: value.mantissa & u64::MAX << 40,
                ..value
            }
        };
        let log = |function: fn(f64) -> f64| {
            move |value: f64| {
                if value == 0.0 {
                    f64::NEG_INFINITY
                } else {
                    function(value)
                }
            }
        };
        let new = match operation {
            0x00 => calculator.adjust(value),
            0x01 => calculator.integer(value),
            0x02 => calculator.apply(value, f64::sinh),
            0x03 => {
                calculator.rounding.direction = Direction::Zero;
                calculator.integer(value)
            }
            0x04 => calculator.square_root(value),
            0x06 => calculator.apply(value, f64::ln_1p),
            0x08 => calculator.apply(value, f64::exp_m1),
            0x09 => calculator.apply(value, f64::tanh),
            0x0A => calculator.apply(value, f64::atan),
            0x0C => calculator.apply(value, f64::asin),
            0x0D => calculator.apply(value, f64::atanh),
            0x0E => calculator.apply(value, f64::sin),
            0x0F => calculator.apply(value, f64::tan),
            0x10 => calculator.apply(value, f64::exp),
            0x11 => calculator.apply(value, f64::exp2),
            0x12 => calculator.apply(value, |value| 10f64.powf(value)),
            0x14 => calculator.apply(value, log(f64::ln)),
            0x15 => calculator.apply(value, log(f64::log10)),
            0x16 => calculator.apply(value, log(f64::log2)),
            0x18 => calculator.adjust(value.with_sign(false)),
            0x19 => calculator.apply(value, f64::cosh),
            0x1A => calculator.adjust(value.with_sign(!value.sign)),
            0x1C => calculator.apply(value, f64::acos),
            0x1D => calculator.apply(value, f64::cos),
            0x1E => calculator.exponent_of(value),
            0x1F => calculator.mantissa_of(value),
            0x20 => calculator.divide(old, value),
            0x21 | 0x25 => {
                let (rest, quotient) = calculator.remainder(old, value, operation == 0x25);
                let is_negative = old.sign != value.sign && !rest.is_nan();
                let sign = u32::from(is_negative) << 23;
                self.status = self.status & !0x00FF_0000 | sign | quotient << 16;
                rest
            }
            0x22 => calculator.add(old, value),
            0x23 => calculator.multiply(old, value),
            // These two only have 24 bits, but the full range.
            0x24 => {
                calculator.rounding.bits = 24;
                calculator.divide(cut(old), cut(value))
            }
            0x26 => calculator.scale(old, value),
            0x27 => {
                calculator.rounding.bits = 24;
                calculator.multiply(cut(old), cut(value))
            }
            0x28 if value.is_nan() => calculator.add(old, value),
            0x28 => calculator.add(old, value.with_sign(!value.sign)),
            0x30..=0x37 => {
                self.numbers[usize::from(operation & 7)] = calculator.apply(value, f64::cos);
                calculator.apply(value, f64::sin)
            }
            0x38 => {
                self.compare(old, value);
                return Some(0);
            }
            0x3A => {
                self.show(value);
                return Some(0);
            }
            _ => return None,
        };
        self.numbers[register] = new;
        self.show(new);
        Some(own.events)
    }

    /// Compares two numbers. Equal ones keep their sign for the status
    /// (REQ-MAC-017).
    fn compare(&mut self, a: Float, b: Float) {
        self.status &= !result::ALL;
        self.status |= match a.compare(b) {
            None => result::NAN,
            Some(Ordering::Equal) if a.sign => result::ZERO | result::NEGATIVE,
            Some(Ordering::Equal) => result::ZERO,
            Some(Ordering::Less) => result::NEGATIVE,
            Some(Ordering::Greater) => 0,
        };
    }
}

/// Changes a number to decimal digits (REQ-MAC-017).
///
/// A positive `digits` counts all of them, and any other counts those behind the
/// point. Like the more complex functions, this has the precision of 53 bits.
fn to_decimal(value: Float, digits: i32) -> [u32; 3] {
    let sign = u32::from(value.sign) << 31;
    if value.exponent == 0x7FFF {
        let [_, high, low] = value.to_words();
        return [sign | 0x7FFF_0000, high, low];
    }
    let amount = value.to_f64().abs();
    if amount == 0.0 {
        return [sign, 0, 0];
    }
    let count = if digits > 0 {
        digits.min(17)
    } else {
        (amount.log10().floor() as i32 + 1 - digits).clamp(1, 17)
    };
    let text = format!("{amount:.*e}", count as usize - 1);
    let (number, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let mut packed = 0u128;
    for digit in number.bytes().filter(u8::is_ascii_digit) {
        packed = packed << 4 | u128::from(digit - b'0');
    }
    packed <<= 4 * (17 - count);
    let power = exponent.unsigned_abs();
    let places = [1000, 100, 10, 1]
        .into_iter()
        .fold(0, |places, weight| places << 4 | (power / weight % 10));
    let first = sign
        | u32::from(exponent < 0) << 30
        | (places & 0xFFF) << 16
        | (places >> 12) << 12
        | (packed >> 64) as u32;
    [first, (packed >> 32) as u32, packed as u32]
}

/// Reads a number written with decimal digits (REQ-MAC-017).
fn from_decimal(words: [u32; 3]) -> Float {
    let sign = words[0] >> 31 != 0;
    if words[0] >> 16 & 0x7FFF == 0x7FFF {
        return Float::from_words(words);
    }
    let packed =
        u128::from(words[0] & 0xF) << 64 | u128::from(words[1]) << 32 | u128::from(words[2]);
    let digits: String = (0..17)
        .rev()
        .map(|place| char::from(b'0' + (packed >> (place * 4) & 0xF).min(9) as u8))
        .collect();
    let exponent =
        (words[0] >> 24 & 0xF) * 100 + (words[0] >> 20 & 0xF) * 10 + (words[0] >> 16 & 0xF);
    let exponent_sign = if words[0] >> 30 & 1 != 0 { "-" } else { "" };
    let text = format!(
        "{}.{}e{exponent_sign}{exponent}",
        &digits[..1],
        &digits[1..]
    );
    Float::from_f64(text.parse().unwrap_or(0.0)).with_sign(sign)
}

impl Cpu {
    /// Group F: the coprocessors (REQ-MAC-016, REQ-MAC-017).
    pub(super) fn group_coprocessor(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        match self.opcode >> 9 & 7 {
            _ if !self.is_extended() => return Err(UNKNOWN),
            1 => {}
            2 if self.model == Model::M68040 => {
                if self.opcode & 0x0100 != 0 {
                    return self.group_paging_040(bus);
                }
                // The instructions for the caches, which have no effect.
                return self.need_supervisor();
            }
            3 if self.model == Model::M68040 => return self.move_line(bus),
            0 if self.model == Model::M68030 => return self.group_paging(bus),
            _ => return Err(UNKNOWN),
        }
        let start = self.pc.wrapping_sub(2);
        match self.opcode >> 6 & 7 {
            0 => self.float_general(bus, start),
            1 => self.float_conditional(bus),
            action @ (2 | 3) => {
                let base = self.pc;
                let displacement = if action == 2 {
                    Size::Word.extend(u32::from(self.fetch(bus)?))
                } else {
                    self.fetch_long(bus)?
                };
                if self.float_condition(self.opcode)? {
                    self.jump(base.wrapping_add(displacement))?;
                }
                Ok(())
            }
            4 => self.float_save(bus),
            5 => self.float_restore(bus),
            _ => Err(UNKNOWN),
        }
    }

    /// Looks at a condition, and complains about a comparison with something
    /// that is no number if the condition cares (REQ-MAC-017).
    fn float_condition(&mut self, condition: u16) -> Result<bool, Exception> {
        if condition & 0x20 != 0 {
            return Err(UNKNOWN);
        }
        let is_nan = self.float.status & result::NAN != 0;
        if condition & 0x10 != 0 && is_nan {
            let old = self.float.status & 0xFF00;
            if let Some(vector) = self.float.note(old | UNORDERED) {
                return Err(Exception::Refused(vector));
            }
        }
        Ok(self.float.is_met(condition))
    }

    /// FScc, FDBcc and FTRAPcc (REQ-MAC-017).
    fn float_conditional(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let condition = self.fetch(bus)?;
        let field = self.field();
        match (field >> 3, field & 7) {
            (1, register) => {
                let base = self.pc;
                let displacement = Size::Word.extend(u32::from(self.fetch(bus)?));
                if self.float_condition(condition)? {
                    return Ok(());
                }
                let register = usize::from(register);
                let count = (self.d[register] as u16).wrapping_sub(1);
                self.store(bus, Operand::Data(register), Size::Word, u32::from(count))?;
                if count != u16::MAX {
                    self.jump(base.wrapping_add(displacement))?;
                }
                Ok(())
            }
            (7, size @ 2..=4) => {
                // The handler may look at a word or a long word behind the
                // instruction.
                match size {
                    2 => {
                        self.fetch(bus)?;
                    }
                    3 => {
                        self.fetch_long(bus)?;
                    }
                    _ => {}
                }
                if self.float_condition(condition)? {
                    return Err(Exception::Raised(vector::OVERFLOW));
                }
                Ok(())
            }
            _ => {
                let operand = self.operand(bus, field, Size::Byte, allow::DATA_ALTERABLE)?;
                let is_met = self.float_condition(condition)?;
                self.store(bus, operand, Size::Byte, if is_met { 0xFF } else { 0 })
            }
        }
    }

    /// Carries out an operation if this processor has it (REQ-MAC-017,
    /// REQ-MAC-021).
    ///
    /// The real 68040 leaves sines and other functions to the system. Here it
    /// calculates them itself.
    fn float_calculate(&mut self, command: u16, value: Float, register: usize) -> Option<u32> {
        let operation = command & 0x7F;
        let is_known = match operation {
            0x00..=0x3F => true,
            0x40 | 0x41 | 0x44 | 0x45 | 0x58 | 0x5A | 0x5C | 0x5E => self.model == Model::M68040,
            0x60 | 0x62..=0x64 | 0x66..=0x68 | 0x6C => self.model == Model::M68040,
            _ => false,
        };
        is_known.then(|| self.float.calculate(operation, value, register))?
    }

    /// The instructions that calculate or move numbers (REQ-MAC-017).
    fn float_general(&mut self, bus: &mut impl Bus, start: u32) -> Result<(), Exception> {
        let command = self.fetch(bus)?;
        let register = usize::from(command >> 7 & 7);
        self.float.is_used = true;
        self.idle(40);
        let events = match command >> 13 {
            0 => {
                let value = self.float.numbers[usize::from(command >> 10 & 7)];
                self.float_calculate(command, value, register)
            }
            2 if command >> 10 & 7 == 7 => {
                let mut calculator = self.float.calculator();
                let value = calculator.adjust(constant(command));
                self.float.numbers[register] = value;
                self.float.show(value);
                Some(calculator.events)
            }
            2 => {
                let value = self.load_float(bus, command >> 10 & 7)?;
                self.float_calculate(command, value, register)
            }
            3 => Some(self.store_float(bus, command)?),
            4 | 5 => return self.move_float_control(bus, command),
            6 | 7 => return self.move_floats(bus, command),
            _ => None,
        };
        let events = events.ok_or(UNKNOWN)?;
        self.float.instruction = start;
        match self.float.note(events) {
            Some(vector) => Err(Exception::Raised(vector)),
            None => Ok(()),
        }
    }

    /// Works out where a number with several long words is, and moves the
    /// address register if the mode asks for it (REQ-MAC-017).
    fn float_address(&mut self, bus: &mut impl Bus, bytes: u32) -> Result<u32, Exception> {
        let field = self.field();
        let register = self.low_register();
        match field >> 3 {
            0 | 1 => Err(UNKNOWN),
            3 => {
                let address = self.a[register];
                self.a[register] = address.wrapping_add(bytes);
                Ok(address)
            }
            4 => {
                self.a[register] = self.a[register].wrapping_sub(bytes);
                Ok(self.a[register])
            }
            7 if register == 4 => {
                let address = self.pc;
                self.pc = address.wrapping_add(bytes);
                Ok(address)
            }
            7 if register > 4 => Err(UNKNOWN),
            _ => self.address(bus, field),
        }
    }

    /// Reads some long words (REQ-MAC-017).
    fn read_longs<const N: usize>(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
    ) -> Result<[u32; N], Exception> {
        let mut words = [0; N];
        for (word, place) in words.iter_mut().zip((0..).step_by(4)) {
            *word = self.read(bus, address.wrapping_add(place), Size::Long)?;
        }
        Ok(words)
    }

    /// Writes some long words (REQ-MAC-017).
    fn write_longs(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        words: &[u32],
    ) -> Result<(), Exception> {
        for (word, place) in words.iter().zip((0..).step_by(4)) {
            self.write(bus, address.wrapping_add(place), Size::Long, *word)?;
        }
        Ok(())
    }

    /// Reads an operand in one of the seven formats (REQ-MAC-017).
    fn load_float(&mut self, bus: &mut impl Bus, format: u16) -> Result<Float, Exception> {
        let size = match format {
            0 | 1 => Size::Long,
            4 => Size::Word,
            6 => Size::Byte,
            5 => {
                let address = self.float_address(bus, 8)?;
                let [high, low] = self.read_longs(bus, address)?;
                return Ok(Float::from_double(u64::from(high) << 32 | u64::from(low)));
            }
            _ => {
                let address = self.float_address(bus, 12)?;
                let words = self.read_longs(bus, address)?;
                return Ok(if format == 3 {
                    from_decimal(words)
                } else {
                    Float::from_words(words)
                });
            }
        };
        let operand = self.operand(bus, self.field(), size, allow::DATA)?;
        let value = self.load(bus, operand, size)?;
        Ok(if format == 1 {
            Float::from_single(value)
        } else {
            Float::from_integer(size.extend(value) as i32)
        })
    }

    /// FMOVE from a register to memory (REQ-MAC-017).
    ///
    /// Returns what happened while the number was converted.
    fn store_float(&mut self, bus: &mut impl Bus, command: u16) -> Result<u32, Exception> {
        let value = self.float.numbers[usize::from(command >> 7 & 7)];
        let mut calculator = self.float.calculator();
        let (size, bits) = match command >> 10 & 7 {
            0 => (Size::Long, calculator.make_integer(value, 32)),
            1 => (Size::Long, calculator.make_single(value)),
            4 => (Size::Word, calculator.make_integer(value, 16)),
            6 => (Size::Byte, calculator.make_integer(value, 8)),
            2 => {
                let address = self.float_address(bus, 12)?;
                self.write_longs(bus, address, &value.to_words())?;
                return Ok(0);
            }
            5 => {
                let bits = calculator.make_double(value);
                let address = self.float_address(bus, 8)?;
                self.write_longs(bus, address, &[(bits >> 32) as u32, bits as u32])?;
                return Ok(calculator.events);
            }
            format => {
                // The number of digits is in the instruction or in a register.
                let digits = if format == 7 {
                    self.d[usize::from(command >> 4 & 7)] as u16
                } else {
                    command
                };
                let digits = i32::from((digits as i8) << 1 >> 1);
                let address = self.float_address(bus, 12)?;
                self.write_longs(bus, address, &to_decimal(value, digits))?;
                return Ok(event::INEXACT);
            }
        };
        let operand = self.operand(bus, self.field(), size, allow::DATA_ALTERABLE)?;
        self.store(bus, operand, size, bits)?;
        Ok(calculator.events)
    }

    /// Moves the registers for control, status and the last instruction
    /// (REQ-MAC-017).
    fn move_float_control(&mut self, bus: &mut impl Bus, command: u16) -> Result<(), Exception> {
        let is_store = command & 0x2000 != 0;
        let list: Vec<usize> = (0..3)
            .filter(|index| command >> (12 - index) & 1 != 0)
            .collect();
        let field = self.field();
        let operand = match field >> 3 {
            0 => Some(Operand::Data(self.low_register())),
            1 => Some(Operand::Address(self.low_register())),
            _ => None,
        };
        let address = if operand.is_none() {
            self.float_address(bus, list.len() as u32 * 4)?
        } else {
            0
        };
        for (index, register) in list.into_iter().enumerate() {
            let place = operand.unwrap_or(Operand::Memory(address.wrapping_add(index as u32 * 4)));
            let own = [
                &mut self.float.control,
                &mut self.float.status,
                &mut self.float.instruction,
            ];
            if is_store {
                let value = *own[register];
                self.store(bus, place, Size::Long, value)?;
            } else {
                let value = self.load(bus, place, Size::Long)?;
                match register {
                    0 => self.float.control = value & 0xFFF0,
                    1 => self.float.status = value & 0x0FFF_FFF8,
                    _ => self.float.instruction = value,
                }
            }
        }
        Ok(())
    }

    /// FMOVEM: moves several numbers without changing them (REQ-MAC-017).
    fn move_floats(&mut self, bus: &mut impl Bus, command: u16) -> Result<(), Exception> {
        let is_store = command & 0x2000 != 0;
        let list = if command & 0x0800 != 0 {
            self.d[usize::from(command >> 4 & 7)] as u8
        } else {
            command as u8
        };
        // Register 0 has the highest bit, except when the address goes down.
        let is_down = command & 0x1000 == 0;
        let has = |register: &usize| {
            let bit = if is_down { *register } else { 7 - register };
            list >> bit & 1 != 0
        };
        let registers: Vec<usize> = (0..8).filter(has).collect();
        let mut address = self.float_address(bus, registers.len() as u32 * 12)?;
        for register in registers {
            if is_store {
                let words = self.float.numbers[register].to_words();
                self.write_longs(bus, address, &words)?;
            } else {
                let words = self.read_longs(bus, address)?;
                self.float.numbers[register] = Float::from_words(words);
            }
            address = address.wrapping_add(12);
        }
        Ok(())
    }

    /// FSAVE: saves what the coprocessor is doing, which is never anything here
    /// (REQ-MAC-017).
    fn float_save(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.need_supervisor()?;
        self.check_mode(self.field(), allow::CONTROL_ALTERABLE | allow::DECREMENT)?;
        if !self.float.is_used {
            let address = self.float_address(bus, 4)?;
            return self.write(bus, address, Size::Long, 0);
        }
        if self.model == Model::M68040 {
            let address = self.float_address(bus, 4)?;
            return self.write(bus, address, Size::Long, 0x4100_0000);
        }
        // The frame of an idle 68882, whose unit for the bus waits as well.
        let mut words = [0; 15];
        words[0] = 0x1F38_0000;
        words[14] = 0x7000_0000;
        let address = self.float_address(bus, 60)?;
        self.write_longs(bus, address, &words)
    }

    /// FRESTORE. An empty frame resets the coprocessor (REQ-MAC-017).
    fn float_restore(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.need_supervisor()?;
        self.check_mode(self.field(), allow::CONTROL | allow::INCREMENT)?;
        let address = self.float_address(bus, 4)?;
        let frame = self.read(bus, address, Size::Long)?;
        if frame >> 24 == 0 {
            self.float = Coprocessor::default();
            return Ok(());
        }
        self.float.is_used = true;
        if self.field() >> 3 == 3 {
            let register = self.low_register();
            self.a[register] = self.a[register].wrapping_add(frame >> 16 & 0xFF);
        }
        Ok(())
    }

    /// Sets the registers of the coprocessor (REQ-MAINT-002).
    #[doc(hidden)]
    pub fn set_float_state(&mut self, numbers: [[u32; 3]; 8], control: u32, status: u32) {
        self.float.numbers = numbers.map(Float::from_words);
        (self.float.control, self.float.status) = (control, status);
    }

    /// Returns the registers of the coprocessor and its status
    /// (REQ-MAINT-002).
    #[doc(hidden)]
    pub fn float_state(&self) -> ([[u32; 3]; 8], u32) {
        (self.float.numbers.map(Float::to_words), self.float.status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the quotients of FMOD and FREM, which the reference gets wrong if
    /// they are large (REQ-MAC-017).
    #[test]
    fn quotients_are_kept() {
        let mut float = Coprocessor::default();
        for (operation, a, b, rest, quotient) in [
            (0x21, 17, 5, 2, 3),
            (0x25, 18, 5, -2, 4),
            (0x25, 25, 10, 5, 2),
            (0x25, 35, 10, -5, 4),
            (0x21, -17, 5, -2, 0x83),
            (0x21, 1003, 2, 1, 501 & 0x7F),
            (0x25, 3, 5, -2, 1),
            (0x25, 1, 5, 1, 0),
        ] {
            float.numbers[0] = Float::from_integer(a);
            float.calculate(operation, Float::from_integer(b), 0);
            assert_eq!(float.numbers[0], Float::from_integer(rest), "{a} {b}");
            assert_eq!(float.status >> 16 & 0xFF, quotient, "{a} {b}");
        }
    }

    /// Checks the operations of the 68040 with their own precision
    /// (REQ-MAC-021).
    #[test]
    fn precision_can_be_fixed() {
        let mut float = Coprocessor::default();
        let three = Float::from_integer(3);
        for (operation, usual, control) in [
            (0x60, 0x20, 0x40),
            (0x64, 0x20, 0x80),
            (0x41, 0x04, 0x40),
            (0x45, 0x04, 0x80),
            (0x5E, 0x1A, 0x80),
            (0x6C, 0x28, 0x80),
        ] {
            let mut run = |operation, control| {
                float.control = control;
                float.numbers[0] = Float::from_integer(1);
                float.calculate(operation, three, 0);
                float.numbers[0]
            };
            assert_eq!(run(operation, 0), run(usual, control), "{operation:X}");
        }
    }

    /// Checks decimal numbers in both directions (REQ-MAC-017).
    #[test]
    fn decimals_are_converted() {
        let value = Float::from_f64(-1234.5);
        let words = to_decimal(value, 6);
        assert_eq!(words, [0x8003_0001, 0x2345_0000, 0]);
        assert_eq!(from_decimal(words), value);
        let words = to_decimal(Float::from_f64(0.0625), -4);
        assert_eq!(words, [0x4002_0006, 0x2500_0000, 0]);
        assert_eq!(from_decimal(words), Float::from_f64(0.0625));
    }

    /// Checks that an unwanted event interrupts a program that asked for it
    /// (REQ-MAC-017).
    #[test]
    fn events_can_interrupt() {
        let mut float = Coprocessor::default();
        float.numbers[0] = Float::from_integer(1);
        let events = float.calculate(0x20, Float::ZERO, 0).unwrap();
        assert!(float.numbers[0].is_infinite());
        assert_eq!(float.note(events), None);
        assert_eq!(float.status & 0xFF, 0x10);
        float.control = event::ZERO_DIVIDE;
        assert_eq!(float.note(events), Some(50));
    }
}
