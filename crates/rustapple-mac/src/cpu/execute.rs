//! Decoding and execution of instructions (REQ-MAC-001).

use super::alu::{Shift, Size};
use super::operand::{Operand, allow};
use super::{Activity, Bus, Cpu, Exception, STATUS_BITS, flag, vector};

/// The answer to an instruction that does not exist.
const ILLEGAL: Result<(), Exception> = Err(Exception::Refused(vector::ILLEGAL));

/// What to do with two values (REQ-MAC-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Or,
    And,
    Subtract,
    Add,
    ExclusiveOr,
    Compare,
}

impl Cpu {
    /// Executes the instruction in `opcode` (REQ-MAC-001).
    ///
    /// The upper four bits sort the instructions into groups.
    pub(super) fn dispatch(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        match self.opcode >> 12 {
            0x0 => self.group_immediate(bus),
            0x1 => self.transfer(bus, Size::Byte),
            0x2 => self.transfer(bus, Size::Long),
            0x3 => self.transfer(bus, Size::Word),
            0x4 => self.group_miscellaneous(bus),
            0x5 => self.group_quick(bus),
            0x6 => self.branch(bus),
            0x7 => self.load_quick(),
            0x8 => self.group_or(bus),
            0x9 => self.group_add(bus, Operation::Subtract),
            0xA => Err(Exception::Refused(vector::LINE_A)),
            0xB => self.group_compare(bus),
            0xC => self.group_and(bus),
            0xD => self.group_add(bus, Operation::Add),
            0xE => self.group_shift(bus),
            _ => self.group_coprocessor(bus),
        }
    }

    /// Returns the addressing mode field of the instruction (REQ-MAC-001).
    pub(super) fn field(&self) -> u16 {
        self.opcode & 0x3F
    }

    /// Returns the register in the lowest three bits (REQ-MAC-001).
    pub(super) fn low_register(&self) -> usize {
        usize::from(self.opcode & 7)
    }

    /// Returns the register in bits 9 to 11 (REQ-MAC-001).
    pub(super) fn high_register(&self) -> usize {
        usize::from(self.opcode >> 9 & 7)
    }

    /// Returns the size in bits 6 and 7 (REQ-MAC-001).
    pub(super) fn size(&self) -> Result<Size, Exception> {
        Size::from_bits(self.opcode >> 6).ok_or(Exception::Refused(vector::ILLEGAL))
    }

    /// Refuses an instruction that only the supervisor may use (REQ-MAC-002).
    pub(super) fn need_supervisor(&self) -> Result<(), Exception> {
        if self.has(flag::S) {
            Ok(())
        } else {
            Err(Exception::Refused(vector::PRIVILEGE))
        }
    }

    /// Combines two values and sets the flags (REQ-MAC-001).
    fn combine(&mut self, operation: Operation, a: u32, b: u32, size: Size) -> u32 {
        let result = match operation {
            Operation::Add => return self.add(a, b, false, size),
            Operation::Subtract => return self.subtract(a, b, size),
            Operation::Compare => return self.compare(a, b, false, size),
            Operation::Or => a | b,
            Operation::And => a & b,
            Operation::ExclusiveOr => a ^ b,
        };
        self.set_logic_flags(result, size);
        result
    }

    /// Combines a value with an operand and stores the result there
    /// (REQ-MAC-001).
    fn modify(
        &mut self,
        bus: &mut impl Bus,
        operation: Operation,
        operand: Operand,
        value: u32,
        size: Size,
    ) -> Result<(), Exception> {
        let old = self.load(bus, operand, size)?;
        let result = self.combine(operation, old, value, size);
        if operation == Operation::Compare {
            if size == Size::Long && operand.is_internal() {
                self.idle(2);
            }
            return Ok(());
        }
        if size == Size::Long && operand.is_internal() {
            self.idle(4);
        }
        self.store(bus, operand, size, result)
    }

    /// Combines a data register with an operand and keeps the result in the
    /// register (REQ-MAC-001).
    fn accumulate(
        &mut self,
        bus: &mut impl Bus,
        operation: Operation,
        allowed: u16,
    ) -> Result<(), Exception> {
        let size = self.size()?;
        let operand = self.operand(bus, self.field(), size, allowed)?;
        let value = self.load(bus, operand, size)?;
        let register = Operand::Data(self.high_register());
        let old = self.d[self.high_register()];
        let result = self.combine(operation, old, value, size);
        if size == Size::Long {
            let is_slow = operand.is_internal() && operation != Operation::Compare;
            self.idle(if is_slow { 4 } else { 2 });
        }
        if operation != Operation::Compare {
            self.store(bus, register, size, result)?;
        }
        Ok(())
    }

