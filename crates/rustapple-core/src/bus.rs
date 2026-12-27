//! The system bus, which connects the processor to memory and devices.

use crate::cpu::Bus;
use crate::display::DisplaySwitches;
use crate::input::KeyboardLatch;
use crate::memory::Memory;
use crate::speaker::Speaker;

/// Memory and every device the processor reaches by address
/// (REQ-CORE-004, REQ-CORE-007).
#[derive(Debug, Clone)]
pub struct SystemBus {
    /// RAM and ROM.
    pub memory: Memory,
    /// The display soft switches.
    pub display: DisplaySwitches,
    /// The keyboard latch.
    pub keyboard: KeyboardLatch,
    /// The speaker.
    pub speaker: Speaker,
}

impl SystemBus {
    /// Creates a bus with empty memory and a speaker that uses `sample_rate`
    /// (REQ-CORE-004, REQ-CORE-011).
    pub fn new(sample_rate: u32) -> Self {
        Self {
            memory: Memory::new(),
            display: DisplaySwitches::default(),
            keyboard: KeyboardLatch::default(),
            speaker: Speaker::new(sample_rate),
        }
    }

    /// Performs the side effects that reads and writes of an address share
    /// (REQ-CORE-007).
    ///
    /// Most soft switches on the II Plus decode only the address and ignore
    /// the direction of the transfer.
    fn touch(&mut self, address: u16) {
        match address {
            0xC010..=0xC01F => self.keyboard.clear_strobe(),
            0xC030..=0xC03F => self.speaker.toggle(),
            0xC050..=0xC057 => self.display.access(address),
            _ => {}
        }
    }
}

impl Bus for SystemBus {
    /// Reads memory or a device register (REQ-CORE-004, REQ-CORE-007).
    ///
    /// Switches that return no data read as zero for now. On the hardware they
    /// return the byte the video circuit is fetching.
    fn read(&mut self, address: u16) -> u8 {
        self.touch(address);
        match address {
            0xC000..=0xC00F => self.keyboard.read(),
            _ => self.memory.read(address),
        }
    }

    /// Writes memory or triggers a device register (REQ-CORE-004,
    /// REQ-CORE-007).
    fn write(&mut self, address: u16, value: u8) {
        self.touch(address);
        self.memory.write(address, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that display switches react to reads and writes alike
    /// (REQ-CORE-007).
    #[test]
    fn reads_and_writes_both_move_switches() {
        let mut bus = SystemBus::new(44_100);
        bus.read(0xC050);
        bus.write(0xC057, 0);
        assert!(!bus.display.text);
        assert!(bus.display.hires);
    }

    /// Checks the keyboard protocol that programs use (REQ-CORE-009).
    #[test]
    fn program_reads_and_acknowledges_a_key() {
        let mut bus = SystemBus::new(44_100);
        bus.keyboard.press(b'Z');
        assert_eq!(bus.read(0xC000), b'Z' | 0x80);
        bus.read(0xC010);
        assert_eq!(bus.read(0xC000), b'Z');
    }
}
