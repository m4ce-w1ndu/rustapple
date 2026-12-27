//! The 6502 and 65C02 processors.
//!
//! The processor reaches everything else through the [`Bus`] trait, so it can
//! be tested against a plain array of bytes.

mod addressing;
mod arithmetic;
mod cmos;

use std::error::Error;
use std::fmt;

use addressing::{Access, Mode};
use arithmetic::Shift;

/// The processor's view of the rest of the machine (REQ-CORE-004).
pub trait Bus {
    /// Reads the byte at `address` (REQ-CORE-004, REQ-CORE-007).
    ///
    /// This takes `&mut self` because reading some Apple II addresses changes
    /// the state of the machine.
    fn read(&mut self, address: u16) -> u8;

    /// Writes `value` to `address` (REQ-CORE-004, REQ-CORE-007).
    fn write(&mut self, address: u16, value: u8);

    /// Reads a 16-bit value stored low byte first (REQ-CORE-004).
    ///
    /// The address of the second byte wraps from `$FFFF` to `$0000`.
    fn read_word(&mut self, address: u16) -> u16 {
        let low = self.read(address);
        let high = self.read(address.wrapping_add(1));
        u16::from_le_bytes([low, high])
    }
}

/// The processor status register, commonly called P (REQ-CORE-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    /// Set when an addition carries or a subtraction does not borrow.
    pub carry: bool,
    /// Set when the last result was zero.
    pub zero: bool,
    /// Set while maskable interrupts are blocked.
    pub interrupt_disable: bool,
    /// Set while arithmetic works in binary coded decimal.
    pub decimal: bool,
    /// Set when signed arithmetic overflows.
    pub overflow: bool,
    /// Copy of bit 7 of the last result.
    pub negative: bool,
}

impl Status {
    /// Sets the zero and negative flags from a result (REQ-CORE-001).
    ///
    /// Most instructions that load or compute a value do this.
    fn set_zero_negative(&mut self, value: u8) {
        self.zero = value == 0;
        self.negative = value & 0x80 != 0;
    }

    /// Packs the flags into the byte that is pushed on the stack
    /// (REQ-CORE-001).
    ///
    /// Bit 5 has no flag and is always set. Bit 4 is not stored in the chip
    /// either. It only tells a handler whether BRK or PHP pushed the byte, and
    /// not a hardware interrupt.
    fn to_byte(self, from_instruction: bool) -> u8 {
        u8::from(self.carry)
            | u8::from(self.zero) << 1
            | u8::from(self.interrupt_disable) << 2
            | u8::from(self.decimal) << 3
            | u8::from(from_instruction) << 4
            | 1 << 5
            | u8::from(self.overflow) << 6
            | u8::from(self.negative) << 7
    }

    /// Returns the flags as one byte, for display (REQ-DEBUG-004).
    pub fn bits(self) -> u8 {
        self.to_byte(true)
    }

    /// Unpacks the flags from a byte pulled off the stack (REQ-CORE-001).
    fn from_byte(byte: u8) -> Self {
        Self {
            carry: byte & 0x01 != 0,
            zero: byte & 0x02 != 0,
            interrupt_disable: byte & 0x04 != 0,
            decimal: byte & 0x08 != 0,
            overflow: byte & 0x40 != 0,
            negative: byte & 0x80 != 0,
        }
    }
}

/// The processor models used in the Apple II family (REQ-CORE-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CpuVariant {
    /// The original NMOS 6502, found in the Apple II, II Plus and early IIe.
    #[default]
    Nmos6502,
    /// The CMOS 65C02, found in the enhanced Apple IIe.
    Cmos65C02,
}

/// Address of the vector that holds the first instruction's address.
const RESET_VECTOR: u16 = 0xFFFC;

/// Address of the vector used by BRK and maskable interrupts.
const INTERRUPT_VECTOR: u16 = 0xFFFE;

/// Start of the page that holds the stack.
const STACK_PAGE: u16 = 0x0100;

/// Cycles from the end of a reset to the first instruction.
const RESET_CYCLES: u32 = 7;

/// The registers and state of the processor (REQ-CORE-001).
///
/// Registers are public so that tests and debuggers can inspect and set them.
#[derive(Debug, Clone)]
pub struct Cpu {
    variant: CpuVariant,
    /// The accumulator, A.
    pub a: u8,
    /// The X index register.
    pub x: u8,
    /// The Y index register.
    pub y: u8,
    /// The stack pointer, an offset into page one.
    pub sp: u8,
    /// The program counter.
    pub pc: u16,
    /// The status register, P.
    pub status: Status,
}

