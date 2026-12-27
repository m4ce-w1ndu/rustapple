//! Starts a small program from a hard disk made for this test.

use rustapple_core::assembler::assemble;
use rustapple_core::banking::Bank;
use rustapple_core::builtin::builtin_rom;
use rustapple_core::cpu::{Bus, CpuVariant};
use rustapple_core::disk::hard_disk::Volume;
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::Model;
use rustapple_core::slots::{CardKind, SlotLayout};

/// Starts block 0 and lets it load block 2 through the driver, whose address it
/// has to work out like any other program. It then writes a copy of the block
/// (REQ-CORE-016, REQ-DISK-004, REQ-DISK-005).
#[test]
fn volume_starts_reads_and_writes() {
    let source = "
        .org $0800
        .byte 1
        stx $43         ; the unit
        txa
        lsr a
        lsr a
        lsr a
        lsr a
        ora #$C0
        sta $11         ; the page of the firmware
        lda #0
        sta $10
        ldy #$FF
        lda ($10),y     ; its last byte is the start of the driver
        sta $10
        lda #1
        sta $42
        lda #0
        sta $44
        lda #$20
        sta $45
        lda #2
        sta $46
        lda #0
        sta $47
        jsr driver
        sta $12
        lda #3          ; past the end
        sta $46
        jsr driver
        sta $13
        lda #1          ; write what was read to block 1
        sta $46
        lda #2
        sta $42
        jsr driver
        sta $14
        lda #0          ; status
        sta $42
        jsr driver
        stx $15
@stop:  jmp @stop
driver: jmp ($10)
    ";
    let code = assemble(CpuVariant::Nmos6502, source).unwrap();
    let mut image = vec![0; 3 * 512];
    let code = &code.segments[0].bytes;
    image[..code.len()].copy_from_slice(code);
    image[1024] = 0xAA;
    image[1535] = 0xBB;

    for (slot, protected) in [(7, false), (5, true)] {
        let mut slots = SlotLayout::default();
        slots.place(slot, CardKind::HardDisk);
        let config = MachineConfig {
            slots,
            ..MachineConfig::default()
        };
        let mut machine = Machine::new(config, builtin_rom(Model::AppleIIPlus));
        let mut volume = Volume::new(image.clone()).unwrap();
        volume.set_write_protected(protected);
        machine.bus.hard_disk.insert(0, volume);
        machine.cpu.pc = 0xC000 + 0x100 * slot as u16;
        for _ in 0..40_000 {
            machine.cpu.step(&mut machine.bus).unwrap();
        }
        let mut read = |address| machine.bus.memory.read(Bank::Main, address);
        assert_eq!([read(0x2000), read(0x21FF)], [0xAA, 0xBB]);
        // Success, input error, the result of writing, and three blocks in all.
        let written = if protected { 0x2B } else { 0 };
        assert_eq!(
            [0x12, 0x13, 0x14, 0x15].map(&mut read),
            [0, 0x27, written, 3]
        );
        assert_eq!(machine.bus.read(0x0012), 0);

        let volume = machine.bus.hard_disk.eject(0).unwrap();
        assert_eq!(volume.is_changed(), !protected);
        let mut expected = image.clone();
        if !protected {
            expected.copy_within(1024..1536, 512);
        }
        assert_eq!(volume.as_bytes(), expected);
    }
}
