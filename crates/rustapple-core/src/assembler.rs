//! A two-pass assembler for the 6502 and 65C02.
//!
//! The source has one statement per line. A label starts in the first column
//! or ends with a colon. A name that starts with `@` is local to the global
//! label above it. Comments start with a semicolon. The directives are `.org`,
//! `.byte`, `.word`, `.text` for ASCII, `.apple` for ASCII with the high bit
//! set as the Apple II screen expects it, and `name = value`.

mod expression;

use std::collections::HashMap;
use std::error::Error;
use std::fmt;

use crate::cpu::CpuVariant;
use crate::instructions::{AddressMode, encode, is_mnemonic};
use expression::{Parser, full_name, is_name_character};

/// The values of all names, by their full lower case name.
type Symbols = HashMap<String, u16>;

/// The address that code gets if the source has no `.org`.
///
/// Page three is the customary place for short routines on an Apple II.
pub const DEFAULT_ORIGIN: u16 = 0x0300;

/// A mistake in the source and its line (REQ-DEBUG-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyError {
    /// The line number, counted from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for AssemblyError {
    /// Writes the line and the problem (REQ-DEBUG-003, REQ-UI-018).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line {}: {}", self.line, self.message)
    }
}

impl Error for AssemblyError {}

/// Bytes that belong at one place in memory (REQ-DEBUG-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Address of the first byte.
    pub address: u16,
    /// The bytes themselves.
    pub bytes: Vec<u8>,
}

/// The result of assembling a source text (REQ-DEBUG-003).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Program {
    /// The code and data. Each `.org` starts a new segment.
    pub segments: Vec<Segment>,
    symbols: Symbols,
}

impl Program {
    /// Returns the address of the first byte, where execution should begin
    /// (REQ-DEBUG-003, REQ-UI-018).
    pub fn start(&self) -> Option<u16> {
        self.segments.first().map(|segment| segment.address)
    }

    /// Returns the number of bytes in all segments (REQ-DEBUG-003).
    pub fn size(&self) -> usize {
        self.segments
            .iter()
            .map(|segment| segment.bytes.len())
            .sum()
    }

    /// Returns the value of a global name (REQ-DEBUG-003).
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.symbols.get(&name.to_ascii_lowercase()).copied()
    }
}

/// Translates source text into bytes (REQ-DEBUG-003).
///
/// # Errors
///
/// Returns the first mistake that was found.
pub fn assemble(variant: CpuVariant, source: &str) -> Result<Program, AssemblyError> {
    let mut assembler = Assembler {
        variant,
        program: Program::default(),
        address: usize::from(DEFAULT_ORIGIN),
        scope: String::new(),
        is_final: false,
        short_operands: Vec::new(),
    };
    // The first pass finds the addresses of all labels, and the second can
    // then fill them in wherever they are used.
    assembler.pass(source)?;
    assembler.is_final = true;
    assembler.program.segments.clear();
    assembler.address = usize::from(DEFAULT_ORIGIN);
    assembler.scope.clear();
    assembler.pass(source)?;
    assembler
        .program
        .segments
        .retain(|segment| !segment.bytes.is_empty());
    Ok(assembler.program)
}

/// The working state of both passes.
struct Assembler {
    variant: CpuVariant,
    program: Program,
    /// Where the next byte goes. One past the last address is possible.
    address: usize,
    /// The last global label.
    scope: String,
    is_final: bool,
    /// For each instruction line of the first pass, whether its operand was
    /// known to fit in page zero.
    ///
    /// The second pass has to make the same choice even if it knows more,
    /// because all addresses depend on the lengths found in the first.
    short_operands: Vec<bool>,
}

impl Assembler {
    /// Goes through the source once (REQ-DEBUG-003).
    fn pass(&mut self, source: &str) -> Result<(), AssemblyError> {
        let mut short_operands = std::mem::take(&mut self.short_operands).into_iter();
        for (index, line) in source.lines().enumerate() {
            let choice = if self.is_final {
                short_operands.next()
            } else {
                None
            };
            let is_short = self
                .statement(strip_comment(line), choice)
                .map_err(|message| AssemblyError {
                    line: index + 1,
                    message,
                })?;
            self.short_operands.push(is_short);
        }
        Ok(())
    }