impl Cpu {
    /// Creates a processor of the given variant (REQ-CORE-001).
    ///
    /// Call [`Cpu::reset`] before running it, since the program counter is
    /// not valid until the reset vector has been read.
    pub fn new(variant: CpuVariant) -> Self {
        Self {
            variant,
            a: 0,
            x: 0,
            y: 0,
            sp: 0,
            pc: 0,
            status: Status::default(),
        }
    }

    /// Returns which processor this is (REQ-CORE-001, REQ-DEBUG-002).
    pub fn variant(&self) -> CpuVariant {
        self.variant
    }

    /// Says whether this is the 65C02 (REQ-CORE-001).
    fn is_cmos(&self) -> bool {
        self.variant == CpuVariant::Cmos65C02
    }

    /// Resets the processor and returns the cycles used (REQ-CORE-002,
    /// REQ-CORE-003).
    ///
    /// A, X and Y keep their values, as they do on the chip.
    pub fn reset(&mut self, bus: &mut impl Bus) -> u32 {
        // Internally a reset is an interrupt whose three stack writes are
        // turned into reads. Nothing is stored, but the pointer still moves.
        self.sp = self.sp.wrapping_sub(3);
        self.status.interrupt_disable = true;
        // The NMOS chip leaves decimal mode as it was, so ROMs have to clear
        // it themselves. The CMOS chip clears it here.
        if self.is_cmos() {
            self.status.decimal = false;
        }
        self.pc = bus.read_word(RESET_VECTOR);
        RESET_CYCLES
    }

