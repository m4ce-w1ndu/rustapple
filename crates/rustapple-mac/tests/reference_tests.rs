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

/// Says whether qemu takes a shortcut that the real coprocessor does not
/// (REQ-MAINT-002).
fn is_simplified(opcode: u16, command: u16, control: u32, status: u32) -> bool {
    let has_short_results = control & 0xC0 != 0;
    let format = command >> 10 & 7;
    let operation = command & 0x7F;
    match command >> 13 {
        // It does not round when a number or constant is only moved, or scaled.
        2 if format == 7 => has_short_results || operation == 0x0F,
        0 | 2 if matches!(operation, 0x00 | 0x26) && has_short_results => true,
        // It rounds numbers from memory before it uses them.
        2 if matches!(format, 0 | 5) => has_short_results,
        // Random memory seldom has the bit that belongs in front of the point,
        // and qemu expects it.
        2 => format == 2 && opcode & 0x3F != 0x3C,
        // It does not notice if a number is too large for a byte or a word, and
        // has its own answer if there is no number.
        3 => matches!(format, 0 | 4 | 6) && status & 0x2000 != 0,
        _ => false,
    }
}

/// Runs all cases of a kind (REQ-MAC-015, REQ-MAC-017).
fn compare(kind: &str, model: Model) {
    let folder = PathBuf::from(env::var_os("RUSTAPPLE_TEST_68030").expect("a folder"));
    let cases = fs::read(folder.join(kind).with_extension("cases")).unwrap();
    let results = fs::read(folder.join(kind).with_extension("results")).unwrap();
    let cases = cases
        .as_chunks::<{ CODE_BYTES + STATE_BYTES + MEMORY_BYTES }>()
        .0;
    let results = results.as_chunks::<{ 4 + STATE_BYTES + MEMORY_BYTES }>().0;
    assert_eq!(cases.len(), results.len());
    let (mut count, mut failures, mut skipped) = (0, 0, 0);
    for (case, result) in cases.iter().zip(results) {
        count += 1;
        let (code, rest) = case.split_at(CODE_BYTES);
        let (state, data) = rest.split_at(STATE_BYTES);
        let mut memory = Memory {
            code: code.to_vec(),
            data: data.to_vec(),
            has_fault: false,
            has_missed: false,
        };
        let mut cpu = Cpu::new(model);
        for index in 0..8 {
            cpu.d[index] = long(state, index * 4);
            cpu.a[index] = long(state, 32 + index * 4);
        }
        cpu.set_sr(long(state, 64) as u16);
        let number = |bytes: &[u8], index: usize| {
            [0, 4, 8].map(|offset| long(bytes, 76 + index * 12 + offset))
        };
        let numbers = std::array::from_fn(|index| number(state, index));
        cpu.set_float_state(numbers, long(state, 68), 0);
        cpu.pc = CODE;
        let has_trapped = !cpu.finishes_one(&mut memory);
        let expected = &result[4..];
        let should_trap = long(result, 0) != 0;
        let opcode = u16::from_be_bytes([code[0], code[1]]);
        let command = u16::from_be_bytes([code[2], code[3]]);
        let mut problems = Vec::new();
        if memory.has_missed && !should_trap {
            // A random address can hit the runner itself, which only exists there.
            skipped += 1;
        } else if has_trapped != should_trap {
            problems.push(format!("trap {has_trapped}"));
        } else if !has_trapped {
            if kind == "float"
                && is_simplified(opcode, command, long(state, 68), cpu.float_state().1)
            {
                skipped += 1;
                continue;
            }
            for index in 0..16 {
                let own = if index < 8 {
                    cpu.d[index]
                } else {
                    cpu.a[index - 8]
                };
                let other = long(expected, index * 4);
                // It changes the whole data register for bytes and words.
                let mask = match command >> 10 & 7 {
                    4 if kind == "float" && command >> 13 == 3 => 0xFFFF,
                    6 if kind == "float" && command >> 13 == 3 => 0xFF,
                    _ => u32::MAX,
                };
                if (own ^ other) & mask != 0 {
                    problems.push(format!("register {index}: {own:08X}, not {other:08X}"));
                }
            }
            let (own, other) = (cpu.sr() & 0x1F, long(expected, 64) as u16 & 0x1F);
            if (own ^ other) & !undefined_flags(opcode, own) != 0 {
                problems.push(format!("flags {own:05b}, not {other:05b}"));
            }
            let (numbers, status) = cpu.float_state();
            for (index, own) in numbers.into_iter().enumerate() {
                let other = number(expected, index);
                // The two do not agree on which bits something has that is no
                // number.
                let is_nan = |words: [u32; 3]| {
                    words[0] >> 16 & 0x7FFF == 0x7FFF && (words[1] << 1 | words[2]) != 0
                };
                // The smallest numbers mean something else on processors by Intel,
                // which qemu follows.
                let is_tiny = |words: [u32; 3]| words[0] << 1 == 0 && words != [0; 3];
                if own != other
                    && !(is_nan(own) && is_nan(other))
                    && !(is_tiny(own) && is_tiny(other))
                {
                    problems.push(format!("number {index}: {own:08X?}, not {other:08X?}"));
                }
            }
            // The kind of the result. A comparison or test sets it as well, and
            // what is no number has no sign that matters.
            let (own, other) = (status >> 24, long(expected, 72) >> 24);
            let mask = match command & 0x7F {
                // It does not show the sign of two equal numbers.
                0x38 if own & 4 != 0 => 0x07,
                _ if own & other & 1 != 0 => 0x07,
                _ => 0x0F,
            };
            if kind == "float" && command >> 13 != 3 && (own ^ other) & mask != 0 {
                problems.push(format!("status {own:X}, not {other:X}"));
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
    assert!(skipped * 5 < count);
}

/// Checks the instructions for whole numbers (REQ-MAC-015).
#[test]
#[ignore = "needs external test files"]
fn integer_instructions_match() {
    compare("integer", Model::M68030);
    compare("integer", Model::M68040);
}

/// Checks the instructions of the coprocessor (REQ-MAC-017).
#[test]
#[ignore = "needs external test files"]
fn float_instructions_match() {
    compare("float", Model::M68030);
    compare("float", Model::M68040);
}
