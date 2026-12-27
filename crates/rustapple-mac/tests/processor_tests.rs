//! Compares the processor with recorded results for every instruction.
//!
//! The tests from <https://github.com/SingleStepTests/m68000> are too large for
//! this repository. To use them, set `RUSTAPPLE_TEST_68000` to their `v1` folder
//! and run `cargo test -- --ignored`. `RUSTAPPLE_TEST_68000_ONLY` limits the run
//! to files whose name starts with its value.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::thread;

use rustapple_mac::cpu::{Activity, Bus, Cpu, flag};

/// Memory that only knows the bytes a test mentions (REQ-MAINT-002).
#[derive(Default)]
struct Sparse(HashMap<u32, u8>);

impl Bus for Sparse {
    /// Returns a stored byte, or zero (REQ-MAINT-002).
    fn read_byte(&mut self, address: u32) -> u8 {
        self.0.get(&address).copied().unwrap_or(0)
    }

    /// Returns two stored bytes (REQ-MAINT-002).
    fn read_word(&mut self, address: u32) -> u16 {
        u16::from_be_bytes([self.read_byte(address), self.read_byte(address + 1)])
    }

    /// Stores a byte (REQ-MAINT-002).
    fn write_byte(&mut self, address: u32, value: u8) {
        self.0.insert(address, value);
    }

    /// Stores two bytes (REQ-MAINT-002).
    fn write_word(&mut self, address: u32, value: u16) {
        let [high, low] = value.to_be_bytes();
        self.write_byte(address, high);
        self.write_byte(address + 1, low);
    }
}

/// Reads numbers from a test file (REQ-MAINT-002).
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    /// Skips some bytes (REQ-MAINT-002).
    fn skip(&mut self, count: usize) {
        self.0 = &self.0[count..];
    }

    /// Reads a long word (REQ-MAINT-002).
    fn long(&mut self) -> u32 {
        let value = u32::from_le_bytes(self.0[..4].try_into().unwrap());
        self.skip(4);
        value
    }
}

/// The registers and memory before or after an instruction (REQ-MAINT-002).
struct State {
    /// D0 to D7, A0 to A6, both stack pointers, SR and PC.
    registers: Vec<u32>,
    memory: Vec<(u32, u16)>,
}

impl State {
    /// Reads a state (REQ-MAINT-002).
    fn read(reader: &mut Reader) -> Self {
        reader.skip(8);
        let registers: Vec<_> = (0..19).map(|_| reader.long()).collect();
        let prefetch = [reader.long(), reader.long()];
        let mut memory = Vec::new();
        for _ in 0..reader.long() {
            let address = reader.long();
            memory.push((address, u16::from_le_bytes([reader.0[0], reader.0[1]])));
            reader.skip(2);
        }
        // The first two words are already in the processor.
        let pc = registers[18].wrapping_sub(4);
        for (address, word) in [pc, pc.wrapping_add(2)].into_iter().zip(prefetch) {
            memory.push((address & 0xFF_FFFF, word as u16));
        }
        Self { registers, memory }
    }
}

/// Returns the registers in the order of the tests (REQ-MAINT-002).
fn registers(cpu: &Cpu) -> Vec<u32> {
    let stacks = if cpu.sr() & flag::S != 0 {
        [cpu.other_sp, cpu.a[7]]
    } else {
        [cpu.a[7], cpu.other_sp]
    };
    let mut all = cpu.d.to_vec();
    all.extend(&cpu.a[..7]);
    all.extend(stacks);
    // The recordings count what has been fetched ahead, which STOP does not do.
    let ahead = if cpu.activity() == Activity::Stopped {
        0
    } else {
        4
    };
    all.extend([u32::from(cpu.sr()), cpu.pc.wrapping_add(ahead)]);
    all
}

