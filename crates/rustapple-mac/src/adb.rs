//! The bus for the keyboard and the mouse of the later Macintosh computers
//! (REQ-MAC-019).
//!
//! A small chip connects it to the interface adapter. Two lines from the program
//! say what the byte in the shift register means, and one line back says that a
//! device has something or that there is no more.

use std::collections::VecDeque;

/// Ticks of the interface adapter for a byte on the bus, about 0.8
/// milliseconds.
const TICKS_PER_BYTE: u32 = 640;

/// Ticks between two questions to the device that was asked last, about 11
/// milliseconds.
const TICKS_PER_QUESTION: u32 = 8600;

/// The states that the two lines from the program can ask for.
mod state {
    pub const COMMAND: u8 = 0;
    pub const IDLE: u8 = 3;
}

/// Returns the number on the bus for one of the Macintosh Plus. Only the arrows
/// differ (REQ-MAC-019).
fn key_on_bus(code: u8) -> u8 {
    match code {
        0x46 => 0x3B,
        0x42 => 0x3C,
        0x48 => 0x3D,
        0x4D => 0x3E,
        code => code,
    }
}

/// What the chip has done, for the interface adapter (REQ-MAC-019).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The byte in the shift register has left.
    Taken,
    /// A byte has arrived.
    Sent(u8),
}

/// The part of a device that all have in common (REQ-MAC-019).
#[derive(Debug, Clone)]
struct Device {
    /// The address, which the program can change.
    address: u8,
    /// How the device behaves, which the program can change as well.
    handler: u8,
    /// The behaviours that it knows.
    handlers: &'static [u8],
}

impl Device {
    /// Returns the register that describes the device (REQ-MAC-019).
    fn description(&self) -> Vec<u8> {
        vec![0x60 | self.address, self.handler]
    }

    /// Changes the description (REQ-MAC-019).
    ///
    /// Two of the behaviours stand for a change of the address.
    fn describe(&mut self, data: &[u8]) {
        let &[first, second] = data else {
            return;
        };
        match second {
            0x00 | 0xFE => self.address = first & 0x0F,
            // Tests itself, and moves only if somebody holds the button.
            0xFD | 0xFF => {}
            handler if self.handlers.contains(&handler) => self.handler = handler,
            _ => {}
        }
    }
}

/// The bus with a keyboard and a mouse (REQ-MAC-019).
#[derive(Debug, Clone)]
pub struct Adb {
    keyboard: Device,
    mouse: Device,
    /// Changes of keys that the program has not asked for yet.
    keys: VecDeque<u8>,
    /// Steps of the mouse to the right and downwards.
    movement: [i32; 2],
    is_pressed: bool,
    /// The state of the button that the program knows.
    was_pressed: bool,
    state: u8,
    /// The last byte from the program.
    written: u8,
    /// The command that is being carried out.
    command: u8,
    /// The last question for new data, which the chip repeats by itself. Before
    /// the first one, it leaves the program alone.
    question: Option<u8>,
    /// Bytes on the way to the program.
    answer: VecDeque<u8>,
    /// Bytes from the program for a device.
    received: Vec<u8>,
    /// Whether the line to the program says that something is special.
    is_calling: bool,
    /// Ticks until the current byte is finished, if there is one.
    byte_ticks: Option<u32>,
    question_ticks: u32,
    /// Whether the program knows of the news but has not reacted yet.
    is_announced: bool,
}

impl Default for Adb {
    /// Connects the two devices with their usual addresses (REQ-MAC-019).
    fn default() -> Self {
        Self {
            keyboard: Device {
                address: 2,
                handler: 2,
                handlers: &[1, 2, 3],
            },
            mouse: Device {
                address: 3,
                handler: 1,
                handlers: &[1, 2],
            },
            keys: VecDeque::new(),
            movement: [0; 2],
            is_pressed: false,
            was_pressed: false,
            state: state::IDLE,
            written: 0,
            command: 0,
            question: None,
            answer: VecDeque::new(),
            received: Vec::new(),
            is_calling: false,
            byte_ticks: None,
            question_ticks: 0,
            is_announced: false,
        }
    }
}

impl Adb {
    /// Presses or releases a key by the number that the Macintosh Plus uses
    /// (REQ-MAC-008, REQ-MAC-019).
    pub fn change_key(&mut self, code: u8, is_down: bool) {
        let released = if is_down { 0 } else { 0x80 };
        self.keys.push_back(key_on_bus(code) | released);
    }

    /// Moves the mouse to the right and downwards (REQ-MAC-009, REQ-MAC-019).
    pub fn move_by(&mut self, x: i32, y: i32) {
        self.movement[0] = self.movement[0].saturating_add(x);
        self.movement[1] = self.movement[1].saturating_add(y);
    }

