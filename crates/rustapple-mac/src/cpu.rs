//! The Motorola 68000 processor (REQ-MAC-001).
//!
//! The processor executes whole instructions and reports the clock cycles each
//! one took. Every access to the bus takes four cycles, which the access itself
//! counts. The instructions only add the time the chip spends on calculating.

mod alu;
mod execute;
mod operand;

use alu::Size;

/// Memory and devices as the processor sees them (REQ-MAC-001).
///
/// Addresses have 24 bits, and those of words are even. Reads take
/// `&mut self` because reading a device can change it.
pub trait Bus {
    /// Reads a byte (REQ-MAC-001).
    fn read_byte(&mut self, address: u32) -> u8;

    /// Reads a word from an even address (REQ-MAC-001).
    fn read_word(&mut self, address: u32) -> u16;

    /// Writes a byte (REQ-MAC-001).
    fn write_byte(&mut self, address: u32, value: u8);

    /// Writes a word to an even address (REQ-MAC-001).
    fn write_word(&mut self, address: u32, value: u16);

    /// Returns the highest interrupt level that a device asks for, or 0
    /// (REQ-MAC-001).
    fn interrupt_level(&self) -> u8 {
        0
    }

    /// Tells the devices that a program executed RESET (REQ-MAC-001).
    fn reset_devices(&mut self) {}
}

/// Bits of the status register.
pub mod flag {
    /// Carry or borrow.
    pub const C: u16 = 0x0001;
    /// Overflow.
    pub const V: u16 = 0x0002;
    /// Zero.
    pub const Z: u16 = 0x0004;
    /// Negative.
    pub const N: u16 = 0x0008;
    /// Extend, a carry for calculations with several words.
    pub const X: u16 = 0x0010;
    /// The lowest level that is held back, in three bits.
    pub const INTERRUPT_MASK: u16 = 0x0700;
    /// Supervisor state.
    pub const S: u16 = 0x2000;
    /// Trace: an exception after every instruction.
    pub const T: u16 = 0x8000;
}

/// The bits of the status register that exist.
const STATUS_BITS: u16 = 0xA71F;

/// The address lines of the 68000.
const ADDRESS_MASK: u32 = 0x00FF_FFFF;

/// Numbers of exception vectors.
mod vector {
    pub const ADDRESS_ERROR: u32 = 3;
    pub const ILLEGAL: u32 = 4;
    pub const ZERO_DIVIDE: u32 = 5;
    pub const CHECK: u32 = 6;
    pub const OVERFLOW: u32 = 7;
    pub const PRIVILEGE: u32 = 8;
    pub const TRACE: u32 = 9;
    pub const LINE_A: u32 = 10;
    pub const LINE_F: u32 = 11;
    pub const AUTOVECTOR: u32 = 24;
    pub const TRAP: u32 = 32;
}

/// What keeps an instruction from finishing normally (REQ-MAC-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exception {
    /// A word or long word was accessed at an odd address.
    Address {
        address: u32,
        is_read: bool,
        is_program: bool,
    },
    /// The instruction cannot be executed. The exception points at it.
    Refused(u32),
    /// The instruction has finished and asks for an exception. The exception
    /// points behind it.
    Raised(u32),
}

/// What the processor is doing (REQ-MAC-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Activity {
    /// It executes instructions.
    #[default]
    Running,
    /// It waits for an interrupt after a STOP instruction.
    Stopped,
    /// It has given up because an error occurred while it handled another one.
    /// Only a reset helps.
    Halted,
}

/// The registers of the processor.
#[derive(Debug, Clone, Default)]
pub struct Cpu {
    /// The data registers.
    pub d: [u32; 8],
    /// The address registers. The last one is the stack pointer of the current
    /// state.
    pub a: [u32; 8],
    /// The stack pointer of the state that is not active.
    pub other_sp: u32,
    /// The address of the next instruction.
    pub pc: u32,
    sr: u16,
    activity: Activity,
    /// The instruction being executed.
    opcode: u16,
    /// Clock cycles of the instruction so far.
    cycles: u32,
    /// How far the program counter that an address error saves is from `pc`.
    /// The chip fetches ahead, and how far depends on the addressing mode.
    fault_offset: u32,
}

impl Cpu {
    /// Returns the status register (REQ-MAC-001).
    pub fn sr(&self) -> u16 {
        self.sr
    }

    /// Changes the status register and swaps the stack pointers if the state
    /// changes with it (REQ-MAC-001).
    pub fn set_sr(&mut self, value: u16) {
        if (self.sr ^ value) & flag::S != 0 {
            std::mem::swap(&mut self.a[7], &mut self.other_sp);
        }
        self.sr = value & STATUS_BITS;
    }

