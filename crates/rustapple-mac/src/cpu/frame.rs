//! Exceptions of the 68030, which leave larger and more varied frames on the
//! stack than those of the 68000 (REQ-MAC-015).

use super::alu::Size;
use super::{Activity, Bus, Cpu, Exception, Fault, Model, flag, vector};

impl Cpu {
    /// Executes the next instruction and handles what goes wrong
    /// (REQ-MAC-015).
    ///
    /// If an access fails, the registers go back to what they were, so that the
    /// instruction can be repeated. The real chip continues in the middle
    /// instead, which programs do not notice.
    pub(super) fn execute_extended(&mut self, bus: &mut impl Bus) -> bool {
        let start = self.pc;
        let (d, a, sr) = (self.d, self.a, self.sr);
        let result = self.fetch(bus).and_then(|opcode| {
            self.opcode = opcode;
            self.dispatch(bus)
        });
        // Most work is done in half the cycles of the 68000.
        let speed = if self.model == Model::M68040 { 4 } else { 2 };
        self.cycles = (self.cycles / speed).max(4 / speed);
        let Err(exception) = result else {
            return true;
        };
        self.cycles += 20;
        match exception {
            Exception::Refused(vector) => self.enter_frame(bus, vector, start, None),
            Exception::Raised(vector) => {
                let is_own = matches!(
                    vector,
                    vector::ZERO_DIVIDE | vector::CHECK | vector::OVERFLOW
                );
                self.enter_frame(bus, vector, self.pc, is_own.then_some(start));
            }
            Exception::Address { address, .. } if self.model == Model::M68040 => {
                self.enter_frame(bus, vector::ADDRESS_ERROR, start, Some(address & !1));
            }
            Exception::Address { address, .. } => {
                let fault = Fault {
                    address,
                    is_read: true,
                    size: Size::Word,
                    space: self.data_space() + 1,
                    is_refused: false,
                };
                self.enter_fault(bus, vector::ADDRESS_ERROR, address, fault);
            }
            Exception::Bus(fault) => {
                // A failed access cannot have changed the state, which only
                // happens at the end of an instruction.
                (self.d, self.a, self.sr) = (d, a, sr);
                self.enter_fault(bus, vector::BUS_ERROR, start, fault);
            }
        }
        false
    }

    /// Handles an interrupt (REQ-MAC-015).
    ///
    /// If the supervisor uses the stack for tasks, a second frame is left on the
    /// stack for interrupts.
    pub(super) fn interrupt_extended(&mut self, bus: &mut impl Bus, level: u16) {
        let vector = vector::AUTOVECTOR + u32::from(level);
        self.cycles += 20;
        self.enter_frame(bus, vector, self.pc, None);
        if self.has(flag::M) && self.activity == Activity::Running {
            let sr = self.sr;
            self.set_sr(sr & !flag::M);
            let words = [sr, 0, 0, 0x1000 | (vector * 4) as u16];
            self.push_frame(bus, &words, self.pc);
        }
        self.sr = self.sr & !flag::INTERRUPT_MASK | level << 8;
    }

    /// Saves the state on the stack and continues at a vector (REQ-MAC-015).
    ///
    /// Some exceptions also save where the instruction was that caused them.
    pub(super) fn enter_frame(
        &mut self,
        bus: &mut impl Bus,
        vector: u32,
        pc: u32,
        source: Option<u32>,
    ) {
        let sr = self.enter_supervisor();
        let offset = (vector * 4) as u16;
        match source {
            Some(address) => {
                let words = [
                    sr,
                    0,
                    0,
                    0x2000 | offset,
                    (address >> 16) as u16,
                    address as u16,
                ];
                self.push_frame(bus, &words, pc);
            }
            None => self.push_frame(bus, &[sr, 0, 0, offset], pc),
        }
        self.jump_to_vector(bus, vector);
    }