    /// Presses or releases the button of the mouse (REQ-MAC-009,
    /// REQ-MAC-019).
    pub fn change_button(&mut self, is_pressed: bool) {
        self.is_pressed = is_pressed;
    }

    /// Returns the level of the line to the program, which is low when something
    /// is special (REQ-MAC-019).
    pub fn is_line_high(&self) -> bool {
        !self.is_calling
    }

    /// Takes the byte that the program put into the shift register
    /// (REQ-MAC-019).
    pub fn write(&mut self, value: u8) {
        self.written = value;
    }

    /// Follows the two lines from the program (REQ-MAC-019).
    pub fn set_state(&mut self, state: u8) {
        if state == self.state {
            return;
        }
        // Going back to idle after a command for a device delivers the data.
        if state == state::IDLE || state == state::COMMAND {
            self.deliver();
        }
        // The program often sends a question and leaves the bus at once. Then the
        // answer arrives like any other news.
        let keeps_answer = self.state == state::COMMAND && state == state::IDLE;
        self.state = state;
        self.is_announced = false;
        self.question_ticks = 0;
        self.byte_ticks = (state != state::IDLE).then_some(TICKS_PER_BYTE);
        if state == state::IDLE {
            self.is_calling = false;
            if !keeps_answer {
                self.answer.clear();
            }
        }
    }

    /// Lets time pass. `is_sending` says that the shift register gives bytes to
    /// the bus (REQ-MAC-019).
    pub fn advance(&mut self, ticks: u32, is_sending: bool) -> Option<Event> {
        if let Some(left) = self.byte_ticks {
            self.byte_ticks = left.checked_sub(ticks);
            return if self.byte_ticks.is_none() {
                Some(self.finish_byte(is_sending))
            } else {
                None
            };
        }
        if self.state != state::IDLE || self.is_announced {
            return None;
        }
        let question = self.question?;
        self.question_ticks += ticks;
        if self.question_ticks < TICKS_PER_QUESTION {
            return None;
        }
        self.question_ticks = 0;
        // The chip only bothers the program if there is an answer.
        if self.answer.is_empty() {
            if !self.has_news() {
                return None;
            }
            self.command = question;
            self.answer = self.talk(question);
        }
        self.is_announced = true;
        if self.answer.is_empty() {
            // Another device has something, so the program has to ask it.
            self.is_calling = true;
        }
        Some(Event::Sent(0xFF))
    }

    /// Ends the transfer of a byte (REQ-MAC-019).
    fn finish_byte(&mut self, is_sending: bool) -> Event {
        if self.state == state::COMMAND {
            self.command = self.written;
            self.received.clear();
            self.answer = self.carry_out(self.command);
            // Another device can call for attention at the end of a command.
            self.is_calling = false;
            return Event::Taken;
        }
        if is_sending {
            self.received.push(self.written);
            return Event::Taken;
        }
        // The line is low from the moment on when nothing more comes.
        let byte = self.answer.pop_front();
        self.is_calling = byte.is_none();
        Event::Sent(byte.unwrap_or(0xFF))
    }

    /// Says whether any device has something new (REQ-MAC-019).
    fn has_news(&self) -> bool {
        !self.keys.is_empty() || self.has_mouse_news()
    }

    /// Says whether the mouse has something new (REQ-MAC-019).
    fn has_mouse_news(&self) -> bool {
        self.movement != [0; 2] || self.is_pressed != self.was_pressed
    }

    /// Carries out a command and returns the answer (REQ-MAC-019).
    fn carry_out(&mut self, command: u8) -> VecDeque<u8> {
        if command & 0x0F == 0 {
            // A reset, which brings the usual addresses back.
            let new = Self::default();
            (self.keyboard, self.mouse) = (new.keyboard, new.mouse);
            self.question = None;
            return VecDeque::new();
        }
        if command & 0x0C == 0x0C {
            if command & 3 == 0 {
                self.question = Some(command);
            }
            return self.talk(command);
        }
        if command & 0x0F == 1 && command >> 4 == self.keyboard.address {
            self.keys.clear();
        }
        VecDeque::new()
    }

