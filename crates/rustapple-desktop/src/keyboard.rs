//! Translates host key presses for the Apple II Plus keyboard.

use std::collections::VecDeque;

use rustapple_core::host::{InputSource, InputState};
use slint::platform::Key;

/// Returns the Apple II code for a key press, or nothing if the Apple II Plus
/// keyboard has no such key (REQ-UI-006).
///
/// `text` is what Slint reports for the key, and `control` says whether the
/// Control key is held down.
pub fn translate(text: &str, control: bool) -> Option<u8> {
    let mut characters = text.chars();
    let character = characters.next()?;
    // Input methods can deliver whole words, which are not key presses.
    if characters.next().is_some() {
        return None;
    }

    if character == char::from(Key::Return) {
        return Some(0x0D);
    }
    if character == char::from(Key::Escape) {
        return Some(0x1B);
    }
    // The II Plus has no Backspace key. Its left arrow does that job and
    // sends the same code.
    if character == char::from(Key::LeftArrow) || character == char::from(Key::Backspace) {
        return Some(0x08);
    }
    if character == char::from(Key::RightArrow) {
        return Some(0x15);
    }

    // The keyboard has capital letters only.
    match u8::try_from(character.to_ascii_uppercase()).ok()? {
        // Control clears the upper bits, which turns A to Z into 1 to 26.
        letter @ b'A'..=b'Z' if control => Some(letter & 0x1F),
        code @ (b' '..=b'Z' | b']' | b'^') if !control => Some(code),
        _ => None,
    }
}

/// The most key presses to hold while the machine is busy.
const MAX_WAITING_KEYS: usize = 32;

/// Key presses waiting to be read by the machine (REQ-UI-006).
#[derive(Debug, Default)]
pub struct KeyQueue {
    codes: VecDeque<u8>,
}

impl KeyQueue {
    /// Adds a translated key press, or drops it if too many are waiting
    /// (REQ-UI-006).
    pub fn push(&mut self, code: u8) {
        if self.codes.len() < MAX_WAITING_KEYS {
            self.codes.push_back(code);
        }
    }
}

impl InputSource for KeyQueue {
    /// Gives the machine the oldest waiting key (REQ-CORE-009,
    /// REQ-PLAT-004).
    ///
    /// Only one key is given per frame, because the machine's latch holds one
    /// and a second would overwrite it. Joystick support is still to come, so
    /// the rest of the state is neutral.
    fn poll(&mut self) -> InputState {
        InputState {
            key: self.codes.pop_front(),
            ..InputState::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks letters, symbols and control codes (REQ-UI-006).
    #[test]
    fn printable_and_control_keys() {
        assert_eq!(translate("a", false), Some(b'A'));
        assert_eq!(translate("?", false), Some(b'?'));
        assert_eq!(translate("c", true), Some(0x03));
    }

    /// Checks the keys that have names instead of characters (REQ-UI-006).
    #[test]
    fn named_keys() {
        for (key, code) in [
            (Key::Return, 0x0D),
            (Key::Escape, 0x1B),
            (Key::Backspace, 0x08),
            (Key::LeftArrow, 0x08),
            (Key::RightArrow, 0x15),
        ] {
            assert_eq!(translate(&char::from(key).to_string(), false), Some(code));
        }
    }

    /// Checks that keys the II Plus lacks are ignored (REQ-UI-006).
    #[test]
    fn missing_keys_are_ignored() {
        for text in ["", "{", "é", "ab"] {
            assert_eq!(translate(text, false), None);
        }
        assert_eq!(translate(&char::from(Key::F1).to_string(), false), None);
    }

    /// Checks that keys arrive one per frame and in order (REQ-UI-006).
    #[test]
    fn keys_are_delivered_in_order() {
        let mut queue = KeyQueue::default();
        queue.push(b'H');
        queue.push(b'I');
        let keys: Vec<_> = (0..3).map(|_| queue.poll().key).collect();
        assert_eq!(keys, [Some(b'H'), Some(b'I'), None]);
    }
}