    /// Combines an operand in memory with a data register (REQ-MAC-001).
    fn accumulate_to_memory(
        &mut self,
        bus: &mut impl Bus,
        operation: Operation,
        allowed: u16,
    ) -> Result<(), Exception> {
        let size = self.size()?;
        let operand = self.operand(bus, self.field(), size, allowed)?;
        self.modify(bus, operation, operand, self.d[self.high_register()], size)
    }

    /// Adds to, subtracts from or compares with an address register
    /// (REQ-MAC-001).
    fn address_arithmetic(
        &mut self,
        bus: &mut impl Bus,
        operation: Operation,
    ) -> Result<(), Exception> {
        let size = if self.opcode & 0x0100 != 0 {
            Size::Long
        } else {
            Size::Word
        };
        let operand = self.operand(bus, self.field(), size, allow::ANY)?;
        let value = size.extend(self.load(bus, operand, size)?);
        let register = self.high_register();
        let old = self.a[register];
        match operation {
            Operation::Compare => {
                self.compare(old, value, false, Size::Long);
                self.idle(2);
                return Ok(());
            }
            Operation::Add => self.a[register] = old.wrapping_add(value),
            _ => self.a[register] = old.wrapping_sub(value),
        }
        let is_fast = size == Size::Long && !operand.is_internal();
        self.idle(if is_fast { 2 } else { 4 });
        Ok(())
    }

    /// Group 0: immediate values, single bits and MOVEP (REQ-MAC-001).
    fn group_immediate(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let field = self.field();
        if self.opcode & 0x0100 != 0 {
            if field >> 3 == 1 {
                return self.move_peripheral(bus);
            }
            let bit = self.d[self.high_register()];
            return self.change_bit(bus, bit);
        }
        if self.is_extended() {
            match (self.opcode >> 9 & 7, self.opcode >> 6 & 3) {
                (0..=2, 3) => return self.compare_bounds(bus),
                (5..=7, 3) => return self.compare_and_swap(bus),
                (7, _) => return self.move_space(bus),
                _ => {}
            }
        }
        let operation = match self.opcode >> 9 & 7 {
            0 => Operation::Or,
            1 => Operation::And,
            2 => Operation::Subtract,
            3 => Operation::Add,
            4 => {
                self.check_bit_mode(true)?;
                let bit = u32::from(self.fetch(bus)?);
                return self.change_bit(bus, bit);
            }
            5 => Operation::ExclusiveOr,
            6 => Operation::Compare,
            _ => return ILLEGAL,
        };
        let size = self.size()?;
        let is_logic = matches!(
            operation,
            Operation::Or | Operation::And | Operation::ExclusiveOr
        );
        if field == 0x3C && is_logic && size != Size::Long {
            return self.change_status(bus, operation, size);
        }
        // The later chips can also compare something next to the program.
        let allowed = if operation == Operation::Compare && self.is_extended() {
            allow::DATA & 0x7FF
        } else {
            allow::DATA_ALTERABLE
        };
        self.check_mode(field, allowed)?;
        let value = match size {
            Size::Long => self.fetch_long(bus)?,
            size => u32::from(self.fetch(bus)?) & size.mask(),
        };
        let operand = self.operand(bus, field, size, allowed)?;
        self.modify(bus, operation, operand, value, size)
    }

    /// Changes the flags or the whole status register with an immediate value
    /// (REQ-MAC-001, REQ-MAC-002).
    fn change_status(
        &mut self,
        bus: &mut impl Bus,
        operation: Operation,
        size: Size,
    ) -> Result<(), Exception> {
        if size == Size::Word {
            self.need_supervisor()?;
        }
        let value = self.fetch(bus)?;
        // A byte only reaches the flags.
        let reach = if size == Size::Word { 0xFFFF } else { 0x00FF };
        let sr = self.sr;
        let result = match operation {
            Operation::Or => sr | value & reach,
            Operation::And => sr & (value | !reach),
            _ => sr ^ value & reach,
        };
        self.set_sr(result);
        self.idle(12);
        Ok(())
    }

    /// Checks the addressing mode of an instruction for a single bit
    /// (REQ-MAC-001).
    fn check_bit_mode(&self, is_immediate: bool) -> Result<(), Exception> {
        // Testing a bit does not change it, so more modes are possible.
        let allowed = match (self.opcode >> 6 & 3, is_immediate) {
            (0, true) => allow::DATA & 0x7FF,
            (0, false) => allow::DATA,
            _ => allow::DATA_ALTERABLE,
        };
        self.check_mode(self.field(), allowed)
    }

