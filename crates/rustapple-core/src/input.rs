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

/// Cycles that a paddle timer runs for each step of the paddle.
///
/// The ROM routine that reads a paddle counts once every 11 cycles.
const CYCLES_PER_STEP: u32 = 11;

/// The four paddle inputs and their timers (REQ-CORE-010).
///
/// The machine cannot measure a voltage. Each paddle sets how long a timer
/// runs, and programs count until it stops.
#[derive(Debug, Clone, Copy, Default)]
pub struct Paddles {
    /// The positions, from 0 to 255.
    pub positions: [u8; 4],
    /// Cycles since the timers were started.
    elapsed: u32,
}

impl Paddles {
    /// Starts all four timers, as an access to `$C070` does (REQ-CORE-010).
    pub fn trigger(&mut self) {
        self.elapsed = 0;
    }

    /// Moves time forward (REQ-CORE-002, REQ-CORE-010).
    pub fn advance(&mut self, cycles: u32) {
        self.elapsed = self.elapsed.saturating_add(cycles);
    }

    /// Says whether the timer of a paddle is still running (REQ-CORE-010).
    ///
    /// # Panics
    ///
    /// Panics if `paddle` is not below 4.
    pub fn is_running(&self, paddle: usize) -> bool {
        self.elapsed < u32::from(self.positions[paddle]) * CYCLES_PER_STEP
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