    /// Handles one line and says whether its operand was a page zero address
    /// (REQ-DEBUG-003).
    fn statement(&mut self, line: &str, short: Option<bool>) -> Result<bool, String> {
        let starts_with_name = line.starts_with(is_name_character);
        let text = line.trim();
        let name_end = text.find(|c| !is_name_character(c)).unwrap_or(text.len());
        let (name, rest) = text.split_at(name_end);
        let rest = rest.trim_start();

        // A definition: name = value
        if let Some(value) = rest.strip_prefix('=').filter(|_| !name.is_empty()) {
            let value = self.word(value)?;
            self.define(name, value)?;
            return Ok(false);
        }

        // A label, which a statement can follow on the same line. A word in the
        // first column or before a directive is one too, unless it is an
        // instruction.
        let after_label = if name.is_empty() {
            None
        } else if let Some(after) = rest.strip_prefix(':') {
            Some(after)
        } else if (starts_with_name || rest.starts_with('.')) && !is_mnemonic(self.variant, name) {
            Some(rest)
        } else {
            None
        };
        let text = match after_label {
            Some(after) => {
                if !name.starts_with('@') {
                    name.clone_into(&mut self.scope);
                }
                let here = self.here()?;
                self.define(name, here)?;
                after.trim()
            }
            None => text,
        };
        if text.is_empty() {
            return Ok(false);
        }

        let (word, operand) = match text.find(char::is_whitespace) {
            Some(end) => (&text[..end], text[end..].trim()),
            None => (text, ""),
        };
        if word.starts_with('.') {
            self.directive(&word.to_ascii_lowercase(), operand)?;
            Ok(false)
        } else {
            self.instruction(word, operand, short)
        }
    }

    /// Carries out a directive (REQ-DEBUG-003).
    fn directive(&mut self, name: &str, operand: &str) -> Result<(), String> {
        match name {
            ".org" => {
                let address = self.word(operand)?;
                self.address = usize::from(address);
                self.program.segments.push(Segment {
                    address,
                    bytes: Vec::new(),
                });
                Ok(())
            }
            ".byte" => {
                for item in split_items(operand) {
                    match quoted(item) {
                        Some(text) => self.emit(text.as_bytes())?,
                        None => {
                            let value = self.byte(item)?;
                            self.emit(&[value])?;
                        }
                    }
                }
                Ok(())
            }
            ".word" => {
                for item in split_items(operand) {
                    let value = self.word(item)?;
                    self.emit(&value.to_le_bytes())?;
                }
                Ok(())
            }
            ".text" | ".apple" => {
                let text = quoted(operand).ok_or("the text needs quotation marks")?;
                if !text.is_ascii() {
                    return Err("the text may only contain ASCII characters".to_owned());
                }
                let high = if name == ".apple" { 0x80 } else { 0 };
                let bytes: Vec<u8> = text.bytes().map(|byte| byte | high).collect();
                self.emit(&bytes)
            }
            _ => Err(format!("unknown directive {name}")),
        }
    }

