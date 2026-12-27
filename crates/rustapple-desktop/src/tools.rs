//! Keeps the developer tools up to date.

use std::rc::Rc;
use std::time::{Duration, Instant};

use rustapple_core::cpu::Cpu;
use rustapple_core::instructions::describe;
use rustapple_core::regions::{REGIONS, region};
use slint::{Model, ModelRc, VecModel};

use crate::emulator::{Emulator, RunState};
use crate::inspector::{BYTES_PER_ROW, CodeRow, CodeView, MemoryView, flags, stack};
use crate::launcher::strings;
use crate::ui::{CodeLine, FlagView, MemoryByte, MemoryRow, RegisterView, ToolsState};

/// Time between two updates while the machine runs.
///
/// Ten times a second looks live, and reading and drawing the tools for every
/// frame would only cost time (REQ-UI-016).
const UPDATE_INTERVAL: Duration = Duration::from_millis(100);

/// Lines of the program listing.
const CODE_ROWS: usize = 14;

/// Bytes of the stack that fit in one line.
const STACK_BYTES: usize = 14;

/// The state of the developer tools (REQ-UI-016).
#[derive(Default)]
pub struct Tools {
    code: CodeView,
    memory: MemoryView,
    /// The registers as shown last, and the machine's cycle count then.
    registers: Option<([u16; 6], u64)>,
    /// Which registers the last step has changed.
    changed: [bool; 6],
    last_update: Option<Instant>,
    code_lines: Rc<VecModel<CodeLine>>,
    register_views: Rc<VecModel<RegisterView>>,
    flag_views: Rc<VecModel<FlagView>>,
    breakpoints: Rc<VecModel<slint::SharedString>>,
    memory_bytes: Rc<VecModel<MemoryByte>>,
    memory_rows: Rc<VecModel<MemoryRow>>,
}

impl Tools {
    /// Updates the tools if one is open and enough time has passed
    /// (REQ-UI-016).
    pub fn tick(&mut self, now: Instant, emulator: &Emulator, state: &ToolsState<'_>) {
        let is_due = self
            .last_update
            .is_none_or(|last| now.saturating_duration_since(last) >= UPDATE_INTERVAL);
        if state.get_panel() != 0 && is_due {
            self.last_update = Some(now);
            self.show(emulator, state);
        }
    }

    /// Brings all panels up to date (REQ-UI-016, REQ-UI-019).
    pub fn show(&mut self, emulator: &Emulator, state: &ToolsState<'_>) {
        let machine = emulator.machine();
        self.track_registers(emulator);
        let values = register_values(&machine.cpu);
        let names = ["A", "X", "Y", "SP", "PC", "P"];
        sync(
            &self.register_views,
            names
                .iter()
                .zip(values)
                .zip(self.changed)
                .map(|((name, value), changed)| RegisterView {
                    name: (*name).into(),
                    value: match *name {
                        "PC" => slint::format!("{value:04X}"),
                        _ => slint::format!("{value:02X}"),
                    },
                    changed,
                }),
        );
        sync(
            &self.flag_views,
            flags(&machine.cpu).map(|(letter, set)| FlagView {
                letter: letter.into(),
                meaning: flag_meaning(letter).into(),
                set,
            }),
        );
        let rows = self.code.rows(machine, CODE_ROWS);
        let current = rows.iter().find(|row| row.is_current);
        state.set_note(current.map(explain).unwrap_or_default().into());
        sync(
            &self.code_lines,
            rows.into_iter().map(|row| CodeLine {
                address: slint::format!("{:04X}", row.address),
                bytes: row.bytes.into(),
                text: row.text.into(),
                current: row.is_current,
                breakpoint: row.has_breakpoint,
            }),
        );
        let stack = stack(machine, STACK_BYTES);
        let stack: Vec<_> = stack.iter().map(|byte| format!("{byte:02X}")).collect();
        state.set_stack(stack.join(" ").into());
        sync(
            &self.breakpoints,
            machine
                .debugger
                .breakpoints()
                .map(|address| slint::format!("{address:04X}")),
        );

        self.show_memory(emulator, state);
        state.set_registers(ModelRc::from(self.register_views.clone()));
        state.set_flags(ModelRc::from(self.flag_views.clone()));
        state.set_code(ModelRc::from(self.code_lines.clone()));
        state.set_breakpoints(ModelRc::from(self.breakpoints.clone()));
    }

    /// Shows the row of memory with an address first (REQ-UI-017).
    pub fn go_to(&mut self, address: u16) {
        self.memory.go_to(address);
    }

    /// Shows the start of a region (REQ-UI-017).
    pub fn go_to_region(&mut self, index: usize) {
        if let Some(region) = REGIONS.get(index) {
            self.memory.go_to(region.start);
        }
    }

    /// Moves through memory by some rows (REQ-UI-017).
    pub fn scroll(&mut self, rows: i32) {
        self.memory.scroll(rows);
    }

    /// Brings the memory explorer up to date (REQ-DEBUG-005, REQ-UI-017).
    fn show_memory(&mut self, emulator: &Emulator, state: &ToolsState<'_>) {
        let top = self.memory.top();
        let cells = self.memory.update(emulator.machine());
        sync(
            &self.memory_bytes,
            cells.iter().map(|cell| MemoryByte {
                text: slint::format!("{:02X}", cell.value),
                changed: cell.is_changed(),
            }),
        );
        let offsets = (0..=u16::MAX).step_by(BYTES_PER_ROW);
        sync(
            &self.memory_rows,
            cells
                .chunks(BYTES_PER_ROW)
                .zip(offsets)
                .map(|(row, offset)| MemoryRow {
                    address: slint::format!("{:04X}", top.wrapping_add(offset)),
                    characters: row
                        .iter()
                        .map(|cell| cell.character())
                        .collect::<String>()
                        .into(),
                }),
        );
        let shown = region(top);
        let index = REGIONS.iter().position(|region| region == shown);
        state.set_region(index.map_or(-1, |index| index as i32));
        state.set_region_purpose(shown.purpose.into());
        state.set_memory(ModelRc::from(self.memory_bytes.clone()));
        state.set_memory_rows(ModelRc::from(self.memory_rows.clone()));
    }

