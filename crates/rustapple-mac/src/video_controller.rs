//! The chip of the Macintosh IIci for the built-in picture and for collecting
//! interrupts (REQ-MAC-018).

/// Interrupts that the chip collects.
pub mod source {
    /// The SCSI port wants to move data.
    pub const SCSI_DATA: u8 = 0x01;
    /// The picture, or a card in a slot.
    pub const SLOT: u8 = 0x02;
    /// The SCSI port wants attention.
    pub const SCSI: u8 = 0x08;
    /// The sound chip wants more samples.
    pub const SOUND: u8 = 0x10;
}

/// The built-in picture among the slots.
const PICTURE_SLOT: u8 = 0x40;

/// The number that a monitor with 640 x 480 pixels gives, in its place in the
/// register.
const MONITOR: u8 = 6 << 3;

/// The registers of the chip (REQ-MAC-018).
#[derive(Debug, Clone)]
pub struct VideoController {
    port: u8,
    expansion: u8,
    /// Slots that want attention.
    slots: u8,
    slots_enabled: u8,
    /// Interrupts that were noted, and those that reach the processor.
    flags: u8,
    enabled: u8,
    /// The number of colours and whether there is a picture at all.
    monitor: u8,
    test: u8,
}

impl Default for VideoController {
    /// Returns the chip after a reset (REQ-MAC-018).
    fn default() -> Self {
        Self {
            port: 0xFF,
            expansion: 0,
            slots: 0,
            slots_enabled: 0,
            flags: 0,
            enabled: 0,
            monitor: 0,
            test: 0,
        }
    }
}

impl VideoController {
    /// Returns the number of the register for an address (REQ-MAC-018).
    ///
    /// The chip replaces a second interface adapter, so its registers for
    /// interrupts can be reached in the places of that as well.
    fn register(offset: u32) -> u32 {
        match offset >> 9 & 0x0F {
            13 => 0x03,
            14 => 0x13,
            _ => offset & 0x13,
        }
    }

    /// Reads a register (REQ-MAC-018).
    pub fn read(&self, offset: u32) -> u8 {
        match Self::register(offset) {
            0x00 => self.port,
            0x01 => self.expansion,
            // A slot that wants attention has a low line.
            0x02 => !self.slots & 0x7F,
            0x03 => self.flags() | u8::from(self.is_interrupting()) << 7,
            0x10 => self.monitor & !0x38 | MONITOR,
            0x11 => self.test,
            0x12 => self.slots_enabled,
            0x13 => self.enabled,
            _ => 0,
        }
    }

    /// Writes a register (REQ-MAC-018).
    pub fn write(&mut self, offset: u32, value: u8) {
        // The highest bit says whether the others are set or cleared.
        let change = |old: u8| {
            if value & 0x80 != 0 {
                old | value & 0x7F
            } else {
                old & !value
            }
        };
        match Self::register(offset) {
            0x00 => self.port = value,
            0x01 => self.expansion = value,
            0x02 => self.slots &= !(value & 0x7F),
            0x03 => self.flags &= !(value & 0x7F),
            0x10 => self.monitor = value,
            0x11 => self.test = value,
            0x12 => self.slots_enabled = change(self.slots_enabled),
            0x13 => self.enabled = change(self.enabled),
            _ => {}
        }
    }

    /// Returns the interrupts that wait (REQ-MAC-018).
    fn flags(&self) -> u8 {
        let has_slot = self.slots & self.slots_enabled != 0;
        self.flags | if has_slot { source::SLOT } else { 0 }
    }

    /// Notes that a device wants attention (REQ-MAC-018).
    pub fn raise(&mut self, sources: u8) {
        self.flags |= sources;
    }

    /// Notes that a picture is complete (REQ-MAC-018).
    pub fn finish_picture(&mut self) {
        self.slots |= PICTURE_SLOT;
    }

    /// Notes that the next picture starts (REQ-MAC-018).
    ///
    /// Programs that do not take the interrupt wait for both changes.
    pub fn start_picture(&mut self) {
        self.slots &= !PICTURE_SLOT;
    }

    /// Says whether the chip asks for an interrupt (REQ-MAC-018).
    pub fn is_interrupting(&self) -> bool {
        self.flags() & self.enabled & 0x7F != 0
    }

    /// Returns the bits of a pixel, or nothing if the picture is off
    /// (REQ-MAC-018).
    pub fn pixel_bits(&self) -> Option<u32> {
        (self.monitor & 0x40 == 0).then_some(1 << (self.monitor & 3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the end of a picture reaches the processor if the program
    /// wants it, through both places of the registers (REQ-MAC-018).
    #[test]
    fn pictures_interrupt() {
        let mut chip = VideoController::default();
        chip.finish_picture();
        assert!(!chip.is_interrupting());
        chip.write(0x12, 0xC0);
        chip.write(0x1C13, 0x82);
        assert!(chip.is_interrupting());
        assert_eq!(chip.read(0x02) & 0x40, 0);
        assert_eq!(chip.read(0x1A03), 0x82);
        chip.write(0x02, 0x40);
        assert!(!chip.is_interrupting());
        chip.write(0x10, 3);
        assert_eq!(chip.pixel_bits(), Some(8));
        assert_eq!(chip.read(0x10), 0x33);
    }
}
