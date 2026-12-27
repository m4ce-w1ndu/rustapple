//! The counters that decide which byte the video circuit fetches.

use crate::display::DisplaySwitches;
use crate::timing::CYCLES_PER_LINE;

/// Returns the address that the video circuit reads at a moment in the frame
/// (REQ-CORE-014).
///
/// `frame_cycle` counts from the start of the first line. A line begins with
/// 25 cycles in which the beam returns to the left, and 40 visible ones follow.
/// The circuit keeps reading while the beam returns, because this also
/// refreshes the RAM, and it does so at addresses that follow from its counters.
/// The arithmetic below is that of the hardware, as Jim Sather describes it in
/// "Understanding the Apple II".
pub(crate) fn fetch_address(frame_cycle: u32, switches: DisplaySwitches, is_iie: bool) -> u16 {
    // Both results are far below the limits of 16 bits.
    let line = (frame_cycle / CYCLES_PER_LINE) as u16;
    let clock = ((frame_cycle + 40) % CYCLES_PER_LINE) as u16;

    // The horizontal counter has 64 states for 65 cycles, and stays in its first
    // state for two of them.
    let horizontal = 0x18 + clock - u16::from(clock >= 41);
    // The vertical counter runs from 256 to 511 and then restarts at 250.
    let vertical = if line < 256 { 256 + line } else { line - 6 };

    let mixed_text = switches.mixed && vertical & 0xA0 == 0xA0;
    let hires = switches.hires && !switches.text && !mixed_text;

    // Address bits 3 to 6 are a sum. It lets rows of 40 bytes share groups of
    // 128 without a multiplication.
    let third = vertical >> 6 & 0x03;
    let sum = 0x0D + (horizontal >> 3 & 0x07) + (third << 2 | third);
    let row = vertical >> 3 & 0x07;
    let address = (horizontal & 0x07) | (sum & 0x0F) << 3 | row << 7;

    if hires {
        let page = if switches.page2 { 0x4000 } else { 0x2000 };
        page | address | (vertical & 0x07) << 10
    } else {
        let page = if switches.page2 { 0x0800 } else { 0x0400 };
        // Before the IIe, text was fetched from elsewhere during the return.
        let returning = !is_iie && clock >= 40;
        page | address | u16::from(returning) << 12
    }
}

#[cfg(test)]
mod tests {
    use super::super::{COLUMNS, FRAME_HEIGHT, hires_line_address, text_row_address};
    use super::*;

    /// Checks every visible position against the addresses that the picture is
    /// drawn from (REQ-CORE-014, REQ-VIDEO-003).
    #[test]
    fn scanner_matches_the_picture() {
        for page2 in [false, true] {
            let text = DisplaySwitches {
                page2,
                ..DisplaySwitches::default()
            };
            let hires = DisplaySwitches {
                text: false,
                hires: true,
                ..text
            };
            for y in 0..FRAME_HEIGHT {
                for column in 0..COLUMNS {
                    let cycle = y as u32 * CYCLES_PER_LINE + 25 + column as u32;
                    assert_eq!(
                        fetch_address(cycle, text, true),
                        text_row_address(page2, y / 8) + column as u16
                    );
                    assert_eq!(
                        fetch_address(cycle, hires, true),
                        hires_line_address(page2, y) + column as u16
                    );
                }
            }
        }
    }
}