    /// Finds out which registers the last step has changed (REQ-UI-016).
    ///
    /// A running machine changes them all the time, so nothing is marked then.
    /// The program counter always moves and is not marked either.
    fn track_registers(&mut self, emulator: &Emulator) {
        let values = register_values(&emulator.machine().cpu);
        let cycles = emulator.cycles();
        let is_running = emulator.state() == RunState::Running;
        match self.registers {
            Some((_, last)) if last == cycles && !is_running => return,
            Some((old, _)) if !is_running => {
                self.changed = std::array::from_fn(|i| i != PC && old[i] != values[i]);
            }
            _ => self.changed = [false; 6],
        }
        self.registers = Some((values, cycles));
    }
}

/// Fills in the lists that never change (REQ-UI-017).
pub fn show_choices(state: &ToolsState<'_>) {
    let regions = REGIONS
        .iter()
        .map(|region| format!("{:04X}  {}", region.start, region.name));
    state.set_regions(strings(regions));
}

/// Place of the program counter among the registers.
const PC: usize = 4;

/// Returns the registers in the order in which they are shown (REQ-UI-016).
fn register_values(cpu: &Cpu) -> [u16; 6] {
    [
        cpu.a.into(),
        cpu.x.into(),
        cpu.y.into(),
        cpu.sp.into(),
        cpu.pc,
        cpu.status.bits().into(),
    ]
}

/// Says in a few words what a flag means (REQ-UI-016).
fn flag_meaning(letter: char) -> &'static str {
    match letter {
        'N' => "Negative: bit 7 of the last result",
        'V' => "Overflow: a signed result did not fit",
        'B' => "Break: set in the copy that BRK puts on the stack",
        'D' => "Decimal: ADC and SBC count in decimal",
        'I' => "Interrupts are switched off",
        'Z' => "Zero: the last result was zero",
        _ => "Carry: the ninth bit of the last result",
    }
}

/// Explains what an instruction does and which flags it changes
/// (REQ-DEBUG-001, REQ-UI-016).
fn explain(row: &CodeRow) -> String {
    let mnemonic = row.text.get(..3).unwrap_or_default();
    match describe(mnemonic) {
        None => String::new(),
        Some(found) if found.flags.is_empty() => {
            format!("{}: {} No flags change.", found.mnemonic, found.summary)
        }
        Some(found) => {
            let flags: Vec<_> = found.flags.chars().map(String::from).collect();
            let flags = flags.join(", ");
            format!("{}: {} Changes {flags}.", found.mnemonic, found.summary)
        }
    }
}

/// Makes a list equal to new rows and touches only what differs (REQ-UI-016).
///
/// Replacing the whole list would create all its elements again, which costs
/// time and loses a click that is in progress.
fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: impl IntoIterator<Item = T>) {
    let mut count = 0;
    for row in rows {
        match model.row_data(count) {
            None => model.push(row),
            Some(old) if old != row => model.set_row_data(count, row),
            Some(_) => {}
        }
        count += 1;
    }
    while model.row_count() > count {
        model.remove(count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::FrameImage;
    use rustapple_core::machine::MachineConfig;
    use rustapple_core::rom::Model as AppleModel;

    /// Checks that lists shrink, grow and change in place (REQ-UI-016).
    #[test]
    fn lists_are_synchronised() {
        let model = VecModel::from(vec![1, 2, 3]);
        for rows in [vec![1, 5], vec![], vec![7, 8, 9]] {
            sync(&model, rows.clone());
            assert_eq!(model.iter().collect::<Vec<_>>(), rows);
        }
    }

    /// Checks that a step marks the registers it changed, and that the marks
    /// stay until the next step (REQ-UI-016).
    #[test]
    fn steps_mark_registers() {
        let mut emulator =
            Emulator::with_builtin_rom(MachineConfig::default(), AppleModel::AppleIIPlus);
        let mut video = FrameImage::default();
        let source = " ldx #5\n nop";
        let program = rustapple_core::assembler::assemble(emulator.machine().cpu.variant(), source);
        emulator.load_program(&program.unwrap()).unwrap();
        emulator.call(0x0300, false);

        let mut tools = Tools::default();
        tools.track_registers(&emulator);
        assert_eq!(tools.changed, [false; 6]);
        emulator.step_into(&mut video);
        for _ in 0..2 {
            tools.track_registers(&emulator);
            assert!(tools.changed[1] && !tools.changed[PC]);
        }
        emulator.step_into(&mut video);
        tools.track_registers(&emulator);
        assert!(!tools.changed[1]);
    }

    /// Checks the sentence for the next instruction (REQ-UI-016).
    #[test]
    fn instructions_are_explained() {
        let row = |text: &str| CodeRow {
            address: 0,
            bytes: String::new(),
            text: text.to_owned(),
            is_current: true,
            has_breakpoint: false,
        };
        assert!(explain(&row("LDA #$01")).ends_with("Changes N, Z."));
        assert_eq!(explain(&row("???")), "");
    }
}