    /// Tests a bit and leaves, flips, clears or sets it (REQ-MAC-001).
    fn change_bit(&mut self, bus: &mut impl Bus, number: u32) -> Result<(), Exception> {
        let action = self.opcode >> 6 & 3;
        self.check_bit_mode(false)?;
        let is_register = self.field() < 8;
        let size = if is_register { Size::Long } else { Size::Byte };
        let operand = self.operand(bus, self.field(), size, allow::DATA)?;
        let old = self.load(bus, operand, size)?;
        let number = number % size.bits();
        let bit = 1 << number;
        self.put(flag::Z, old & bit == 0);
        if is_register {
            // The chip handles the upper half of a register in a second step.
            let second = if number > 15 { 2 } else { 0 };
            self.idle(match action {
                0 => 2,
                2 => 4 + second,
                _ => 2 + second,
            });
        } else if matches!(operand, Operand::Immediate(_)) {
            self.idle(2);
        }
        let new = match action {
            0 => return Ok(()),
            1 => old ^ bit,
            2 => old & !bit,
            _ => old | bit,
        };
        self.store(bus, operand, size, new)
    }

    /// MOVEP: moves a register to or from every other byte in memory, where
    /// devices with eight data lines are (REQ-MAC-001).
    fn move_peripheral(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let displacement = Size::Word.extend(u32::from(self.fetch(bus)?));
        let mut address = self.a[self.low_register()].wrapping_add(displacement);
        let size = if self.opcode & 0x0040 != 0 {
            Size::Long
        } else {
            Size::Word
        };
        let register = self.high_register();
        let is_store = self.opcode & 0x0080 != 0;
        let mut loaded = 0;
        for index in (0..size.bytes()).rev() {
            if is_store {
                let byte = self.d[register] >> (index * 8);
                self.write(bus, address, Size::Byte, byte)?;
            } else {
                loaded = loaded << 8 | self.read(bus, address, Size::Byte)?;
            }
            address = address.wrapping_add(2);
        }
        if !is_store {
            self.store(bus, Operand::Data(register), size, loaded)?;
        }
        Ok(())
    }

    /// Groups 1 to 3: MOVE and MOVEA (REQ-MAC-001).
    fn transfer(&mut self, bus: &mut impl Bus, size: Size) -> Result<(), Exception> {
        // The destination has its two halves the other way round.
        let target = self.opcode >> 9 & 7 | self.opcode >> 3 & 0x38;
        let to_address = target >> 3 == 1;
        if size == Size::Byte && (to_address || self.field() >> 3 == 1) {
            return ILLEGAL;
        }
        self.check_mode(target, allow::ALTERABLE)?;
        let source = self.operand(bus, self.field(), size, allow::ANY)?;
        let value = self.load(bus, source, size)?;
        if to_address {
            self.a[usize::from(target & 7)] = size.extend(value);
            return Ok(());
        }
        let destination = self.operand(bus, target, size, allow::ALTERABLE)?;
        if target >> 3 == 4 {
            // Here the chip decrements the register while it does other work.
            self.cycles -= 2;
        }
        self.fault_offset = 2;
        self.set_logic_flags(value, size);
        self.store(bus, destination, size, value)
    }

    /// MOVEQ (REQ-MAC-001).
    fn load_quick(&mut self) -> Result<(), Exception> {
        if self.opcode & 0x0100 != 0 {
            return ILLEGAL;
        }
        let value = Size::Byte.extend(u32::from(self.opcode));
        self.d[self.high_register()] = value;
        self.set_logic_flags(value, Size::Long);
        Ok(())
    }