    /// Returns what the processor is doing (REQ-MAC-002).
    pub fn activity(&self) -> Activity {
        self.activity
    }

    /// Resets the processor, which loads the stack pointer and the program
    /// counter from the first two long words of memory (REQ-MAC-002).
    pub fn reset(&mut self, bus: &mut impl Bus) {
        self.activity = Activity::Running;
        self.set_sr(flag::S | flag::INTERRUPT_MASK);
        self.a[7] = self.load_vector(bus, 0);
        self.pc = self.load_vector(bus, 1);
    }

    /// Executes one instruction or starts handling an interrupt, and returns
    /// the clock cycles that passed (REQ-MAC-001, REQ-MAC-002).
    pub fn step(&mut self, bus: &mut impl Bus) -> u32 {
        self.cycles = 0;
        if self.activity == Activity::Halted {
            return 4;
        }
        let level = u16::from(bus.interrupt_level());
        // Level 7 cannot be held back.
        if level > (self.sr & flag::INTERRUPT_MASK) >> 8 || level == 7 {
            self.activity = Activity::Running;
            self.interrupt(bus, level);
            return self.cycles;
        }
        if self.activity == Activity::Stopped {
            return 4;
        }
        let is_traced = self.sr & flag::T != 0;
        let has_finished = self.execute(bus);
        if is_traced && has_finished {
            self.enter(bus, vector::TRACE, self.pc, self.cycles + 34);
        }
        self.cycles
    }

    /// Executes one instruction, whatever interrupts and trace ask for, and
    /// returns the clock cycles that passed (REQ-MAC-001, REQ-MAC-002).
    pub fn execute_alone(&mut self, bus: &mut impl Bus) -> u32 {
        self.cycles = 0;
        self.execute(bus);
        self.cycles
    }

    /// Executes the next instruction and handles what goes wrong
    /// (REQ-MAC-001, REQ-MAC-002).
    ///
    /// Returns whether the instruction finished without an exception.
    fn execute(&mut self, bus: &mut impl Bus) -> bool {
        let start = self.pc;
        self.fault_offset = 0;
        let result = self.fetch(bus).and_then(|opcode| {
            self.opcode = opcode;
            self.dispatch(bus)
        });
        if let Err(exception) = result {
            self.handle(bus, exception, start);
        }
        result.is_ok()
    }

    /// Starts handling an interrupt (REQ-MAC-002).
    ///
    /// The Macintosh has no devices that supply their own vector, so the level
    /// decides.
    fn interrupt(&mut self, bus: &mut impl Bus, level: u16) {
        self.enter(bus, vector::AUTOVECTOR + u32::from(level), self.pc, 44);
        self.sr = self.sr & !flag::INTERRUPT_MASK | level << 8;
    }

    /// Handles what went wrong in an instruction (REQ-MAC-002).
    ///
    /// The frame of an address error is right for most instructions. Where the
    /// chip had already gone ahead, as in a MOVE to memory, the saved flags and
    /// program counter can differ a little. Programs only show them.
    fn handle(&mut self, bus: &mut impl Bus, exception: Exception, start: u32) {
        match exception {
            Exception::Refused(vector) => self.enter(bus, vector, start, 34),
            Exception::Raised(vector) => {
                let cycles = match vector {
                    vector::ZERO_DIVIDE => self.cycles + 34,
                    vector::CHECK => self.cycles + 30,
                    _ => 34,
                };
                self.enter(bus, vector, self.pc, cycles);
            }
            Exception::Address {
                address,
                is_read,
                is_program,
            } => {
                let state = if self.sr & flag::S != 0 { 4 } else { 0 };
                let space = if is_program { 2 } else { 1 };
                let access = self.opcode & 0xFFE0 | u16::from(is_read) << 4 | state | space;
                let elapsed = self.cycles;
                let pc = self.pc.wrapping_add(self.fault_offset);
                self.enter(bus, vector::ADDRESS_ERROR, pc, elapsed + 50);
                if self.activity == Activity::Halted {
                    return;
                }
                let frame = [access, (address >> 16) as u16, address as u16, self.opcode];
                self.a[7] = self.a[7].wrapping_sub(8);
                for (word, index) in frame.into_iter().zip((0..).step_by(2)) {
                    bus.write_word(self.a[7].wrapping_add(index) & ADDRESS_MASK, word);
                }
            }
        }
    }

