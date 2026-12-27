//! The machine together with its run state, independent of the window.

use std::borrow::Cow;
use std::fmt;

use rustapple_core::assembler::Program;
use rustapple_core::builtin::builtin_rom;
use rustapple_core::cpu::CpuError;
use rustapple_core::debugger::StopReason;
use rustapple_core::disk::DiskImage;
use rustapple_core::disk::hard_disk::Volume;
use rustapple_core::host::{AudioOutput, InputSource, VideoOutput};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::{Model, SystemRom};
use rustapple_core::slots::CardKind;
use rustapple_core::video::Monitor;

use crate::disks::{DiskHost, DiskStatus, FLOPPY_DRIVES};
use crate::media::Media;

/// Whether the machine is running (REQ-UI-003, REQ-UI-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Frames are being emulated.
    Running,
    /// The user has paused the machine.
    Paused,
    /// The processor met a fault and needs a reset.
    Faulted(CpuError),
}

impl RunState {
    /// Explains a fault and what to do about it, or returns an empty text if
    /// there is none (REQ-CORE-012, REQ-UI-005).
    pub fn explanation(&self) -> String {
        match self {
            Self::Running | Self::Paused => String::new(),
            Self::Faulted(fault) => format!("{fault}. Press Reset to start again."),
        }
    }
}

/// A machine that can be run, paused and reset (REQ-UI-003).
#[derive(Debug)]
pub struct Emulator {
    machine: Machine,
    /// The system ROM, kept for when the machine is switched on again.
    rom: SystemRom,
    /// Whether `rom` is the one that comes with the program.
    is_builtin: bool,
    config: MachineConfig,
    state: RunState,
    /// Why the debugger last stopped the machine, until it runs again.
    stop_reason: Option<StopReason>,
    /// The machine before the user's last experiment.
    before_experiment: Option<Box<Machine>>,
}

impl Emulator {
    /// Creates a running machine with the given system ROM (REQ-CORE-005,
    /// REQ-UI-003).
    pub fn new(config: MachineConfig, rom: SystemRom) -> Self {
        Self {
            machine: Machine::new(config, rom.clone()),
            rom,
            is_builtin: false,
            config,
            state: RunState::Running,
            stop_reason: None,
            before_experiment: None,
        }
    }

    /// Creates a machine that runs the built-in ROM (REQ-CORE-017,
    /// REQ-MAINT-004).
    pub fn with_builtin_rom(config: MachineConfig, model: Model) -> Self {
        Self {
            is_builtin: true,
            ..Self::new(config, builtin_rom(model))
        }
    }

    /// Returns the run state (REQ-UI-005).
    pub fn state(&self) -> RunState {
        self.state
    }

    /// Switches between running and paused (REQ-UI-003).
    ///
    /// A faulted machine stays as it is, because it cannot continue without a
    /// reset.
    pub fn toggle_pause(&mut self) {
        self.stop_reason = None;
        self.machine.debugger.cancel();
        self.state = match self.state {
            RunState::Running => RunState::Paused,
            RunState::Paused => RunState::Running,
            faulted @ RunState::Faulted(_) => faulted,
        };
    }

