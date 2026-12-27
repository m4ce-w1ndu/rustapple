//! Timing constants of the NTSC Apple II.

/// Processor cycles in one scan line, including the horizontal blank.
pub const CYCLES_PER_LINE: u32 = 65;

/// Scan lines in one frame, including the vertical blank.
pub const LINES_PER_FRAME: u32 = 262;

/// Processor cycles in one video frame (REQ-CORE-008).
pub const CYCLES_PER_FRAME: u32 = CYCLES_PER_LINE * LINES_PER_FRAME;

/// Average processor speed in cycles per second.
///
/// The machine divides a 14.31818 MHz crystal by 14, but stretches the last
/// cycle of each line by two crystal periods to keep lines in step with the
/// colour signal. A line is therefore 912 crystal periods for 65 cycles.
pub const CPU_CLOCK_HZ: u32 = 1_020_484;

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the derived frame length and clock against the crystal
    /// (REQ-CORE-002, REQ-CORE-008).
    #[test]
    fn constants_match_the_crystal() {
        let crystal_hz = 14_318_180_u64;
        assert_eq!(CYCLES_PER_FRAME, 17_030);
        assert_eq!(
            u64::from(CPU_CLOCK_HZ),
            crystal_hz * u64::from(CYCLES_PER_LINE) / 912
        );
    }
}