    /// Group 4: everything that fits nowhere else (REQ-MAC-001).
    fn group_miscellaneous(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let field = self.field();
        if self.opcode & 0x0100 != 0 {
            return match self.opcode >> 6 & 7 {
                7 if self.is_extended() && self.opcode & 0x0E38 == 0x0800 => {
                    // EXTB
                    let register = self.low_register();
                    self.d[register] = Size::Byte.extend(self.d[register]);
                    self.set_logic_flags(self.d[register], Size::Long);
                    Ok(())
                }
                7 => self.load_address(bus),
                6 => self.check_bounds(bus, Size::Word),
                4 if self.is_extended() => self.check_bounds(bus, Size::Long),
                _ => ILLEGAL,
            };
        }
        match self.opcode >> 6 & 0x3F {
            0x03 => {
                if self.is_extended() {
                    self.need_supervisor()?;
                }
                // The chip reads the place before it writes there.
                let operand = self.operand(bus, field, Size::Word, allow::DATA_ALTERABLE)?;
                self.load(bus, operand, Size::Word)?;
                if operand.is_internal() {
                    self.idle(2);
                }
                self.store(bus, operand, Size::Word, u32::from(self.sr))
            }
            0x0B if self.is_extended() => {
                let operand = self.operand(bus, field, Size::Word, allow::DATA_ALTERABLE)?;
                self.store(bus, operand, Size::Word, u32::from(self.sr & 0x1F))
            }
            0x13 | 0x1B => {
                let is_status = self.opcode & 0x0200 != 0;
                if is_status {
                    self.need_supervisor()?;
                }
                let operand = self.operand(bus, field, Size::Word, allow::DATA)?;
                let value = self.load(bus, operand, Size::Word)? as u16;
                let kept = if is_status { 0 } else { self.sr & 0xFF00 };
                let new = if is_status { value } else { value & 0x00FF };
                self.set_sr(kept | new);
                self.idle(8);
                Ok(())
            }
            0x00..=0x02 | 0x08..=0x0A | 0x10..=0x12 | 0x18..=0x1A => self.change_one(bus),
            0x20 if self.is_extended() && field >> 3 == 1 => self.link(bus, Size::Long),
            0x20 => self.negate_decimal(bus),
            0x21 if field >> 3 == 0 => {
                let register = self.low_register();
                self.d[register] = self.d[register].rotate_left(16);
                self.set_logic_flags(self.d[register], Size::Long);
                Ok(())
            }
            0x21 => {
                let address = self.jump_target(bus, [12, 16, 20, 16, 20])?;
                let cycles = self.cycles;
                self.push(bus, address)?;
                self.cycles = cycles;
                Ok(())
            }
            0x22 | 0x23 if field >> 3 == 0 => {
                let register = self.low_register();
                let (from, to) = if self.opcode & 0x0040 == 0 {
                    (Size::Byte, Size::Word)
                } else {
                    (Size::Word, Size::Long)
                };
                let value = from.extend(self.d[register]);
                self.set_logic_flags(value, to);
                self.store(bus, Operand::Data(register), to, value)
            }
            0x22 | 0x23 => self.store_registers(bus),
            0x30 if self.is_extended() => self.multiply_long(bus),
            0x31 if self.is_extended() => self.divide_long(bus),
            0x32 | 0x33 => self.load_registers(bus),
            0x28..=0x2A => {
                let size = self.size()?;
                let allowed = match size {
                    _ if !self.is_extended() => allow::DATA_ALTERABLE,
                    Size::Byte => allow::DATA,
                    _ => allow::ANY,
                };
                let operand = self.operand(bus, field, size, allowed)?;
                let value = self.load(bus, operand, size)?;
                self.set_logic_flags(value, size);
                Ok(())
            }
            0x2B => self.test_and_set(bus),
            0x39 => self.group_control(bus),
            0x3A => {
                let target = self.jump_target(bus, [8, 10, 14, 10, 12])?;
                let back = self.pc;
                self.jump(target)?;
                self.push(bus, back)
            }
            0x3B => {
                let start = self.pc;
                let target = self.jump_target(bus, [8, 10, 14, 10, 12])?;
                self.fault_offset = start.wrapping_sub(self.pc);
                self.jump(target)
            }
            _ => ILLEGAL,
        }
    }

    /// Returns the address for LEA, PEA, JMP and JSR (REQ-MAC-001).
    ///
    /// These instructions overlap their work with fetching in their own ways,
    /// so their times are given: for indirect, displacement, index, short and
    /// long addresses.
    fn jump_target(&mut self, bus: &mut impl Bus, times: [u32; 5]) -> Result<u32, Exception> {
        let field = self.field();
        self.check_mode(field, allow::CONTROL)?;
        let address = self.address(bus, field)?;
        self.cycles = match (field >> 3, field & 7) {
            (2, _) => times[0],
            (5, _) | (7, 2) => times[1],
            (6, _) | (7, 3) => times[2],
            (7, 0) => times[3],
            _ => times[4],
        };
        Ok(address)
    }

    /// LEA (REQ-MAC-001).
    fn load_address(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let address = self.jump_target(bus, [4, 8, 12, 8, 12])?;
        self.a[self.high_register()] = address;
        Ok(())
    }

    /// CHK: raises an exception if a register is outside of its bounds
    /// (REQ-MAC-001, REQ-MAC-002).
    fn check_bounds(&mut self, bus: &mut impl Bus, size: Size) -> Result<(), Exception> {
        let operand = self.operand(bus, self.field(), size, allow::DATA)?;
        let bound = size.extend(self.load(bus, operand, size)?) as i32;
        let value = size.extend(self.d[self.high_register()]) as i32;
        self.put(flag::Z, value == 0);
        self.put(flag::V | flag::C, false);
        self.put(flag::N, value < 0);
        // The chip looks at the sign of the difference first, and that is wrong
        // if the difference is too large for a word.
        let difference = size.extend(bound.wrapping_sub(value) as u32) as i32;
        if value > bound || difference < 0 && !self.is_extended() {
            self.idle(4);
            return Err(Exception::Raised(vector::CHECK));
        }
        self.idle(6);
        if value < 0 {
            return Err(Exception::Raised(vector::CHECK));
        }
        Ok(())
    }