    /// Runs one frame if the machine is running (REQ-CORE-008, REQ-UI-003).
    ///
    /// A processor fault changes the state to [`RunState::Faulted`]
    /// (REQ-CORE-012, REQ-UI-005). A breakpoint pauses the machine
    /// (REQ-DEBUG-004).
    pub fn run_frame(
        &mut self,
        input: &mut impl InputSource,
        video: &mut impl VideoOutput,
        audio: &mut impl AudioOutput,
    ) {
        if self.state != RunState::Running {
            return;
        }
        match self.machine.run_frame(input, video, audio) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                self.state = RunState::Paused;
                self.stop_reason = Some(reason);
            }
            Err(fault) => self.state = RunState::Faulted(fault),
        }
    }

    /// Resets the machine (REQ-CORE-003, REQ-UI-003).
    ///
    /// A faulted machine starts running again. A paused one stays paused, so
    /// that its state after the reset can be looked at.
    pub fn reset(&mut self) {
        self.machine.reset();
        if matches!(self.state, RunState::Faulted(_)) {
            self.state = RunState::Running;
        }
    }

    /// Switches the machine off and on again (REQ-UI-009).
    ///
    /// Memory is cleared. The disks and the disk controller's ROM stay in
    /// place, so the machine starts from drive 1 if there is a disk in it.
    pub fn restart(&mut self) {
        let mut machine = Machine::new(self.config, self.rom.clone());
        machine.bus.disk = std::mem::take(&mut self.machine.bus.disk);
        // The new machine has reset an empty card, so reset the real one too.
        machine.bus.disk.reset();
        for index in 0..2 {
            if let Some(volume) = self.machine.bus.hard_disk.eject(index) {
                machine.bus.hard_disk.insert(index, volume);
            }
        }
        machine.monitor = self.machine.monitor;
        for address in self.machine.debugger.breakpoints() {
            machine.debugger.toggle_breakpoint(address);
        }
        self.machine = machine;
        self.state = RunState::Running;
        self.stop_reason = None;
        self.before_experiment = None;
    }

    /// Puts a disk in a drive or installs a ROM (REQ-DISK-002, REQ-DISK-005,
    /// REQ-UI-004, REQ-UI-010).
    ///
    /// `drive` is 0 or 1 and matters only for disks. A new ROM takes effect
    /// when the machine starts, so it is restarted. Returns a sentence for the
    /// status bar.
    pub fn load(&mut self, media: Media, drive: usize) -> String {
        match media {
            Media::Disk(disk) => {
                self.machine.bus.disk.drive_mut(drive).insert(disk);
                format!("Disk inserted in drive {}.", drive + 1)
            }
            Media::Volume(volume) => {
                self.machine.bus.hard_disk.insert(drive, volume);
                let slots = self.machine.bus.slots();
                match slots.slot_of(CardKind::HardDisk) {
                    Some(_) => format!("Hard disk {} connected.", drive + 1),
                    None => "The machine has no hard disk controller. Add one in the launcher."
                        .to_owned(),
                }
            }
            Media::SystemRom(rom) => {
                self.rom = rom;
                self.is_builtin = false;
                self.restart();
                "System ROM loaded.".to_owned()
            }
            Media::DiskRom(rom) => {
                self.machine
                    .bus
                    .disk
                    .load_boot_rom(&rom)
                    .expect("the size was checked when the file was read");
                self.restart();
                "Disk II ROM loaded.".to_owned()
            }
        }
    }

    /// Returns the disk in a floppy drive for saving or protecting it
    /// (REQ-DISK-004).
    pub fn disk_mut(&mut self, drive: usize) -> Option<&mut DiskImage> {
        self.machine.bus.disk.drive_mut(drive).disk_mut()
    }

    /// Returns a hard disk for saving or protecting it (REQ-DISK-004).
    pub fn volume_mut(&mut self, unit: usize) -> Option<&mut Volume> {
        self.machine.bus.hard_disk.volume_mut(unit)
    }

    /// Takes the disk out of a drive (REQ-DISK-002, REQ-UI-004).
    pub fn eject(&mut self, drive: usize) {
        self.machine.bus.disk.drive_mut(drive).eject();
    }

    /// Returns the drive whose disk is turning, if the machine is running
    /// (REQ-UI-005).
    pub fn active_drive(&self) -> Option<usize> {
        match self.state {
            RunState::Running => self.machine.bus.disk.active_drive(),
            _ => None,
        }
    }

    /// Returns the model being emulated (REQ-CORE-005, REQ-UI-006).
    pub fn model(&self) -> Model {
        self.machine.model()
    }

    /// Names the model for the status bar, and mentions the built-in ROM
    /// (REQ-CORE-005, REQ-UI-005).
    pub fn model_name(&self) -> String {
        if self.is_builtin {
            format!("{} with built-in BASIC", self.model())
        } else {
            self.model().to_string()
        }
    }

    /// Returns the processor cycles executed since the machine was switched on
    /// (REQ-CORE-002, REQ-UI-005).
    pub fn cycles(&self) -> u64 {
        self.machine.cycles()
    }

    /// Shows the picture as another monitor would (REQ-UI-011, REQ-VIDEO-004).
    ///
    /// The current picture is sent again, so that the change is visible while
    /// the machine is paused.
    pub fn set_monitor(&mut self, monitor: Monitor, video: &mut impl VideoOutput) {
        self.machine.monitor = monitor;
        self.machine.refresh(video);
    }

    /// Disconnects a hard disk (REQ-DISK-005, REQ-UI-004).
    pub fn disconnect(&mut self, unit: usize) {
        self.machine.bus.hard_disk.eject(unit);
    }

    /// Returns the machine, for tools that only look at it (REQ-DEBUG-005).
    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// Returns why the debugger stopped the machine, if it did
    /// (REQ-DEBUG-004, REQ-UI-016).
    pub fn stop_reason(&self) -> Option<StopReason> {
        self.stop_reason
    }

    /// Sets a breakpoint or removes it (REQ-DEBUG-004, REQ-UI-016).
    pub fn toggle_breakpoint(&mut self, address: u16) -> bool {
        self.machine.debugger.toggle_breakpoint(address)
    }

    /// Executes one instruction and leaves the machine paused (REQ-DEBUG-004,
    /// REQ-UI-016).
    ///
    /// A running machine is paused first, without executing anything. A faulted
    /// one stays as it is.
    pub fn step_into(&mut self, video: &mut impl VideoOutput) {
        self.stop_reason = None;
        match self.state {
            RunState::Running => self.state = RunState::Paused,
            RunState::Paused => {
                if let Err(fault) = self.machine.step() {
                    self.state = RunState::Faulted(fault);
                }
                self.machine.refresh(video);
            }
            RunState::Faulted(_) => {}
        }
    }

    /// Executes one instruction, and a subroutine call as a whole
    /// (REQ-DEBUG-004, REQ-UI-016).
    ///
    /// A call can take any time, so the machine runs until it is over and the
    /// window stays usable.
    pub fn step_over(&mut self, video: &mut impl VideoOutput) {
        if self.state == RunState::Paused && self.machine.step_over() {
            self.stop_reason = None;
            self.state = RunState::Running;
        } else {
            self.step_into(video);
        }
    }

    /// Runs until the current subroutine returns (REQ-DEBUG-004, REQ-UI-016).
    pub fn step_out(&mut self) {
        if self.state == RunState::Paused {
            self.stop_reason = None;
            self.machine.step_out();
            self.state = RunState::Running;
        }
    }

    /// Writes an assembled program into memory (REQ-UI-018).
    ///
    /// The state before is kept, so that the user can go back to it.
    ///
    /// # Errors
    ///
    /// Returns the first address that cannot be changed because it holds ROM or
    /// a device. Nothing has changed then.
    pub fn load_program(&mut self, program: &Program) -> Result<(), u16> {
        let before = self.machine.clone();
        for segment in &program.segments {
            for (address, byte) in (segment.address..=0xFFFF).zip(&segment.bytes) {
                if !self.machine.bus.poke(address, *byte) {
                    self.machine = before;
                    return Err(address);
                }
            }
        }
        // Several attempts in a row count as one experiment, so going back
        // always leads to the state before the first.
        self.before_experiment
            .get_or_insert_with(|| Box::new(before));
        Ok(())
    }

    /// Calls a routine and runs it, or stops at its first instruction
    /// (REQ-DEBUG-004, REQ-UI-018).
    pub fn call(&mut self, address: u16, run: bool) {
        self.machine.call(address);
        self.stop_reason = None;
        self.state = if run {
            RunState::Running
        } else {
            RunState::Paused
        };
    }

    /// Goes back to the state before the first experiment and says whether
    /// there was one (REQ-UI-018).
    ///
    /// The disks keep what was written to them (REQ-DISK-004).
    pub fn undo_experiment(&mut self, video: &mut impl VideoOutput) -> bool {
        let Some(before) = self.before_experiment.take() else {
            return false;
        };
        // A disk is not part of the machine. What the program wrote may already
        // be in a file, and going back would make the two disagree.
        let monitor = self.machine.monitor;
        let mut after = std::mem::replace(&mut self.machine, *before);
        for unit in 0..2 {
            let drive = self.machine.bus.disk.drive_mut(unit);
            drive.eject();
            if let Some(disk) = after.bus.disk.drive_mut(unit).eject() {
                drive.insert(disk);
            }
            self.machine.bus.hard_disk.eject(unit);
            if let Some(volume) = after.bus.hard_disk.eject(unit) {
                self.machine.bus.hard_disk.insert(unit, volume);
            }
        }
        self.machine.monitor = monitor;
        self.stop_reason = None;
        if matches!(self.state, RunState::Faulted(_)) {
            self.state = RunState::Paused;
        }
        self.machine.refresh(video);
        true
    }

    /// Says whether there is an experiment to undo (REQ-UI-018).
    pub fn has_experiment(&self) -> bool {
        self.before_experiment.is_some()
    }

    /// Returns the machine for tests that act in place of a program
    /// (REQ-MAINT-002).
    #[cfg(test)]
    pub fn machine_mut(&mut self) -> &mut Machine {
        &mut self.machine
    }
}

