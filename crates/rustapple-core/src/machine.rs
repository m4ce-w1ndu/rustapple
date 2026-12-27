//! The complete emulated computer.

use crate::bus::SystemBus;
use crate::cpu::{Cpu, CpuError, CpuVariant};
use crate::host::{AudioOutput, InputSource, VideoOutput};
use crate::memory::MemorySize;
use crate::rom::{Model, SystemRom};
use crate::slots::SlotLayout;
use crate::timing::{CYCLES_PER_FRAME, CYCLES_PER_LINE};
use crate::video::{FRAME_HEIGHT, FrameBuffer, Monitor, Screen, flash_phase};

/// Settings chosen when a machine is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineConfig {
    /// Audio samples per second (REQ-CORE-011).
    pub sample_rate: u32,
    /// The size of the memory, or nothing for the usual one of the ROM's model
    /// (REQ-CORE-015).
    pub memory: Option<MemorySize>,
    /// The cards in the slots (REQ-CORE-016).
    pub slots: SlotLayout,
}

impl Default for MachineConfig {
    /// Describes a machine with 44.1 kHz sound and the usual memory
    /// (REQ-CORE-011, REQ-CORE-015).
    fn default() -> Self {
        Self {
            sample_rate: 44_100,
            memory: None,
            slots: SlotLayout::default(),
        }
    }
}

/// An Apple II with its processor, memory and devices.
///
/// The parts are public so that tests and debugging tools can inspect them.
#[derive(Debug, Clone)]
pub struct Machine {
    model: Model,
    /// The processor.
    pub cpu: Cpu,
    /// Memory and the devices reached by address.
    pub bus: SystemBus,
    /// The monitor that pictures are drawn for (REQ-VIDEO-005).
    pub monitor: Monitor,
    /// Cycles executed since the machine was created.
    cycles: u64,
    /// The cycle count at which the current frame ends.
    frame_end: u64,
    frame: FrameBuffer,
    /// The first line of the current frame that has not been drawn.
    next_line: usize,
    /// Frames completed since the machine was created.
    frame_number: u64,
}

impl Machine {
    /// Creates a machine with the given system ROM and resets it
    /// (REQ-CORE-003, REQ-CORE-005).
    ///
    /// The ROM decides which model the machine is, and with it the processor
    /// (REQ-CORE-001).
    pub fn new(config: MachineConfig, rom: SystemRom) -> Self {
        let model = rom.model();
        let variant = match model {
            Model::AppleIIeEnhanced => CpuVariant::Cmos65C02,
            _ => CpuVariant::Nmos6502,
        };
        let bus = SystemBus::new(
            rom,
            config.memory.unwrap_or(MemorySize::usual(model)),
            config.slots,
            config.sample_rate,
        );
        let mut machine = Self {
            model,
            cpu: Cpu::new(variant),
            bus,
            monitor: Monitor::default(),
            cycles: 0,
            frame_end: 0,
            frame: FrameBuffer::new(),
            next_line: 0,
            frame_number: 0,
        };
        machine.reset();
        machine
    }

    /// Resets the processor and keeps memory and disks (REQ-CORE-003).
    pub fn reset(&mut self) {
        self.bus.reset();
        let cycles = self.cpu.reset(&mut self.bus);
        self.advance(cycles);
        // Start a new frame here, so that a frame cut short by a fault is not
        // made up for later.
        self.frame_end = self.cycles;
        self.bus.start_frame();
    }

    /// Returns the model that is being emulated (REQ-CORE-005).
    pub fn model(&self) -> Model {
        self.model
    }

    /// Returns the cycles executed since the machine was created
    /// (REQ-CORE-002).
    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Moves time forward for every device (REQ-CORE-002).
    fn advance(&mut self, cycles: u32) {
        self.cycles += u64::from(cycles);
        self.bus.advance(cycles);
    }

    /// Executes instructions until one frame's worth of cycles has passed, and
    /// draws the picture along the way (REQ-CORE-008, REQ-VIDEO-004).
    ///
    /// The end of the frame is a fixed point in time. If the last instruction
    /// passes it, the next frame starts late and is shorter, so no cycles are
    /// gained or lost.
    fn run_frame_cycles(&mut self) -> Result<(), CpuError> {
        self.frame_end += u64::from(CYCLES_PER_FRAME);
        self.next_line = 0;
        while self.cycles < self.frame_end {
            let cycles = self.cpu.step(&mut self.bus)?;
            self.advance(cycles);
            self.draw_finished_lines();
        }
        Ok(())
    }

