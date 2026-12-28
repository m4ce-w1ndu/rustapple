//! The chip for the built-in picture of the Quadra computers (REQ-MAC-023).

use crate::palette::Palette;

/// Bytes of the memory for the picture.
pub const MEMORY_BYTES: usize = 0x10_0000;

/// The version of the chip, in its place in the register.
const VERSION: u32 = 3 << 9;

/// The lines of a monitor with 640 x 480 pixels. The register shows them the
/// other way round.
const MONITOR: u32 = !6 & 7;

/// The interrupt for the end of a picture.
const PICTURE_ENDS: u32 = 1;

/// The interrupt for a line that the program chooses. Here it always comes at
/// the end of the picture.
const LINE_REACHED: u32 = 4;

/// The chip with its memory (REQ-MAC-023).
#[derive(Debug, Clone)]
pub struct Dafb {
    /// The memory for the picture.
    pub memory: Vec<u8>,
    /// What the program wrote to the registers.
    registers: Box<[u32; 0x100]>,
    /// The colours.
    pub palette: Palette,
    flags: u32,
}

impl Default for Dafb {
    /// Returns the chip after a reset (REQ-MAC-023).
    fn default() -> Self {
        Self {
            memory: vec![0; MEMORY_BYTES],
            registers: Box::new([0; 0x100]),
            palette: Palette::default(),
            flags: 0,
        }
    }
}

impl Dafb {
    /// Reads a register, all of which have 32 bits (REQ-MAC-023).
    pub fn read(&mut self, address: u32) -> u32 {
        match address & 0x3FC {
            0x01C => MONITOR,
            0x02C => VERSION,
            0x108 => self.flags,
            0x210 => u32::from(self.palette.read()),
            address => self.registers[address as usize / 4],
        }
    }

    /// Writes a register (REQ-MAC-023).
    pub fn write(&mut self, address: u32, value: u32) {
        let address = address & 0x3FC;
        self.registers[address as usize / 4] = value;
        match address {
            0x10C => self.flags &= !LINE_REACHED,
            0x114 => self.flags &= !PICTURE_ENDS,
            0x200 => self.palette.select(value as u8),
            0x210 => self.palette.write(value as u8),
            _ => {}
        }
    }

    /// Notes that a picture is complete (REQ-MAC-023).
    pub fn finish_picture(&mut self) {
        self.flags |= PICTURE_ENDS | LINE_REACHED;
    }

    /// Says whether the chip asks for an interrupt (REQ-MAC-023).
    pub fn is_interrupting(&self) -> bool {
        self.flags & self.registers[0x41] & 7 != 0
    }

    /// Returns the start of the picture in the memory (REQ-MAC-023).
    pub fn start(&self) -> usize {
        ((self.registers[0] & 0xFFF) << 9 | (self.registers[1] & 0xF) << 5) as usize
    }

    /// Returns the bytes from one line to the next (REQ-MAC-023).
    pub fn line_bytes(&self) -> usize {
        (self.registers[2] & 0xFFF) as usize * 4
    }

    /// Returns the bits of a pixel, or nothing if the picture is off
    /// (REQ-MAC-023).
    pub fn pixel_bits(&self) -> Option<u32> {
        if self.line_bytes() == 0 {
            return None;
        }
        Some(match self.registers[0x88] & 0x1C {
            0x00 => 1,
            0x08 => 2,
            0x10 => 4,
            0x18 => 8,
            0x14 => 32,
            _ => return None,
        })
    }

    /// Returns the registers (REQ-MAINT-002).
    #[doc(hidden)]
    pub fn registers(&self) -> &[u32; 0x100] {
        &self.registers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the interrupts come only if they are wanted, and stay until
    /// the program clears them (REQ-MAC-023).
    #[test]
    fn interrupts_stay_until_cleared() {
        let mut chip = Dafb::default();
        chip.finish_picture();
        assert!(!chip.is_interrupting());
        chip.write(0x104, LINE_REACHED);
        assert!(chip.is_interrupting());
        chip.write(0x114, 0);
        assert_eq!(chip.read(0x108), LINE_REACHED);
        chip.write(0x10C, 0);
        assert!(!chip.is_interrupting());
    }

    /// Checks the place and the depth of the picture, and that the monitor shows
    /// its lines the other way round (REQ-MAC-023).
    #[test]
    fn registers_describe_the_picture() {
        let mut chip = Dafb::default();
        assert_eq!((chip.pixel_bits(), chip.read(0x1C)), (None, 1));
        for (address, value) in [(0x0, 2), (0x4, 3), (0x8, 256)] {
            chip.write(address, value);
        }
        assert_eq!((chip.start(), chip.line_bytes()), (1024 + 96, 1024));
        for (value, bits) in [(0x00, 1), (0x08, 2), (0x10, 4), (0x18, 8), (0x14, 32)] {
            chip.write(0x220, value);
            assert_eq!(chip.pixel_bits(), Some(bits));
        }
    }
}