impl DiskHost for Emulator {
    /// Reads the marks of a floppy or hard disk (REQ-DISK-004, REQ-UI-005).
    fn disk_status(&mut self, drive: usize) -> DiskStatus {
        match drive.checked_sub(FLOPPY_DRIVES) {
            Some(unit) => self.volume_mut(unit).map(|volume| DiskStatus {
                is_changed: volume.is_changed(),
                is_protected: volume.is_write_protected(),
            }),
            None => self.disk_mut(drive).map(|disk| DiskStatus {
                is_changed: disk.is_changed(),
                is_protected: disk.is_write_protected(),
            }),
        }
        .unwrap_or_default()
    }

    /// Changes the protection of a floppy or hard disk (REQ-DISK-004).
    fn set_protected(&mut self, drive: usize, protected: bool) {
        if let Some(unit) = drive.checked_sub(FLOPPY_DRIVES) {
            if let Some(volume) = self.volume_mut(unit) {
                volume.set_write_protected(protected);
            }
        } else if let Some(disk) = self.disk_mut(drive) {
            disk.set_write_protected(protected);
        }
    }

    /// Returns the image without copying it (REQ-DISK-004).
    fn disk_contents(&mut self, drive: usize) -> Option<Cow<'_, [u8]>> {
        match drive.checked_sub(FLOPPY_DRIVES) {
            Some(unit) => self.volume_mut(unit).map(|volume| volume.as_bytes()),
            None => self.disk_mut(drive).map(|disk| disk.as_bytes()),
        }
        .map(Cow::Borrowed)
    }

    /// Clears the mark of a floppy or hard disk (REQ-DISK-004).
    fn mark_saved(&mut self, drive: usize) {
        if let Some(unit) = drive.checked_sub(FLOPPY_DRIVES) {
            if let Some(volume) = self.volume_mut(unit) {
                volume.mark_saved();
            }
        } else if let Some(disk) = self.disk_mut(drive) {
            disk.mark_saved();
        }
    }

    /// Returns the count of a hard disk (REQ-DISK-004).
    fn changes(&mut self, drive: usize) -> u64 {
        drive
            .checked_sub(FLOPPY_DRIVES)
            .and_then(|unit| self.volume_mut(unit))
            .map_or(0, |volume| volume.changes())
    }

    /// Asks the controller, which knows this while the machine is paused too
    /// (REQ-DISK-004).
    fn active_drive(&self) -> Option<usize> {
        self.machine.bus.disk.active_drive()
    }

    /// Says whether a floppy disk has tracks in a format of their own
    /// (REQ-DISK-004).
    fn has_lost_data(&mut self, drive: usize) -> bool {
        drive < FLOPPY_DRIVES
            && self
                .disk_mut(drive)
                .is_some_and(|disk| disk.has_lost_data())
    }
}

