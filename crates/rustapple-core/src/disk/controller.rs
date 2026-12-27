//! The Disk II controller card.

use std::error::Error;
use std::fmt;

use super::DiskDrive;
use crate::timing::CPU_CLOCK_HZ;

/// Size in bytes of the program on the card that starts a disk.
pub const BOOT_ROM_SIZE: usize = 256;

/// Cycles for one byte to pass under the head: eight bits of four cycles.
const CYCLES_PER_BYTE: u32 = 32;

/// How long the disk keeps turning after the program switches the motor off.
///
/// A timer on the card does this, so that a program which soon needs the disk
/// again does not have to wait for it to get up to speed.
const SPIN_DOWN_CYCLES: u32 = CPU_CLOCK_HZ;

/// The reason a boot ROM was refused (REQ-DISK-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootRomSizeError {
    /// Size of the refused image in bytes.
    pub actual: usize,
}

impl fmt::Display for BootRomSizeError {
    /// Explains the size mismatch in plain words (REQ-DISK-003).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the Disk II ROM must be {BOOT_ROM_SIZE} bytes, but this image has {}",
            self.actual
        )
    }
}

impl Error for BootRomSizeError {}

/// The controller card and its two drives (REQ-DISK-002, REQ-DISK-003).
///
/// The card is modelled one disk byte at a time. The hardware works on bits,
/// which only matters for some forms of copy protection. All disks count as
/// write protected until writing is supported (REQ-DISK-004).
#[derive(Debug, Clone)]
pub struct DiskController {
    drives: [DiskDrive; 2],
    boot_rom: Option<Box<[u8]>>,
    /// Index of the drive the card is talking to.
    selected: usize,
    /// The stepper magnets that are on, one bit each.
    magnets: u8,
    motor_on: bool,
    /// Cycles until the disk stops, counted while the motor is off.
    spin_down: u32,
    /// Progress towards the next byte, in cycles.
    byte_cycles: u32,
    /// The last byte read from the disk.
    latch: u8,
    /// Whether the program has not seen the byte in the latch yet.
    latch_is_new: bool,
    /// The switch called Q6, which chooses between data and status.
    status_selected: bool,
}

impl Default for DiskController {
    /// Creates a card with two empty drives and no boot ROM (REQ-DISK-002).
    fn default() -> Self {
        Self {
            drives: Default::default(),
            boot_rom: None,
            selected: 0,
            magnets: 0,
            motor_on: false,
            spin_down: 0,
            byte_cycles: 0,
            latch: 0,
            latch_is_new: false,
            status_selected: false,
        }
    }
}

impl DiskController {
    /// Returns a drive for inserting or ejecting a disk (REQ-DISK-002).
    ///
    /// # Panics
    ///
    /// Panics if `index` is not 0 or 1.
    pub fn drive_mut(&mut self, index: usize) -> &mut DiskDrive {
        &mut self.drives[index]
    }

    /// Installs the boot ROM supplied by the host (REQ-DISK-003).
    ///
    /// Without it the machine does not see the card and cannot start from a
    /// disk.
    ///
    /// # Errors
    ///
    /// Returns [`BootRomSizeError`] if the image is not exactly
    /// [`BOOT_ROM_SIZE`] bytes long.
    pub fn load_boot_rom(&mut self, image: &[u8]) -> Result<(), BootRomSizeError> {
        if image.len() != BOOT_ROM_SIZE {
            return Err(BootRomSizeError {
                actual: image.len(),
            });
        }
        self.boot_rom = Some(image.into());
        Ok(())
    }

    /// Says whether a boot ROM is installed (REQ-DISK-003).
    pub fn has_boot_rom(&self) -> bool {
        self.boot_rom.is_some()
    }

    /// Reads the boot ROM, which the processor sees at `$C600`
    /// (REQ-DISK-003).
    pub fn read_boot_rom(&self, offset: u8) -> u8 {
        self.boot_rom
            .as_ref()
            .map_or(0, |rom| rom[usize::from(offset)])
    }

    /// Switches everything off, as the machine's reset line does
    /// (REQ-CORE-003, REQ-DISK-003).
    pub fn reset(&mut self) {
        self.selected = 0;
        self.magnets = 0;
        self.motor_on = false;
        self.spin_down = 0;
        self.status_selected = false;
    }

    /// Says whether the selected drive's disk is turning (REQ-DISK-003).
    pub fn is_spinning(&self) -> bool {
        self.motor_on || self.spin_down > 0
    }

    /// Turns the disk for some processor cycles (REQ-CORE-002,
    /// REQ-DISK-003).
    pub fn advance(&mut self, cycles: u32) {
        if !self.is_spinning() {
            return;
        }
        if !self.motor_on {
            self.spin_down = self.spin_down.saturating_sub(cycles);
        }
        self.byte_cycles += cycles;
        while self.byte_cycles >= CYCLES_PER_BYTE {
            self.byte_cycles -= CYCLES_PER_BYTE;
            if let Some(byte) = self.drives[self.selected].next_byte() {
                self.latch = byte;
                self.latch_is_new = true;
            }
        }
    }