    /// Executes one instruction and returns the cycles it took
    /// (REQ-CORE-001, REQ-CORE-002).
    ///
    /// # Errors
    ///
    /// Returns [`CpuError::UnsupportedOpcode`] if the opcode is not supported.
    /// The program counter then still points at that opcode (REQ-CORE-012).
    pub fn step(&mut self, bus: &mut impl Bus) -> Result<u32, CpuError> {
        let address = self.pc;
        let opcode = bus.read(address);
        self.pc = address.wrapping_add(1);

        let cycles = match opcode {
            // NOP
            0xEA => 2,
            // LDA
            0xA9 => self.lda(bus, Mode::Immediate),
            0xA5 => self.lda(bus, Mode::ZeroPage),
            0xB5 => self.lda(bus, Mode::ZeroPageX),
            0xAD => self.lda(bus, Mode::Absolute),
            0xBD => self.lda(bus, Mode::AbsoluteX),
            0xB9 => self.lda(bus, Mode::AbsoluteY),
            0xA1 => self.lda(bus, Mode::IndexedIndirect),
            0xB1 => self.lda(bus, Mode::IndirectIndexed),
            // LDX
            0xA2 => self.ldx(bus, Mode::Immediate),
            0xA6 => self.ldx(bus, Mode::ZeroPage),
            0xB6 => self.ldx(bus, Mode::ZeroPageY),
            0xAE => self.ldx(bus, Mode::Absolute),
            0xBE => self.ldx(bus, Mode::AbsoluteY),
            // LDY
            0xA0 => self.ldy(bus, Mode::Immediate),
            0xA4 => self.ldy(bus, Mode::ZeroPage),
            0xB4 => self.ldy(bus, Mode::ZeroPageX),
            0xAC => self.ldy(bus, Mode::Absolute),
            0xBC => self.ldy(bus, Mode::AbsoluteX),
            // STA
            0x85 => self.store(bus, Mode::ZeroPage, self.a),
            0x95 => self.store(bus, Mode::ZeroPageX, self.a),
            0x8D => self.store(bus, Mode::Absolute, self.a),
            0x9D => self.store(bus, Mode::AbsoluteX, self.a),
            0x99 => self.store(bus, Mode::AbsoluteY, self.a),
            0x81 => self.store(bus, Mode::IndexedIndirect, self.a),
            0x91 => self.store(bus, Mode::IndirectIndexed, self.a),
            // STX and STY
            0x86 => self.store(bus, Mode::ZeroPage, self.x),
            0x96 => self.store(bus, Mode::ZeroPageY, self.x),
            0x8E => self.store(bus, Mode::Absolute, self.x),
            0x84 => self.store(bus, Mode::ZeroPage, self.y),
            0x94 => self.store(bus, Mode::ZeroPageX, self.y),
            0x8C => self.store(bus, Mode::Absolute, self.y),
            // JMP to an absolute address
            0x4C => {
                self.pc = self.fetch_word(bus);
                3
            }
            // BNE
            0xD0 => self.branch(bus, !self.status.zero),
            // Register transfers
            0xAA => self.set_x(self.a),
            0xA8 => self.set_y(self.a),
            0x8A => self.set_a(self.x),
            0x98 => self.set_a(self.y),
            0xBA => self.set_x(self.sp),
            // TXS is the only transfer that leaves the flags alone.
            0x9A => {
                self.sp = self.x;
                2
            }
            // INX, INY, DEX and DEY
            0xE8 => self.set_x(self.x.wrapping_add(1)),
            0xC8 => self.set_y(self.y.wrapping_add(1)),
            0xCA => self.set_x(self.x.wrapping_sub(1)),
            0x88 => self.set_y(self.y.wrapping_sub(1)),
            // CLC, SEC, CLI, SEI, CLV, CLD and SED
            0x18 => set_flag(&mut self.status.carry, false),
            0x38 => set_flag(&mut self.status.carry, true),
            0x58 => set_flag(&mut self.status.interrupt_disable, false),
            0x78 => set_flag(&mut self.status.interrupt_disable, true),
            0xB8 => set_flag(&mut self.status.overflow, false),
            0xD8 => set_flag(&mut self.status.decimal, false),
            0xF8 => set_flag(&mut self.status.decimal, true),
            // BPL, BMI, BVC, BVS, BCC, BCS and BEQ
            0x10 => self.branch(bus, !self.status.negative),
            0x30 => self.branch(bus, self.status.negative),
            0x50 => self.branch(bus, !self.status.overflow),
            0x70 => self.branch(bus, self.status.overflow),
            0x90 => self.branch(bus, !self.status.carry),
            0xB0 => self.branch(bus, self.status.carry),
            0xF0 => self.branch(bus, self.status.zero),
            // PHA, PLA, PHP and PLP
            0x48 => {
                self.push(bus, self.a);
                3
            }
            0x68 => {
                let value = self.pull(bus);
                self.set_a(value) + 2
            }
            0x08 => {
                self.push(bus, self.status.to_byte(true));
                3
            }
            0x28 => {
                self.status = Status::from_byte(self.pull(bus));
                4
            }
            // JMP through a pointer, JSR, RTS, BRK and RTI
            0x6C => self.jmp_indirect(bus),
            0x20 => self.jsr(bus),
            0x60 => {
                self.pc = self.pull_word(bus).wrapping_add(1);
                6
            }
            0x00 => self.brk(bus),
            0x40 => {
                self.status = Status::from_byte(self.pull(bus));
                self.pc = self.pull_word(bus);
                6
            }
            // ORA
            0x09 => self.ora(bus, Mode::Immediate),
            0x05 => self.ora(bus, Mode::ZeroPage),
            0x15 => self.ora(bus, Mode::ZeroPageX),
            0x0D => self.ora(bus, Mode::Absolute),
            0x1D => self.ora(bus, Mode::AbsoluteX),
            0x19 => self.ora(bus, Mode::AbsoluteY),
            0x01 => self.ora(bus, Mode::IndexedIndirect),
            0x11 => self.ora(bus, Mode::IndirectIndexed),
            // AND
            0x29 => self.and(bus, Mode::Immediate),
            0x25 => self.and(bus, Mode::ZeroPage),
            0x35 => self.and(bus, Mode::ZeroPageX),
            0x2D => self.and(bus, Mode::Absolute),
            0x3D => self.and(bus, Mode::AbsoluteX),
            0x39 => self.and(bus, Mode::AbsoluteY),
            0x21 => self.and(bus, Mode::IndexedIndirect),
            0x31 => self.and(bus, Mode::IndirectIndexed),
            // EOR
            0x49 => self.eor(bus, Mode::Immediate),
            0x45 => self.eor(bus, Mode::ZeroPage),
            0x55 => self.eor(bus, Mode::ZeroPageX),
            0x4D => self.eor(bus, Mode::Absolute),
            0x5D => self.eor(bus, Mode::AbsoluteX),
            0x59 => self.eor(bus, Mode::AbsoluteY),
            0x41 => self.eor(bus, Mode::IndexedIndirect),
            0x51 => self.eor(bus, Mode::IndirectIndexed),
            // BIT
            0x24 => self.bit(bus, Mode::ZeroPage),
            0x2C => self.bit(bus, Mode::Absolute),
            // CMP
            0xC9 => self.compare(bus, Mode::Immediate, self.a),
            0xC5 => self.compare(bus, Mode::ZeroPage, self.a),
            0xD5 => self.compare(bus, Mode::ZeroPageX, self.a),
            0xCD => self.compare(bus, Mode::Absolute, self.a),
            0xDD => self.compare(bus, Mode::AbsoluteX, self.a),
            0xD9 => self.compare(bus, Mode::AbsoluteY, self.a),
            0xC1 => self.compare(bus, Mode::IndexedIndirect, self.a),
            0xD1 => self.compare(bus, Mode::IndirectIndexed, self.a),
            // CPX and CPY
            0xE0 => self.compare(bus, Mode::Immediate, self.x),
            0xE4 => self.compare(bus, Mode::ZeroPage, self.x),
            0xEC => self.compare(bus, Mode::Absolute, self.x),
            0xC0 => self.compare(bus, Mode::Immediate, self.y),
            0xC4 => self.compare(bus, Mode::ZeroPage, self.y),
            0xCC => self.compare(bus, Mode::Absolute, self.y),
            // ADC
            0x69 => self.adc(bus, Mode::Immediate),
            0x65 => self.adc(bus, Mode::ZeroPage),
            0x75 => self.adc(bus, Mode::ZeroPageX),
            0x6D => self.adc(bus, Mode::Absolute),
            0x7D => self.adc(bus, Mode::AbsoluteX),
            0x79 => self.adc(bus, Mode::AbsoluteY),
            0x61 => self.adc(bus, Mode::IndexedIndirect),
            0x71 => self.adc(bus, Mode::IndirectIndexed),
            // SBC
            0xE9 => self.sbc(bus, Mode::Immediate),
            0xE5 => self.sbc(bus, Mode::ZeroPage),
            0xF5 => self.sbc(bus, Mode::ZeroPageX),
            0xED => self.sbc(bus, Mode::Absolute),
            0xFD => self.sbc(bus, Mode::AbsoluteX),
            0xF9 => self.sbc(bus, Mode::AbsoluteY),
            0xE1 => self.sbc(bus, Mode::IndexedIndirect),
            0xF1 => self.sbc(bus, Mode::IndirectIndexed),
            // ASL
            0x0A => self.shift_a(Shift::Asl),
            0x06 => self.shift(bus, Mode::ZeroPage, Shift::Asl),
            0x16 => self.shift(bus, Mode::ZeroPageX, Shift::Asl),
            0x0E => self.shift(bus, Mode::Absolute, Shift::Asl),
            0x1E => self.shift(bus, Mode::AbsoluteX, Shift::Asl),
            // LSR
            0x4A => self.shift_a(Shift::Lsr),
            0x46 => self.shift(bus, Mode::ZeroPage, Shift::Lsr),
            0x56 => self.shift(bus, Mode::ZeroPageX, Shift::Lsr),
            0x4E => self.shift(bus, Mode::Absolute, Shift::Lsr),
            0x5E => self.shift(bus, Mode::AbsoluteX, Shift::Lsr),
            // ROL
            0x2A => self.shift_a(Shift::Rol),
            0x26 => self.shift(bus, Mode::ZeroPage, Shift::Rol),
            0x36 => self.shift(bus, Mode::ZeroPageX, Shift::Rol),
            0x2E => self.shift(bus, Mode::Absolute, Shift::Rol),
            0x3E => self.shift(bus, Mode::AbsoluteX, Shift::Rol),
            // ROR
            0x6A => self.shift_a(Shift::Ror),
            0x66 => self.shift(bus, Mode::ZeroPage, Shift::Ror),
            0x76 => self.shift(bus, Mode::ZeroPageX, Shift::Ror),
            0x6E => self.shift(bus, Mode::Absolute, Shift::Ror),
            0x7E => self.shift(bus, Mode::AbsoluteX, Shift::Ror),
            // INC
            0xE6 => self.add_to_memory(bus, Mode::ZeroPage, 1),
            0xF6 => self.add_to_memory(bus, Mode::ZeroPageX, 1),
            0xEE => self.add_to_memory(bus, Mode::Absolute, 1),
            0xFE => self.add_to_memory(bus, Mode::AbsoluteX, 1),
            // DEC
            0xC6 => self.add_to_memory(bus, Mode::ZeroPage, 0xFF),
            0xD6 => self.add_to_memory(bus, Mode::ZeroPageX, 0xFF),
            0xCE => self.add_to_memory(bus, Mode::Absolute, 0xFF),
            0xDE => self.add_to_memory(bus, Mode::AbsoluteX, 0xFF),
            _ => match self.step_cmos(bus, opcode) {
                Some(cycles) => cycles,
                None => {
                    self.pc = address;
                    return Err(CpuError::UnsupportedOpcode { opcode, address });
                }
            },
        };
        Ok(cycles)
    }

