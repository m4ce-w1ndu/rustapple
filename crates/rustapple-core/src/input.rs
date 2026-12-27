//! Keyboard and joystick input.

/// The keyboard latch read at `$C000` (REQ-CORE-009).
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardLatch(u8);

impl KeyboardLatch {
    /// Bit 7, the strobe, which tells a program that a key is waiting.
    const STROBE: u8 = 0x80;

    /// Latches the ASCII code of a key press (REQ-CORE-009).
    ///
    /// A key that has not been read yet is replaced, as on the hardware.
    pub fn press(&mut self, ascii: u8) {
        self.0 = ascii | Self::STROBE;
    }

    /// Returns the latched code, with bit 7 set if the key is new
    /// (REQ-CORE-009).
    pub fn read(self) -> u8 {
        self.0
    }

    /// Marks the key as seen without erasing its code (REQ-CORE-009).
    pub fn clear_strobe(&mut self) {
        self.0 &= !Self::STROBE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that clearing the strobe keeps the key code (REQ-CORE-009).
    #[test]
    fn strobe_clears_but_code_remains() {
        let mut latch = KeyboardLatch::default();
        latch.press(b'A');
        assert_eq!(latch.read(), 0xC1);
        latch.clear_strobe();
        assert_eq!(latch.read(), 0x41);
    }
}