    /// Asks a device for one of its registers (REQ-MAC-019).
    fn talk(&mut self, command: u8) -> VecDeque<u8> {
        let (address, register) = (command >> 4, command & 3);
        let answer = if address == self.keyboard.address {
            match register {
                0 => self.take_keys(),
                // All lights are off and no modifiers are held.
                2 => vec![0xFF, 0xFF],
                3 => self.keyboard.description(),
                _ => Vec::new(),
            }
        } else if address == self.mouse.address {
            match register {
                0 if self.has_mouse_news() => self.take_movement(),
                3 => self.mouse.description(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        answer.into()
    }

    /// Returns up to two changes of keys (REQ-MAC-008, REQ-MAC-019).
    fn take_keys(&mut self) -> Vec<u8> {
        match (self.keys.pop_front(), self.keys.pop_front()) {
            (Some(first), second) => vec![first, second.unwrap_or(0xFF)],
            _ => Vec::new(),
        }
    }

    /// Returns the button and up to 63 steps of the mouse in each direction
    /// (REQ-MAC-009, REQ-MAC-019).
    fn take_movement(&mut self) -> Vec<u8> {
        self.was_pressed = self.is_pressed;
        let mut step = |axis: usize| {
            let step = self.movement[axis].clamp(-63, 63);
            self.movement[axis] -= step;
            step as u8 & 0x7F
        };
        let (x, y) = (step(0), step(1));
        let button = if self.is_pressed { 0 } else { 0x80 };
        vec![button | y, 0x80 | x]
    }

    /// Gives a device what the program has sent (REQ-MAC-019).
    fn deliver(&mut self) {
        let data = std::mem::take(&mut self.received);
        if data.is_empty() || self.command & 0x0F != 0x0B {
            return;
        }
        for device in [&mut self.keyboard, &mut self.mouse] {
            if device.address == self.command >> 4 {
                device.describe(&data);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs until something happens (REQ-MAINT-002).
    fn wait(adb: &mut Adb, is_sending: bool) -> Option<Event> {
        (0..2 * TICKS_PER_QUESTION).find_map(|_| adb.advance(1, is_sending))
    }

    /// Sends a command and returns the bytes of the answer (REQ-MAINT-002).
    fn ask(adb: &mut Adb, command: u8) -> Vec<u8> {
        adb.write(command);
        adb.set_state(state::COMMAND);
        assert_eq!(wait(adb, true), Some(Event::Taken));
        let mut answer = Vec::new();
        for state in [1, 2, 1, 2] {
            adb.set_state(state);
            let Some(Event::Sent(byte)) = wait(adb, false) else {
                panic!("no byte");
            };
            if !adb.is_line_high() {
                break;
            }
            answer.push(byte);
        }
        adb.set_state(state::IDLE);
        answer
    }

    /// Checks questions, the repeated one, and a change of the address
    /// (REQ-MAC-019).
    #[test]
    fn devices_answer() {
        let mut adb = Adb::default();
        assert_eq!(ask(&mut adb, 0x2C), []);
        adb.change_key(0x00, true);
        adb.change_key(0x46, false);
        assert_eq!(ask(&mut adb, 0x2C), [0x00, 0xBB]);
        adb.move_by(5, -100);
        adb.change_button(true);
        assert_eq!(ask(&mut adb, 0x3C), [0x41, 0x85]);
        // The rest of the movement is reported without another command.
        assert_eq!(wait(&mut adb, false), Some(Event::Sent(0xFF)));
        adb.set_state(1);
        assert_eq!(wait(&mut adb, false), Some(Event::Sent(0x5B)));
        adb.set_state(2);
        assert_eq!(wait(&mut adb, false), Some(Event::Sent(0x80)));
        adb.set_state(state::IDLE);
        assert_eq!(wait(&mut adb, false), None);

        // A question can also be left alone until its answer is announced.
        adb.change_key(0x01, true);
        adb.write(0x2C);
        adb.set_state(state::COMMAND);
        assert_eq!(wait(&mut adb, true), Some(Event::Taken));
        adb.set_state(state::IDLE);
        adb.change_key(0x02, true);
        assert_eq!(wait(&mut adb, false), Some(Event::Sent(0xFF)));
        assert_eq!(wait(&mut adb, false), None);
        adb.set_state(1);
        assert_eq!(wait(&mut adb, false), Some(Event::Sent(0x01)));
        adb.set_state(state::IDLE);
        assert_eq!(ask(&mut adb, 0x2C), [0x02, 0xFF]);

        assert_eq!(ask(&mut adb, 0x3F), [0x63, 0x01]);
        adb.write(0x3B);
        adb.set_state(state::COMMAND);
        wait(&mut adb, true);
        for (state, byte) in [(1, 0x09), (2, 0xFE)] {
            adb.write(byte);
            adb.set_state(state);
            wait(&mut adb, true);
        }
        adb.set_state(state::IDLE);
        assert_eq!(ask(&mut adb, 0x3F), []);
        assert_eq!(ask(&mut adb, 0x9F), [0x69, 0x01]);
    }

    /// Checks that a key waits until the program has asked for the first time
    /// (REQ-MAC-019).
    #[test]
    fn keys_wait_for_the_first_question() {
        let mut bus = Adb::default();
        bus.change_key(0x08, true);
        assert!(bus.advance(TICKS_PER_QUESTION, false).is_none());
        bus.question = Some(0x2C);
        assert!(bus.advance(TICKS_PER_QUESTION, false).is_some());
    }
}