    /// Saves the state after a failed access and continues at a vector
    /// (REQ-MAC-015).
    fn enter_fault(&mut self, bus: &mut impl Bus, vector: u32, pc: u32, fault: Fault) {
        if self.model == Model::M68040 {
            return self.enter_fault_040(bus, vector, pc, fault);
        }
        let sr = self.enter_supervisor();
        let is_program = fault.space & 3 == 2;
        let size = match fault.size {
            Size::Byte => 0x10,
            Size::Word => 0x20,
            Size::Long => 0x00,
        };
        // What failed: the program with the words fetched ahead, or data.
        let kind = if is_program {
            0x5000
        } else {
            0x0100 | size | u16::from(fault.is_read) << 6
        };
        let mut words = [0; 46];
        words[0] = sr;
        words[3] = 0xB000 | (vector * 4) as u16;
        words[5] = kind | fault.space as u16;
        for index in [8, 18] {
            words[index] = (fault.address >> 16) as u16;
            words[index + 1] = fault.address as u16;
        }
        self.push_frame(bus, &words, pc);
        self.jump_to_vector(bus, vector);
    }

    /// Saves the state of a 68040 after a failed access (REQ-MAC-021).
    ///
    /// The real chip can leave up to three writes to the handler. Here none are
    /// open, because the whole instruction is repeated.
    fn enter_fault_040(&mut self, bus: &mut impl Bus, vector: u32, pc: u32, fault: Fault) {
        let sr = self.enter_supervisor();
        let size = match fault.size {
            Size::Byte => 0x20,
            Size::Word => 0x40,
            Size::Long => 0x00,
        };
        // Whether the memory management refused the access or nobody answered.
        let is_missing = if fault.is_refused { 0x0400 } else { 0 };
        let mut words = [0; 30];
        words[0] = sr;
        words[3] = 0x7000 | (vector * 4) as u16;
        words[6] = is_missing | u16::from(fault.is_read) << 8 | size | fault.space as u16;
        for index in [4, 10] {
            words[index] = (fault.address >> 16) as u16;
            words[index + 1] = fault.address as u16;
        }
        self.push_frame(bus, &words, pc);
        self.jump_to_vector(bus, vector);
    }

    /// Goes to the supervisor state without trace and returns the status from
    /// before (REQ-MAC-015).
    fn enter_supervisor(&mut self) -> u16 {
        let sr = self.sr;
        self.set_sr(sr & !(flag::T | flag::T0) | flag::S);
        sr
    }

    /// Puts a frame on the stack, with the program counter in its place
    /// (REQ-MAC-015).
    fn push_frame(&mut self, bus: &mut impl Bus, words: &[u16], pc: u32) {
        self.a[7] = self.a[7].wrapping_sub(words.len() as u32 * 2);
        for (index, word) in words.iter().enumerate() {
            let word = match index {
                1 => pc >> 16,
                2 => pc & 0xFFFF,
                _ => u32::from(*word),
            };
            let place = self.a[7].wrapping_add(index as u32 * 2);
            if self.write(bus, place, Size::Word, word).is_err() {
                self.activity = Activity::Halted;
                return;
            }
        }
    }

    /// Continues at the address in a vector (REQ-MAC-015).
    fn jump_to_vector(&mut self, bus: &mut impl Bus, vector: u32) {
        match self.read(bus, self.vbr.wrapping_add(vector * 4), Size::Long) {
            Ok(address) => self.pc = address,
            // The processor gives up if it cannot even handle the error.
            Err(_) => self.activity = Activity::Halted,
        }
    }

    /// RTE (REQ-MAC-015).
    pub(super) fn return_from_frame(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        loop {
            let frame = self.a[7];
            let sr = self.read(bus, frame, Size::Word)? as u16;
            let pc = self.read(bus, frame.wrapping_add(2), Size::Long)?;
            let kind = self.read(bus, frame.wrapping_add(6), Size::Word)? >> 12;
            let bytes = match kind {
                0 | 1 => 8,
                2 | 3 => 12,
                4 => 16,
                7 if self.model == Model::M68040 => 60,
                9 => 20,
                0xA => 32,
                0xB => 92,
                _ => return Err(Exception::Refused(vector::FORMAT)),
            };
            self.a[7] = frame.wrapping_add(bytes);
            self.set_sr(sr);
            // The second frame of an interrupt only leads to the first one.
            if kind != 1 {
                return self.jump(pc);
            }
        }
    }
}