    /// NEGX, CLR, NEG and NOT (REQ-MAC-001).
    fn change_one(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let size = self.size()?;
        let operand = self.operand(bus, self.field(), size, allow::DATA_ALTERABLE)?;
        // Only the 68000 reads a place before it clears it.
        let old = if self.opcode >> 9 & 3 == 1 && self.is_extended() {
            0
        } else {
            self.load(bus, operand, size)?
        };
        let new = match self.opcode >> 9 & 3 {
            0 => self.chain(0, old, size, false),
            2 => self.subtract(0, old, size),
            action => {
                let new = if action == 1 { 0 } else { !old };
                self.set_logic_flags(new, size);
                new
            }
        };
        if size == Size::Long && operand.is_internal() {
            self.idle(2);
        }
        self.store(bus, operand, size, new)
    }

    /// NBCD (REQ-MAC-001).
    fn negate_decimal(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let operand = self.operand(bus, self.field(), Size::Byte, allow::DATA_ALTERABLE)?;
        let old = self.load(bus, operand, Size::Byte)?;
        let new = self.subtract_decimal(0, old);
        if operand.is_internal() {
            self.idle(2);
        }
        self.store(bus, operand, Size::Byte, new)
    }

    /// TAS (REQ-MAC-001).
    fn test_and_set(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let operand = self.operand(bus, self.field(), Size::Byte, allow::DATA_ALTERABLE)?;
        let old = self.load(bus, operand, Size::Byte)?;
        self.set_logic_flags(old, Size::Byte);
        if !operand.is_internal() {
            self.idle(2);
        }
        self.store(bus, operand, Size::Byte, old | 0x80)
    }

    /// MOVEM from registers to memory (REQ-MAC-001).
    fn store_registers(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let field = self.field();
        self.check_mode(field, allow::CONTROL_ALTERABLE | allow::DECREMENT)?;
        let size = self.register_list_size();
        let mut list = self.fetch(bus)?;
        self.fault_offset = 2;
        if field >> 3 != 4 {
            let mut address = self.address(bus, field)?;
            for register in (0..16).filter(|register| list >> register & 1 != 0) {
                self.write(bus, address, size, self.any_register(register))?;
                address = address.wrapping_add(size.bytes());
            }
            return Ok(());
        }
        // Counting downwards, the list is reversed and the last register comes
        // first, so that the order in memory stays the same.
        list = list.reverse_bits();
        let base = self.low_register();
        let mut address = self.a[base];
        for register in (0..16).rev().filter(|register| list >> register & 1 != 0) {
            address = address.wrapping_sub(size.bytes());
            let mut value = self.any_register(register);
            if register == base + 8 && self.is_extended() {
                value = value.wrapping_sub(size.bytes());
            }
            self.write(bus, address, size, value)?;
        }
        self.a[base] = address;
        Ok(())
    }

    /// MOVEM from memory to registers (REQ-MAC-001).
    fn load_registers(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let field = self.field();
        self.check_mode(field, allow::CONTROL | allow::INCREMENT)?;
        let size = self.register_list_size();
        let list = self.fetch(bus)?;
        self.fault_offset = 2;
        let mut address = self.address(bus, field)?;
        for register in (0..16).filter(|register| list >> register & 1 != 0) {
            let value = size.extend(self.read(bus, address, size)?);
            if register < 8 {
                self.d[register] = value;
            } else {
                self.a[register - 8] = value;
            }
            address = address.wrapping_add(size.bytes());
        }
        // The 68000 reads one word too many. If that is a device, it notices.
        if !self.is_extended() {
            self.read(bus, address, Size::Word)?;
        }
        if field >> 3 == 3 {
            self.a[self.low_register()] = address;
        }
        Ok(())
    }

    /// Returns the size that MOVEM uses (REQ-MAC-001).
    fn register_list_size(&self) -> Size {
        if self.opcode & 0x0040 != 0 {
            Size::Long
        } else {
            Size::Word
        }
    }

    /// Returns a register by its number in a list, where the address registers
    /// follow the data registers (REQ-MAC-001).
    pub(super) fn any_register(&self, number: usize) -> u32 {
        if number < 8 {
            self.d[number]
        } else {
            self.a[number - 8]
        }
    }