impl fmt::Display for RunState {
    /// Names the state for the status bar (REQ-UI-005).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Running => write!(f, "Running"),
            Self::Paused => write!(f, "Paused"),
            Self::Faulted(_) => write!(f, "Stopped"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustapple_core::assembler::assemble;
    use rustapple_core::banking::Bank;
    use rustapple_core::cpu::CpuVariant;
    use rustapple_core::disk::DiskFormat;
    use rustapple_core::host::InputState;
    use rustapple_core::rom::MAIN_ROM_SIZE;
    use rustapple_core::video::FrameBuffer;

    /// Returns a ROM whose reset vector is `$D2D2`, where the unsupported
    /// opcode `$D2` waits (REQ-MAINT-002).
    fn faulty_rom() -> SystemRom {
        SystemRom::from_image(&[0xD2; MAIN_ROM_SIZE]).unwrap()
    }

    /// A host that ignores everything except the number of frames shown.
    #[derive(Default)]
    struct FrameCounter(usize);

    impl InputSource for FrameCounter {
        /// Reports that nothing is pressed (REQ-MAINT-002).
        fn poll(&mut self) -> InputState {
            InputState::default()
        }
    }

    impl VideoOutput for FrameCounter {
        /// Counts the frame (REQ-MAINT-002).
        fn present(&mut self, _frame: &FrameBuffer) {
            self.0 += 1;
        }
    }

    impl AudioOutput for FrameCounter {
        /// Discards the samples (REQ-MAINT-002).
        fn queue_samples(&mut self, _samples: &[f32]) {}
    }

    /// Runs one frame and returns how many pictures it produced
    /// (REQ-MAINT-002).
    fn frames_shown(emulator: &mut Emulator) -> usize {
        let mut video = FrameCounter::default();
        emulator.run_frame(
            &mut FrameCounter::default(),
            &mut video,
            &mut FrameCounter::default(),
        );
        video.0
    }

    /// Checks that only a running machine produces frames (REQ-UI-003).
    #[test]
    fn pause_stops_frames() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        assert_eq!(frames_shown(&mut emulator), 1);
        emulator.toggle_pause();
        assert_eq!(frames_shown(&mut emulator), 0);
        emulator.toggle_pause();
        assert_eq!(frames_shown(&mut emulator), 1);
    }