    /// Translates an instruction (REQ-DEBUG-001, REQ-DEBUG-003).
    fn instruction(
        &mut self,
        mnemonic: &str,
        operand: &str,
        short: Option<bool>,
    ) -> Result<bool, String> {
        if !is_mnemonic(self.variant, mnemonic) {
            return Err(format!("unknown instruction {mnemonic}"));
        }
        let has = |mode| encode(self.variant, mnemonic, mode);
        let (shape, expression) = Shape::find(operand);

        // Instructions without an operand value.
        if shape == Shape::None {
            // ASL and its relatives work on A if nothing else is named.
            let opcode = has(AddressMode::Implied)
                .or_else(|| has(AddressMode::Accumulator))
                .ok_or_else(|| format!("{mnemonic} needs an operand"))?;
            self.emit(&[opcode])?;
            return Ok(false);
        }
        let misuse = || format!("{mnemonic} cannot be used with this kind of operand");

        if shape == Shape::Immediate {
            let opcode = has(AddressMode::Immediate).ok_or_else(misuse)?;
            let value = self.byte(expression)?;
            self.emit(&[opcode, value])?;
            return Ok(false);
        }
        if let Some(opcode) = has(AddressMode::Relative) {
            if shape != Shape::Plain {
                return Err(misuse());
            }
            let target = self.word(expression)?;
            let offset = self.branch_offset(target)?;
            self.emit(&[opcode, offset])?;
            return Ok(false);
        }

        let (value, is_known) = self.evaluate(expression)?;
        let (short_mode, long_mode) = shape.memory_modes();
        // Page zero is shorter and faster, so use it wherever the value is
        // known to fit. Some instructions offer only one of the two lengths.
        let fits = short.unwrap_or(is_known && (0..=0xFF).contains(&value));
        let short_opcode = short_mode.and_then(has);
        let long_opcode = long_mode.and_then(has);
        match (short_opcode, long_opcode) {
            (Some(opcode), None) => {
                let value = self.check_range(value, 0, 0xFF)?;
                self.emit(&[opcode, value as u8])?;
                Ok(true)
            }
            (Some(opcode), Some(_)) if fits => {
                self.emit(&[opcode, value as u8])?;
                Ok(true)
            }
            (_, Some(opcode)) => {
                let value = self.check_range(value, 0, 0xFFFF)?;
                let [low, high] = (value as u16).to_le_bytes();
                self.emit(&[opcode, low, high])?;
                Ok(false)
            }
            (None, None) => Err(misuse()),
        }
    }

    /// Works out the byte that takes a branch to its target (REQ-DEBUG-003).
    fn branch_offset(&self, target: u16) -> Result<u8, String> {
        if !self.is_final {
            return Ok(0);
        }
        let distance = i32::from(target) - (self.address as i32 + 2);
        i8::try_from(distance).map(i8::cast_unsigned).map_err(|_| {
            format!("the branch target is {distance} bytes away, but 127 is the limit")
        })
    }

    /// Gives a name its value (REQ-DEBUG-003).
    ///
    /// The second pass meets every definition again. The value must then be
    /// the same, and a different one means that the name was defined twice.
    fn define(&mut self, name: &str, value: u16) -> Result<(), String> {
        if name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(format!("the name {name} starts with a digit"));
        }
        let previous = self
            .program
            .symbols
            .insert(full_name(name, &self.scope), value);
        match previous {
            Some(_) if !self.is_final => Err(format!("{name} is defined twice")),
            _ => Ok(()),
        }
    }

    /// Evaluates an expression and says whether all its names are known
    /// (REQ-DEBUG-003).
    fn evaluate(&self, text: &str) -> Result<(i32, bool), String> {
        let here = self.here()?;
        let mut parser = Parser::new(text, here, &self.program.symbols, &self.scope);
        let value = parser.parse()?;
        match parser.unresolved {
            Some(name) if self.is_final => Err(format!("{name} is not defined")),
            unresolved => Ok((value, unresolved.is_none())),
        }
    }

    /// Evaluates an expression that must fit in 16 bits (REQ-DEBUG-003).
    fn word(&self, text: &str) -> Result<u16, String> {
        let (value, _) = self.evaluate(text)?;
        // Negative numbers are stored as their two's complement.
        Ok(self.check_range(value, -0x8000, 0xFFFF)? as u16)
    }

    /// Evaluates an expression that must fit in 8 bits (REQ-DEBUG-003).
    fn byte(&self, text: &str) -> Result<u8, String> {
        let (value, _) = self.evaluate(text)?;
        Ok(self.check_range(value, -0x80, 0xFF)? as u8)
    }

    /// Checks a value against the limits of its place (REQ-DEBUG-003).
    ///
    /// The first pass does not check, since it may not know the value yet.
    fn check_range(&self, value: i32, low: i32, high: i32) -> Result<i32, String> {
        if self.is_final && !(low..=high).contains(&value) {
            return Err(format!("{value} does not fit, the limit is {high}"));
        }
        Ok(value)
    }

    /// Returns the current address (REQ-DEBUG-003).
    fn here(&self) -> Result<u16, String> {
        u16::try_from(self.address).map_err(|_| "the program runs past $FFFF".to_owned())
    }

    /// Adds bytes at the current address (REQ-DEBUG-003).
    fn emit(&mut self, bytes: &[u8]) -> Result<(), String> {
        let address = self.here()?;
        self.address += bytes.len();
        if self.address > 0x1_0000 {
            return Err("the program runs past $FFFF".to_owned());
        }
        if self.program.segments.is_empty() {
            self.program.segments.push(Segment {
                address,
                bytes: Vec::new(),
            });
        }
        if let Some(segment) = self.program.segments.last_mut() {
            segment.bytes.extend(bytes);
        }
        Ok(())
    }
}

