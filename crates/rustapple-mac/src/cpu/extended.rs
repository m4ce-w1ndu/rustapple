//! What the 68030 adds to the instructions of the 68000 (REQ-MAC-015).

use super::alu::Size;
use super::operand::{Operand, allow};
use super::{Bus, Cpu, Exception, Model, flag, vector};

/// The answer to an instruction that does not exist.
const ILLEGAL: Result<(), Exception> = Err(Exception::Refused(vector::ILLEGAL));

/// A row of bits that an instruction works on (REQ-MAC-015).
#[derive(Debug, Clone, Copy)]
enum BitField {
    /// In a data register, from a bit counted from the top. It can wrap around.
    Register(usize, u32),
    /// In memory, from a byte and a bit in it counted from the top.
    Memory(u32, u32),
}

impl Cpu {
    /// Adds an index and displacements as the extension word asks for
    /// (REQ-MAC-015).
    ///
    /// The long form can leave out every part and read an address from memory on
    /// the way.
    pub(super) fn indexed_extended(
        &mut self,
        bus: &mut impl Bus,
        base: u32,
        extension: u16,
        index: u32,
    ) -> Result<u32, Exception> {
        let index = index << (extension >> 9 & 3);
        if extension & 0x0100 == 0 {
            let displacement = Size::Byte.extend(u32::from(extension));
            return Ok(base.wrapping_add(index).wrapping_add(displacement));
        }
        let base = if extension & 0x0080 != 0 { 0 } else { base };
        let index = if extension & 0x0040 != 0 { 0 } else { index };
        let base = base.wrapping_add(self.optional_displacement(bus, extension >> 4)?);
        if extension & 3 == 0 {
            return Ok(base.wrapping_add(index));
        }
        let adds_index_last = extension & 4 != 0;
        let place = if adds_index_last {
            base
        } else {
            base.wrapping_add(index)
        };
        let address = self.read(bus, place, Size::Long)?;
        let address = if adds_index_last {
            address.wrapping_add(index)
        } else {
            address
        };
        let outer = self.optional_displacement(bus, extension)?;
        Ok(address.wrapping_add(outer))
    }

    /// Reads a displacement whose size two bits give: 2 for a word and 3 for a
    /// long word (REQ-MAC-015).
    fn optional_displacement(&mut self, bus: &mut impl Bus, bits: u16) -> Result<u32, Exception> {
        match bits & 3 {
            2 => Ok(Size::Word.extend(u32::from(self.fetch(bus)?))),
            3 => self.fetch_long(bus),
            _ => Ok(0),
        }
    }

    /// Returns a register by the four bits of an extension word (REQ-MAC-015).
    fn extension_register(&self, extension: u16) -> u32 {
        self.any_register(usize::from(extension >> 12))
    }

    /// Changes a register by its number in a list (REQ-MAC-015).
    fn set_any_register(&mut self, number: usize, value: u32) {
        if number < 8 {
            self.d[number] = value;
        } else {
            self.a[number - 8] = value;
        }
    }

    /// CHK2 and CMP2: compare a register with a pair of bounds in memory
    /// (REQ-MAC-015).
    pub(super) fn compare_bounds(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let size = Size::from_bits(self.opcode >> 9).ok_or(Exception::Refused(vector::ILLEGAL))?;
        self.check_mode(self.field(), allow::CONTROL)?;
        let extension = self.fetch(bus)?;
        let address = self.address(bus, self.field())?;
        let lower = self.read(bus, address, size)?;
        let upper = self.read(bus, address.wrapping_add(size.bytes()), size)?;
        let value = self.extension_register(extension);
        // The whole of an address register counts.
        let (value, lower, upper, mask) = if extension & 0x8000 != 0 {
            (value, size.extend(lower), size.extend(upper), u32::MAX)
        } else {
            (value & size.mask(), lower, upper, size.mask())
        };
        // This way of counting works for signed and for unsigned bounds.
        let is_outside = value.wrapping_sub(lower) & mask > upper.wrapping_sub(lower) & mask;
        self.put(flag::Z, value == lower || value == upper);
        self.put(flag::C, is_outside);
        if is_outside && extension & 0x0800 != 0 {
            return Err(Exception::Raised(vector::CHECK));
        }
        Ok(())
    }