    /// The instructions from `$4E40` to `$4E7F`, which mostly control the
    /// processor (REQ-MAC-001, REQ-MAC-002).
    fn group_control(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let register = self.low_register();
        match self.opcode & 0x3F {
            0x00..=0x0F => Err(Exception::Raised(
                vector::TRAP + u32::from(self.opcode & 0x0F),
            )),
            0x10..=0x17 => self.link(bus, Size::Word),
            0x18..=0x1F => {
                // UNLK
                let frame = self.a[register];
                self.fault_offset = 2;
                let value = self.read(bus, frame, Size::Long)?;
                self.a[7] = frame.wrapping_add(4);
                self.a[register] = value;
                Ok(())
            }
            0x20..=0x27 => {
                self.need_supervisor()?;
                self.other_sp = self.a[register];
                Ok(())
            }
            0x28..=0x2F => {
                self.need_supervisor()?;
                self.a[register] = self.other_sp;
                Ok(())
            }
            0x30 => {
                self.need_supervisor()?;
                bus.reset_devices();
                self.idle(128);
                Ok(())
            }
            0x31 => Ok(()),
            0x32 => {
                self.need_supervisor()?;
                let sr = self.fetch(bus)?;
                self.set_sr(sr);
                self.cycles = 4;
                self.activity = Activity::Stopped;
                Ok(())
            }
            0x33 => {
                self.need_supervisor()?;
                if self.is_extended() {
                    return self.return_from_frame(bus);
                }
                self.return_with_status(bus, STATUS_BITS)
            }
            0x35 => {
                let target = self.pop(bus, Size::Long)?;
                self.idle(4);
                self.jump(target)
            }
            0x34 if self.is_extended() => {
                // RTD
                let displacement = u32::from(self.fetch(bus)?);
                let target = self.pop(bus, Size::Long)?;
                self.a[7] = self.a[7].wrapping_add(Size::Word.extend(displacement));
                self.jump(target)
            }
            0x3A | 0x3B if self.is_extended() => self.move_control(bus),
            0x36 if self.has(flag::V) => Err(Exception::Raised(vector::OVERFLOW)),
            0x36 => Ok(()),
            0x37 => self.return_with_status(bus, 0x00FF),
            _ => ILLEGAL,
        }
    }

    /// LINK. For the stack pointer itself, the old value is saved
    /// (REQ-MAC-001).
    fn link(&mut self, bus: &mut impl Bus, size: Size) -> Result<(), Exception> {
        let register = self.low_register();
        let value = self.a[register];
        self.a[7] = self.a[7].wrapping_sub(4);
        self.write(bus, self.a[7], Size::Long, value)?;
        self.a[register] = self.a[7];
        let displacement = if size == Size::Long {
            self.fetch_long(bus)?
        } else {
            Size::Word.extend(u32::from(self.fetch(bus)?))
        };
        self.a[7] = self.a[7].wrapping_add(displacement);
        Ok(())
    }

    /// RTE and RTR, which take a part of the status register and the program
    /// counter from the stack (REQ-MAC-001, REQ-MAC-002).
    fn return_with_status(&mut self, bus: &mut impl Bus, bits: u16) -> Result<(), Exception> {
        let status = self.pop(bus, Size::Word)? as u16;
        let target = self.pop(bus, Size::Long)?;
        self.set_sr(self.sr & !bits | status & bits);
        self.idle(4);
        self.jump(target)
    }

    /// Group 5: ADDQ, SUBQ, Scc and DBcc (REQ-MAC-001).
    fn group_quick(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let field = self.field();
        let Some(size) = Size::from_bits(self.opcode >> 6) else {
            return if field >> 3 == 1 {
                self.count_and_branch(bus)
            } else if self.is_extended() && matches!(field, 0x3A..=0x3C) {
                self.trap_by_condition(bus)
            } else {
                self.set_by_condition(bus)
            };
        };
        // Zero stands for eight.
        let value = match u32::from(self.opcode >> 9 & 7) {
            0 => 8,
            value => value,
        };
        let is_add = self.opcode & 0x0100 == 0;
        if field >> 3 == 1 {
            if size == Size::Byte {
                return ILLEGAL;
            }
            // Address registers change as a whole and leave the flags alone.
            let register = &mut self.a[usize::from(field & 7)];
            *register = if is_add {
                register.wrapping_add(value)
            } else {
                register.wrapping_sub(value)
            };
            self.idle(4);
            return Ok(());
        }
        let operation = if is_add {
            Operation::Add
        } else {
            Operation::Subtract
        };
        let operand = self.operand(bus, field, size, allow::DATA_ALTERABLE)?;
        self.modify(bus, operation, operand, value, size)
    }

    /// Scc (REQ-MAC-001).
    fn set_by_condition(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let operand = self.operand(bus, self.field(), Size::Byte, allow::DATA_ALTERABLE)?;
        if !self.is_extended() {
            self.load(bus, operand, Size::Byte)?;
        }
        let is_met = self.is_met();
        if is_met && operand.is_internal() {
            self.idle(2);
        }
        self.store(bus, operand, Size::Byte, if is_met { 0xFF } else { 0 })
    }

