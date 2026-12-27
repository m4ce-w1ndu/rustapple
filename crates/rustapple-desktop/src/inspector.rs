//! What the developer tools show, independent of how it is drawn.

use rustapple_core::cpu::Cpu;
use rustapple_core::disassembler::{disassemble, go_back};
use rustapple_core::machine::Machine;

/// One line of the program listing (REQ-UI-016, REQ-UI-018).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRow {
    /// Where the instruction is.
    pub address: u16,
    /// Its bytes in hexadecimal.
    pub bytes: String,
    /// The instruction in assembly.
    pub text: String,
    /// Whether it is executed next.
    pub is_current: bool,
    /// Whether the machine stops here.
    pub has_breakpoint: bool,
}

/// The program listing around the program counter (REQ-UI-016).
#[derive(Debug, Clone, Default)]
pub struct CodeView {
    /// Address of the first line, if one has been chosen.
    top: Option<u16>,
}

impl CodeView {
    /// Returns the lines to show (REQ-DEBUG-002, REQ-UI-016).
    ///
    /// The listing stays still while the program counter moves within it, which
    /// makes stepping easy to follow. When the program counter leaves it, the
    /// listing starts again a few instructions before the new place.
    pub fn rows(&mut self, machine: &Machine, count: usize) -> Vec<CodeRow> {
        let pc = machine.cpu.pc;
        if let Some(top) = self.top {
            let rows = listing(machine, top, count);
            // Leave a little room below, so that the next steps are visible.
            let visible = rows.len().saturating_sub(2);
            if rows[..visible].iter().any(|row| row.is_current) {
                return rows;
            }
        }
        let peek = |address| machine.bus.peek(address);
        // Bytes in front of the program can look like an instruction that
        // reaches into it. The listing then starts closer, at the latest with
        // the current instruction itself.
        let top = (1..=3)
            .rev()
            .map(|back| go_back(machine.cpu.variant(), pc, back, peek))
            .find(|top| listing(machine, *top, 4).iter().any(|row| row.is_current))
            .unwrap_or(pc);
        self.top = Some(top);
        listing(machine, top, count)
    }
}

/// Disassembles some lines from an address on (REQ-DEBUG-002, REQ-UI-016).
fn listing(machine: &Machine, top: u16, count: usize) -> Vec<CodeRow> {
    let mut address = top;
    (0..count)
        .map(|_| {
            let line = disassemble(machine.cpu.variant(), address, |a| machine.bus.peek(a));
            address = line.next_address();
            CodeRow {
                address: line.address,
                bytes: hex_list(line.bytes()),
                text: line.to_string(),
                is_current: line.address == machine.cpu.pc,
                has_breakpoint: machine.debugger.has_breakpoint(line.address),
            }
        })
        .collect()
}

/// Writes bytes as pairs of digits with spaces between them (REQ-UI-016).
fn hex_list(bytes: &[u8]) -> String {
    let pairs: Vec<_> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    pairs.join(" ")
}

/// The flags by their letter, from bit 7 to bit 0 (REQ-UI-016).
///
/// Bit 5 does not exist in the processor and is left out.
pub fn flags(cpu: &Cpu) -> [(char, bool); 7] {
    let bits = cpu.status.bits();
    [
        ('N', 7),
        ('V', 6),
        ('B', 4),
        ('D', 3),
        ('I', 2),
        ('Z', 1),
        ('C', 0),
    ]
    .map(|(letter, bit)| (letter, bits >> bit & 1 != 0))
}

/// Returns the bytes on the stack, the newest first (REQ-UI-016).
pub fn stack(machine: &Machine, count: usize) -> Vec<u8> {
    (u16::from(machine.cpu.sp) + 1..=0xFF)
        .take(count)
        .map(|offset| machine.bus.peek(0x0100 | offset))
        .collect()
}

/// Bytes in one row of the memory explorer.
pub const BYTES_PER_ROW: usize = 8;

/// Rows of the memory explorer.
pub const MEMORY_ROWS: usize = 22;

/// Updates for which a changed byte stays highlighted.
const HIGHLIGHT_UPDATES: u8 = 6;

/// One byte of the memory explorer (REQ-UI-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cell {
    /// The byte.
    pub value: u8,
    /// Updates left until the highlight goes out.
    heat: u8,
}

impl Cell {
    /// Says whether the byte has changed a moment ago (REQ-UI-017).
    pub fn is_changed(self) -> bool {
        self.heat > 0
    }

    /// Returns the character that the byte stands for (REQ-UI-017).
    ///
    /// Bit 7 is ignored, because text for the Apple II screen has it set. Bytes
    /// that are no character appear as a dot.
    pub fn character(self) -> char {
        match self.value & 0x7F {
            code @ 0x20..=0x7E => char::from(code),
            _ => '.',
        }
    }
}

/// The part of memory that the explorer shows (REQ-UI-017).
#[derive(Debug, Clone, Default)]
pub struct MemoryView {
    top: u16,
    cells: Vec<Cell>,
}

impl MemoryView {
    /// Returns the address of the first row (REQ-UI-017).
    pub fn top(&self) -> u16 {
        self.top
    }

    /// Shows the row that contains an address first (REQ-UI-017).
    ///
    /// Nothing counts as changed right after a jump.
    pub fn go_to(&mut self, address: u16) {
        self.top = address - address % BYTES_PER_ROW as u16;
        self.cells.clear();
    }