    /// Checks that a fault is kept and cannot be resumed past
    /// (REQ-CORE-012, REQ-UI-005).
    #[test]
    fn fault_is_remembered() {
        let mut emulator = Emulator::new(MachineConfig::default(), faulty_rom());
        assert_eq!(frames_shown(&mut emulator), 0);
        let fault = emulator.state();
        assert!(matches!(fault, RunState::Faulted(_)));
        emulator.toggle_pause();
        assert_eq!(emulator.state(), fault);
    }

    /// Checks that reset clears a fault but does not end a pause
    /// (REQ-UI-003).
    #[test]
    fn reset_recovers_from_a_fault() {
        let mut emulator = Emulator::new(MachineConfig::default(), faulty_rom());
        frames_shown(&mut emulator);
        emulator.reset();
        assert_eq!(emulator.state(), RunState::Running);

        emulator.toggle_pause();
        emulator.reset();
        assert_eq!(emulator.state(), RunState::Paused);
    }

    /// Checks that the user is told what went wrong and what to do
    /// (REQ-UI-005).
    #[test]
    fn fault_text_is_helpful() {
        let mut emulator = Emulator::new(MachineConfig::default(), faulty_rom());
        frames_shown(&mut emulator);
        assert_eq!(
            emulator.state().explanation(),
            "unsupported opcode $D2 at $D2D2. Press Reset to start again."
        );
    }

    /// Checks that a restart clears memory, keeps the disk and starts running
    /// (REQ-UI-009).
    #[test]
    fn restart_keeps_disks() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        emulator.machine.bus.memory.write(Bank::Main, 0x0300, 1);
        let disk = DiskImage::new(DiskFormat::DosOrder, vec![0; 143_360]).unwrap();
        emulator.machine.bus.disk.drive_mut(0).insert(disk);
        emulator.toggle_pause();

        emulator.restart();

