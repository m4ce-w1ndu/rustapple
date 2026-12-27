//! A tiny ROM written for this project.
//!
//! It gives the processor something legal to run when the user has not
//! supplied an Apple ROM (REQ-MAINT-004).

use crate::memory::ROM_SIZE;

/// A program that counts in X and clicks the speaker each time X wraps.
///
/// One pass of the outer loop is about 1,290 cycles, so the speaker makes a
/// low tone of roughly 400 Hz.
const PROGRAM: [u8; 11] = [
    0xA2, 0x00, // D000: LDX #$00
    0xE8, // D002: INX
    0xD0, 0xFD, // D003: BNE $D002
    0xAD, 0x30, 0xC0, // D005: LDA $C030
    0x4C, 0x00, 0xD0, // D008: JMP $D000
];

/// Offset of the reset vector, `$FFFC`, within the ROM.
const RESET_VECTOR_OFFSET: usize = 0x2FFC;

/// Builds the diagnostic ROM image (REQ-CORE-005, REQ-MAINT-004).
pub fn diagnostic_rom() -> Vec<u8> {
    let mut rom = vec![0; ROM_SIZE];
    rom[..PROGRAM.len()].copy_from_slice(&PROGRAM);
    rom[RESET_VECTOR_OFFSET..RESET_VECTOR_OFFSET + 2].copy_from_slice(&0xD000_u16.to_le_bytes());
    rom
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::SystemBus;
    use crate::cpu::{Cpu, CpuVariant};
    use crate::timing::CPU_CLOCK_HZ;

    /// Runs the ROM for about a second and checks that it never faults and
    /// moves the speaker both ways (REQ-CORE-001, REQ-CORE-011).
    #[test]
    fn diagnostic_rom_runs_and_clicks() {
        let mut bus = SystemBus::new(8_000);
        bus.memory.load_rom(&diagnostic_rom()).unwrap();
        let mut cpu = Cpu::new(CpuVariant::Nmos6502);
        cpu.reset(&mut bus);

        let mut elapsed = 0;
        while elapsed < CPU_CLOCK_HZ {
            let cycles = cpu.step(&mut bus).unwrap();
            bus.speaker.advance(cycles);
            elapsed += cycles;
        }
        assert!(bus.speaker.samples().iter().any(|sample| *sample > 0.0));
        assert!(bus.speaker.samples().iter().any(|sample| *sample < 0.0));
    }
}
