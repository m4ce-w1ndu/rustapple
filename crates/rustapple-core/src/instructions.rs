//! The instruction set of the 6502 and 65C02, described as data.
//!
//! The processor itself does not use this table. It serves the tools around it,
//! and a test makes sure that the two agree.

use crate::cpu::CpuVariant;

/// How an instruction names its operand (REQ-DEBUG-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressMode {
    /// There is no operand.
    Implied,
    /// The operand is the accumulator, as in `ASL A`.
    Accumulator,
    /// The operand itself, as in `LDA #$01`.
    Immediate,
    /// An address in page zero.
    ZeroPage,
    /// An address in page zero plus X.
    ZeroPageX,
    /// An address in page zero plus Y.
    ZeroPageY,
    /// A full address.
    Absolute,
    /// A full address plus X.
    AbsoluteX,
    /// A full address plus Y.
    AbsoluteY,
    /// A pointer at a full address, as in `JMP ($1234)`.
    Indirect,
    /// A pointer at a full address plus X, as in `JMP ($1234,X)`.
    AbsoluteIndexedIndirect,
    /// A pointer in page zero, found by adding X, as in `LDA ($12,X)`.
    IndexedIndirect,
    /// A pointer in page zero, with Y added to its value, as in `LDA ($12),Y`.
    IndirectIndexed,
    /// A pointer in page zero, as in `LDA ($12)`.
    ZeroPageIndirect,
    /// The distance to a branch target.
    Relative,
}

impl AddressMode {
    /// Returns the bytes that follow the opcode (REQ-DEBUG-001).
    pub fn operand_size(self) -> u16 {
        match self {
            Self::Implied | Self::Accumulator => 0,
            Self::Absolute
            | Self::AbsoluteX
            | Self::AbsoluteY
            | Self::Indirect
            | Self::AbsoluteIndexedIndirect => 2,
            _ => 1,
        }
    }
}

/// One opcode's instruction and addressing mode (REQ-DEBUG-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instruction {
    /// The three letters that name the instruction.
    pub mnemonic: &'static str,
    /// How the operand is given.
    pub mode: AddressMode,
}

impl Instruction {
    /// Returns the length with the opcode, in bytes (REQ-DEBUG-001).
    pub fn size(self) -> u16 {
        1 + self.mode.operand_size()
    }
}

/// What an instruction does, for people who are learning (REQ-DEBUG-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Description {
    /// The three letters that name the instruction.
    pub mnemonic: &'static str,
    /// One sentence about its effect.
    pub summary: &'static str,
    /// The flags it changes, as letters of the status register.
    pub flags: &'static str,
}

/// An entry of the tables below: a name and its opcodes.
type Row = (&'static str, &'static [(AddressMode, u8)]);

use AddressMode::{
    Absolute as Abs, AbsoluteIndexedIndirect as Aix, AbsoluteX as Abx, AbsoluteY as Aby,
    Accumulator as Acc, Immediate as Imm, Implied as Imp, IndexedIndirect as Izx, Indirect as Ind,
    IndirectIndexed as Izy, Relative as Rel, ZeroPage as Zp, ZeroPageIndirect as Izp,
    ZeroPageX as Zpx, ZeroPageY as Zpy,
};

