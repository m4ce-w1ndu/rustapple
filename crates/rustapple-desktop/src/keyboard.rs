//! Translates host key presses for the Apple II Plus keyboard.

use std::collections::VecDeque;

use rustapple_core::host::{InputSource, InputState};
use rustapple_core::rom::Model;
use slint::platform::Key;

/// Returns the code for a key press, or nothing if the model's keyboard has no
/// such key (REQ-UI-006).
///
/// `text` is what Slint reports for the key, and `control` says whether the
/// Control key is held down.
pub fn translate(text: &str, control: bool, model: Model) -> Option<u8> {
    let mut characters = text.chars();
    let character = characters.next()?;
    // Input methods can deliver whole words, which are not key presses.
    if characters.next().is_some() {
        return None;
    }
    if let Some(code) = translate_named_key(character, model) {
        return Some(code);
    }

    let code = u8::try_from(character).ok()?;
    if control {
        // Control clears the upper bits, which turns A to Z into 1 to 26.
        return code.is_ascii_alphabetic().then_some(code & 0x1F);
    }
    if model.is_iie() {
        return matches!(code, b' '..=b'~').then_some(code);
    }
    // The older keyboards have capital letters only, and few symbols.
    let code = code.to_ascii_uppercase();
    matches!(code, b' '..=b'Z' | b']' | b'^').then_some(code)
}

/// Translates the keys that have a name instead of a character (REQ-UI-006).
fn translate_named_key(character: char, model: Model) -> Option<u8> {
    let is = |key: Key| character == char::from(key);
    // Backspace has no counterpart. The left arrow does its job and sends the
    // same code.
    if is(Key::Return) {
        Some(0x0D)
    } else if is(Key::Escape) {
        Some(0x1B)
    } else if is(Key::LeftArrow) || is(Key::Backspace) {
        Some(0x08)
    } else if is(Key::RightArrow) {
        Some(0x15)
    } else if !model.is_iie() {
        None
    } else if is(Key::UpArrow) {
        Some(0x0B)
    } else if is(Key::DownArrow) {
        Some(0x0A)
    } else if is(Key::Tab) {
        Some(0x09)
    } else if is(Key::Delete) {
        Some(0x7F)
    } else {
        None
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
        assert_eq!(translate("a", false, Model::AppleIIPlus), Some(b'A'));
        assert_eq!(translate("?", false, Model::AppleIIPlus), Some(b'?'));
        assert_eq!(translate("c", true, Model::AppleIIPlus), Some(0x03));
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
            assert_eq!(
                translate(&char::from(key).to_string(), false, Model::AppleIIPlus),
                Some(code)
            );
        }
    }

    /// Checks that keys the II Plus lacks are ignored (REQ-UI-006).
    #[test]
    fn missing_keys_are_ignored() {
        for text in ["", "{", "é", "ab"] {
            assert_eq!(translate(text, false, Model::AppleIIPlus), None);
        }
        assert_eq!(
            translate(&char::from(Key::F1).to_string(), false, Model::AppleIIPlus),
            None
        );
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

    /// Checks the keys that came with the Apple IIe (REQ-UI-006).
    #[test]
    fn iie_has_more_keys() {
        for (text, code) in [
            ("a".to_owned(), b'a'),
            ("{".to_owned(), b'{'),
            (char::from(Key::UpArrow).to_string(), 0x0B),
            (char::from(Key::Tab).to_string(), 0x09),
        ] {
            assert_eq!(translate(&text, false, Model::AppleIIe), Some(code));
        }
        assert_eq!(translate("a", true, Model::AppleIIe), Some(0x01));
    }
}