    /// Moves by some rows, wrapping around at the ends (REQ-UI-017).
    pub fn scroll(&mut self, rows: i32) {
        let bytes = (rows * BYTES_PER_ROW as i32) as u16;
        self.go_to(self.top.wrapping_add(bytes));
    }

    /// Reads memory and marks what has changed since the last call
    /// (REQ-DEBUG-005, REQ-UI-017).
    pub fn update(&mut self, machine: &Machine) -> &[Cell] {
        let values = (0..(BYTES_PER_ROW * MEMORY_ROWS) as u16)
            .map(|offset| machine.bus.peek(self.top.wrapping_add(offset)));
        if self.cells.is_empty() {
            self.cells = values.map(|value| Cell { value, heat: 0 }).collect();
        } else {
            for (cell, value) in self.cells.iter_mut().zip(values) {
                cell.heat = if cell.value == value {
                    cell.heat.saturating_sub(1)
                } else {
                    HIGHLIGHT_UPDATES
                };
                cell.value = value;
            }
        }
        &self.cells
    }
}

/// Reads an address typed by the user, which is always hexadecimal
/// (REQ-UI-016, REQ-UI-017).
///
/// The usual ways to mark hexadecimal numbers are accepted.
pub fn parse_address(text: &str) -> Option<u16> {
    let digits = text.trim();
    let digits = digits
        .strip_prefix('$')
        .or_else(|| digits.strip_prefix("0x"))
        .unwrap_or(digits);
    if digits.starts_with('+') {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustapple_core::builtin::builtin_rom;
    use rustapple_core::machine::MachineConfig;
    use rustapple_core::rom::Model;

    /// Returns a machine that is about to run a short loop (REQ-MAINT-002).
    fn machine() -> Machine {
        let mut machine = Machine::new(MachineConfig::default(), builtin_rom(Model::AppleIIPlus));
        // Ten NOPs and a jump back.
        for (address, byte) in (0x0300..).zip([0xEA; 10].into_iter().chain([0x4C, 0x00, 0x03])) {
            machine.bus.poke(address, byte);
        }
        machine.cpu.pc = 0x0300;
        machine
    }

    /// Checks that the listing keeps still while stepping and follows a jump
    /// (REQ-UI-016).
    #[test]
    fn listing_follows_the_program() {
        let mut machine = machine();
        machine.debugger.toggle_breakpoint(0x0302);
        let mut view = CodeView::default();
        let first = view.rows(&machine, 10);
        assert!(
            first
                .iter()
                .any(|row| row.is_current && row.address == 0x0300)
        );
        assert!(
            first
                .iter()
                .any(|row| row.has_breakpoint && row.address == 0x0302)
        );
        machine.step().unwrap();
        assert_eq!(view.rows(&machine, 10)[0].address, first[0].address);
        machine.cpu.pc = 0xFC58;
        let rows = view.rows(&machine, 10);
        assert!(
            rows.iter()
                .any(|row| row.is_current && row.text.starts_with("JMP"))
        );
    }

    /// Checks that the current instruction is listed even if the byte in front
    /// of it looks like the start of a longer one (REQ-UI-016).
    #[test]
    fn current_instruction_is_always_listed() {
        let mut machine = machine();
        // A boot block starts with a count, here followed by JMP $0801.
        for (address, byte) in (0x0800..).zip([0x01, 0x4C, 0x01, 0x08]) {
            machine.bus.poke(address, byte);
        }
        machine.cpu.pc = 0x0801;
        let rows = CodeView::default().rows(&machine, 10);
        assert!(
            rows.iter()
                .any(|row| row.is_current && row.text == "JMP $0801")
        );
    }

    /// Checks that a changed byte is marked for a while, but not after a jump
    /// to another place (REQ-UI-017).
    #[test]
    fn changes_are_highlighted() {
        let mut machine = machine();
        let mut view = MemoryView::default();
        view.go_to(0x0305);
        assert_eq!(view.top(), 0x0300);
        view.update(&machine);
        machine.bus.poke(0x0301, 0xC1);
        let cell = view.update(&machine)[1];
        assert!(cell.is_changed() && cell.character() == 'A');
        for _ in 0..HIGHLIGHT_UPDATES {
            view.update(&machine);
        }
        assert!(!view.update(&machine)[1].is_changed());
        view.scroll(-1);
        assert_eq!(view.top(), 0x02F8);
        assert!(view.update(&machine).iter().all(|cell| !cell.is_changed()));
    }

    /// Checks the notations for addresses (REQ-UI-017).
    #[test]
    fn addresses_are_hexadecimal() {
        for text in ["300", "$0300", " 0x300 "] {
            assert_eq!(parse_address(text), Some(0x0300));
        }
        for text in ["", "$", "xyz", "12345", "+3"] {
            assert_eq!(parse_address(text), None);
        }
    }

    /// Checks the order of the flags and of the stack (REQ-UI-016).
    #[test]
    fn processor_state_is_readable() {
        let mut machine = machine();
        machine.cpu.status.negative = true;
        machine.cpu.status.carry = false;
        let flags = flags(&machine.cpu);
        assert_eq!((flags[0], flags[6]), (('N', true), ('C', false)));
        machine.call(0x0300);
        assert_eq!(stack(&machine, 8), [0x68, 0xFF]);
    }
}