/// The instructions that both processors have.
#[rustfmt::skip]
const COMMON: &[Row] = &[
    ("ADC", &[(Izx, 0x61), (Zp, 0x65), (Imm, 0x69), (Abs, 0x6D), (Izy, 0x71), (Zpx, 0x75), (Aby, 0x79), (Abx, 0x7D)]),
    ("AND", &[(Izx, 0x21), (Zp, 0x25), (Imm, 0x29), (Abs, 0x2D), (Izy, 0x31), (Zpx, 0x35), (Aby, 0x39), (Abx, 0x3D)]),
    ("ASL", &[(Zp, 0x06), (Acc, 0x0A), (Abs, 0x0E), (Zpx, 0x16), (Abx, 0x1E)]),
    ("BCC", &[(Rel, 0x90)]),
    ("BCS", &[(Rel, 0xB0)]),
    ("BEQ", &[(Rel, 0xF0)]),
    ("BIT", &[(Zp, 0x24), (Abs, 0x2C)]),
    ("BMI", &[(Rel, 0x30)]),
    ("BNE", &[(Rel, 0xD0)]),
    ("BPL", &[(Rel, 0x10)]),
    ("BRK", &[(Imp, 0x00)]),
    ("BVC", &[(Rel, 0x50)]),
    ("BVS", &[(Rel, 0x70)]),
    ("CLC", &[(Imp, 0x18)]),
    ("CLD", &[(Imp, 0xD8)]),
    ("CLI", &[(Imp, 0x58)]),
    ("CLV", &[(Imp, 0xB8)]),
    ("CMP", &[(Izx, 0xC1), (Zp, 0xC5), (Imm, 0xC9), (Abs, 0xCD), (Izy, 0xD1), (Zpx, 0xD5), (Aby, 0xD9), (Abx, 0xDD)]),
    ("CPX", &[(Imm, 0xE0), (Zp, 0xE4), (Abs, 0xEC)]),
    ("CPY", &[(Imm, 0xC0), (Zp, 0xC4), (Abs, 0xCC)]),
    ("DEC", &[(Zp, 0xC6), (Abs, 0xCE), (Zpx, 0xD6), (Abx, 0xDE)]),
    ("DEX", &[(Imp, 0xCA)]),
    ("DEY", &[(Imp, 0x88)]),
    ("EOR", &[(Izx, 0x41), (Zp, 0x45), (Imm, 0x49), (Abs, 0x4D), (Izy, 0x51), (Zpx, 0x55), (Aby, 0x59), (Abx, 0x5D)]),
    ("INC", &[(Zp, 0xE6), (Abs, 0xEE), (Zpx, 0xF6), (Abx, 0xFE)]),
    ("INX", &[(Imp, 0xE8)]),
    ("INY", &[(Imp, 0xC8)]),
    ("JMP", &[(Abs, 0x4C), (Ind, 0x6C)]),
    ("JSR", &[(Abs, 0x20)]),
    ("LDA", &[(Izx, 0xA1), (Zp, 0xA5), (Imm, 0xA9), (Abs, 0xAD), (Izy, 0xB1), (Zpx, 0xB5), (Aby, 0xB9), (Abx, 0xBD)]),
    ("LDX", &[(Imm, 0xA2), (Zp, 0xA6), (Abs, 0xAE), (Zpy, 0xB6), (Aby, 0xBE)]),
    ("LDY", &[(Imm, 0xA0), (Zp, 0xA4), (Abs, 0xAC), (Zpx, 0xB4), (Abx, 0xBC)]),
    ("LSR", &[(Zp, 0x46), (Acc, 0x4A), (Abs, 0x4E), (Zpx, 0x56), (Abx, 0x5E)]),
    ("NOP", &[(Imp, 0xEA)]),
    ("ORA", &[(Izx, 0x01), (Zp, 0x05), (Imm, 0x09), (Abs, 0x0D), (Izy, 0x11), (Zpx, 0x15), (Aby, 0x19), (Abx, 0x1D)]),
    ("PHA", &[(Imp, 0x48)]),
    ("PHP", &[(Imp, 0x08)]),
    ("PLA", &[(Imp, 0x68)]),
    ("PLP", &[(Imp, 0x28)]),
    ("ROL", &[(Zp, 0x26), (Acc, 0x2A), (Abs, 0x2E), (Zpx, 0x36), (Abx, 0x3E)]),
    ("ROR", &[(Zp, 0x66), (Acc, 0x6A), (Abs, 0x6E), (Zpx, 0x76), (Abx, 0x7E)]),
    ("RTI", &[(Imp, 0x40)]),
    ("RTS", &[(Imp, 0x60)]),
    ("SBC", &[(Izx, 0xE1), (Zp, 0xE5), (Imm, 0xE9), (Abs, 0xED), (Izy, 0xF1), (Zpx, 0xF5), (Aby, 0xF9), (Abx, 0xFD)]),
    ("SEC", &[(Imp, 0x38)]),
    ("SED", &[(Imp, 0xF8)]),
    ("SEI", &[(Imp, 0x78)]),
    ("STA", &[(Izx, 0x81), (Zp, 0x85), (Abs, 0x8D), (Izy, 0x91), (Zpx, 0x95), (Aby, 0x99), (Abx, 0x9D)]),
    ("STX", &[(Zp, 0x86), (Abs, 0x8E), (Zpy, 0x96)]),
    ("STY", &[(Zp, 0x84), (Abs, 0x8C), (Zpx, 0x94)]),
    ("TAX", &[(Imp, 0xAA)]),
    ("TAY", &[(Imp, 0xA8)]),
    ("TSX", &[(Imp, 0xBA)]),
    ("TXA", &[(Imp, 0x8A)]),
    ("TXS", &[(Imp, 0x9A)]),
    ("TYA", &[(Imp, 0x98)]),
];

