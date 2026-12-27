//! RAM and ROM storage.
//!
//! This module holds the bytes behind the processor's address space. The input
//! and output range from `$C000` to `$CFFF` is not memory and is handled by the
//! system bus.

/// Size of the main RAM bank in bytes.
///
/// The Apple II Plus shows 48K of it directly. The top 16K is what a language
/// card would provide, and is allocated now so that REQ-CORE-006 can use it.
const RAM_SIZE: usize = 0x1_0000;

/// First address of the input and output range, just past visible RAM.
const IO_START: u16 = 0xC000;

/// The RAM of the emulated machine (REQ-CORE-004).
#[derive(Debug, Clone)]
pub struct Memory {
    ram: Box<[u8]>,
}

impl Memory {
    /// Creates memory with all RAM set to zero (REQ-CORE-004).
    ///
    /// Real RAM powers up with unpredictable contents. Zeros keep every run
    /// identical, as REQ-CORE-008 asks.
    pub fn new() -> Self {
        Self {
            ram: vec![0; RAM_SIZE].into_boxed_slice(),
        }
    }

    /// Reads the byte at `address` (REQ-CORE-004).
    ///
    /// Addresses with nothing behind them read as zero. The real machine would
    /// return whatever the video circuit had last put on the bus.
    pub fn read(&self, address: u16) -> u8 {
        match address {
            0..IO_START => self.ram[usize::from(address)],
            _ => 0,
        }
    }

    /// Writes `value` to `address` if RAM is visible there (REQ-CORE-004).
    ///
    /// Writes to any other address are ignored.
    pub fn write(&mut self, address: u16, value: u8) {
        if address < IO_START {
            self.ram[usize::from(address)] = value;
        }
    }
}

impl Default for Memory {
    /// Creates the same zeroed memory as [`Memory::new`] (REQ-CORE-004).
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that both ends of visible RAM keep what is written to them
    /// (REQ-CORE-004).
    #[test]
    fn ram_keeps_written_bytes() {
        let mut memory = Memory::new();
        memory.write(0x0000, 0x12);
        memory.write(0xBFFF, 0x34);
        assert_eq!(memory.read(0x0000), 0x12);
        assert_eq!(memory.read(0xBFFF), 0x34);
    }
}
