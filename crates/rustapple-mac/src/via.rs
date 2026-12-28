//! The versatile interface adapter, a chip with timers, a shift register and
//! two ports (REQ-MAC-005).

/// Bits of the interrupt flags.
pub mod interrupt {
    /// A second has passed.
    pub const SECOND: u8 = 0x01;
    /// The beam has reached the bottom of the screen.
    pub const VERTICAL_BLANK: u8 = 0x02;
    /// The keyboard has sent or taken a byte.
    pub const SHIFT: u8 = 0x04;
    /// The second timer has run out.
    pub const TIMER_2: u8 = 0x20;
    /// The first timer has run out.
    pub const TIMER_1: u8 = 0x40;
}

/// What an access to a register means for the rest of the machine
/// (REQ-MAC-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing outside of the chip.
    None,
    /// The lines of a port may have changed.
    Ports,
    /// The program has written a byte for the keyboard.
    ShiftWritten(u8),
}

/// The chip (REQ-MAC-005).
#[derive(Debug, Clone, Default)]
pub struct Via {
    /// What the program wrote to port A and port B.
    outputs: [u8; 2],
    /// The lines of each port that the program drives.
    directions: [u8; 2],
    /// The levels that devices put on the lines of each port.
    pub inputs: [u8; 2],
    timer_1: i32,
    timer_1_latch: u16,
    /// Whether the timer still has to report that it ran out.
    timer_1_armed: bool,
    /// The level that the first timer can put on the top line of port B.
    timer_1_output: bool,
    timer_2: i32,
    timer_2_latch: u8,
    timer_2_armed: bool,
    shift: u8,
    auxiliary: u8,
    peripheral: u8,
    flags: u8,
    enabled: u8,
}

/// The indices of the ports.
pub const PORT_A: usize = 0;
/// The index of port B.
pub const PORT_B: usize = 1;

impl Via {
    /// Returns the chip after a reset, when all lines are inputs
    /// (REQ-MAC-005).
    pub fn new() -> Self {
        Self {
            inputs: [0xFF; 2],
            ..Self::default()
        }
    }

    /// Returns the levels on the lines of a port (REQ-MAC-005).
    pub fn lines(&self, port: usize) -> u8 {
        let driven = self.directions[port];
        let mut lines = self.outputs[port] & driven | self.inputs[port] & !driven;
        if port == PORT_B && self.auxiliary & 0x80 != 0 {
            lines = lines & 0x7F | u8::from(self.timer_1_output) << 7;
        }
        lines
    }

    /// Notes that something has happened (REQ-MAC-005).
    pub fn raise(&mut self, interrupts: u8) {
        self.flags |= interrupts;
    }

    /// Lets flags follow the level of a line (REQ-MAC-024).
    pub fn follow(&mut self, interrupts: u8, is_active: bool) {
        if is_active {
            self.flags |= interrupts;
        } else {
            self.flags &= !interrupts;
        }
    }

    /// Says whether the chip asks for an interrupt (REQ-MAC-005).
    pub fn is_interrupting(&self) -> bool {
        self.flags & self.enabled & 0x7F != 0
    }

    /// Says whether the program waits for a byte from the keyboard
    /// (REQ-MAC-008).
    pub fn is_shifting_in(&self) -> bool {
        self.auxiliary & 0x1C == 0x0C
    }

    /// Takes a byte from the keyboard (REQ-MAC-008).
    pub fn shift_in(&mut self, value: u8) {
        self.shift = value;
        self.raise(interrupt::SHIFT);
    }

    /// Lets the timers run for some of the chip's clock cycles (REQ-MAC-005).
    pub fn advance(&mut self, ticks: u32) {
        self.timer_1 -= ticks as i32;
        while self.timer_1 < 0 {
            let repeats = self.auxiliary & 0x40 != 0;
            if self.timer_1_armed {
                self.raise(interrupt::TIMER_1);
                self.timer_1_output = !self.timer_1_output;
                self.timer_1_armed = repeats;
            }
            // Reloading takes the chip two cycles.
            self.timer_1 += if repeats {
                i32::from(self.timer_1_latch) + 2
            } else {
                0x1_0000
            };
        }
        // The second timer can count pulses on a line instead, which nothing in
        // the Macintosh produces.
        if self.auxiliary & 0x20 != 0 {
            return;
        }
        self.timer_2 -= ticks as i32;
        if self.timer_2 < 0 {
            if self.timer_2_armed {
                self.raise(interrupt::TIMER_2);
                self.timer_2_armed = false;
            }
            self.timer_2 &= 0xFFFF;
        }
    }