    /// CAS: replaces a value in memory if it is as expected (REQ-MAC-015).
    pub(super) fn compare_and_swap(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let size = Size::from_bits((self.opcode >> 9 & 3).wrapping_sub(1))
            .ok_or(Exception::Refused(vector::ILLEGAL))?;
        if self.field() == 0x3C && size != Size::Byte {
            return self.compare_and_swap_two(bus, size);
        }
        self.check_mode(self.field(), allow::MEMORY_ALTERABLE)?;
        let extension = self.fetch(bus)?;
        let operand = self.operand(bus, self.field(), size, allow::MEMORY_ALTERABLE)?;
        let old = self.load(bus, operand, size)?;
        let expected = usize::from(extension & 7);
        self.compare(old, self.d[expected], false, size);
        if self.has(flag::Z) {
            let new = self.d[usize::from(extension >> 6 & 7)];
            self.store(bus, operand, size, new)
        } else {
            self.store(bus, Operand::Data(expected), size, old)
        }
    }

    /// CAS2: replaces two values in memory if both are as expected
    /// (REQ-MAC-015).
    fn compare_and_swap_two(&mut self, bus: &mut impl Bus, size: Size) -> Result<(), Exception> {
        let extensions = [self.fetch(bus)?, self.fetch(bus)?];
        let mut old = [0; 2];
        for (value, extension) in old.iter_mut().zip(extensions) {
            *value = self.read(bus, self.extension_register(extension), size)?;
        }
        for (value, extension) in old.into_iter().zip(extensions) {
            self.compare(value, self.d[usize::from(extension & 7)], false, size);
            if !self.has(flag::Z) {
                for (value, extension) in old.into_iter().zip(extensions).rev() {
                    let expected = Operand::Data(usize::from(extension & 7));
                    self.store(bus, expected, size, value)?;
                }
                return Ok(());
            }
        }
        for extension in extensions {
            let new = self.d[usize::from(extension >> 6 & 7)];
            self.write(bus, self.extension_register(extension), size, new)?;
        }
        Ok(())
    }

    /// MOVES: reaches memory as if in another state (REQ-MAC-015).
    pub(super) fn move_space(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.need_supervisor()?;
        let size = self.size()?;
        self.check_mode(self.field(), allow::MEMORY_ALTERABLE)?;
        let extension = self.fetch(bus)?;
        let Operand::Memory(address) =
            self.operand(bus, self.field(), size, allow::MEMORY_ALTERABLE)?
        else {
            return ILLEGAL;
        };
        let register = usize::from(extension >> 12);
        if extension & 0x0800 != 0 {
            let value = self.any_register(register);
            return self.write_space(bus, address, size, value, self.dfc);
        }
        let value = self.read_space(bus, address, size, self.sfc)?;
        if register < 8 {
            self.store(bus, Operand::Data(register), size, value)
        } else {
            self.store(bus, Operand::Address(register - 8), size, value)
        }
    }

    /// MULU and MULS with 32 bits (REQ-MAC-015).
    pub(super) fn multiply_long(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.check_mode(self.field(), allow::DATA)?;
        let extension = self.fetch(bus)?;
        let operand = self.operand(bus, self.field(), Size::Long, allow::DATA)?;
        let value = self.load(bus, operand, Size::Long)?;
        let low = usize::from(extension >> 12 & 7);
        let is_signed = extension & 0x0800 != 0;
        let product = if is_signed {
            (i64::from(self.d[low] as i32) * i64::from(value as i32)) as u64
        } else {
            u64::from(self.d[low]) * u64::from(value)
        };
        self.idle(60);
        if extension & 0x0400 != 0 {
            self.d[usize::from(extension & 7)] = (product >> 32) as u32;
            self.put(flag::N, product >> 63 != 0);
            self.put(flag::Z, product == 0);
            self.put(flag::V | flag::C, false);
        } else {
            self.set_logic_flags(product as u32, Size::Long);
            let fits = if is_signed {
                product == Size::Long.extend(product as u32) as i32 as i64 as u64
            } else {
                product >> 32 == 0
            };
            self.put(flag::V, !fits);
        }
        self.d[low] = product as u32;
        Ok(())
    }

