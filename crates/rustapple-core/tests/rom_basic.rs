//! Starts real system ROMs and types a line of BASIC.
//!
//! Apple's ROMs are under copyright and not part of this repository. To run
//! these tests, set `RUSTAPPLE_TEST_ROMS` to a list of ROM files, separated
//! like the entries of `PATH`, and run `cargo test -- --ignored`.

mod common;

use std::env;
use std::fs;

use common::{run, screen};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::{Model, SystemRom};

/// Starts each ROM without a disk and lets BASIC do a sum (REQ-CORE-005,
/// REQ-CORE-009, REQ-CORE-013).
#[test]
#[ignore = "needs system ROMs"]
fn roms_start_basic() {
    let roms = env::var_os("RUSTAPPLE_TEST_ROMS").expect("the variable should list ROM files");
    for path in env::split_paths(&roms) {
        let rom = SystemRom::from_image(&fs::read(&path).unwrap()).unwrap();
        let mut machine = Machine::new(MachineConfig::default(), rom);
        run(&mut machine, "", 120);
        if machine.model() == Model::AppleII {
            // Control+B starts Integer BASIC from the monitor.
            run(&mut machine, "\u{2}\r", 60);
        }
        run(&mut machine, "PRINT 6*7\r", 200);
        let screen = screen(&machine);
        assert!(
            screen.iter().any(|row| row == "42"),
            "{} did not answer:\n{}",
            path.display(),
            screen.join("\n")
        );
        println!("{}: {}", path.display(), machine.model());
    }
}
