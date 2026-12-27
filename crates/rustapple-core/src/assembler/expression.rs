//! Numbers and expressions in assembly source.

use super::Symbols;

/// The complaint about a result that not even 32 bits can hold.
const TOO_LARGE: &str = "the number is too large";

/// Reads an expression from text (REQ-DEBUG-003).
///
/// Values are kept in 32 bits so that sums and differences cannot overflow
/// before their range is checked. `*` and `/` come before the other operators,
/// which are applied from left to right.
pub(super) struct Parser<'a> {
    text: &'a str,
    /// The address of the current line, written `*`.
    here: u16,
    symbols: &'a Symbols,
    /// The last global label, which local names belong to.
    scope: &'a str,
    /// Set when a name was used that has no value yet.
    pub(super) unresolved: Option<String>,
}

impl<'a> Parser<'a> {
    /// Starts reading at the beginning of `text` (REQ-DEBUG-003).
    pub(super) fn new(text: &'a str, here: u16, symbols: &'a Symbols, scope: &'a str) -> Self {
        Self {
            text,
            here,
            symbols,
            scope,
            unresolved: None,
        }
    }

    /// Reads a complete expression and expects nothing after it
    /// (REQ-DEBUG-003).
    ///
    /// A leading `<` or `>` takes the low or high byte of the whole result.
    pub(super) fn parse(&mut self) -> Result<i32, String> {
        self.text = self.text.trim();
        let part = self.text.chars().next().filter(|c| "<>".contains(*c));
        if part.is_some() {
            self.text = &self.text[1..];
        }
        let mut value = self.product()?;
        while let Some(operator) = self.next_operator() {
            self.text = &self.text[operator.len_utf8()..];
            let right = match operator {
                '+' | '-' | '&' | '|' => self.product()?,
                _ => return Err(format!("unexpected \u{201C}{operator}\u{201D}")),
            };
            value = match operator {
                '+' => value.checked_add(right).ok_or(TOO_LARGE)?,
                '-' => value.checked_sub(right).ok_or(TOO_LARGE)?,
                '&' => value & right,
                _ => value | right,
            };
        }
        Ok(match part {
            Some('<') => value & 0xFF,
            Some(_) => value >> 8 & 0xFF,
            None => value,
        })
    }

    /// Reads values that are multiplied or divided (REQ-DEBUG-003).
    fn product(&mut self) -> Result<i32, String> {
        let mut value = self.term()?;
        while let Some(operator @ ('*' | '/')) = self.next_operator() {
            self.text = &self.text[1..];
            let right = self.term()?;
            value = match operator {
                '*' => value.checked_mul(right),
                _ if right == 0 => return Err("division by zero".to_owned()),
                _ => value.checked_div(right),
            }
            .ok_or(TOO_LARGE)?;
        }
        Ok(value)
    }

    /// Returns the character that follows a value, if any (REQ-DEBUG-003).
    fn next_operator(&mut self) -> Option<char> {
        self.text = self.text.trim_start();
        self.text.chars().next()
    }

    /// Reads one number, character, name or `*` (REQ-DEBUG-003).
    fn term(&mut self) -> Result<i32, String> {
        self.text = self.text.trim_start();
        let Some(first) = self.text.chars().next() else {
            return Err("a value is missing".to_owned());
        };
        match first {
            '-' => {
                self.text = &self.text[1..];
                Ok(-self.term()?)
            }
            '*' => {
                self.text = &self.text[1..];
                Ok(i32::from(self.here))
            }
            '$' => {
                self.text = &self.text[1..];
                self.number(16)
            }
            '%' => {
                self.text = &self.text[1..];
                self.number(2)
            }
            '0'..='9' => self.number(10),
            '\'' => {
                let mut characters = self.text[1..].chars();
                let value = characters.next().ok_or("a character is missing")?;
                self.text = characters.as_str();
                // The closing quote may be left out, as in many assemblers.
                self.text = self.text.strip_prefix('\'').unwrap_or(self.text);
                u8::try_from(value)
                    .map(i32::from)
                    .map_err(|_| format!("\u{201C}{value}\u{201D} is not an ASCII character"))
            }
            _ => self.name(),
        }
    }

    /// Reads digits in the given base (REQ-DEBUG-003).
    fn number(&mut self, base: u32) -> Result<i32, String> {
        let digits = self.take_while(|c| c.is_ascii_alphanumeric());
        i32::from_str_radix(digits, base)
            .map_err(|_| format!("\u{201C}{digits}\u{201D} is not a number"))
    }

    /// Looks up a name (REQ-DEBUG-003).
    ///
    /// An unknown name counts as zero and is remembered. In the first pass it
    /// may still be defined further down.
    fn name(&mut self) -> Result<i32, String> {
        let name = self.take_while(is_name_character);
        if name.is_empty() {
            let rest = self.text;
            return Err(format!("\u{201C}{rest}\u{201D} is not a value"));
        }
        match self.symbols.get(&full_name(name, self.scope)) {
            Some(value) => Ok(i32::from(*value)),
            None => {
                self.unresolved.get_or_insert_with(|| name.to_owned());
                Ok(0)
            }
        }
    }

    /// Takes characters off the front as long as they match (REQ-DEBUG-003).
    fn take_while(&mut self, matches: impl Fn(char) -> bool) -> &'a str {
        let end = self.text.find(|c| !matches(c)).unwrap_or(self.text.len());
        let (taken, rest) = self.text.split_at(end);
        self.text = rest;
        taken
    }
}

/// Says whether a character can be part of a name (REQ-DEBUG-003).
pub(super) fn is_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '@')
}

/// Returns the key under which a name is stored (REQ-DEBUG-003).
///
/// Case does not matter. A name that starts with `@` is local, so it is
/// combined with the global label above it and can be used again elsewhere.
pub(super) fn full_name(name: &str, scope: &str) -> String {
    if name.starts_with('@') {
        format!("{scope}{name}").to_ascii_lowercase()
    } else {
        name.to_ascii_lowercase()
    }
}
