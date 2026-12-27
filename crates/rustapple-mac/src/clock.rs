//! The battery-powered clock and its memory for settings (REQ-MAC-006).

/// Bytes of settings.
pub const SETTINGS: usize = 256;

/// Lines between the clock and port B.
const DATA: u8 = 0x01;
const TICK: u8 = 0x02;
const DISABLE: u8 = 0x04;

/// What the chip expects next (REQ-MAC-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Command,
    /// The second byte of a command for the larger memory.
    Extension(u8),
    /// The value for a place.
    Value(Place),
    /// The chip sends a value.
    Reply,
}

/// A register of the chip (REQ-MAC-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Seconds(u8),
    Protection,
    Memory(u8),
    Nowhere,
}

/// The clock chip (REQ-MAC-006).
///
/// It talks to the program one bit at a time.
#[derive(Debug, Clone)]
pub struct Clock {
    /// Seconds since the start of 1904, where the Macintosh begins to count.
    pub seconds: u32,
    /// The settings that survive without power.
    pub memory: [u8; SETTINGS],
    is_protected: bool,
    phase: Phase,
    /// The bits received or still to be sent.
    bits: u8,
    count: u8,
    lines: u8,
    output: bool,
}

impl Clock {
    /// Creates a clock with a time and empty settings (REQ-MAC-006).
    pub fn new(seconds: u32) -> Self {
        Self {
            seconds,
            memory: [0; SETTINGS],
            is_protected: false,
            phase: Phase::default(),
            bits: 0,
            count: 0,
            lines: DISABLE,
            output: true,
        }
    }

    /// Returns the level on the data line, as long as the program does not
    /// drive it (REQ-MAC-006).
    pub fn data_line(&self) -> u8 {
        if self.output { DATA } else { 0 }
    }

    /// Follows the lines of port B (REQ-MAC-006).
    ///
    /// A bit is exchanged whenever the tick line rises.
    pub fn follow(&mut self, lines: u8) {
        let has_risen = lines & !self.lines & TICK != 0;
        let has_fallen = self.lines & !lines & TICK != 0;
        self.lines = lines;
        if lines & DISABLE != 0 {
            self.phase = Phase::Command;
            self.count = 0;
            self.output = true;
            return;
        }
        if self.phase == Phase::Reply {
            // The next bit appears when the tick falls and is read afterwards.
            if has_fallen {
                self.output = self.bits & 0x80 != 0;
                self.bits <<= 1;
                self.count += 1;
            } else if has_risen && self.count == 8 {
                self.phase = Phase::Command;
                self.count = 0;
            }
            return;
        }
        if has_risen {
            self.bits = self.bits << 1 | lines & DATA;
            self.count += 1;
            if self.count == 8 {
                self.count = 0;
                self.take(self.bits);
            }
        }
    }

    /// Handles a complete byte (REQ-MAC-006).
    fn take(&mut self, byte: u8) {
        let (command, place) = match self.phase {
            Phase::Value(place) => {
                self.store(place, byte);
                self.phase = Phase::Command;
                return;
            }
            Phase::Extension(first) => (first, Place::Memory((first & 7) << 5 | byte >> 2 & 0x1F)),
            _ if byte & 0x78 == 0x38 => {
                self.phase = Phase::Extension(byte);
                return;
            }
            _ => (byte, Self::place(byte)),
        };
        self.phase = if command & 0x80 != 0 {
            self.bits = self.load(place);
            Phase::Reply
        } else {
            Phase::Value(place)
        };
    }

    /// Finds the register for a short command (REQ-MAC-006).
    ///
    /// The first twenty bytes of settings lie at two places of the larger
    /// memory.
    fn place(command: u8) -> Place {
        let number = command >> 2 & 0x1F;
        match number {
            0..=7 => Place::Seconds(number & 3),
            8..=11 => Place::Memory(number),
            13 => Place::Protection,
            16..=31 => Place::Memory(number),
            _ => Place::Nowhere,
        }
    }

    /// Reads a register (REQ-MAC-006).
    fn load(&self, place: Place) -> u8 {
        match place {
            Place::Seconds(index) => self.seconds.to_le_bytes()[usize::from(index)],
            Place::Memory(address) => self.memory[usize::from(address)],
            Place::Protection | Place::Nowhere => 0,
        }
    }

    /// Writes a register, unless the program has protected them
    /// (REQ-MAC-006).
    fn store(&mut self, place: Place, value: u8) {
        match place {
            Place::Protection => self.is_protected = value & 0x80 != 0,
            _ if self.is_protected => {}
            Place::Seconds(index) => {
                let mut bytes = self.seconds.to_le_bytes();
                bytes[usize::from(index)] = value;
                self.seconds = u32::from_le_bytes(bytes);
            }
            Place::Memory(address) => self.memory[usize::from(address)] = value,
            Place::Nowhere => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends a byte as a program does (REQ-MAINT-002).
    fn send(clock: &mut Clock, byte: u8) {
        for bit in (0..8).rev() {
            let data = byte >> bit & 1;
            clock.follow(data);
            clock.follow(data | TICK);
        }
    }

    /// Receives a byte as a program does (REQ-MAINT-002).
    fn receive(clock: &mut Clock) -> u8 {
        (0..8).fold(0, |byte, _| {
            clock.follow(0);
            let bit = clock.data_line();
            clock.follow(TICK);
            byte << 1 | bit
        })
    }

    /// Checks the time, both ways to reach the settings, and the protection
    /// (REQ-MAC-006).
    #[test]
    fn registers_are_read_and_written() {
        let mut clock = Clock::new(0x1234_5678);
        clock.follow(0);
        send(&mut clock, 0x81);
        assert_eq!(receive(&mut clock), 0x78);
        send(&mut clock, 0x8D);
        assert_eq!(receive(&mut clock), 0x12);

        // Setting $10 through the short and $E7 through the long command.
        send(&mut clock, 0x41);
        send(&mut clock, 0xA8);
        send(&mut clock, 0x3F);
        send(&mut clock, 0x07 << 2);
        send(&mut clock, 0x5A);
        assert_eq!((clock.memory[0x10], clock.memory[0xE7]), (0xA8, 0x5A));
        send(&mut clock, 0xBF);
        send(&mut clock, 0x07 << 2);
        assert_eq!(receive(&mut clock), 0x5A);

        send(&mut clock, 0x35);
        send(&mut clock, 0x80);
        send(&mut clock, 0x41);
        send(&mut clock, 0x00);
        assert_eq!(clock.memory[0x10], 0xA8);
        // Raising the line starts over in the middle of a command.
        clock.follow(TICK);
        clock.follow(DISABLE);
        clock.follow(0);
        send(&mut clock, 0xC1);
        assert_eq!(receive(&mut clock), 0xA8);
    }
}