    /// DBcc: counts a register down and repeats a loop until it is -1 or the
    /// condition is met (REQ-MAC-001).
    fn count_and_branch(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let base = self.pc;
        let displacement = Size::Word.extend(u32::from(self.fetch(bus)?));
        if self.is_met() {
            self.idle(4);
            return Ok(());
        }
        let register = self.low_register();
        let count = (self.d[register] as u16).wrapping_sub(1);
        if count == u16::MAX {
            self.idle(6);
        } else {
            self.idle(2);
            self.jump(base.wrapping_add(displacement))?;
        }
        self.store(bus, Operand::Data(register), Size::Word, u32::from(count))
    }

    /// Group 6: BRA, BSR and Bcc (REQ-MAC-001).
    fn branch(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let base = self.pc;
        let short = Size::Byte.extend(u32::from(self.opcode));
        let displacement = match short {
            0 => Size::Word.extend(u32::from(self.fetch(bus)?)),
            u32::MAX if self.is_extended() => self.fetch_long(bus)?,
            _ => short,
        };
        let target = base.wrapping_add(displacement);
        let condition = self.opcode >> 8 & 0x0F;
        if condition == 1 {
            self.push(bus, self.pc)?;
            self.cycles = 18;
            // An address error shows where the branch was going.
            self.fault_offset = target.wrapping_sub(self.pc);
            return self.jump(target);
        }
        if condition == 0 || self.is_met() {
            self.cycles = 10;
            return self.jump(target);
        }
        self.idle(4);
        Ok(())
    }

    /// Says whether the condition in bits 8 to 11 is met (REQ-MAC-001).
    pub(super) fn is_met(&self) -> bool {
        let is_less = self.has(flag::N) != self.has(flag::V);
        let condition = self.opcode >> 8 & 0x0F;
        let is_met = match condition >> 1 {
            0 => true,
            1 => !self.has(flag::C | flag::Z),
            2 => !self.has(flag::C),
            3 => !self.has(flag::Z),
            4 => !self.has(flag::V),
            5 => !self.has(flag::N),
            6 => !is_less,
            _ => !is_less && !self.has(flag::Z),
        };
        // Every second condition is the opposite of the one before.
        is_met != (condition & 1 != 0)
    }

    /// Group 8: OR, DIVU, DIVS and SBCD (REQ-MAC-001).
    fn group_or(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        match self.opcode >> 6 & 7 {
            3 => self.group_divide(bus, false),
            7 => self.group_divide(bus, true),
            4 if self.field() < 0x10 => self.chain_decimal(bus, false),
            action @ (5 | 6) if self.field() < 0x10 && self.is_extended() => {
                self.repack(bus, action == 5)
            }
            0..=2 => self.accumulate(bus, Operation::Or, allow::DATA),
            _ => self.accumulate_to_memory(bus, Operation::Or, allow::MEMORY_ALTERABLE),
        }
    }

    /// DIVU and DIVS (REQ-MAC-001, REQ-MAC-002).
    fn group_divide(&mut self, bus: &mut impl Bus, is_signed: bool) -> Result<(), Exception> {
        let operand = self.operand(bus, self.field(), Size::Word, allow::DATA)?;
        let divisor = self.load(bus, operand, Size::Word)?;
        if divisor == 0 {
            self.put(flag::N | flag::Z | flag::V | flag::C, false);
            return Err(Exception::Raised(vector::ZERO_DIVIDE));
        }
        let register = self.high_register();
        if let Some(result) = self.divide(self.d[register], divisor, is_signed) {
            self.d[register] = result;
        }
        Ok(())
    }

    /// Groups 9 and D: SUB, SUBA, SUBX, ADD, ADDA and ADDX (REQ-MAC-001).
    fn group_add(&mut self, bus: &mut impl Bus, operation: Operation) -> Result<(), Exception> {
        match self.opcode >> 6 & 7 {
            3 | 7 => self.address_arithmetic(bus, operation),
            0..=2 => self.accumulate(bus, operation, allow::ANY),
            _ if self.field() < 0x10 => self.chain_binary(bus, operation == Operation::Add),
            _ => self.accumulate_to_memory(bus, operation, allow::MEMORY_ALTERABLE),
        }
    }

    /// Returns the two operands of an instruction that works on two data
    /// registers or on two places in memory from the end to the start
    /// (REQ-MAC-001).
    fn chained_operands(
        &mut self,
        bus: &mut impl Bus,
        size: Size,
    ) -> Result<(Operand, Operand), Exception> {
        let mode = if self.opcode & 0x0008 != 0 { 0x20 } else { 0 };
        let source = mode | self.low_register() as u16;
        let target = mode | self.high_register() as u16;
        let source = self.operand(bus, source, size, allow::ANY)?;
        if source.is_internal() {
            return Ok((source, Operand::Data(usize::from(target))));
        }
        let value = Operand::Immediate(self.load(bus, source, size)?);
        let target = self.operand(bus, target, size, allow::ANY)?;
        self.cycles -= 2;
        Ok((value, target))
    }