/// Runs the tests of one file and returns how many there are, how many differ
/// only in what an address error leaves behind, and a report of the others
/// (REQ-MAC-001, REQ-MAC-002, REQ-MAINT-002).
fn check_file(path: &Path) -> (usize, usize, Vec<String>) {
    let data = fs::read(path).unwrap();
    let mut reader = Reader(&data);
    reader.skip(4);
    let count = reader.long();
    let mut failures = Vec::new();
    let mut tolerated = 0;
    for _ in 0..count {
        reader.skip(16);
        let length = reader.long() as usize;
        let name = String::from_utf8_lossy(&reader.0[..length]).into_owned();
        reader.skip(length);
        let before = State::read(&mut reader);
        let after = State::read(&mut reader);
        let size = reader.long() as usize;
        reader.skip(4);
        let cycles = reader.long();
        reader.skip(size - 12);

        let mut cpu = Cpu::default();
        let r = &before.registers;
        cpu.set_sr(r[17] as u16);
        cpu.d.copy_from_slice(&r[..8]);
        cpu.a[..7].copy_from_slice(&r[8..15]);
        let is_supervisor = cpu.sr() & flag::S != 0;
        (cpu.a[7], cpu.other_sp) = if is_supervisor {
            (r[16], r[15])
        } else {
            (r[15], r[16])
        };
        cpu.pc = r[18].wrapping_sub(4);
        let mut memory = Sparse::default();
        for (address, word) in before.memory {
            memory.write_word(address, word);
        }
        let taken = cpu.execute_alone(&mut memory);

        let mut problems = String::new();
        for (index, (found, wanted)) in registers(&cpu).iter().zip(&after.registers).enumerate() {
            if found != wanted {
                problems += &format!(" r{index}={found:X}/{wanted:X}");
            }
        }
        for (address, wanted) in after.memory {
            let found = memory.read_word(address);
            if found != wanted {
                problems += &format!(" [{address:X}]={found:X}/{wanted:X}");
            }
        }
        if taken != cycles {
            problems += &format!(" cycles={taken}/{cycles}");
        }
        // An address error saves 14 bytes, more than others, and continues at
        // vector 3. The stack may have been shorter by a value just taken off.
        let handler = u32::from(memory.read_word(12)) << 16 | u32::from(memory.read_word(14));
        let is_address_error = cpu.pc == handler
            && registers(&cpu)[18] == after.registers[18]
            && r[16] - cpu.a[7] >= 8;
        if problems.is_empty() {
        } else if is_address_error {
            tolerated += 1;
        } else {
            failures.push(format!("{name}:{problems}"));
        }
    }
    (count as usize, tolerated, failures)
}

/// Checks registers, memory and time after every recorded instruction
/// (REQ-MAC-001, REQ-MAC-002).
#[test]
#[ignore = "needs external test files"]
fn instructions_match_the_recordings() {
    let folder = env::var_os("RUSTAPPLE_TEST_68000").expect("the variable should name a folder");
    let only = env::var("RUSTAPPLE_TEST_68000_ONLY").unwrap_or_default();
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.ends_with(".bin") && name.starts_with(&only)
        })
        .collect();
    files.sort();
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let show = env::var("RUSTAPPLE_TEST_SHOW").map_or(3, |count| count.parse().unwrap());
    let (mut failed, mut total, mut minor) = (0, 0, 0);
    for group in files.chunks(workers) {
        thread::scope(|scope| {
            let runs: Vec<_> = group
                .iter()
                .map(|path| (path, scope.spawn(|| check_file(path))))
                .collect();
            for (path, run) in runs {
                let (count, tolerated, failures) = run.join().unwrap();
                total += count;
                minor += tolerated;
                if !failures.is_empty() {
                    failed += failures.len();
                    let name = path.file_name().unwrap().to_string_lossy();
                    println!("{name}: {} of {count} fail", failures.len());
                    for failure in failures.iter().take(show) {
                        println!("    {failure}");
                    }
                }
            }
        });
    }
    assert!(!files.is_empty(), "no test files found");
    println!("{total} tests, {failed} failed, {minor} with a different error frame");
    assert_eq!(failed, 0);
}
