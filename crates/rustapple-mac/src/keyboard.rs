//! The keyboard of the Macintosh Plus (REQ-MAC-008).

use std::collections::VecDeque;

/// How long a byte takes on the cable, in cycles of the interface adapter.
const BYTE_TIME: u32 = 2_500;

/// How long the keyboard waits for a key before it answers that there is none.
const PATIENCE: u32 = 195_000;

/// What the keyboard sends before the code of an arrow key or a key of the
/// number pad.
const PAD_PREFIX: u8 = 0x79;

/// The answer if no key has changed.
const NO_KEY: u8 = 0x7B;

/// The answer to a question for the model. It stands for the Plus keyboard.
const MODEL: u8 = 0x0B;

/// The answer to a self test.
const TEST_PASSED: u8 = 0x7D;

/// What the keyboard wants from the interface adapter (REQ-MAC-008).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// It has taken the byte of the program.
    Taken,
    /// It sends a byte.
    Sent(u8),
}

/// What the keyboard is busy with (REQ-MAC-008).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Task {
    #[default]
    None,
    /// A command arrives.
    Receive(u8),
    /// The answer is known.
    Answer(u8),
    /// It waits for a key.
    Wait,
}

/// The keyboard (REQ-MAC-008).
///
/// It only speaks when the Macintosh has asked.
#[derive(Debug, Clone, Default)]
pub struct Keyboard {
    keys: VecDeque<u8>,
    task: Task,
    time: u32,
}

impl Keyboard {
    /// Notes that a key went down or up (REQ-MAC-008).
    ///
    /// `code` is the number of the key on the Macintosh, from 0 to 127. The
    /// arrow keys and the number pad begin at 64. They came later and share the
    /// other codes, so a prefix tells them apart.
    pub fn change_key(&mut self, code: u8, is_down: bool) {
        let direction = if is_down { 0 } else { 0x80 };
        if code & 0x40 != 0 {
            self.keys.push_back(PAD_PREFIX);
        }
        // Bit 0 is always set on the cable.
        self.keys.push_back(direction | (code << 1 | 1) & 0x7F);
    }

    /// Returns the changes that have not been sent yet, as they were given to
    /// [`Keyboard::change_key`] (REQ-MAC-008).
    pub fn waiting(&self) -> impl Iterator<Item = (u8, bool)> {
        let mut pad = 0;
        self.keys.iter().filter_map(move |byte| {
            if *byte == PAD_PREFIX {
                pad = 0x40;
                return None;
            }
            let code = byte >> 1 & 0x3F | pad;
            pad = 0;
            Some((code, byte & 0x80 == 0))
        })
    }

    /// Takes a command from the Macintosh (REQ-MAC-008).
    pub fn command(&mut self, command: u8) {
        self.task = Task::Receive(command);
        self.time = 0;
    }

    /// Lets time pass and returns what has happened (REQ-MAC-008).
    ///
    /// `is_listened_to` says whether the Macintosh is ready for an answer.
    pub fn advance(&mut self, ticks: u32, is_listened_to: bool) -> Option<Event> {
        if self.task == Task::None {
            return None;
        }
        self.time += ticks;
        if self.time < BYTE_TIME {
            return None;
        }
        let answer = match self.task {
            Task::Receive(command) => {
                self.time = 0;
                self.task = match command {
                    0x10 => Task::Wait,
                    0x14 => Task::Answer(self.keys.pop_front().unwrap_or(NO_KEY)),
                    0x16 => Task::Answer(MODEL),
                    0x36 => Task::Answer(TEST_PASSED),
                    _ => Task::None,
                };
                return Some(Event::Taken);
            }
            _ if !is_listened_to => return None,
            Task::Answer(answer) => answer,
            _ => match self.keys.pop_front() {
                Some(key) => key,
                None if self.time >= PATIENCE => NO_KEY,
                None => return None,
            },
        };
        self.task = Task::None;
        Some(Event::Sent(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a key ends the wait and that silence does too in the end
    /// (REQ-MAC-008).
    #[test]
    fn inquiry_waits_for_a_key() {
        let mut keyboard = Keyboard::default();
        keyboard.command(0x10);
        assert_eq!(keyboard.advance(BYTE_TIME, false), Some(Event::Taken));
        assert_eq!(keyboard.advance(BYTE_TIME, true), None);
        keyboard.change_key(0x00, true);
        keyboard.change_key(0x31, false);
        assert_eq!(keyboard.advance(1, false), None);
        assert_eq!(keyboard.advance(1, true), Some(Event::Sent(0x01)));
        keyboard.command(0x14);
        assert_eq!(keyboard.advance(BYTE_TIME, true), Some(Event::Taken));
        assert_eq!(keyboard.advance(BYTE_TIME, true), Some(Event::Sent(0xE3)));
        keyboard.command(0x10);
        assert_eq!(keyboard.advance(BYTE_TIME, true), Some(Event::Taken));
        assert_eq!(keyboard.advance(PATIENCE - 1, true), None);
        assert_eq!(keyboard.advance(1, true), Some(Event::Sent(NO_KEY)));
    }

    /// Checks that an arrow key is sent with its prefix (REQ-MAC-008).
    #[test]
    fn arrow_keys_have_a_prefix() {
        let mut keyboard = Keyboard::default();
        keyboard.change_key(0x46, true);
        keyboard.change_key(0x46, false);
        assert_eq!(keyboard.keys, [0x79, 0x0D, 0x79, 0x8D]);
        let waiting: Vec<_> = keyboard.waiting().collect();
        assert_eq!(waiting, [(0x46, true), (0x46, false)]);
    }
}
