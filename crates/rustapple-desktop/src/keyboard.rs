//! Translates host key presses for the Apple II Plus keyboard.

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
}