    /// DIVU and DIVS with 32 bits (REQ-MAC-015).
    pub(super) fn divide_long(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.check_mode(self.field(), allow::DATA)?;
        let extension = self.fetch(bus)?;
        let operand = self.operand(bus, self.field(), Size::Long, allow::DATA)?;
        let divisor = self.load(bus, operand, Size::Long)?;
        let quotient_register = usize::from(extension >> 12 & 7);
        let rest_register = usize::from(extension & 7);
        self.put(flag::C, false);
        if divisor == 0 {
            return Err(Exception::Raised(vector::ZERO_DIVIDE));
        }
        self.idle(100);
        let low = self.d[quotient_register];
        let high = self.d[rest_register];
        let is_wide = extension & 0x0400 != 0;
        let result = if extension & 0x0800 != 0 {
            let dividend = if is_wide {
                (u64::from(high) << 32 | u64::from(low)) as i64
            } else {
                i64::from(low as i32)
            };
            let divisor = i64::from(divisor as i32);
            dividend
                .checked_div(divisor)
                .and_then(|quotient| i32::try_from(quotient).ok())
                .map(|quotient| (quotient as u32, (dividend % divisor) as u32))
        } else {
            let dividend = if is_wide {
                u64::from(high) << 32 | u64::from(low)
            } else {
                u64::from(low)
            };
            let divisor = u64::from(divisor);
            u32::try_from(dividend / divisor)
                .ok()
                .map(|quotient| (quotient, (dividend % divisor) as u32))
        };
        let Some((quotient, rest)) = result else {
            self.put(flag::V, true);
            return Ok(());
        };
        self.d[rest_register] = rest;
        self.d[quotient_register] = quotient;
        self.set_logic_flags(quotient, Size::Long);
        Ok(())
    }

    /// The instructions for rows of up to 32 bits (REQ-MAC-015).
    pub(super) fn bit_field(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let action = self.opcode >> 8 & 7;
        let allowed = if matches!(action, 0 | 1 | 3 | 5) {
            allow::CONTROL | 1
        } else {
            allow::CONTROL_ALTERABLE | 1
        };
        self.check_mode(self.field(), allowed)?;
        let extension = self.fetch(bus)?;
        let offset = if extension & 0x0800 != 0 {
            self.d[usize::from(extension >> 6 & 7)]
        } else {
            u32::from(extension >> 6 & 0x1F)
        };
        let width = if extension & 0x0020 != 0 {
            self.d[usize::from(extension & 7)]
        } else {
            u32::from(extension)
        };
        // Zero stands for 32.
        let width = (width.wrapping_sub(1) & 0x1F) + 1;
        // In a register, the offset wraps around.
        let offset = if self.field() < 8 {
            offset & 0x1F
        } else {
            offset
        };
        let field = if self.field() < 8 {
            BitField::Register(self.low_register(), offset)
        } else {
            let address = self.address(bus, self.field())?;
            let bytes = (offset as i32 >> 3) as u32;
            BitField::Memory(address.wrapping_add(bytes), offset & 7)
        };
        let old = self.load_field(bus, field, width)?;
        let mask = u32::MAX >> (32 - width);
        let register = usize::from(extension >> 12 & 7);
        let new = match action {
            2 => !old & mask,
            4 => 0,
            6 => mask,
            7 => self.d[register] & mask,
            _ => old,
        };
        let shown = if action == 7 { new } else { old };
        self.put(flag::N, shown >> (width - 1) != 0);
        self.put(flag::Z, shown == 0);
        self.put(flag::V | flag::C, false);
        self.idle(8);
        match action {
            0 => {}
            1 => self.d[register] = old,
            3 => {
                let shift = 32 - width;
                self.d[register] = ((old << shift) as i32 >> shift) as u32;
            }
            5 => {
                let zeros = old.leading_zeros() - (32 - width);
                self.d[register] = offset.wrapping_add(zeros);
            }
            _ => self.store_field(bus, field, width, new)?,
        }
        Ok(())
    }

