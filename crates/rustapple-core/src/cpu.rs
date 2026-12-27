//! The 6502 and 65C02 processors.
//!
//! The processor reaches everything else through the [`Bus`] trait, so it can
//! be tested against a plain array of bytes.

/// The processor's view of the rest of the machine (REQ-CORE-004).
pub trait Bus {
    /// Reads the byte at `address` (REQ-CORE-004, REQ-CORE-007).
    ///
    /// This takes `&mut self` because reading some Apple II addresses changes
    /// the state of the machine.
    fn read(&mut self, address: u16) -> u8;

    /// Writes `value` to `address` (REQ-CORE-004, REQ-CORE-007).
    fn write(&mut self, address: u16, value: u8);

    /// Reads a 16-bit value stored low byte first (REQ-CORE-004).
    ///
    /// The address of the second byte wraps from `$FFFF` to `$0000`.
    fn read_word(&mut self, address: u16) -> u16 {
        let low = self.read(address);
        let high = self.read(address.wrapping_add(1));
        u16::from_le_bytes([low, high])
    }
}

/// The processor status register, commonly called P (REQ-CORE-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    /// Set when an addition carries or a subtraction does not borrow.
    pub carry: bool,
    /// Set when the last result was zero.
    pub zero: bool,
    /// Set while maskable interrupts are blocked.
    pub interrupt_disable: bool,
    /// Set while arithmetic works in binary coded decimal.
    pub decimal: bool,
    /// Set when signed arithmetic overflows.
    pub overflow: bool,
    /// Copy of bit 7 of the last result.
    pub negative: bool,
}

impl Status {
    /// Sets the zero and negative flags from a result (REQ-CORE-001).
    ///
    /// Most instructions that load or compute a value do this.
    #[cfg_attr(not(test), expect(dead_code))]
    fn set_zero_negative(&mut self, value: u8) {
        self.zero = value == 0;
        self.negative = value & 0x80 != 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus with 64K of plain RAM and no devices.
    struct FlatBus(Vec<u8>);

    impl Bus for FlatBus {
        /// Returns the stored byte (REQ-MAINT-002).
        fn read(&mut self, address: u16) -> u8 {
            self.0[usize::from(address)]
        }

        /// Stores the byte (REQ-MAINT-002).
        fn write(&mut self, address: u16, value: u8) {
            self.0[usize::from(address)] = value;
        }
    }

    /// Checks byte order and address wrapping of word reads (REQ-CORE-004).
    #[test]
    fn words_are_little_endian_and_wrap() {
        let mut bus = FlatBus(vec![0; 0x1_0000]);
        bus.write(0xFFFF, 0x34);
        bus.write(0x0000, 0x12);
        assert_eq!(bus.read_word(0xFFFF), 0x1234);
    }

    /// Checks the zero and negative flags for zero, positive and negative
    /// values (REQ-CORE-001).
    #[test]
    fn flags_follow_the_result() {
        for (value, zero, negative) in [(0, true, false), (1, false, false), (0x80, false, true)] {
            let mut status = Status::default();
            status.set_zero_negative(value);
            assert_eq!((status.zero, status.negative), (zero, negative));
        }
    }
}