/// The instructions and addressing modes that the 65C02 added.
#[rustfmt::skip]
const CMOS_ADDITIONS: &[Row] = &[
    ("ADC", &[(Izp, 0x72)]),
    ("AND", &[(Izp, 0x32)]),
    ("BIT", &[(Zpx, 0x34), (Abx, 0x3C), (Imm, 0x89)]),
    ("BRA", &[(Rel, 0x80)]),
    ("CMP", &[(Izp, 0xD2)]),
    ("DEC", &[(Acc, 0x3A)]),
    ("EOR", &[(Izp, 0x52)]),
    ("INC", &[(Acc, 0x1A)]),
    ("JMP", &[(Aix, 0x7C)]),
    ("LDA", &[(Izp, 0xB2)]),
    ("ORA", &[(Izp, 0x12)]),
    ("PHX", &[(Imp, 0xDA)]),
    ("PHY", &[(Imp, 0x5A)]),
    ("PLX", &[(Imp, 0xFA)]),
    ("PLY", &[(Imp, 0x7A)]),
    ("SBC", &[(Izp, 0xF2)]),
    ("STA", &[(Izp, 0x92)]),
    ("STZ", &[(Zp, 0x64), (Zpx, 0x74), (Abs, 0x9C), (Abx, 0x9E)]),
    ("TRB", &[(Zp, 0x14), (Abs, 0x1C)]),
    ("TSB", &[(Zp, 0x04), (Abs, 0x0C)]),
];

