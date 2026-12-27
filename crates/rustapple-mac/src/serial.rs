//! The serial controller, of which only the part for the mouse exists
//! (REQ-MAC-009, REQ-MAC-010).

/// Status bits that say that the transmitter takes a byte, and that it has sent
/// everything.
const IS_EMPTY: u8 = 0x04;
const IS_SENT: u8 = 0x40;

/// One of the two channels (REQ-MAC-010).
#[derive(Debug, Clone, Default)]
struct Channel {
    /// The level of the line that the mouse uses.
    has_carrier: bool,
    /// The level that the program sees, held since it last changed.
    latched: Option<bool>,
    /// The registers as the program wrote them.
    registers: [u8; 16],
}

impl Channel {
    /// Says whether a change of the mouse line waits for the program
    /// (REQ-MAC-009).
    fn is_pending(&self) -> bool {
        self.latched.is_some() && self.registers[1] & 0x01 != 0
    }

    /// Returns the state of the lines and of the transmitter (REQ-MAC-009,
    /// REQ-MAC-010).
    ///
    /// Everything is sent at once. A network without other members is always
    /// quiet, which the chip shows by looking for the start of a packet. Without
    /// that, AppleTalk would wait forever to send one.
    fn status(&self) -> u8 {
        let carrier = u8::from(self.latched.unwrap_or(self.has_carrier)) << 3;
        let uses_packets = self.registers[4] & 0x30 == 0x20;
        let is_quiet = u8::from(uses_packets) << 4;
        IS_SENT | IS_EMPTY | carrier | is_quiet
    }
}

/// The serial controller (REQ-MAC-010).
///
/// The first channel is the modem port and the second one the printer port.
/// Nothing is connected to either, so nothing ever arrives and everything can be
/// sent.
#[derive(Debug, Clone, Default)]
pub struct Serial {
    channels: [Channel; 2],
    /// The register that the next access reaches.
    pointer: u8,
}

impl Serial {
    /// Puts levels on the lines of the mouse (REQ-MAC-009).
    pub fn set_carriers(&mut self, levels: [bool; 2]) {
        for (channel, level) in self.channels.iter_mut().zip(levels) {
            if channel.has_carrier != level {
                channel.has_carrier = level;
                if channel.registers[15] & 0x08 != 0 {
                    channel.latched = Some(level);
                }
            }
        }
    }

    /// Says whether the chip asks for an interrupt (REQ-MAC-009).
    pub fn is_interrupting(&self) -> bool {
        self.is_enabled() && self.channels.iter().any(Channel::is_pending)
    }

    /// Says whether the program has turned interrupts on (REQ-MAC-009).
    fn is_enabled(&self) -> bool {
        // The two channels share this register.
        self.channels[0].registers[9] & 0x08 != 0
    }

    /// Reads a control register (REQ-MAC-009, REQ-MAC-010).
    pub fn read_control(&mut self, channel: usize) -> u8 {
        let register = std::mem::take(&mut self.pointer);
        let own = &self.channels[channel];
        match register {
            0 | 4 => own.status(),
            1 | 5 => 0x07,
            // The second channel adds the reason to its answer.
            2 if channel == 1 => {
                let reason = match self.channels.iter().position(Channel::is_pending) {
                    Some(0) => 5,
                    Some(_) => 1,
                    None => 3,
                };
                self.channels[0].registers[2] & 0xF1 | reason << 1
            }
            2 => self.channels[0].registers[2],
            3 if channel == 0 => {
                u8::from(self.channels[1].is_pending())
                    | u8::from(self.channels[0].is_pending()) << 3
            }
            15 => own.registers[15],
            _ => 0,
        }
    }

    /// Writes a control register (REQ-MAC-009, REQ-MAC-010).
    pub fn write_control(&mut self, channel: usize, value: u8) {
        let register = std::mem::take(&mut self.pointer);
        match register {
            0 => {
                self.pointer = value & 0x07;
                match value >> 3 & 7 {
                    1 => self.pointer |= 0x08,
                    2 => self.channels[channel].latched = None,
                    _ => {}
                }
            }
            2 | 9 => self.channels[0].registers[usize::from(register)] = value,
            _ => self.channels[channel].registers[usize::from(register)] = value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the way from a movement to the interrupt and back
    /// (REQ-MAC-009).
    #[test]
    fn mouse_lines_raise_interrupts() {
        let mut serial = Serial::default();
        serial.set_carriers([true, false]);
        assert!(!serial.is_interrupting());
        for (register, value) in [(15, 0x08), (1, 0x01), (9, 0x08)] {
            serial.write_control(
                0,
                if register > 7 {
                    0x08 | register & 7
                } else {
                    register
                },
            );
            serial.write_control(0, value);
        }
        serial.set_carriers([false, false]);
        assert!(serial.is_interrupting());
        serial.write_control(1, 2);
        assert_eq!(serial.read_control(1), 5 << 1);
        assert_eq!(serial.read_control(0) & 0x08, 0);
        serial.write_control(0, 0x10);
        assert!(!serial.is_interrupting());
    }

    /// Checks that a network is quiet and that ordinary connections do not claim
    /// to be one (REQ-MAC-010).
    #[test]
    fn network_is_quiet() {
        let mut serial = Serial::default();
        assert_eq!(serial.read_control(1), IS_SENT | IS_EMPTY);
        serial.write_control(1, 4);
        serial.write_control(1, 0x20);
        assert_eq!(serial.read_control(1), IS_SENT | IS_EMPTY | 0x10);
    }
}