        assert_eq!(emulator.state(), RunState::Running);
        assert_eq!(emulator.machine.bus.memory.read(Bank::Main, 0x0300), 0);
        assert!(emulator.machine.bus.disk.drive_mut(0).disk().is_some());
    }

    /// Checks that a disk goes to the chosen drive and that a ROM starts the
    /// machine again (REQ-UI-004, REQ-UI-010).
    #[test]
    fn media_goes_to_its_place() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        let disk = DiskImage::new(DiskFormat::DosOrder, vec![0; 143_360]).unwrap();
        let message = emulator.load(Media::Disk(disk), 1);
        assert_eq!(message, "Disk inserted in drive 2.");
        assert!(emulator.machine.bus.disk.drive_mut(1).disk().is_some());

        emulator.load(Media::DiskRom(vec![7; 256]), 0);
        assert_eq!(emulator.machine.bus.disk.read_boot_rom(0), 7);
        assert_eq!(emulator.model_name(), "Apple II Plus with built-in BASIC");
        emulator.load(Media::SystemRom(faulty_rom()), 0);
        assert_eq!(emulator.machine.cpu.pc, 0xD2D2);
        assert_eq!(emulator.model_name(), "Apple II Plus");
    }

    /// Checks that ejecting empties only the chosen drive (REQ-UI-004).
    #[test]
    fn eject_empties_one_drive() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        for drive in 0..2 {
            let disk = DiskImage::new(DiskFormat::DosOrder, vec![0; 143_360]).unwrap();
            emulator.load(Media::Disk(disk), drive);
        }
        emulator.eject(0);
        assert!(emulator.machine.bus.disk.drive_mut(0).disk().is_none());
        assert!(emulator.machine.bus.disk.drive_mut(1).disk().is_some());
    }

    /// Checks that the monitors take turns, are shown at once and outlast a
    /// restart (REQ-UI-011).
    #[test]
    fn monitors_take_turns() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        let mut video = FrameCounter::default();
        emulator.set_monitor(Monitor::White, &mut video);
        assert_eq!(emulator.machine().monitor, Monitor::White);
        assert_eq!(video.0, 1);
        emulator.restart();
        emulator.set_monitor(Monitor::Green, &mut video);
        assert_eq!(emulator.machine().monitor, Monitor::Green);
        emulator.set_monitor(Monitor::Amber, &mut video);
        assert_eq!(emulator.machine().monitor, Monitor::Amber);
        emulator.set_monitor(Monitor::Colour, &mut video);
        assert_eq!(emulator.machine().monitor, Monitor::Colour);
    }

    /// Checks that a program can be loaded, stepped through and undone, and
    /// that ROM is refused (REQ-DEBUG-004, REQ-UI-018).
    #[test]
    fn experiments_can_be_undone() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        let mut video = FrameCounter::default();
        let load = |source| assemble(CpuVariant::Nmos6502, source).unwrap();
        emulator
            .load_program(&load(" lda #7\n sta $10\n rts"))
            .unwrap();
        emulator.call(0x0300, false);
        emulator.step_into(&mut video);
        assert_eq!(emulator.machine().cpu.a, 7);
        assert_eq!(emulator.machine().cpu.pc, 0x0302);

        emulator.load_program(&load(" nop")).unwrap();
        assert!(emulator.undo_experiment(&mut video));
        assert_eq!(emulator.machine().bus.peek(0x0300), 0);
        assert!(!emulator.undo_experiment(&mut video));

        let rom = load(" .org $E000\n nop");
        assert_eq!(emulator.load_program(&rom), Err(0xE000));
        assert!(!emulator.has_experiment());
    }

    /// Checks that a breakpoint pauses the machine and survives a restart
    /// (REQ-DEBUG-004, REQ-UI-016).
    #[test]
    fn breakpoints_pause() {
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        let address = emulator.machine().cpu.pc + 1;
        emulator.toggle_breakpoint(address);
        for _ in 0..2 {
            assert_eq!(frames_shown(&mut emulator), 1);
            assert_eq!(emulator.state(), RunState::Paused);
            assert_eq!(
                emulator.stop_reason(),
                Some(StopReason::Breakpoint(address))
            );
            emulator.restart();
        }
    }
}
