//! Lets DOS 3.3 and ProDOS write to disks.
//!
//! The software and Apple's ROMs are under copyright and not part of this
//! repository. To run these tests, name the files in the variables below and
//! run `cargo test -- --ignored`. The files themselves are never changed.
//!
//! `RUSTAPPLE_TEST_SYSTEM_ROM` is the ROM of an enhanced IIe and
//! `RUSTAPPLE_TEST_DISK_ROM` that of the Disk II controller.
//! `RUSTAPPLE_TEST_DOS` is a DOS 3.3 disk that ends at the prompt, and
//! `RUSTAPPLE_TEST_PRODOS` a ProDOS 2.4 disk in DOS order with Bitsy Bye and
//! BASIC.SYSTEM. `RUSTAPPLE_TEST_VOLUME` is a hard disk that starts by itself.

mod common;

use std::env;
use std::fs;

use common::{run, screen};
use rustapple_core::disk::hard_disk::Volume;
use rustapple_core::disk::{DiskFormat, DiskImage};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::SystemRom;
use rustapple_core::slots::{CardKind, SlotLayout, StartFrom};

/// Reads the file that a variable names (REQ-MAINT-002).
fn file(variable: &str) -> Vec<u8> {
    let path = env::var_os(variable).unwrap_or_else(|| panic!("{variable} should name a file"));
    fs::read(path).unwrap()
}

/// Returns a machine with both controllers that starts from one slot
/// (REQ-CORE-018, REQ-MAINT-002).
fn machine(slot: usize) -> Machine {
    let mut slots = SlotLayout::default();
    slots.place(7, CardKind::HardDisk);
    let config = MachineConfig {
        slots,
        start_from: StartFrom::Slot(slot),
        ..MachineConfig::default()
    };
    let rom = SystemRom::from_image(&file("RUSTAPPLE_TEST_SYSTEM_ROM")).unwrap();
    let mut machine = Machine::new(config, rom);
    let disk_rom = file("RUSTAPPLE_TEST_DISK_ROM");
    machine.bus.disk.load_boot_rom(&disk_rom).unwrap();
    machine
}

/// Puts a disk in drive 1 (REQ-MAINT-002).
fn insert(machine: &mut Machine, format: DiskFormat, data: Vec<u8>) {
    let disk = DiskImage::new(format, data).unwrap();
    machine.bus.disk.drive_mut(0).insert(disk);
}

/// Takes the disk out as a file would hold it, after checking that everything
/// on it could be stored (REQ-DISK-004, REQ-MAINT-002).
fn eject(machine: &mut Machine) -> Vec<u8> {
    let disk = machine.bus.disk.drive_mut(0).eject().unwrap();
    assert!(disk.is_changed() && !disk.has_lost_data());
    disk.as_bytes().to_vec()
}

/// Checks that the screen shows a row (REQ-MAINT-002).
#[track_caller]
fn expect_row(machine: &Machine, expected: &str) {
    let screen = screen(machine);
    let found = screen.iter().any(|row| row.trim_end() == expected);
    assert!(found, "no {expected:?} in:\n{}", screen.join("\n"));
}

/// Saves a program with DOS, loads it from the saved image, and formats disks
/// that start (REQ-DISK-003, REQ-DISK-004).
#[test]
#[ignore = "needs ROMs and a DOS 3.3 disk"]
fn dos_saves_and_formats() {
    let mut dos = machine(6);
    insert(&mut dos, DiskFormat::DosOrder, file("RUSTAPPLE_TEST_DOS"));
    run(&mut dos, "", 900);
    // A greeting program may still wait for a key. The command is split so that
    // the listing does not look like the result.
    let program = "\u{3}\r\rNEW\r10 PRINT \"SA\";\"VED\"\r";
    run(&mut dos, &format!("{program}SAVE RUSTTEST\r"), 1500);
    let saved = eject(&mut dos);
    insert(&mut dos, DiskFormat::DosOrder, saved);
    run(&mut dos, "NEW\rHOME\rRUN RUSTTEST\r", 900);
    expect_row(&dos, "SAVED");

    for format in [
        DiskFormat::DosOrder,
        DiskFormat::ProDosOrder,
        DiskFormat::Nibble,
    ] {
        insert(&mut dos, format, vec![0; format.image_size()]);
        run(&mut dos, "INIT HELLO\r", 4500);
        let formatted = eject(&mut dos);
        let mut fresh = machine(6);
        insert(&mut fresh, format, formatted);
        run(&mut fresh, "", 1200);
        expect_row(&fresh, "SAVED");
        run(&mut fresh, "CATALOG\r", 300);
        expect_row(&fresh, " A 002 HELLO");
    }
}

/// Saves a program with ProDOS on a floppy disk and on a hard disk, and loads
/// both after a restart (REQ-DISK-004, REQ-DISK-005).
#[test]
#[ignore = "needs ROMs and ProDOS disks"]
fn prodos_saves() {
    let mut floppy = file("RUSTAPPLE_TEST_PRODOS");
    let mut volume = file("RUSTAPPLE_TEST_VOLUME");
    for round in 0..2 {
        let mut prodos = machine(6);
        insert(&mut prodos, DiskFormat::DosOrder, floppy.clone());
        let disk = Volume::new(volume.clone()).unwrap();
        prodos.bus.hard_disk.insert(0, disk);
        run(&mut prodos, "", 1200);
        // The third file in the list is BASIC.SYSTEM.
        run(&mut prodos, "\n\n\n\r", 900);
        if round == 0 {
            run(&mut prodos, "NEW\r10 PRINT \"SA\";\"VED\"\r", 300);
            // The machine remembers only one key, so nothing may be typed while
            // ProDOS is busy.
            run(&mut prodos, "SAVE RUSTTEST,S6,D1\r", 900);
            run(&mut prodos, "SAVE RUSTTEST,S7,D1\r", 900);
            floppy = eject(&mut prodos);
            let disk = prodos.bus.hard_disk.eject(0).unwrap();
            assert!(disk.is_changed());
            volume = disk.as_bytes().to_vec();
        } else {
            for slot in [6, 7] {
                run(
                    &mut prodos,
                    &format!("HOME\rRUN RUSTTEST,S{slot},D1\r"),
                    900,
                );
                expect_row(&prodos, "SAVED");
            }
        }
    }
}

/// Starts ProDOS from a hard disk (REQ-CORE-018, REQ-DISK-005).
#[test]
#[ignore = "needs ROMs and a ProDOS hard disk"]
fn prodos_starts_from_a_hard_disk() {
    let mut prodos = machine(7);
    let disk = Volume::new(file("RUSTAPPLE_TEST_VOLUME")).unwrap();
    prodos.bus.hard_disk.insert(0, disk);
    run(&mut prodos, "", 600);
    // The system bit map at $BF58 marks page zero, the stack, the screen and
    // the pages of ProDOS as taken, and MLI starts with a jump.
    assert_eq!(prodos.bus.peek(0xBF00), 0x4C);
    assert_eq!(prodos.bus.peek(0xBF58) & 0xCF, 0xCF);
}