/// The way an operand is written, before its size is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    None,
    Immediate,
    Plain,
    IndexedX,
    IndexedY,
    Indirect,
    IndirectX,
    IndirectY,
}

impl Shape {
    /// Recognises the notation and returns the expression inside it
    /// (REQ-DEBUG-003).
    fn find(operand: &str) -> (Self, &str) {
        if operand.is_empty() || operand.eq_ignore_ascii_case("a") {
            return (Self::None, "");
        }
        if let Some(value) = operand.strip_prefix('#') {
            return (Self::Immediate, value);
        }
        let (before, index) = match operand.rsplit_once(',') {
            Some((before, index)) => (before.trim_end(), index.trim()),
            None => (operand, ""),
        };
        // Parentheses are never used for grouping, so they always mean a
        // pointer.
        if let Some(inner) = operand.strip_prefix('(') {
            if let Some(inner) = inner.strip_suffix(')') {
                return match inner.rsplit_once(',') {
                    Some((value, x)) if x.trim().eq_ignore_ascii_case("x") => {
                        (Self::IndirectX, value)
                    }
                    _ => (Self::Indirect, inner),
                };
            }
            if let Some(inner) = before[1..].strip_suffix(')')
                && index.eq_ignore_ascii_case("y")
            {
                return (Self::IndirectY, inner);
            }
        }
        if index.eq_ignore_ascii_case("x") {
            (Self::IndexedX, before)
        } else if index.eq_ignore_ascii_case("y") {
            (Self::IndexedY, before)
        } else {
            (Self::Plain, operand)
        }
    }

    /// Returns the addressing modes this notation can mean, the one for page
    /// zero first (REQ-DEBUG-001, REQ-DEBUG-003).
    fn memory_modes(self) -> (Option<AddressMode>, Option<AddressMode>) {
        let (short, long) = match self {
            Self::Plain => (AddressMode::ZeroPage, AddressMode::Absolute),
            Self::IndexedX => (AddressMode::ZeroPageX, AddressMode::AbsoluteX),
            Self::IndexedY => (AddressMode::ZeroPageY, AddressMode::AbsoluteY),
            Self::Indirect => (AddressMode::ZeroPageIndirect, AddressMode::Indirect),
            Self::IndirectX => (
                AddressMode::IndexedIndirect,
                AddressMode::AbsoluteIndexedIndirect,
            ),
            Self::IndirectY => return (Some(AddressMode::IndirectIndexed), None),
            Self::None | Self::Immediate => return (None, None),
        };
        (Some(short), Some(long))
    }
}

/// Finds the first of the given characters that is not inside a text or a
/// character constant (REQ-DEBUG-003).
fn find_unquoted(text: &str, wanted: char) -> Option<usize> {
    let mut in_text = false;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        match character {
            '"' => in_text = !in_text,
            _ if in_text => {}
            // Skip the constant and the closing quote, which is optional.
            '\'' => {
                characters.next();
                characters.next_if(|(_, next)| *next == '\'');
            }
            _ if character == wanted => return Some(index),
            _ => {}
        }
    }
    None
}

/// Removes a comment, leaving semicolons inside quotes alone (REQ-DEBUG-003).
fn strip_comment(line: &str) -> &str {
    find_unquoted(line, ';').map_or(line, |end| &line[..end])
}

/// Splits a list at its commas, leaving those inside quotes alone
/// (REQ-DEBUG-003).
fn split_items(list: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(list);
    std::iter::from_fn(move || {
        let text = rest?;
        let (item, remaining) = match find_unquoted(text, ',') {
            Some(end) => (&text[..end], Some(&text[end + 1..])),
            None => (text, None),
        };
        rest = remaining;
        Some(item.trim())
    })
}