    /// Reads a register (REQ-MAC-005).
    pub fn read(&mut self, register: u8) -> u8 {
        match register & 0x0F {
            0 => {
                self.flags &= !0x18;
                self.lines(PORT_B)
            }
            1 => {
                self.flags &= !(interrupt::SECOND | interrupt::VERTICAL_BLANK);
                self.lines(PORT_A)
            }
            2 => self.directions[PORT_B],
            3 => self.directions[PORT_A],
            4 => {
                self.flags &= !interrupt::TIMER_1;
                self.timer_1 as u8
            }
            5 => (self.timer_1 >> 8) as u8,
            6 => self.timer_1_latch as u8,
            7 => (self.timer_1_latch >> 8) as u8,
            8 => {
                self.flags &= !interrupt::TIMER_2;
                self.timer_2 as u8
            }
            9 => (self.timer_2 >> 8) as u8,
            10 => {
                self.flags &= !interrupt::SHIFT;
                self.shift
            }
            11 => self.auxiliary,
            12 => self.peripheral,
            13 => self.flags | u8::from(self.is_interrupting()) << 7,
            14 => self.enabled | 0x80,
            _ => self.lines(PORT_A),
        }
    }

    /// Writes a register and says what that means for others (REQ-MAC-005).
    pub fn write(&mut self, register: u8, value: u8) -> Effect {
        match register & 0x0F {
            0 => {
                self.flags &= !0x18;
                self.outputs[PORT_B] = value;
                return Effect::Ports;
            }
            1 => {
                self.flags &= !(interrupt::SECOND | interrupt::VERTICAL_BLANK);
                self.outputs[PORT_A] = value;
                return Effect::Ports;
            }
            15 => {
                self.outputs[PORT_A] = value;
                return Effect::Ports;
            }
            2 => {
                self.directions[PORT_B] = value;
                return Effect::Ports;
            }
            3 => {
                self.directions[PORT_A] = value;
                return Effect::Ports;
            }
            4 | 6 => self.timer_1_latch = self.timer_1_latch & 0xFF00 | u16::from(value),
            5 => {
                self.timer_1_latch = self.timer_1_latch & 0x00FF | u16::from(value) << 8;
                self.timer_1 = i32::from(self.timer_1_latch);
                self.timer_1_armed = true;
                self.timer_1_output = false;
                self.flags &= !interrupt::TIMER_1;
            }
            7 => {
                self.timer_1_latch = self.timer_1_latch & 0x00FF | u16::from(value) << 8;
                self.flags &= !interrupt::TIMER_1;
            }
            8 => self.timer_2_latch = value,
            9 => {
                self.timer_2 = i32::from(u16::from_be_bytes([value, self.timer_2_latch]));
                self.timer_2_armed = true;
                self.flags &= !interrupt::TIMER_2;
            }
            10 => {
                self.flags &= !interrupt::SHIFT;
                self.shift = value;
                if self.auxiliary & 0x1C == 0x1C {
                    return Effect::ShiftWritten(value);
                }
            }
            11 => self.auxiliary = value,
            12 => self.peripheral = value,
            13 => self.flags &= !value,
            _ => {
                // The top bit says whether the others are set or cleared.
                if value & 0x80 != 0 {
                    self.enabled |= value & 0x7F;
                } else {
                    self.enabled &= !value;
                }
            }
        }
        Effect::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the first timer runs once or repeats, and that reading it
    /// clears the interrupt (REQ-MAC-005).
    #[test]
    fn first_timer_runs_out() {
        for repeats in [false, true] {
            let mut via = Via::new();
            via.write(14, 0x80 | interrupt::TIMER_1);
            via.write(11, if repeats { 0x40 } else { 0 });
            via.write(4, 100);
            via.write(5, 0);
            via.advance(100);
            assert!(!via.is_interrupting());
            via.advance(1);
            assert!(via.is_interrupting());
            assert_eq!(via.read(13), 0x80 | interrupt::TIMER_1);
            via.read(4);
            assert!(!via.is_interrupting());
            via.advance(110);
            assert_eq!(via.is_interrupting(), repeats);
        }
    }

    /// Checks that the second timer reports once (REQ-MAC-005).
    #[test]
    fn second_timer_runs_once() {
        let mut via = Via::new();
        via.write(8, 0x10);
        via.write(9, 0x01);
        via.advance(0x111);
        assert_eq!(via.read(13), interrupt::TIMER_2);
        via.write(13, interrupt::TIMER_2);
        via.advance(0x1_0000);
        assert_eq!(via.read(13), 0);
    }

    /// Checks that lines come from the program or the devices, depending on the
    /// direction (REQ-MAC-005).
    #[test]
    fn directions_choose_the_source() {
        let mut via = Via::new();
        via.inputs[PORT_B] = 0x3C;
        assert_eq!(via.write(2, 0xF0), Effect::Ports);
        via.write(0, 0xA5);
        assert_eq!(via.read(0), 0xAC);
    }
}
