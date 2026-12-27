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
/// has to work out like any other program (REQ-CORE-016, REQ-DISK-005).
#[test]
fn volume_starts_and_reads_blocks() {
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
        lda #2          ; write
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

    for slot in [7, 5] {
        let mut slots = SlotLayout::default();
        slots.place(slot, CardKind::HardDisk);
        let config = MachineConfig {
            slots,
            ..MachineConfig::default()
        };
        let mut machine = Machine::new(config, builtin_rom(Model::AppleIIPlus));
        let volume = Volume::new(image.clone()).unwrap();
        machine.bus.hard_disk.insert(0, volume);
        machine.cpu.pc = 0xC000 + 0x100 * slot as u16;
        for _ in 0..40_000 {
            machine.cpu.step(&mut machine.bus).unwrap();
        }
        let mut read = |address| machine.bus.memory.read(Bank::Main, address);
        assert_eq!([read(0x2000), read(0x21FF)], [0xAA, 0xBB]);
        // Success, input error, write protected, and three blocks in all.
        assert_eq!([0x12, 0x13, 0x14, 0x15].map(&mut read), [0, 0x27, 0x2B, 3]);
        assert_eq!(machine.bus.read(0x0012), 0);
    }
}