    /// Reads a row of bits (REQ-MAC-015).
    fn load_field(
        &mut self,
        bus: &mut impl Bus,
        field: BitField,
        width: u32,
    ) -> Result<u32, Exception> {
        match field {
            BitField::Register(register, bit) => {
                Ok(self.d[register].rotate_left(bit) >> (32 - width))
            }
            BitField::Memory(address, bit) => {
                let bytes = (bit + width).div_ceil(8);
                let mut value = 0u64;
                for index in 0..bytes {
                    let byte = self.read(bus, address.wrapping_add(index), Size::Byte)?;
                    value = value << 8 | u64::from(byte);
                }
                let value = value >> (bytes * 8 - bit - width);
                Ok(value as u32 & u32::MAX >> (32 - width))
            }
        }
    }

    /// Changes a row of bits and leaves its neighbours alone (REQ-MAC-015).
    fn store_field(
        &mut self,
        bus: &mut impl Bus,
        field: BitField,
        width: u32,
        value: u32,
    ) -> Result<(), Exception> {
        let mask = u32::MAX >> (32 - width);
        match field {
            BitField::Register(register, bit) => {
                let mask = (mask << (32 - width)).rotate_right(bit);
                let value = (value << (32 - width)).rotate_right(bit);
                self.d[register] = self.d[register] & !mask | value;
            }
            BitField::Memory(address, bit) => {
                let bytes = (bit + width).div_ceil(8);
                let shift = bytes * 8 - bit - width;
                let (mask, value) = (u64::from(mask) << shift, u64::from(value) << shift);
                for index in 0..bytes {
                    let place = address.wrapping_add(index);
                    let shift = (bytes - 1 - index) * 8;
                    let old = self.read(bus, place, Size::Byte)?;
                    let new = old & !(mask >> shift) as u32 | (value >> shift) as u32;
                    self.write(bus, place, Size::Byte, new & 0xFF)?;
                }
            }
        }
        Ok(())
    }

    /// PACK and UNPK: change between one and two decimal digits in a byte
    /// (REQ-MAC-015).
    pub(super) fn repack(&mut self, bus: &mut impl Bus, is_pack: bool) -> Result<(), Exception> {
        let adjustment = u32::from(self.fetch(bus)?);
        let (from, to) = if is_pack {
            (Size::Word, Size::Byte)
        } else {
            (Size::Byte, Size::Word)
        };
        let is_memory = self.opcode & 0x0008 != 0;
        let mode = if is_memory { 0x20 } else { 0 };
        let source = mode | self.low_register() as u16;
        let target = mode | self.high_register() as u16;
        let value = if is_memory && is_pack {
            // The digits are fetched one by one, and the later one first.
            let low = self.operand(bus, source, Size::Byte, allow::ANY)?;
            let low = self.load(bus, low, Size::Byte)?;
            let high = self.operand(bus, source, Size::Byte, allow::ANY)?;
            self.load(bus, high, Size::Byte)? << 8 | low
        } else {
            let source = self.operand(bus, source, from, allow::ANY)?;
            self.load(bus, source, from)?
        };
        let value = if is_pack {
            let sum = value.wrapping_add(adjustment);
            sum >> 4 & 0xF0 | sum & 0x0F
        } else {
            ((value & 0xF0) << 4 | value & 0x0F).wrapping_add(adjustment)
        };
        if is_memory && !is_pack {
            for byte in [value & 0xFF, value >> 8 & 0xFF] {
                let target = self.operand(bus, target, Size::Byte, allow::ANY)?;
                self.store(bus, target, Size::Byte, byte)?;
            }
            return Ok(());
        }
        let target = self.operand(bus, target, to, allow::ANY)?;
        self.store(bus, target, to, value)
    }

    /// TRAPcc, whose operand is only for the handler to look at (REQ-MAC-015).
    pub(super) fn trap_by_condition(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        match self.opcode & 7 {
            2 => {
                self.fetch(bus)?;
            }
            3 => {
                self.fetch_long(bus)?;
            }
            _ => {}
        }
        if self.is_met() {
            return Err(Exception::Raised(vector::OVERFLOW));
        }
        Ok(())
    }