/// What each instruction does, in alphabetical order.
#[rustfmt::skip]
pub const DESCRIPTIONS: &[Description] = &[
    Description { mnemonic: "ADC", summary: "Adds a value and the carry to A.", flags: "NVZC" },
    Description { mnemonic: "AND", summary: "Keeps only the bits of A that are also set in the value.", flags: "NZ" },
    Description { mnemonic: "ASL", summary: "Moves all bits one place to the left, which doubles the number.", flags: "NZC" },
    Description { mnemonic: "BCC", summary: "Jumps if the carry is clear, for example when a comparison found less.", flags: "" },
    Description { mnemonic: "BCS", summary: "Jumps if the carry is set.", flags: "" },
    Description { mnemonic: "BEQ", summary: "Jumps if the last result was zero, or a comparison found equality.", flags: "" },
    Description { mnemonic: "BIT", summary: "Tests bits of a value without changing A.", flags: "NVZ" },
    Description { mnemonic: "BMI", summary: "Jumps if the last result had bit 7 set.", flags: "" },
    Description { mnemonic: "BNE", summary: "Jumps if the last result was not zero.", flags: "" },
    Description { mnemonic: "BPL", summary: "Jumps if the last result had bit 7 clear.", flags: "" },
    Description { mnemonic: "BRA", summary: "Always jumps, over a short distance.", flags: "" },
    Description { mnemonic: "BRK", summary: "Stops the program and calls the break handler.", flags: "I" },
    Description { mnemonic: "BVC", summary: "Jumps if signed arithmetic did not overflow.", flags: "" },
    Description { mnemonic: "BVS", summary: "Jumps if signed arithmetic overflowed.", flags: "" },
    Description { mnemonic: "CLC", summary: "Clears the carry, usually before an addition.", flags: "C" },
    Description { mnemonic: "CLD", summary: "Selects ordinary binary arithmetic.", flags: "D" },
    Description { mnemonic: "CLI", summary: "Allows interrupts.", flags: "I" },
    Description { mnemonic: "CLV", summary: "Clears the overflow flag.", flags: "V" },
    Description { mnemonic: "CMP", summary: "Compares A with a value, as if subtracting it.", flags: "NZC" },
    Description { mnemonic: "CPX", summary: "Compares X with a value.", flags: "NZC" },
    Description { mnemonic: "CPY", summary: "Compares Y with a value.", flags: "NZC" },
    Description { mnemonic: "DEC", summary: "Subtracts one from memory.", flags: "NZ" },
    Description { mnemonic: "DEX", summary: "Subtracts one from X. Often used to count a loop.", flags: "NZ" },
    Description { mnemonic: "DEY", summary: "Subtracts one from Y.", flags: "NZ" },
    Description { mnemonic: "EOR", summary: "Flips the bits of A that are set in the value.", flags: "NZ" },
    Description { mnemonic: "INC", summary: "Adds one to memory.", flags: "NZ" },
    Description { mnemonic: "INX", summary: "Adds one to X.", flags: "NZ" },
    Description { mnemonic: "INY", summary: "Adds one to Y.", flags: "NZ" },
    Description { mnemonic: "JMP", summary: "Continues at another address.", flags: "" },
    Description { mnemonic: "JSR", summary: "Calls a subroutine and remembers where to return.", flags: "" },
    Description { mnemonic: "LDA", summary: "Loads a value into A.", flags: "NZ" },
    Description { mnemonic: "LDX", summary: "Loads a value into X.", flags: "NZ" },
    Description { mnemonic: "LDY", summary: "Loads a value into Y.", flags: "NZ" },
    Description { mnemonic: "LSR", summary: "Moves all bits one place to the right, which halves the number.", flags: "NZC" },
    Description { mnemonic: "NOP", summary: "Does nothing for two cycles.", flags: "" },
    Description { mnemonic: "ORA", summary: "Sets the bits of A that are set in the value.", flags: "NZ" },
    Description { mnemonic: "PHA", summary: "Puts A on the stack.", flags: "" },
    Description { mnemonic: "PHP", summary: "Puts the flags on the stack.", flags: "" },
    Description { mnemonic: "PHX", summary: "Puts X on the stack.", flags: "" },
    Description { mnemonic: "PHY", summary: "Puts Y on the stack.", flags: "" },
    Description { mnemonic: "PLA", summary: "Takes A from the stack.", flags: "NZ" },
    Description { mnemonic: "PLP", summary: "Takes the flags from the stack.", flags: "NVDIZC" },
    Description { mnemonic: "PLX", summary: "Takes X from the stack.", flags: "NZ" },
    Description { mnemonic: "PLY", summary: "Takes Y from the stack.", flags: "NZ" },
    Description { mnemonic: "ROL", summary: "Moves all bits to the left, passing through the carry.", flags: "NZC" },
    Description { mnemonic: "ROR", summary: "Moves all bits to the right, passing through the carry.", flags: "NZC" },
    Description { mnemonic: "RTI", summary: "Returns from an interrupt or break.", flags: "NVDIZC" },
    Description { mnemonic: "RTS", summary: "Returns from a subroutine.", flags: "" },
    Description { mnemonic: "SBC", summary: "Subtracts a value from A. Set the carry first.", flags: "NVZC" },
    Description { mnemonic: "SEC", summary: "Sets the carry, usually before a subtraction.", flags: "C" },
    Description { mnemonic: "SED", summary: "Selects decimal arithmetic.", flags: "D" },
    Description { mnemonic: "SEI", summary: "Blocks interrupts.", flags: "I" },
    Description { mnemonic: "STA", summary: "Stores A in memory.", flags: "" },
    Description { mnemonic: "STX", summary: "Stores X in memory.", flags: "" },
    Description { mnemonic: "STY", summary: "Stores Y in memory.", flags: "" },
    Description { mnemonic: "STZ", summary: "Stores zero in memory.", flags: "" },
    Description { mnemonic: "TAX", summary: "Copies A to X.", flags: "NZ" },
    Description { mnemonic: "TAY", summary: "Copies A to Y.", flags: "NZ" },
    Description { mnemonic: "TRB", summary: "Clears the bits of memory that are set in A.", flags: "Z" },
    Description { mnemonic: "TSB", summary: "Sets the bits of memory that are set in A.", flags: "Z" },
    Description { mnemonic: "TSX", summary: "Copies the stack pointer to X.", flags: "NZ" },
    Description { mnemonic: "TXA", summary: "Copies X to A.", flags: "NZ" },
    Description { mnemonic: "TXS", summary: "Copies X to the stack pointer.", flags: "" },
    Description { mnemonic: "TYA", summary: "Copies Y to A.", flags: "NZ" },
];