    /// Draws one line into the frame (REQ-VIDEO-003).
    fn draw_line(&mut self, y: usize) {
        let screen = Screen {
            memory: &self.bus.memory,
            switches: self.bus.visible_display(),
            flash: flash_phase(self.frame_number),
            monitor: self.monitor,
        };
        screen.draw_line(&mut self.frame, y);
    }

    /// Draws the lines that the video circuit has completed since the last
    /// call (REQ-VIDEO-004).
    ///
    /// A line is drawn with the switches as they are at its end, so a program
    /// can change the display between one line and the next.
    fn draw_finished_lines(&mut self) {
        let frame_start = self.frame_end - u64::from(CYCLES_PER_FRAME);
        let finished = (self.cycles - frame_start) / u64::from(CYCLES_PER_LINE);
        while self.next_line < FRAME_HEIGHT && (self.next_line as u64) < finished {
            self.draw_line(self.next_line);
            self.next_line += 1;
        }
    }

    /// Runs one video frame and exchanges input, picture and sound with the
    /// host (REQ-CORE-008, REQ-PLAT-004).
    ///
    /// # Errors
    ///
    /// Returns the fault if the processor cannot continue (REQ-CORE-012). No
    /// picture or sound is delivered for that frame.
    pub fn run_frame(
        &mut self,
        input: &mut impl InputSource,
        video: &mut impl VideoOutput,
        audio: &mut impl AudioOutput,
    ) -> Result<(), CpuError> {
        let state = input.poll();
        if let Some(key) = state.key {
            self.bus.keyboard.press(key);
        }
        self.bus.buttons = state.buttons;
        self.bus.paddles.positions = state.paddles;

        self.run_frame_cycles()?;

        self.frame_number += 1;
        video.present(&self.frame);

        audio.queue_samples(self.bus.speaker.samples());
        self.bus.speaker.clear_samples();
        Ok(())
    }