    /// Saves the state on the supervisor stack and continues at a vector
    /// (REQ-MAC-002).
    fn enter(&mut self, bus: &mut impl Bus, vector: u32, pc: u32, cycles: u32) {
        let sr = self.sr;
        self.set_sr(sr & !flag::T | flag::S);
        self.a[7] = self.a[7].wrapping_sub(6);
        let sp = self.a[7];
        if !sp.is_multiple_of(2) {
            // The processor needs the stack for an error in the stack.
            self.activity = Activity::Halted;
            return;
        }
        bus.write_word(sp & ADDRESS_MASK, sr);
        bus.write_word(sp.wrapping_add(2) & ADDRESS_MASK, (pc >> 16) as u16);
        bus.write_word(sp.wrapping_add(4) & ADDRESS_MASK, pc as u16);
        self.pc = self.load_vector(bus, vector);
        self.cycles = cycles;
    }

    /// Reads the address of an exception handler (REQ-MAC-002).
    fn load_vector(&mut self, bus: &mut impl Bus, vector: u32) -> u32 {
        let high = u32::from(bus.read_word(vector * 4));
        high << 16 | u32::from(bus.read_word(vector * 4 + 2))
    }

    /// Lets time pass without using the bus (REQ-MAC-001).
    fn idle(&mut self, cycles: u32) {
        self.cycles += cycles;
    }

    /// Reads the next word of the program (REQ-MAC-001).
    fn fetch(&mut self, bus: &mut impl Bus) -> Result<u16, Exception> {
        if !self.pc.is_multiple_of(2) {
            return Err(Exception::Address {
                address: self.pc,
                is_read: true,
                is_program: true,
            });
        }
        let word = bus.read_word(self.pc & ADDRESS_MASK);
        self.pc = self.pc.wrapping_add(2);
        self.cycles += 4;
        Ok(word)
    }

    /// Reads the next long word of the program (REQ-MAC-001).
    fn fetch_long(&mut self, bus: &mut impl Bus) -> Result<u32, Exception> {
        let high = u32::from(self.fetch(bus)?);
        Ok(high << 16 | u32::from(self.fetch(bus)?))
    }

    /// Continues at another address (REQ-MAC-001).
    ///
    /// An odd address is noticed at once, before the next instruction.
    fn jump(&mut self, address: u32) -> Result<(), Exception> {
        if !address.is_multiple_of(2) {
            return Err(Exception::Address {
                address,
                is_read: true,
                is_program: true,
            });
        }
        self.pc = address;
        Ok(())
    }

    /// Reads a value from memory (REQ-MAC-001).
    fn read(&mut self, bus: &mut impl Bus, address: u32, size: Size) -> Result<u32, Exception> {
        if size == Size::Byte {
            self.cycles += 4;
            return Ok(u32::from(bus.read_byte(address & ADDRESS_MASK)));
        }
        if !address.is_multiple_of(2) {
            self.cycles += 4;
            return Err(Exception::Address {
                address,
                is_read: true,
                is_program: false,
            });
        }
        self.cycles += 4;
        let word = u32::from(bus.read_word(address & ADDRESS_MASK));
        if size == Size::Word {
            return Ok(word);
        }
        self.cycles += 4;
        let low = bus.read_word(address.wrapping_add(2) & ADDRESS_MASK);
        Ok(word << 16 | u32::from(low))
    }

    /// Writes a value to memory (REQ-MAC-001).
    fn write(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        value: u32,
    ) -> Result<(), Exception> {
        if size == Size::Byte {
            self.cycles += 4;
            bus.write_byte(address & ADDRESS_MASK, value as u8);
            return Ok(());
        }
        if !address.is_multiple_of(2) {
            self.cycles += 4;
            return Err(Exception::Address {
                address,
                is_read: false,
                is_program: false,
            });
        }
        let mut address = address;
        if size == Size::Long {
            self.cycles += 4;
            bus.write_word(address & ADDRESS_MASK, (value >> 16) as u16);
            address = address.wrapping_add(2);
        }
        self.cycles += 4;
        bus.write_word(address & ADDRESS_MASK, value as u16);
        Ok(())
    }

    /// Puts a long word on the stack (REQ-MAC-001).
    fn push(&mut self, bus: &mut impl Bus, value: u32) -> Result<(), Exception> {
        self.a[7] = self.a[7].wrapping_sub(4);
        self.write(bus, self.a[7], Size::Long, value)
    }

    /// Takes a value from the stack (REQ-MAC-001).
    fn pop(&mut self, bus: &mut impl Bus, size: Size) -> Result<u32, Exception> {
        let value = self.read(bus, self.a[7], size)?;
        self.a[7] = self.a[7].wrapping_add(size.bytes());
        Ok(value)
    }
}
