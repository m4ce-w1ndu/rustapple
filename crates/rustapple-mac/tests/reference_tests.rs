//! Compares the 68030 with another implementation (REQ-MAINT-002).
//!
//! `reference/cases.py` makes random instructions, and `reference/runner.c` runs
//! them on a Linux system for the 68k, such as qemu-m68k. This test needs the
//! files with the cases and the results, so it is left out normally. The folder
//! with `integer.cases`, `integer.results` and so on is named by the variable
//! `RUSTAPPLE_TEST_68030`.

use std::env;
use std::fs;
use std::path::PathBuf;

use rustapple_mac::cpu::{Bus, Cpu, Model, flag};

/// Where the memory and the code are.
const MEMORY: u32 = 0x4000_0000;
const CODE: u32 = 0x5000_0000;

const MEMORY_BYTES: usize = 4096;
const CODE_BYTES: usize = 32;
/// Sixteen registers, the flags, two registers of the coprocessor and its eight
/// numbers.
const STATE_BYTES: usize = 64 + 4 + 8 + 96;

/// The memory of a case.
struct Memory {
    code: Vec<u8>,
    data: Vec<u8>,
    has_fault: bool,
    /// Whether any access has missed the memory.
    has_missed: bool,
}

impl Memory {
    /// Returns the byte at an address (REQ-MAINT-002).
    fn byte(&mut self, address: u32) -> Option<&mut u8> {
        let place = if address >= CODE {
            self.code.get_mut((address - CODE) as usize)
        } else {
            address
                .checked_sub(MEMORY)
                .and_then(|offset| self.data.get_mut(offset as usize))
        };
        self.has_fault |= place.is_none();
        self.has_missed |= place.is_none();
        place
    }
}

impl Bus for Memory {
    /// Reads a byte (REQ-MAINT-002).
    fn read_byte(&mut self, address: u32) -> u8 {
        self.byte(address).map_or(0, |byte| *byte)
    }

    /// Reads a word (REQ-MAINT-002).
    fn read_word(&mut self, address: u32) -> u16 {
        u16::from_be_bytes([self.read_byte(address), self.read_byte(address + 1)])
    }

    /// Writes a byte (REQ-MAINT-002).
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(byte) = self.byte(address) {
            *byte = value;
        }
    }

    /// Writes a word (REQ-MAINT-002).
    fn write_word(&mut self, address: u32, value: u16) {
        for (byte, address) in value.to_be_bytes().into_iter().zip(address..) {
            self.write_byte(address, byte);
        }
    }

    /// Says whether an access missed the memory (REQ-MAINT-002).
    fn take_fault(&mut self) -> bool {
        std::mem::take(&mut self.has_fault)
    }
}

/// Reads a long word (REQ-MAINT-002).
fn long(bytes: &[u8], place: usize) -> u32 {
    u32::from_be_bytes(bytes[place..place + 4].try_into().unwrap())
}

/// Returns the flags that Motorola leaves undefined for an instruction
/// (REQ-MAINT-002).
fn undefined_flags(opcode: u16, result: u16) -> u16 {
    let has_overflow = result & flag::V != 0;
    match opcode {
        // CMP2 and CHK2
        _ if opcode & 0xF9C0 == 0x00C0 => flag::N | flag::V,
        // Division that did not fit
        _ if opcode & 0xFFC0 == 0x4C40 && has_overflow => flag::N | flag::Z,
        _ if opcode & 0xF0C0 == 0x80C0 && has_overflow => flag::N | flag::Z,
        // CHK
        _ if opcode & 0xF140 == 0x4100 => flag::N | flag::Z | flag::V | flag::C,
        _ => 0,
    }
}

/// Runs all cases of a kind (REQ-MAC-015, REQ-MAC-017).
fn compare(kind: &str) {
    let folder = PathBuf::from(env::var_os("RUSTAPPLE_TEST_68030").expect("a folder"));
    let cases = fs::read(folder.join(kind).with_extension("cases")).unwrap();
    let results = fs::read(folder.join(kind).with_extension("results")).unwrap();
    let cases = cases.chunks_exact(CODE_BYTES + STATE_BYTES + MEMORY_BYTES);
    let results = results.chunks_exact(4 + STATE_BYTES + MEMORY_BYTES);
    assert_eq!(cases.len(), results.len());
    let (mut count, mut failures, mut skipped) = (0, 0, 0);
    for (case, result) in cases.zip(results) {
        count += 1;
        let (code, rest) = case.split_at(CODE_BYTES);
        let (state, data) = rest.split_at(STATE_BYTES);
        let mut memory = Memory {
            code: code.to_vec(),
            data: data.to_vec(),
            has_fault: false,
            has_missed: false,
        };
        let mut cpu = Cpu::new(Model::M68030);
        for index in 0..8 {
            cpu.d[index] = long(state, index * 4);
            cpu.a[index] = long(state, 32 + index * 4);
        }
        cpu.set_sr(long(state, 64) as u16);
        cpu.pc = CODE;
        let has_trapped = !cpu.finishes_one(&mut memory);
        let expected = &result[4..];
        let should_trap = long(result, 0) != 0;
        let opcode = u16::from_be_bytes([code[0], code[1]]);
        let mut problems = Vec::new();
        if memory.has_missed && !should_trap {
            // A random address can hit the runner itself, which only exists there.
            skipped += 1;
        } else if has_trapped != should_trap {
            problems.push(format!("trap {has_trapped}"));
        } else if !has_trapped {
            for index in 0..16 {
                let own = if index < 8 {
                    cpu.d[index]
                } else {
                    cpu.a[index - 8]
                };
                let other = long(expected, index * 4);
                if own != other {
                    problems.push(format!("register {index}: {own:08X}, not {other:08X}"));
                }
            }
            let (own, other) = (cpu.sr() & 0x1F, long(expected, 64) as u16 & 0x1F);
            if (own ^ other) & !undefined_flags(opcode, own) != 0 {
                problems.push(format!("flags {own:05b}, not {other:05b}"));
            }
            for index in 0..MEMORY_BYTES {
                let (own, other) = (memory.data[index], expected[STATE_BYTES + index]);
                if own != other {
                    problems.push(format!("memory {index:03X}: {own:02X}, not {other:02X}"));
                }
            }
        }
        if !problems.is_empty() {
            failures += 1;
            if failures <= 40 {
                let words: Vec<String> = code
                    .chunks(2)
                    .map(|word| format!("{:02X}{:02X}", word[0], word[1]))
                    .collect();
                problems.truncate(3);
                println!("{}: {}", words[..7].join(" "), problems.join(", "));
            }
        }
    }
    println!("{count} cases, {failures} failures, {skipped} skipped");
    assert_eq!(failures, 0);
    assert!(skipped * 100 < count);
}

/// Checks the instructions for whole numbers (REQ-MAC-015).
#[test]
#[ignore = "needs external test files"]
fn integer_instructions_match() {
    compare("integer");
}