/// Returns the instruction for an opcode, or nothing if the processor does not
/// define it (REQ-DEBUG-001).
pub fn decode(variant: CpuVariant, opcode: u8) -> Option<Instruction> {
    rows(variant).find_map(|(mnemonic, forms)| {
        let (mode, _) = forms.iter().find(|(_, code)| *code == opcode)?;
        Some(Instruction {
            mnemonic,
            mode: *mode,
        })
    })
}

/// Returns the opcode for an instruction and addressing mode, or nothing if
/// they cannot be combined (REQ-DEBUG-001, REQ-DEBUG-003).
///
/// The name can be in upper or lower case.
pub fn encode(variant: CpuVariant, mnemonic: &str, mode: AddressMode) -> Option<u8> {
    rows(variant)
        .filter(|(name, _)| name.eq_ignore_ascii_case(mnemonic))
        .find_map(|(_, forms)| forms.iter().find(|(form, _)| *form == mode))
        .map(|(_, opcode)| *opcode)
}

/// Says whether the processor has an instruction of that name (REQ-DEBUG-001,
/// REQ-DEBUG-003).
pub fn is_mnemonic(variant: CpuVariant, name: &str) -> bool {
    rows(variant).any(|(mnemonic, _)| mnemonic.eq_ignore_ascii_case(name))
}

/// Explains an instruction (REQ-DEBUG-001, REQ-UI-018).
pub fn describe(mnemonic: &str) -> Option<&'static Description> {
    DESCRIPTIONS
        .iter()
        .find(|description| description.mnemonic.eq_ignore_ascii_case(mnemonic))
}

/// Returns the table rows that apply to a processor (REQ-DEBUG-001).
fn rows(variant: CpuVariant) -> impl Iterator<Item = &'static Row> {
    let added = match variant {
        CpuVariant::Nmos6502 => &[][..],
        CpuVariant::Cmos65C02 => CMOS_ADDITIONS,
    };
    COMMON.iter().chain(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::{Bus, Cpu};

    /// 64K of RAM without devices.
    struct Ram(Vec<u8>);

    impl Bus for Ram {
        /// Returns the stored byte (REQ-MAINT-002).
        fn read(&mut self, address: u16) -> u8 {
            self.0[usize::from(address)]
        }

        /// Stores the byte (REQ-MAINT-002).
        fn write(&mut self, address: u16, value: u8) {
            self.0[usize::from(address)] = value;
        }
    }

    /// Runs every opcode on both processors and checks that the table knows
    /// the same ones, with the same length (REQ-DEBUG-001).
    #[test]
    fn table_agrees_with_the_processor() {
        for (variant, count) in [(CpuVariant::Nmos6502, 151), (CpuVariant::Cmos65C02, 178)] {
            let known = (0..=255).filter(|code| decode(variant, *code).is_some());
            assert_eq!(known.count(), count);
            for opcode in 0..=255 {
                let mut cpu = Cpu::new(variant);
                cpu.pc = 0x1000;
                let mut bus = Ram(vec![0; 0x1_0000]);
                bus.0[0x1000] = opcode;
                let result = cpu.step(&mut bus);
                let Some(instruction) = decode(variant, opcode) else {
                    // The 65C02 defines the rest as doing nothing.
                    assert_eq!(result.is_ok(), variant == CpuVariant::Cmos65C02);
                    continue;
                };
                assert!(result.is_ok(), "{instruction:?}");
                let jumps = ["JMP", "JSR", "RTS", "RTI", "BRK"].contains(&instruction.mnemonic);
                if !jumps {
                    assert_eq!(cpu.pc, 0x1000 + instruction.size(), "{instruction:?}");
                }
            }
        }
    }

    /// Checks that encoding undoes decoding and that every instruction is
    /// explained (REQ-DEBUG-001).
    #[test]
    fn every_instruction_is_complete() {
        for opcode in 0..=255 {
            if let Some(instruction) = decode(CpuVariant::Cmos65C02, opcode) {
                let encoded = encode(
                    CpuVariant::Cmos65C02,
                    instruction.mnemonic,
                    instruction.mode,
                );
                assert_eq!(encoded, Some(opcode));
                assert!(describe(instruction.mnemonic).is_some(), "{instruction:?}");
            }
        }
        assert!(is_mnemonic(CpuVariant::Nmos6502, "lda"));
        assert!(!is_mnemonic(CpuVariant::Nmos6502, "STZ"));
    }
}