    /// MOVE16: moves the sixteen bytes of a line (REQ-MAC-021).
    pub(super) fn move_line(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let register = self.low_register();
        let form = self.opcode >> 3 & 7;
        let own = self.a[register];
        let (source, target, other) = match form {
            4 if self.opcode & 0x01C0 == 0 => {
                let other = usize::from(self.fetch(bus)? >> 12 & 7);
                (own, self.a[other], Some(other))
            }
            0 | 2 => (own, self.fetch_long(bus)?, None),
            1 | 3 => (self.fetch_long(bus)?, own, None),
            _ => return Err(Exception::Refused(vector::LINE_F)),
        };
        let mut line = [0; 4];
        for (word, place) in line.iter_mut().zip((source & !15..).step_by(4)) {
            *word = self.read(bus, place, Size::Long)?;
        }
        for (word, place) in line.into_iter().zip((target & !15..).step_by(4)) {
            self.write(bus, place, Size::Long, word)?;
        }
        if form != 2 && form != 3 {
            self.a[register] = own.wrapping_add(16);
        }
        if let Some(other) = other.filter(|other| *other != register) {
            self.a[other] = target.wrapping_add(16);
        }
        Ok(())
    }

    /// MOVEC: moves the registers that control the processor (REQ-MAC-015).
    pub(super) fn move_control(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.need_supervisor()?;
        let extension = self.fetch(bus)?;
        let register = usize::from(extension >> 12);
        let value = self.any_register(register);
        let number = extension & 0x0FFF;
        let is_040 = self.model == Model::M68040;
        let is_store = self.opcode & 1 != 0;
        if is_040 && let Some(place) = self.paging_register(number) {
            if !is_store {
                let value = *place;
                self.set_any_register(register, value);
            } else {
                *place = value;
                self.forget_pages();
            }
            return Ok(());
        }
        let bits = match number {
            0x000 | 0x001 => 7,
            // Emptying the caches happens at once, so those bits read as zero.
            0x002 if is_040 => 0x8000_8000,
            0x002 => 0x3313,
            _ => u32::MAX,
        };
        let is_master = self.has(flag::M);
        let place = match number {
            0x000 => &mut self.sfc,
            0x001 => &mut self.dfc,
            0x002 => &mut self.cacr,
            0x800 => &mut self.other_sp,
            0x801 => &mut self.vbr,
            0x802 if !is_040 => &mut self.caar,
            0x803 if is_master => &mut self.a[7],
            0x803 => &mut self.third_sp,
            0x804 if is_master => &mut self.third_sp,
            0x804 => &mut self.a[7],
            _ => return ILLEGAL,
        };
        if !is_store {
            let value = *place;
            self.set_any_register(register, value);
        } else {
            *place = value & bits;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Bus, Cpu, Model, flag};

    /// Memory of 4 KB that repeats, except that nothing answers from `$8000` on
    /// (REQ-MAINT-002).
    pub struct Memory(Vec<u8>, bool);

    impl Bus for Memory {
        /// Reads a byte (REQ-MAINT-002).
        fn read_byte(&mut self, address: u32) -> u8 {
            self.1 |= address >= 0x8000;
            self.0[address as usize % 4096]
        }

        /// Reads a word (REQ-MAINT-002).
        fn read_word(&mut self, address: u32) -> u16 {
            u16::from_be_bytes([self.read_byte(address), self.read_byte(address + 1)])
        }

        /// Writes a byte (REQ-MAINT-002).
        fn write_byte(&mut self, address: u32, value: u8) {
            self.1 |= address >= 0x8000;
            self.0[address as usize % 4096] = value;
        }

        /// Writes a word (REQ-MAINT-002).
        fn write_word(&mut self, address: u32, value: u16) {
            for (byte, address) in value.to_be_bytes().into_iter().zip(address..) {
                self.write_byte(address, byte);
            }
        }

        /// Says whether nothing has answered (REQ-MAINT-002).
        fn take_fault(&mut self) -> bool {
            std::mem::take(&mut self.1)
        }
    }

    /// Returns a processor in the supervisor state in front of a program. Vector
    /// number N leads to `$C00` plus N times 2 (REQ-MAINT-002).
    pub fn prepare(program: &[u16]) -> (Cpu, Memory) {
        let mut memory = Memory(vec![0; 4096], false);
        for vector in 0..64 {
            memory.write_long(vector * 4, 0xC00 + vector * 2);
        }
        memory.write_long(0, 0x800);
        memory.write_long(4, 0x400);
        for (word, address) in program.iter().zip((0x400..).step_by(2)) {
            memory.write_word(address, *word);
        }
        let mut cpu = Cpu::new(Model::M68030);
        cpu.reset(&mut memory);
        (cpu, memory)
    }

    /// Checks PACK and UNPK, which the reference does not know (REQ-MAC-015).
    #[test]
    fn digits_are_packed() {
        let (mut cpu, mut memory) = prepare(&[
            0x8340, 0x0000, // PACK D0,D1,#0
            0x8581, 0x3030, // UNPK D1,D2,#$3030
            0x8348, 0x0000, // PACK -(A0),-(A1),#0
        ]);
        cpu.d[0] = 0x3739;
        (cpu.a[0], cpu.a[1]) = (0x902, 0xA01);
        memory.write_word(0x900, 0x3132);
        for _ in 0..3 {
            assert!(cpu.finishes_one(&mut memory));
        }
        assert_eq!((cpu.d[1], cpu.d[2]), (0x79, 0x3739));
        assert_eq!((cpu.a[0], cpu.a[1]), (0x900, 0xA00));
        assert_eq!(memory.read_byte(0xA00), 0x12);
    }

    /// Checks CMP2 with signed and unsigned bounds (REQ-MAC-015).
    #[test]
    fn bounds_are_compared() {
        let (mut cpu, mut memory) = prepare(&[0x02D0, 0x1000]);
        cpu.a[0] = 0x900;
        for (value, bounds, is_outside, is_equal) in [
            (5, [0xFFFF, 6], false, false),
            (7, [0xFFFF, 6], true, false),
            (0xFFFF, [0xFFFF, 6], false, true),
            (0xF000, [0x10, 0xF001], false, false),
        ] {
            cpu.pc = 0x400;
            cpu.d[1] = value;
            memory.write_word(0x900, bounds[0]);
            memory.write_word(0x902, bounds[1]);
            assert!(cpu.finishes_one(&mut memory));
            assert_eq!(cpu.sr() & flag::C != 0, is_outside);
            assert_eq!(cpu.sr() & flag::Z != 0, is_equal);
        }
    }

    /// Checks that a failed access leaves a frame and can be repeated
    /// (REQ-MAC-015).
    #[test]
    fn failed_access_is_repeated() {
        let (mut cpu, mut memory) = prepare(&[0x20D9]); // MOVE.L (A1)+,(A0)+
        memory.write_word(0xC04, 0x4E73); // RTE
        (cpu.a[0], cpu.a[1]) = (0x8000, 0x500);
        assert!(!cpu.finishes_one(&mut memory));
        assert_eq!((cpu.pc, cpu.a[7]), (0xC04, 0x800 - 92));
        assert_eq!((cpu.a[0], cpu.a[1]), (0x8000, 0x500));
        assert_eq!(memory.read_word(0x800 - 92 + 6), 0xB008);
        assert_eq!(memory.read_word(0x800 - 92 + 10), 0x0105);
        assert_eq!(memory.read_long(0x800 - 92 + 16), 0x8000);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!((cpu.pc, cpu.a[7]), (0x400, 0x800));
        cpu.a[0] = 0x600;
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!((cpu.a[0], cpu.a[1]), (0x604, 0x504));
    }

    /// Checks the three stack pointers, the place of the vectors and the second
    /// frame of an interrupt (REQ-MAC-015).
    #[test]
    fn interrupts_use_their_own_stack() {
        let (mut cpu, mut memory) = prepare(&[
            0x4E7B, 0x0803, // MOVEC D0,MSP
            0x46FC, 0x3000, // MOVE #$3000,SR
        ]);
        memory.write_word(0xC00 + 26 * 2, 0x4E73); // RTE
        cpu.d[0] = 0x700;
        assert!(cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.a[7], 0x700);
        cpu.interrupt_extended(&mut memory, 2);
        assert_eq!((cpu.a[7], cpu.pc), (0x7F8, 0xC34));
        assert_eq!(memory.read_word(0x7FE), 0x1068);
        assert_eq!(cpu.sr(), 0x2200);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!((cpu.a[7], cpu.pc, cpu.sr()), (0x700, 0x408, 0x3000));
    }
}