/// Returns the text between quotation marks (REQ-DEBUG-003).
fn quoted(item: &str) -> Option<&str> {
    item.strip_prefix('"')?.strip_suffix('"')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disassembler::disassemble;
    use crate::instructions::decode;

    /// Assembles source and returns the bytes of its only segment
    /// (REQ-MAINT-002).
    fn bytes(source: &str) -> Vec<u8> {
        let program = assemble(CpuVariant::Cmos65C02, source).unwrap();
        assert_eq!(program.segments.len(), 1);
        program.segments[0].bytes.clone()
    }

    /// Returns the error for a source text (REQ-MAINT-002).
    fn error(source: &str) -> String {
        assemble(CpuVariant::Nmos6502, source)
            .unwrap_err()
            .to_string()
    }

    /// Checks that the assembler reads back what the disassembler writes, for
    /// every opcode (REQ-DEBUG-002, REQ-DEBUG-003).
    #[test]
    fn disassembly_can_be_assembled() {
        for opcode in 0..=255 {
            let code = [opcode, 0x12, 0x34];
            if decode(CpuVariant::Cmos65C02, opcode).is_none() {
                continue;
            }
            let line = disassemble(CpuVariant::Cmos65C02, 0x1000, |address| {
                code[usize::from(address - 0x1000)]
            });
            assert_eq!(bytes(&format!(" .org $1000\n {line}")), line.bytes());
        }
    }

    /// Checks labels in both directions, local names and expressions
    /// (REQ-DEBUG-003).
    #[test]
    fn labels_and_expressions() {
        let source = "
            .org $2000
            screen = $0400
            count = 2 + 2 * 2
            start:  ldx #count-1    ; a comment
            @loop:  lda text,x
                    sta screen+$80,x
                    dex
                    bpl @loop
                    jmp done
            text    .apple \"AB\"
            done:   lda #<text
                    ldy #>text
            @loop:  bne @loop
                    rts
        ";
        assert_eq!(
            bytes(source),
            [
                0xA2, 0x05, 0xBD, 0x0E, 0x20, 0x9D, 0x80, 0x04, 0xCA, 0x10, 0xF7, 0x4C, 0x10, 0x20,
                0xC1, 0xC2, 0xA9, 0x0E, 0xA0, 0x20, 0xD0, 0xFE, 0x60
            ]
        );
    }

    /// Checks the data directives and characters that look like punctuation
    /// (REQ-DEBUG-003).
    #[test]
    fn data_directives() {
        assert_eq!(
            bytes(" .byte 1, \"A;,\", ';', ',', -1\n .word $1234, *"),
            [
                1, 0x41, 0x3B, 0x2C, 0x3B, 0x2C, 0xFF, 0x34, 0x12, 0x09, 0x03
            ]
        );
    }

    /// Checks that a page zero name defined too late still gets a consistent
    /// length in both passes (REQ-DEBUG-003).
    #[test]
    fn late_definitions_use_full_addresses() {
        assert_eq!(
            bytes("    lda late\nlate = $10\n    lda late"),
            [0xAD, 0x10, 0x00, 0xA5, 0x10]
        );
    }

    /// Checks that mistakes are reported with their line (REQ-DEBUG-003).
    #[test]
    fn mistakes_are_explained() {
        assert_eq!(error("\n lda missing"), "Line 2: missing is not defined");
        assert_eq!(error(" foo #1"), "Line 1: unknown instruction foo");
        assert_eq!(
            error(" lda #300"),
            "Line 1: 300 does not fit, the limit is 255"
        );
        assert_eq!(
            error(" sta #1"),
            "Line 1: sta cannot be used with this kind of operand"
        );
        assert_eq!(error("a1: nop\na1: nop"), "Line 2: a1 is defined twice");
        assert_eq!(
            error(" beq $1000"),
            "Line 1: the branch target is 3326 bytes away, but 127 is the limit"
        );
        assert_eq!(
            error(" .org $FFFF\n lda #1"),
            "Line 2: the program runs past $FFFF"
        );
        // The 65C02 instructions do not exist on the older chip.
        assert_eq!(error(" stz $10"), "Line 1: unknown instruction stz");
    }
}
