//! Turns machine code back into assembly text.

use std::fmt;

use crate::cpu::CpuVariant;
use crate::instructions::{AddressMode, Instruction, decode};

/// One line of disassembly (REQ-DEBUG-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Where the instruction starts.
    pub address: u16,
    /// Its bytes. Only the first [`Line::size`] are part of it.
    bytes: [u8; 3],
    /// The instruction, or nothing if the byte is not a known opcode.
    pub instruction: Option<Instruction>,
}

impl Line {
    /// Returns the length in bytes (REQ-DEBUG-002).
    ///
    /// Bytes that are no opcode are shown one at a time.
    pub fn size(&self) -> u16 {
        self.instruction.map_or(1, Instruction::size)
    }

    /// Returns the bytes of the instruction (REQ-DEBUG-002).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.size())]
    }

    /// Returns the address after this line (REQ-DEBUG-002).
    pub fn next_address(&self) -> u16 {
        self.address.wrapping_add(self.size())
    }

    /// Returns the address a branch leads to (REQ-DEBUG-002).
    ///
    /// The offset counts from the instruction that follows.
    fn branch_target(&self) -> u16 {
        let offset = i16::from(self.bytes[1].cast_signed());
        self.next_address().wrapping_add_signed(offset)
    }
}

impl fmt::Display for Line {
    /// Writes the instruction the way the assembler accepts it
    /// (REQ-DEBUG-002, REQ-DEBUG-003).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(Instruction { mnemonic, mode }) = self.instruction else {
            return write!(f, ".byte ${:02X}", self.bytes[0]);
        };
        let byte = self.bytes[1];
        let word = u16::from_le_bytes([self.bytes[1], self.bytes[2]]);
        match mode {
            AddressMode::Implied => write!(f, "{mnemonic}"),
            AddressMode::Accumulator => write!(f, "{mnemonic} A"),
            AddressMode::Immediate => write!(f, "{mnemonic} #${byte:02X}"),
            AddressMode::ZeroPage => write!(f, "{mnemonic} ${byte:02X}"),
            AddressMode::ZeroPageX => write!(f, "{mnemonic} ${byte:02X},X"),
            AddressMode::ZeroPageY => write!(f, "{mnemonic} ${byte:02X},Y"),
            AddressMode::Absolute => write!(f, "{mnemonic} ${word:04X}"),
            AddressMode::AbsoluteX => write!(f, "{mnemonic} ${word:04X},X"),
            AddressMode::AbsoluteY => write!(f, "{mnemonic} ${word:04X},Y"),
            AddressMode::Indirect => write!(f, "{mnemonic} (${word:04X})"),
            AddressMode::AbsoluteIndexedIndirect => write!(f, "{mnemonic} (${word:04X},X)"),
            AddressMode::IndexedIndirect => write!(f, "{mnemonic} (${byte:02X},X)"),
            AddressMode::IndirectIndexed => write!(f, "{mnemonic} (${byte:02X}),Y"),
            AddressMode::ZeroPageIndirect => write!(f, "{mnemonic} (${byte:02X})"),
            AddressMode::Relative => write!(f, "{mnemonic} ${:04X}", self.branch_target()),
        }
    }
}

/// Reads one instruction (REQ-DEBUG-002).
///
/// `peek` returns the byte at an address and must have no side effects.
pub fn disassemble(variant: CpuVariant, address: u16, peek: impl Fn(u16) -> u8) -> Line {
    let bytes = [0, 1, 2].map(|offset| peek(address.wrapping_add(offset)));
    Line {
        address,
        bytes,
        instruction: decode(variant, bytes[0]),
    }
}

/// Finds an address a few instructions back, for showing what came before
/// (REQ-DEBUG-002).
///
/// Instructions differ in length, so memory cannot be read backwards with
/// certainty. This tries starting points further back and takes the first from
/// which decoding arrives exactly at `address`. If there is none, it goes back
/// one byte per instruction.
pub fn go_back(
    variant: CpuVariant,
    address: u16,
    instructions: u16,
    peek: impl Fn(u16) -> u8,
) -> u16 {
    for distance in (instructions..=instructions * 3).rev() {
        let start = address.wrapping_sub(distance);
        let mut current = start;
        let mut all_known = true;
        for _ in 0..instructions {
            let line = disassemble(variant, current, &peek);
            all_known &= line.instruction.is_some();
            current = line.next_address();
        }
        if all_known && current == address {
            return start;
        }
    }
    address.wrapping_sub(instructions)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Disassembles bytes placed at `$1000` (REQ-MAINT-002).
    fn text(bytes: [u8; 3]) -> String {
        disassemble(CpuVariant::Cmos65C02, 0x1000, |address| {
            bytes[usize::from(address - 0x1000)]
        })
        .to_string()
    }

    /// Checks the notation of every addressing mode (REQ-DEBUG-002).
    #[test]
    fn all_modes_are_written() {
        for (bytes, expected) in [
            ([0xEA, 0, 0], "NOP"),
            ([0x0A, 0, 0], "ASL A"),
            ([0xA9, 0x41, 0], "LDA #$41"),
            ([0xA5, 0x24, 0], "LDA $24"),
            ([0xB5, 0x24, 0], "LDA $24,X"),
            ([0xB6, 0x24, 0], "LDX $24,Y"),
            ([0x20, 0xED, 0xFD], "JSR $FDED"),
            ([0x9D, 0x00, 0x04], "STA $0400,X"),
            ([0x99, 0x00, 0x04], "STA $0400,Y"),
            ([0x6C, 0xFC, 0xFF], "JMP ($FFFC)"),
            ([0x7C, 0x00, 0x20], "JMP ($2000,X)"),
            ([0xA1, 0x10, 0], "LDA ($10,X)"),
            ([0xB1, 0x10, 0], "LDA ($10),Y"),
            ([0xB2, 0x10, 0], "LDA ($10)"),
            ([0xD0, 0xFE, 0], "BNE $1000"),
            ([0x03, 0, 0], ".byte $03"),
        ] {
            assert_eq!(text(bytes), expected);
        }
    }

    /// Checks that going back lands on the start of an instruction
    /// (REQ-DEBUG-002).
    #[test]
    fn going_back_finds_instructions() {
        // LDA #$00, STA $0400, INX
        let code = [0xA9, 0x00, 0x8D, 0x00, 0x04, 0xE8];
        let peek = |address: u16| code.get(usize::from(address)).copied().unwrap_or(0x02);
        assert_eq!(go_back(CpuVariant::Nmos6502, 6, 3, peek), 0);
    }
}
