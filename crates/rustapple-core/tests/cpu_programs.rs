//! Runs published processor test programs.
//!
//! The well-known 6502 and 65C02 functional tests by Klaus Dormann are not part
//! of this repository because they have their own license. To use them, set the
//! variables named below and run `cargo test -- --ignored`. Each test program
//! ends by jumping to itself, at an address that depends on how it was built,
//! so that address has to be given in hexadecimal.

use std::env;
use std::fs;

use rustapple_core::cpu::{Bus, Cpu, CpuVariant};

/// 64K of RAM with no devices.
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

/// Runs the 64K image named by the variable `name` from `$0400` until it jumps
/// to itself, and checks that it stopped at the address in `name_END`
/// (REQ-CORE-001, REQ-MAINT-002).
fn run_program(variant: CpuVariant, name: &str) {
    let path = env::var(name).expect("the variable should name the test image");
    let end = env::var(format!("{name}_END")).expect("the end address should be set");
    let end = u16::from_str_radix(&end, 16).expect("the end address should be hexadecimal");

    let mut ram = Ram(fs::read(path).expect("the test image should be readable"));
    assert_eq!(ram.0.len(), 0x1_0000);
    let mut cpu = Cpu::new(variant);
    cpu.pc = 0x0400;
    loop {
        let before = cpu.pc;
        cpu.step(&mut ram).unwrap();
        if cpu.pc == before {
            break;
        }
    }
    assert_eq!(cpu.pc, end, "stopped at ${:04X}", cpu.pc);
}

/// Checks every documented 6502 instruction (REQ-CORE-001).
#[test]
#[ignore = "needs an external test image"]
fn nmos_functional_test() {
    run_program(CpuVariant::Nmos6502, "RUSTAPPLE_TEST_6502");
}

/// Checks the instructions added by the 65C02 (REQ-CORE-001).
#[test]
#[ignore = "needs an external test image"]
fn cmos_extended_test() {
    run_program(CpuVariant::Cmos65C02, "RUSTAPPLE_TEST_65C02");
}