    /// Fetches the byte after the opcode and moves past it (REQ-CORE-001).
    fn fetch_byte(&mut self, bus: &mut impl Bus) -> u8 {
        let value = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    /// Fetches a 16-bit operand and moves past it (REQ-CORE-001).
    fn fetch_word(&mut self, bus: &mut impl Bus) -> u16 {
        let value = bus.read_word(self.pc);
        self.pc = self.pc.wrapping_add(2);
        value
    }

    /// Completes a relative branch and returns its cycles (REQ-CORE-001,
    /// REQ-CORE-002).
    ///
    /// A branch costs two cycles, one more if it is taken, and another if the
    /// target is on a different page from the next instruction.
    fn branch(&mut self, bus: &mut impl Bus, taken: bool) -> u32 {
        // The offset is signed, so a branch can go back as well as forward.
        let offset = self.fetch_byte(bus).cast_signed();
        if !taken {
            return 2;
        }
        let next = self.pc;
        self.pc = next.wrapping_add_signed(i16::from(offset));
        let crosses_page = next & 0xFF00 != self.pc & 0xFF00;
        3 + u32::from(crosses_page)
    }

    /// Reads the operand and returns it with the instruction's cycles
    /// (REQ-CORE-001, REQ-CORE-002).
    fn load(&mut self, bus: &mut impl Bus, mode: Mode) -> (u8, u32) {
        let (address, cycles) = self.operand(bus, mode, Access::Read);
        (bus.read(address), cycles)
    }

    /// Writes a register to memory: STA, STX and STY (REQ-CORE-001).
    fn store(&mut self, bus: &mut impl Bus, mode: Mode, value: u8) -> u32 {
        let (address, cycles) = self.operand(bus, mode, Access::Write);
        bus.write(address, value);
        cycles
    }

    /// Loads A from memory (REQ-CORE-001).
    fn lda(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.a = value;
        self.status.set_zero_negative(value);
        cycles
    }

    /// Loads X from memory (REQ-CORE-001).
    fn ldx(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.x = value;
        self.status.set_zero_negative(value);
        cycles
    }

    /// Loads Y from memory (REQ-CORE-001).
    fn ldy(&mut self, bus: &mut impl Bus, mode: Mode) -> u32 {
        let (value, cycles) = self.load(bus, mode);
        self.y = value;
        self.status.set_zero_negative(value);
        cycles
    }

    /// Completes a two-cycle instruction whose result goes to A
    /// (REQ-CORE-001).
    fn set_a(&mut self, value: u8) -> u32 {
        self.a = value;
        self.status.set_zero_negative(value);
        2
    }

    /// Completes a two-cycle instruction whose result goes to X
    /// (REQ-CORE-001).
    fn set_x(&mut self, value: u8) -> u32 {
        self.x = value;
        self.status.set_zero_negative(value);
        2
    }

    /// Completes a two-cycle instruction whose result goes to Y
    /// (REQ-CORE-001).
    fn set_y(&mut self, value: u8) -> u32 {
        self.y = value;
        self.status.set_zero_negative(value);
        2
    }

    /// Pushes a byte on the stack (REQ-CORE-001).
    fn push(&mut self, bus: &mut impl Bus, value: u8) {
        bus.write(STACK_PAGE | u16::from(self.sp), value);
        self.sp = self.sp.wrapping_sub(1);
    }

    /// Pulls a byte off the stack (REQ-CORE-001).
    fn pull(&mut self, bus: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(STACK_PAGE | u16::from(self.sp))
    }

    /// Pushes a 16-bit value, high byte first (REQ-CORE-001).
    fn push_word(&mut self, bus: &mut impl Bus, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
    }

    /// Pulls a 16-bit value, low byte first (REQ-CORE-001).
    fn pull_word(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.pull(bus);
        let high = self.pull(bus);
        u16::from_le_bytes([low, high])
    }

    /// Calls a subroutine: JSR (REQ-CORE-001).
    ///
    /// The address pushed is that of the instruction's last byte, one less
    /// than where execution will continue. RTS makes up for it.
    fn jsr(&mut self, bus: &mut impl Bus) -> u32 {
        let target = self.fetch_word(bus);
        self.push_word(bus, self.pc.wrapping_sub(1));
        self.pc = target;
        6
    }

    /// Jumps through a pointer: JMP (abs) (REQ-CORE-001, REQ-CORE-002).
    ///
    /// The NMOS chip does not carry into the high byte while reading the
    /// pointer, so one at `$xxFF` takes its second byte from `$xx00`. The
    /// 65C02 fixed this and needs one more cycle.
    fn jmp_indirect(&mut self, bus: &mut impl Bus) -> u32 {
        let pointer = self.fetch_word(bus);
        if self.is_cmos() {
            self.pc = bus.read_word(pointer);
            return 6;
        }
        let second = (pointer & 0xFF00) | (pointer.wrapping_add(1) & 0x00FF);
        self.pc = u16::from_le_bytes([bus.read(pointer), bus.read(second)]);
        5
    }

    /// Runs a software interrupt: BRK (REQ-CORE-001).
    ///
    /// BRK skips the byte after it, which programs can use as a parameter.
    fn brk(&mut self, bus: &mut impl Bus) -> u32 {
        self.push_word(bus, self.pc.wrapping_add(1));
        self.push(bus, self.status.to_byte(true));
        self.status.interrupt_disable = true;
        if self.is_cmos() {
            self.status.decimal = false;
        }
        self.pc = bus.read_word(INTERRUPT_VECTOR);
        7
    }
}

/// The reason the processor could not continue (REQ-CORE-012).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuError {
    /// The emulator does not support this opcode.
    UnsupportedOpcode {
        /// The opcode that was fetched.
        opcode: u8,
        /// The address it was fetched from.
        address: u16,
    },
}