    /// Draws the whole picture again from the current state and passes it on
    /// (REQ-UI-011, REQ-VIDEO-005).
    ///
    /// This lets a frontend show a change of monitor while the machine is
    /// paused. No time passes for the machine.
    pub fn refresh(&mut self, video: &mut impl VideoOutput) {
        for y in 0..FRAME_HEIGHT {
            self.draw_line(y);
        }
        video.present(&self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::banking::Bank;
    use crate::host::InputState;
    use crate::rom::MAIN_ROM_SIZE;
    use crate::video::FRAME_WIDTH;

    /// Returns a machine whose ROM starts `program` at `$D000` on reset
    /// (REQ-MAINT-002, REQ-MAINT-004).
    fn machine_with(program: &[u8]) -> Machine {
        let mut rom = vec![0; MAIN_ROM_SIZE];
        rom[..program.len()].copy_from_slice(program);
        rom[0x2FFC..0x2FFE].copy_from_slice(&0xD000_u16.to_le_bytes());
        Machine::new(
            MachineConfig::default(),
            SystemRom::from_image(&rom).unwrap(),
        )
    }

    /// Checks that a reset restarts the ROM and preserves RAM
    /// (REQ-CORE-003).
    #[test]
    fn reset_keeps_ram() {
        let mut machine = machine_with(&[]);
        machine.bus.memory.write(Bank::Main, 0x0300, 0x99);
        machine.cpu.pc = 0x1234;
        machine.reset();
        assert_eq!(machine.cpu.pc, 0xD000);
        assert_eq!(machine.bus.memory.read(Bank::Main, 0x0300), 0x99);
        assert_eq!(machine.cycles(), 14);
    }

    /// Checks that instructions crossing a frame's end do not change the
    /// average speed (REQ-CORE-008).
    #[test]
    fn frames_do_not_drift() {
        // A jump to itself takes three cycles, which does not divide 17,030.
        let mut machine = machine_with(&[0x4C, 0x00, 0xD0]);
        let start = machine.cycles();
        for _ in 0..100 {
            machine.run_frame_cycles().unwrap();
        }
        let elapsed = machine.cycles() - start;
        assert!((1_703_000..1_703_003).contains(&elapsed));
    }

    /// A host without a screen or sound device that records what it receives.
    #[derive(Default)]
    struct HeadlessHost {
        key: Option<u8>,
        frames: usize,
        samples: usize,
    }

    impl InputSource for HeadlessHost {
        /// Returns the prepared key once (REQ-PLAT-004).
        fn poll(&mut self) -> InputState {
            InputState {
                key: self.key.take(),
                ..InputState::default()
            }
        }
    }

    impl VideoOutput for HeadlessHost {
        /// Counts the frame (REQ-PLAT-004).
        fn present(&mut self, _frame: &FrameBuffer) {
            self.frames += 1;
        }
    }

    impl AudioOutput for HeadlessHost {
        /// Counts the samples (REQ-PLAT-004).
        fn queue_samples(&mut self, samples: &[f32]) {
            self.samples += samples.len();
        }
    }

    /// Runs a program that copies the keyboard to the screen, and checks that
    /// input, picture and sound all pass through (REQ-CORE-008,
    /// REQ-CORE-009, REQ-PLAT-004).
    #[test]
    fn headless_frame_connects_the_host() {
        // LDA $C000, STA $0400, JMP $D000
        let mut machine = machine_with(&[0xAD, 0x00, 0xC0, 0x8D, 0x00, 0x04, 0x4C, 0x00, 0xD0]);
        let mut input = HeadlessHost {
            key: Some(b'A'),
            ..HeadlessHost::default()
        };
        let mut video = HeadlessHost::default();
        let mut audio = HeadlessHost::default();

        machine
            .run_frame(&mut input, &mut video, &mut audio)
            .unwrap();

        assert_eq!(machine.bus.memory.read(Bank::Main, 0x0400), 0xC1);
        assert_eq!(video.frames, 1);
        // One frame at 44.1 kHz is a little under 736 samples.
        assert!((735..=737).contains(&audio.samples));
    }

    /// Checks that a fault ends the frame without a picture and that the
    /// machine stays on the faulting instruction (REQ-CORE-012).
    #[test]
    fn fault_stops_the_frame() {
        let mut machine = machine_with(&[0x02]);
        let mut video = HeadlessHost::default();
        let result = machine.run_frame(
            &mut HeadlessHost::default(),
            &mut video,
            &mut HeadlessHost::default(),
        );
        assert!(result.is_err());
        assert_eq!(video.frames, 0);
        assert_eq!(machine.cpu.pc, 0xD000);
    }

    /// Checks that a change of display mode affects only the lines below it
    /// (REQ-VIDEO-004).
    #[test]
    fn mode_changes_apply_from_the_current_line() {
        // Wait in a loop of 1,279 cycles five times, about 98 lines, and then
        // switch to graphics: LDY #5, LDX #0, INX, BNE, DEY, BNE, LDA $C050,
        // JMP to itself.
        let mut machine = machine_with(&[
            0xA0, 0x05, 0xA2, 0x00, 0xE8, 0xD0, 0xFD, 0x88, 0xD0, 0xF8, 0xAD, 0x50, 0xC0, 0x4C,
            0x0D, 0xD0,
        ]);
        machine.bus.display.text = true;
        machine.run_frame_cycles().unwrap();
        // Zeros are inverse @ signs as text, and black blocks in lo-res.
        let is_black = |y: usize| {
            let start = y * FRAME_WIDTH * 4;
            machine.frame.as_bytes()[start..start + 3] == [0, 0, 0]
        };
        assert!(!is_black(80));
        assert!(is_black(120));
    }

    /// Checks that a refresh shows a new monitor without running the machine
    /// (REQ-UI-011).
    #[test]
    fn refresh_redraws_without_running() {
        let mut machine = machine_with(&[]);
        machine.monitor = Monitor::Amber;
        let cycles = machine.cycles();
        let mut video = HeadlessHost::default();
        machine.refresh(&mut video);
        assert_eq!((video.frames, machine.cycles()), (1, cycles));
        // The first cell is an inverse @ sign, whose corner is lit.
        assert_eq!(machine.frame.as_bytes()[..3], [0xFF, 0xB0, 0x20]);
    }
}
