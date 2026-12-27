//! Keeps the developer tools up to date.

use std::rc::Rc;
use std::time::{Duration, Instant};

use rustapple_core::assembler::assemble;
use rustapple_core::cpu::Cpu;
use rustapple_core::instructions::{Description, describe};
use rustapple_core::lessons::LESSONS;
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
        let current = rows.iter().position(|row| row.is_current);
        state.set_current_line(current.unwrap_or_default() as i32);
        let note = current.map(|index| explain(&rows[index]));
        state.set_note(note.unwrap_or_default().into());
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
        state.set_can_undo(emulator.has_experiment());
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
    state.set_lessons(strings(LESSONS.iter().map(|lesson| lesson.title)));
    open_lesson(state, 0);
}

/// Puts an example in the editor (REQ-UI-018).
pub fn open_lesson(state: &ToolsState<'_>, index: usize) {
    if let Some(lesson) = LESSONS.get(index) {
        state.set_lesson_note(lesson.explanation.into());
        state.set_source(lesson.source.into());
        state.set_assembly_message(slint::SharedString::new());
    }
}

/// What to do with a program once it is in memory (REQ-UI-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadMode {
    /// Run it.
    Run,
    /// Stop at its first instruction.
    Step,
    /// Leave the machine alone.
    LoadOnly,
}

/// Assembles a program and puts it into the machine (REQ-DEBUG-003,
/// REQ-UI-018).
///
/// # Errors
///
/// Returns an explanation if the program has a mistake or does not fit. The
/// machine has not changed then.
pub fn load_source(
    emulator: &mut Emulator,
    source: &str,
    mode: LoadMode,
) -> Result<String, String> {
    let program = assemble(emulator.machine().cpu.variant(), source)
        .map_err(|error| format!("Line {}: {}.", error.line, error.message))?;
    let start = program.start().ok_or("The program is empty.")?;
    emulator
        .load_program(&program)
        .map_err(|address| format!("${address:04X} cannot be changed. It is ROM or a device."))?;
    let place = match program.size() {
        1 => format!("1 byte at ${start:04X}"),
        size => format!("{size} bytes at ${start:04X}"),
    };
    Ok(match mode {
        LoadMode::Run => {
            emulator.call(start, true);
            format!("Running {place}.")
        }
        LoadMode::Step => {
            emulator.call(start, false);
            format!("Loaded {place}. Press F11 to execute one instruction.")
        }
        LoadMode::LoadOnly => format!("Loaded {place}."),
    })
}

/// Explains an instruction by its name (REQ-DEBUG-001, REQ-UI-018).
pub fn look_up(mnemonic: &str) -> String {
    match describe(mnemonic.trim()) {
        Some(found) => explain_description(found),
        None => "There is no such instruction.".to_owned(),
    }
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
    describe(mnemonic).map_or_else(String::new, explain_description)
}

/// Writes a description as one or two sentences (REQ-DEBUG-001, REQ-UI-016,
/// REQ-UI-018).
fn explain_description(found: &Description) -> String {
    if found.flags.is_empty() {
        return format!("{}: {} No flags change.", found.mnemonic, found.summary);
    }
    let flags: Vec<_> = found.flags.chars().map(String::from).collect();
    let flags = flags.join(", ");
    format!("{}: {} Changes {flags}.", found.mnemonic, found.summary)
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

    /// Checks the three ways to load a program and the messages for mistakes
    /// (REQ-UI-018).
    #[test]
    fn sources_are_loaded() {
        let mut emulator =
            Emulator::with_builtin_rom(MachineConfig::default(), AppleModel::AppleIIPlus);
        let mut load = |source, mode| load_source(&mut emulator, source, mode);
        let message = load(" nop", LoadMode::LoadOnly).unwrap();
        assert_eq!(message, "Loaded 1 byte at $0300.");
        assert!(
            load(" nop\n rts", LoadMode::Step)
                .unwrap()
                .contains("2 bytes")
        );
        assert!(
            load("\n lda", LoadMode::Run)
                .unwrap_err()
                .starts_with("Line 2")
        );
        assert!(load("", LoadMode::Run).is_err());
        assert!(
            load(" .org $FF00\n nop", LoadMode::Run)
                .unwrap_err()
                .contains("$FF00")
        );
        assert_eq!(emulator.state(), RunState::Paused);
        assert_eq!(emulator.machine().cpu.pc, 0x0300);
    }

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
        assert!(look_up(" lda ").starts_with("LDA: "));
        assert!(look_up("XYZ").starts_with("There is no"));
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