impl fmt::Display for CpuError {
    /// Describes the fault with its opcode and address (REQ-CORE-012).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedOpcode { opcode, address } => {
                write!(f, "unsupported opcode ${opcode:02X} at ${address:04X}")
            }
        }
    }
}

impl Error for CpuError {}

/// Completes an instruction that only changes one flag (REQ-CORE-001).
fn set_flag(flag: &mut bool, value: bool) -> u32 {
    *flag = value;
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus with 64K of plain RAM and no devices.
    pub(super) struct FlatBus(pub(super) Vec<u8>);

    impl Bus for FlatBus {
        /// Returns the stored byte (REQ-MAINT-002).
        fn read(&mut self, address: u16) -> u8 {
            self.0[usize::from(address)]
        }

        /// Stores the byte (REQ-MAINT-002).
        fn write(&mut self, address: u16, value: u8) {
            self.0[usize::from(address)] = value;
        }
    }

    /// Checks byte order and address wrapping of word reads (REQ-CORE-004).
    #[test]
    fn words_are_little_endian_and_wrap() {
        let mut bus = FlatBus(vec![0; 0x1_0000]);
        bus.write(0xFFFF, 0x34);
        bus.write(0x0000, 0x12);
        assert_eq!(bus.read_word(0xFFFF), 0x1234);
    }

    /// Checks the zero and negative flags for zero, positive and negative
    /// values (REQ-CORE-001).
    #[test]
    fn flags_follow_the_result() {
        for (value, zero, negative) in [(0, true, false), (1, false, false), (0x80, false, true)] {
            let mut status = Status::default();
            status.set_zero_negative(value);
            assert_eq!((status.zero, status.negative), (zero, negative));
        }
    }

    /// Checks the vector, stack pointer and interrupt flag after a reset
    /// (REQ-CORE-003).
    #[test]
    fn reset_follows_the_vector() {
        let mut bus = FlatBus(vec![0; 0x1_0000]);
        bus.write(0xFFFC, 0x62);
        bus.write(0xFFFD, 0xFA);
        let mut cpu = Cpu::new(CpuVariant::Nmos6502);

        assert_eq!(cpu.reset(&mut bus), 7);
        assert_eq!((cpu.pc, cpu.sp), (0xFA62, 0xFD));
        assert!(cpu.status.interrupt_disable);
    }

    /// Checks that only the 65C02 leaves decimal mode on reset
    /// (REQ-CORE-001, REQ-CORE-003).
    #[test]
    fn reset_clears_decimal_mode_on_cmos_only() {
        for (variant, expected) in [(CpuVariant::Nmos6502, true), (CpuVariant::Cmos65C02, false)] {
            let mut cpu = Cpu::new(variant);
            cpu.status.decimal = true;
            cpu.reset(&mut FlatBus(vec![0; 0x1_0000]));
            assert_eq!(cpu.status.decimal, expected);
        }
    }

    /// Returns a processor about to run `program` from `$0300`, and its bus
    /// (REQ-MAINT-002).
    pub(super) fn prepare(program: &[u8]) -> (Cpu, FlatBus) {
        let mut bus = FlatBus(vec![0; 0x1_0000]);
        bus.0[0x0300..0x0300 + program.len()].copy_from_slice(program);
        let mut cpu = Cpu::new(CpuVariant::Nmos6502);
        cpu.pc = 0x0300;
        (cpu, bus)
    }

    /// Checks that NOP only moves the program counter (REQ-CORE-001,
    /// REQ-CORE-002).
    #[test]
    fn nop_takes_two_cycles() {
        let (mut cpu, mut bus) = prepare(&[0xEA]);
        assert_eq!(cpu.step(&mut bus), Ok(2));
        assert_eq!(cpu.pc, 0x0301);
    }

    /// Checks that an unsupported opcode is reported and not skipped
    /// (REQ-CORE-012).
    #[test]
    fn unsupported_opcode_stops_the_processor() {
        let (mut cpu, mut bus) = prepare(&[0x02]);
        let error = cpu.step(&mut bus).unwrap_err();
        assert_eq!(error.to_string(), "unsupported opcode $02 at $0300");
        assert_eq!(cpu.pc, 0x0300);
    }

    /// Checks that immediate loads set the register and flags
    /// (REQ-CORE-001, REQ-CORE-002).
    #[test]
    fn immediate_loads() {
        let (mut cpu, mut bus) = prepare(&[0xA9, 0x80, 0xA2, 0x00]);
        assert_eq!(cpu.step(&mut bus), Ok(2));
        assert_eq!(cpu.a, 0x80);
        assert!(cpu.status.negative);

        cpu.x = 0xFF;
        assert_eq!(cpu.step(&mut bus), Ok(2));
        assert_eq!(cpu.x, 0);
        assert!(cpu.status.zero);
    }

    /// Checks that a byte can be copied through the accumulator
    /// (REQ-CORE-001, REQ-CORE-002).
    #[test]
    fn absolute_load_and_store() {
        let (mut cpu, mut bus) = prepare(&[0xAD, 0x00, 0x20, 0x8D, 0x01, 0x20]);
        bus.write(0x2000, 0x42);
        assert_eq!(cpu.step(&mut bus), Ok(4));
        assert_eq!(cpu.step(&mut bus), Ok(4));
        assert_eq!(bus.read(0x2001), 0x42);
    }

    /// Checks that INX wraps from `$FF` to zero and sets the zero flag
    /// (REQ-CORE-001).
    #[test]
    fn inx_wraps() {
        let (mut cpu, mut bus) = prepare(&[0xE8]);
        cpu.x = 0xFF;
        assert_eq!(cpu.step(&mut bus), Ok(2));
        assert_eq!(cpu.x, 0);
        assert!(cpu.status.zero);
    }

    /// Checks that JMP continues at its operand (REQ-CORE-001,
    /// REQ-CORE-002).
    #[test]
    fn jump_goes_to_the_operand() {
        let (mut cpu, mut bus) = prepare(&[0x4C, 0x00, 0xC6]);
        assert_eq!(cpu.step(&mut bus), Ok(3));
        assert_eq!(cpu.pc, 0xC600);
    }

    /// Checks the target and cycle count of a branch in its three cases
    /// (REQ-CORE-001, REQ-CORE-002).
    #[test]
    fn branch_timing_depends_on_the_target() {
        // The next instruction is at $0302. An offset of $FD goes back three
        // bytes, which lands on page two.
        for (offset, zero, pc, cycles) in [
            (0x10, true, 0x0302, 2),
            (0x10, false, 0x0312, 3),
            (0xFD, false, 0x02FF, 4),
        ] {
            let (mut cpu, mut bus) = prepare(&[0xD0, offset]);
            cpu.status.zero = zero;
            assert_eq!(cpu.step(&mut bus), Ok(cycles));
            assert_eq!(cpu.pc, pc);
        }
    }

    /// Checks where each indexed mode reads from and what it costs
    /// (REQ-CORE-001, REQ-CORE-002).
    #[test]
    fn indexed_modes_find_their_operand() {
        // X is 4 and Y is $80. The pointer at $24 holds $20C0.
        for (program, address, cycles) in [
            (vec![0xB5, 0xFE], 0x0002, 4),       // zp,X wraps in page zero
            (vec![0xBD, 0x00, 0x20], 0x2004, 4), // abs,X
            (vec![0xB9, 0xC0, 0x20], 0x2140, 5), // abs,Y crossing a page
            (vec![0xA1, 0x20], 0x20C0, 6),       // (zp,X)
            (vec![0xB1, 0x24], 0x2140, 6),       // (zp),Y crossing a page
        ] {
            let (mut cpu, mut bus) = prepare(&program);
            (cpu.x, cpu.y) = (0x04, 0x80);
            bus.write(0x0024, 0xC0);
            bus.write(0x0025, 0x20);
            bus.write(address, 0x5A);
            assert_eq!(cpu.step(&mut bus), Ok(cycles));
            assert_eq!(cpu.a, 0x5A);
        }
    }

    /// Checks that an indexed store costs the same with or without a page
    /// crossing (REQ-CORE-002).
    #[test]
    fn indexed_store_has_fixed_timing() {
        for low in [0x00, 0xFF] {
            let (mut cpu, mut bus) = prepare(&[0x9D, low, 0x20]);
            cpu.x = 1;
            cpu.a = 7;
            assert_eq!(cpu.step(&mut bus), Ok(5));
            assert_eq!(bus.read(0x2001 + u16::from(low)), 7);
        }
    }

    /// Checks that TXS keeps the flags and TSX sets them (REQ-CORE-001).
    #[test]
    fn stack_pointer_transfers() {
        let (mut cpu, mut bus) = prepare(&[0x9A, 0xBA]);
        cpu.x = 0;
        cpu.step(&mut bus).unwrap();
        assert!(!cpu.status.zero);
        cpu.step(&mut bus).unwrap();
        assert!(cpu.status.zero);
    }

    /// Checks that each branch follows its own flag, using the flag
    /// instructions where they exist (REQ-CORE-001).
    #[test]
    fn branches_follow_their_flags() {
        // SEC, BCS +0, CLC, BCC +0, CLV, BVC +0
        let (mut cpu, mut bus) = prepare(&[0x38, 0xB0, 0, 0x18, 0x90, 0, 0xB8, 0x50, 0]);
        for _ in 0..3 {
            assert_eq!(cpu.step(&mut bus), Ok(2));
            assert_eq!(cpu.step(&mut bus), Ok(3));
        }
    }

    /// Checks that the flags survive a trip through the stack
    /// (REQ-CORE-001).
    #[test]
    fn status_survives_push_and_pull() {
        let (mut cpu, mut bus) = prepare(&[0x08, 0x28]);
        let before = Status {
            carry: true,
            negative: true,
            decimal: true,
            ..Status::default()
        };
        cpu.status = before;
        cpu.sp = 0x00;
        assert_eq!(cpu.step(&mut bus), Ok(3));
        assert_eq!(bus.read(0x0100), 0b1011_1001);
        // The pointer wraps, so the stack never leaves page one.
        assert_eq!(cpu.sp, 0xFF);
        cpu.status = Status::default();
        assert_eq!(cpu.step(&mut bus), Ok(4));
        assert_eq!(cpu.status, before);
    }

    /// Checks that a subroutine returns to the next instruction
    /// (REQ-CORE-001, REQ-CORE-002).
    #[test]
    fn subroutine_returns_after_the_call() {
        let (mut cpu, mut bus) = prepare(&[0x20, 0x00, 0x20]);
        bus.write(0x2000, 0x60);
        cpu.sp = 0xFF;
        assert_eq!(cpu.step(&mut bus), Ok(6));
        assert_eq!(cpu.pc, 0x2000);
        assert_eq!(cpu.step(&mut bus), Ok(6));
        assert_eq!((cpu.pc, cpu.sp), (0x0303, 0xFF));
    }

    /// Checks the page wrap of indirect jumps on both chips (REQ-CORE-001).
    #[test]
    fn indirect_jump_wraps_on_nmos_only() {
        for (variant, target) in [
            (CpuVariant::Nmos6502, 0x1234),
            (CpuVariant::Cmos65C02, 0x5634),
        ] {
            let (mut cpu, mut bus) = prepare(&[0x6C, 0xFF, 0x20]);
            cpu.variant = variant;
            bus.write(0x20FF, 0x34);
            bus.write(0x2000, 0x12);
            bus.write(0x2100, 0x56);
            cpu.step(&mut bus).unwrap();
            assert_eq!(cpu.pc, target);
        }
    }

    /// Checks that RTI undoes BRK and lands past the parameter byte
    /// (REQ-CORE-001).
    #[test]
    fn interrupt_round_trip() {
        let (mut cpu, mut bus) = prepare(&[0x00]);
        bus.write(0xFFFF, 0x20);
        bus.write(0x2000, 0x40);
        cpu.status.carry = true;
        assert_eq!(cpu.step(&mut bus), Ok(7));
        assert!(cpu.status.interrupt_disable);
        assert_eq!(cpu.step(&mut bus), Ok(6));
        assert_eq!(cpu.pc, 0x0302);
        assert!(cpu.status.carry && !cpu.status.interrupt_disable);
    }
}