    /// ADDX and SUBX (REQ-MAC-001).
    fn chain_binary(&mut self, bus: &mut impl Bus, is_add: bool) -> Result<(), Exception> {
        let size = self.size()?;
        let (source, target) = self.chained_operands(bus, size)?;
        let b = self.load(bus, source, size)?;
        let a = self.load(bus, target, size)?;
        let result = self.chain(a, b, size, is_add);
        if size == Size::Long && target.is_internal() {
            self.idle(4);
        }
        self.store(bus, target, size, result)
    }

    /// ABCD and SBCD (REQ-MAC-001).
    fn chain_decimal(&mut self, bus: &mut impl Bus, is_add: bool) -> Result<(), Exception> {
        let (source, target) = self.chained_operands(bus, Size::Byte)?;
        let b = self.load(bus, source, Size::Byte)?;
        let a = self.load(bus, target, Size::Byte)?;
        let result = if is_add {
            self.add_decimal(a, b)
        } else {
            self.subtract_decimal(a, b)
        };
        if target.is_internal() {
            self.idle(2);
        }
        self.store(bus, target, Size::Byte, result)
    }

    /// Group B: CMP, CMPA, CMPM and EOR (REQ-MAC-001).
    fn group_compare(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        match self.opcode >> 6 & 7 {
            3 | 7 => self.address_arithmetic(bus, Operation::Compare),
            0..=2 => self.accumulate(bus, Operation::Compare, allow::ANY),
            _ if self.field() >> 3 == 1 => {
                let size = self.size()?;
                let source = 0x18 | self.low_register() as u16;
                let target = 0x18 | self.high_register() as u16;
                let source = self.operand(bus, source, size, allow::ANY)?;
                self.fault_offset = 2;
                let b = self.load(bus, source, size)?;
                let target = self.operand(bus, target, size, allow::ANY)?;
                self.fault_offset = 2;
                let a = self.load(bus, target, size)?;
                self.compare(a, b, false, size);
                Ok(())
            }
            _ => self.accumulate_to_memory(bus, Operation::ExclusiveOr, allow::DATA_ALTERABLE),
        }
    }

    /// Group C: AND, MULU, MULS, ABCD and EXG (REQ-MAC-001).
    fn group_and(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let is_register_pair = self.field() < 0x10;
        match self.opcode >> 6 & 7 {
            action @ (3 | 7) => {
                let operand = self.operand(bus, self.field(), Size::Word, allow::DATA)?;
                let value = self.load(bus, operand, Size::Word)?;
                let register = self.high_register();
                self.d[register] = self.multiply(self.d[register], value, action == 7);
                Ok(())
            }
            0..=2 => self.accumulate(bus, Operation::And, allow::DATA),
            4 if is_register_pair => self.chain_decimal(bus, true),
            5 | 6 if is_register_pair => self.exchange(),
            _ => self.accumulate_to_memory(bus, Operation::And, allow::MEMORY_ALTERABLE),
        }
    }

    /// EXG (REQ-MAC-001).
    fn exchange(&mut self) -> Result<(), Exception> {
        let (high, low) = (self.high_register(), self.low_register());
        match self.opcode & 0x00F8 {
            0x40 => self.d.swap(high, low),
            0x48 => self.a.swap(high, low),
            0x88 => std::mem::swap(&mut self.d[high], &mut self.a[low]),
            _ => return ILLEGAL,
        }
        self.idle(2);
        Ok(())
    }

    /// Group E: shifts and rotations (REQ-MAC-001).
    fn group_shift(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        let is_left = self.opcode & 0x0100 != 0;
        let Some(size) = Size::from_bits(self.opcode >> 6) else {
            // In memory, a word moves by one place.
            if self.opcode & 0x0800 != 0 {
                if self.is_extended() {
                    return self.bit_field(bus);
                }
                return ILLEGAL;
            }
            let kind = Shift::from_bits(self.opcode >> 9);
            let operand = self.operand(bus, self.field(), Size::Word, allow::MEMORY_ALTERABLE)?;
            let old = self.load(bus, operand, Size::Word)?;
            let new = self.shift(kind, is_left, old, 1, Size::Word);
            return self.store(bus, operand, Size::Word, new);
        };
        let kind = Shift::from_bits(self.opcode >> 3);
        let count = match (self.opcode & 0x0020 != 0, self.high_register()) {
            (true, register) => self.d[register] % 64,
            (false, 0) => 8,
            (false, count) => count as u32,
        };
        let register = self.low_register();
        let new = self.shift(kind, is_left, self.d[register], count, size);
        self.idle(if size == Size::Long { 4 } else { 2 } + 2 * count);
        self.store(bus, Operand::Data(register), size, new)
    }
}