    /// Applies an access to one of the card's 16 addresses and returns the
    /// value on the bus (REQ-CORE-007, REQ-DISK-003).
    ///
    /// The switches react to reads and writes alike.
    pub fn access(&mut self, address: u16) -> u8 {
        let on = address & 0x01 != 0;
        match address & 0x0F {
            offset @ 0x0..=0x7 => {
                let magnet = 1 << (offset >> 1);
                if on {
                    self.magnets |= magnet;
                } else {
                    self.magnets &= !magnet;
                }
                // The magnets have power only while the drive is running.
                if self.is_spinning() {
                    self.drives[self.selected].step(self.magnets);
                }
            }
            0x8 => {
                if self.motor_on {
                    self.spin_down = SPIN_DOWN_CYCLES;
                }
                self.motor_on = false;
            }
            0x9 => self.motor_on = true,
            offset @ (0xA | 0xB) => self.selected = usize::from(offset - 0xA),
            0xC | 0xD => self.status_selected = on,
            // Q7, which starts writing, has no effect yet.
            _ => {}
        }
        // Only even addresses put the card's data on the bus.
        if on { 0 } else { self.read_latch() }
    }

    /// Reads the data latch or the write protect status (REQ-DISK-003).
    ///
    /// Programs wait for a byte by testing bit 7. On the hardware that bit
    /// goes low when the next byte starts to shift in. Clearing it after the
    /// first read has the same effect: no byte is seen twice.
    fn read_latch(&mut self) -> u8 {
        if self.status_selected {
            return 0x80;
        }
        if std::mem::take(&mut self.latch_is_new) {
            self.latch
        } else {
            self.latch & 0x7F
        }
    }

    /// Returns the drive whose disk is turning, if any (REQ-DISK-003,
    /// REQ-UI-005).
    ///
    /// The real drives show this with a red light.
    pub fn active_drive(&self) -> Option<usize> {
        self.is_spinning().then_some(self.selected)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DiskFormat, DiskImage};
    use super::*;

    /// Returns a card with a nibble disk whose tracks are filled with
    /// `$80 + track` (REQ-MAINT-002).
    fn card_with_disk() -> DiskController {
        let data = (0..232_960).map(|index| 0x80 + (index / 6656) as u8);
        let mut card = DiskController::default();
        card.drive_mut(0)
            .insert(DiskImage::new(DiskFormat::Nibble, data.collect()).unwrap());
        card
    }

    /// Checks that bytes arrive every 32 cycles and are seen once
    /// (REQ-DISK-003).
    #[test]
    fn bytes_arrive_at_disk_speed() {
        let mut card = card_with_disk();
        card.access(0xC0E9);
        card.advance(31);
        assert_eq!(card.access(0xC0EC) & 0x80, 0);
        card.advance(1);
        assert_eq!(card.access(0xC0EC), 0x80);
        assert_eq!(card.access(0xC0EC) & 0x80, 0);
    }

    /// Checks that the head moves only while the motor runs (REQ-DISK-003).
    #[test]
    fn stepping_needs_the_motor() {
        let mut card = card_with_disk();
        for (motor, expected) in [(0xC0E8, 0x80), (0xC0E9, 0x81)] {
            card.access(motor);
            // Magnets one and two in turn, which is one whole track.
            for address in [0xC0E3, 0xC0E2, 0xC0E5, 0xC0E4] {
                card.access(address);
            }
            card.access(0xC0E9);
            card.advance(CYCLES_PER_BYTE);
            assert_eq!(card.access(0xC0EC), expected);
        }
    }

    /// Checks that the disk keeps turning for a second after the motor is
    /// switched off (REQ-DISK-003).
    #[test]
    fn disk_spins_down_after_a_second() {
        let mut card = card_with_disk();
        card.access(0xC0E9);
        card.access(0xC0E8);
        card.advance(SPIN_DOWN_CYCLES - 1);
        assert!(card.is_spinning());
        card.advance(1);
        assert!(!card.is_spinning());
    }

    /// Checks that the status switch reports write protection
    /// (REQ-DISK-003).
    #[test]
    fn disks_are_write_protected() {
        let mut card = card_with_disk();
        card.access(0xC0ED);
        assert_eq!(card.access(0xC0EE), 0x80);
    }

    /// Checks that the light follows the motor and the selected drive
    /// (REQ-UI-005).
    #[test]
    fn active_drive_is_reported() {
        let mut card = card_with_disk();
        assert_eq!(card.active_drive(), None);
        card.access(0xC0E9);
        assert_eq!(card.active_drive(), Some(0));
        card.access(0xC0EB);
        assert_eq!(card.active_drive(), Some(1));
    }
}
