//! The machine together with its run state, independent of the window.

use std::fmt;

use rustapple_core::builtin::builtin_rom;
use rustapple_core::cpu::CpuError;
use rustapple_core::host::{AudioOutput, InputSource, VideoOutput};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::{Model, SystemRom};
use rustapple_core::slots::CardKind;
use rustapple_core::video::Monitor;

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
        }
    }

    /// Creates a machine that runs the built-in ROM (REQ-CORE-017,
    /// REQ-MAINT-004).
    pub fn with_builtin_rom(config: MachineConfig) -> Self {
        Self {
            is_builtin: true,
            ..Self::new(config, builtin_rom(Model::AppleIIPlus))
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
        self.state = match self.state {
            RunState::Running => RunState::Paused,
            RunState::Paused => RunState::Running,
            faulted @ RunState::Faulted(_) => faulted,
        };
    }

    /// Runs one frame if the machine is running (REQ-CORE-008, REQ-UI-003).
    ///
    /// A processor fault changes the state to [`RunState::Faulted`]
    /// (REQ-CORE-012, REQ-UI-005).
    pub fn run_frame(
        &mut self,
        input: &mut impl InputSource,
        video: &mut impl VideoOutput,
        audio: &mut impl AudioOutput,
    ) {
        if self.state != RunState::Running {
            return;
        }
        if let Err(fault) = self.machine.run_frame(input, video, audio) {
            self.state = RunState::Faulted(fault);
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
        self.machine = machine;
        self.state = RunState::Running;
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

    /// Switches to the next type of monitor and returns it (REQ-UI-011).
    pub fn next_monitor(&mut self, video: &mut impl VideoOutput) -> Monitor {
        self.machine.monitor = match self.machine.monitor {
            Monitor::Colour => Monitor::White,
            Monitor::White => Monitor::Green,
            Monitor::Green => Monitor::Amber,
            Monitor::Amber => Monitor::Colour,
        };
        self.machine.refresh(video);
        self.machine.monitor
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
    use rustapple_core::banking::Bank;
    use rustapple_core::disk::{DiskFormat, DiskImage};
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
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default());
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
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default());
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
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default());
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
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default());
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
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default());
        let mut video = FrameCounter::default();
        assert_eq!(emulator.next_monitor(&mut video), Monitor::White);
        assert_eq!(video.0, 1);
        emulator.restart();
        assert_eq!(emulator.next_monitor(&mut video), Monitor::Green);
        assert_eq!(emulator.next_monitor(&mut video), Monitor::Amber);
        assert_eq!(emulator.next_monitor(&mut video), Monitor::Colour);
    }
}
