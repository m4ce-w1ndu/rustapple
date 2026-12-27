//! The complete Macintosh Plus.

use crate::bus::{MemorySize, SystemBus};
use crate::cpu::Cpu;
use crate::rom::Rom;
use crate::sound::Sound;
use crate::via::interrupt;
use crate::video::{CYCLES_PER_LINE, CYCLES_PER_SECOND, Frame, HEIGHT, LINES_PER_FRAME};

/// Settings chosen when a machine is created (REQ-MAC-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineConfig {
    /// The size of the memory.
    pub memory: MemorySize,
    /// Audio samples per second.
    pub sample_rate: u32,
    /// The time, in seconds since the start of 1904.
    pub seconds: u32,
}

impl Default for MachineConfig {
    /// Describes a machine with 4 MB and 44.1 kHz sound (REQ-MAC-004).
    fn default() -> Self {
        Self {
            memory: MemorySize::default(),
            sample_rate: 44_100,
            seconds: 0,
        }
    }
}

/// How many lines pass between two steps of the mouse. The system needs some
/// time for the interrupt that each step raises.
const LINES_PER_MOUSE_STEP: u32 = 8;

/// A Macintosh Plus (REQ-MAC-004).
///
/// The picture uses a part of the processor's time on the memory bus. This is
/// not modelled yet, so programs run somewhat faster than on a real machine.
#[derive(Debug, Clone)]
pub struct Machine {
    /// The processor.
    pub cpu: Cpu,
    /// Memory and devices.
    pub bus: SystemBus,
    /// The sound.
    pub sound: Sound,
    frame: Frame,
    /// The line that the beam is in.
    line: u32,
    /// Cycles since the start of the line.
    line_cycles: u32,
    /// Cycles since the last full second.
    second_cycles: u32,
}

impl Machine {
    /// Creates a machine and turns it on (REQ-MAC-002, REQ-MAC-004).
    pub fn new(config: MachineConfig, rom: Rom) -> Self {
        let mut machine = Self {
            cpu: Cpu::default(),
            bus: SystemBus::new(rom, config.memory, config.seconds),
            sound: Sound::new(config.sample_rate),
            frame: Frame::default(),
            line: 0,
            line_cycles: 0,
            second_cycles: 0,
        };
        machine.reset();
        machine
    }

    /// Presses the reset button (REQ-MAC-002).
    pub fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
    }

    /// Returns the last finished picture (REQ-MAC-007).
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Executes one instruction and lets time pass for everything else
    /// (REQ-MAC-001). Returns whether a picture was finished.
    pub fn step(&mut self) -> bool {
        let cycles = self.cpu.step(&mut self.bus);
        self.bus.advance(cycles);
        self.second_cycles += cycles;
        if self.second_cycles >= CYCLES_PER_SECOND {
            self.second_cycles -= CYCLES_PER_SECOND;
            self.bus.count_second();
        }
        self.line_cycles += cycles;
        let mut is_finished = false;
        while self.line_cycles >= CYCLES_PER_LINE {
            self.line_cycles -= CYCLES_PER_LINE;
            is_finished |= self.finish_line();
        }
        is_finished
    }

    /// Runs until the next picture is finished (REQ-MAC-007).
    pub fn run_frame(&mut self) {
        while !self.step() {}
    }

    /// Does what happens once in every line, and says whether it was the last
    /// visible one (REQ-MAC-005, REQ-MAC-007, REQ-MAC-009, REQ-MAC-011).
    fn finish_line(&mut self) -> bool {
        if (self.line as usize) < HEIGHT {
            let is_main = self.bus.shows_main_screen();
            self.frame
                .draw_line(self.bus.ram(), is_main, self.line as usize);
        }
        let is_main = self.bus.plays_main_sound();
        self.sound
            .play_line(self.bus.ram(), is_main, self.line, self.bus.volume());
        if self.line.is_multiple_of(LINES_PER_MOUSE_STEP) {
            self.bus.step_mouse();
        }
        self.line = (self.line + 1) % LINES_PER_FRAME;
        let is_finished = self.line == HEIGHT as u32;
        if is_finished {
            self.bus.via.raise(interrupt::VERTICAL_BLANK);
        }
        is_finished
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::Bus;
    use crate::rom::test_rom;

    /// A program that turns the overlay off, blackens the screen and counts the
    /// vertical blanks at `$1000` (REQ-MAINT-002).
    const PROGRAM: &[u16] = &[
        0x46FC, 0x2700, // MOVE   #$2700,SR
        0x4FF9, 0x0000, 0x4000, // LEA    $4000,A7
        0x4BF9, 0x00EF, 0xE1FE, // LEA    $EFE1FE,A5
        0x1B7C, 0x007F, 0x0600, // MOVE.B #$7F,$600(A5)  directions of port A
        0x1B7C, 0x0040, 0x0200, // MOVE.B #$40,$200(A5)  main screen, no overlay
        0x41F9, 0x003F, 0xA700, // LEA    $3FA700,A0
        0x303C, 0x155F, // MOVE.W #5471,D0
        0x20FC, 0xFFFF, 0xFFFF, // loop: MOVE.L #-1,(A0)+
        0x51C8, 0xFFF8, // DBRA   D0,loop
        0x21FC, 0x0040, 0x0070, 0x0064, // MOVE.L #handler,$64
        0x1B7C, 0x0082, 0x1C00, // MOVE.B #$82,$1C00(A5)  enable the interrupt
        0x46FC, 0x2000, // MOVE   #$2000,SR
        0x60FE, // BRA    *
        0x0000, // the handler starts at $400070
        0x5278, 0x1000, // ADDQ.W #1,$1000
        0x1B7C, 0x0002, 0x1A00, // MOVE.B #2,$1A00(A5)   clear the flag
        0x4E73, // RTE
    ];

    /// Checks the overlay, the screen and interrupts with a program
    /// (REQ-MAC-002, REQ-MAC-004, REQ-MAC-005, REQ-MAC-007).
    #[test]
    fn program_draws_and_counts_frames() {
        assert_eq!(0x2A + PROGRAM.len() * 2 - 12, 0x70);
        let mut machine = Machine::new(MachineConfig::default(), test_rom(PROGRAM));
        assert_eq!(machine.cpu.pc, 0x40_002A);
        for _ in 0..4 {
            machine.run_frame();
        }
        let frame = machine.frame();
        assert!(frame.is_black(0, 0) && frame.is_black(511, 341));
        let before = machine.bus.read_word(0x1000);
        for _ in 0..10 {
            machine.run_frame();
        }
        assert_eq!(machine.bus.read_word(0x1000), before + 10);
        // Fourteen pictures, of which the first one had no invisible lines.
        let lines = (14 * LINES_PER_FRAME - (LINES_PER_FRAME - HEIGHT as u32)) as usize;
        let samples = lines * 44_100 * CYCLES_PER_LINE as usize / CYCLES_PER_SECOND as usize;
        assert!(machine.sound.take_samples().len().abs_diff(samples) <= 1);
    }

    /// Checks that a small memory repeats and that the clock counts seconds
    /// (REQ-MAC-004, REQ-MAC-006).
    #[test]
    fn memory_repeats_and_time_passes() {
        let config = MachineConfig {
            memory: MemorySize::One,
            seconds: 100,
            ..MachineConfig::default()
        };
        let mut machine = Machine::new(config, test_rom(PROGRAM));
        for _ in 0..61 {
            machine.run_frame();
        }
        machine.bus.write_byte(0x2_0000, 0xA5);
        assert_eq!(machine.bus.read_byte(0x12_0000), 0xA5);
        assert_eq!(machine.bus.clock.seconds, 101);
        // This difference tells the system that there is a SCSI port.
        assert_ne!(
            machine.bus.read_word(0x42_0000),
            machine.bus.read_word(0x44_0000)
        );
    }

    /// Checks that the pointer is only moved once the system has prepared it
    /// (REQ-MAC-009).
    #[test]
    fn pointer_waits_for_the_system() {
        let mut machine = Machine::new(MachineConfig::default(), test_rom(PROGRAM));
        assert!(!machine.bus.point_at(300, 20));
        for _ in 0..4 {
            machine.run_frame();
        }
        assert!(!machine.bus.point_at(300, 20));
        for (address, value) in [(0x824, 0x003F), (0x826, 0xA700), (0x8CE, 0x00FF)] {
            machine.bus.write_word(address, value);
        }
        assert!(machine.bus.point_at(300, 20));
        for address in [0x828, 0x82C] {
            assert_eq!(machine.bus.read_word(address), 20);
            assert_eq!(machine.bus.read_word(address + 2), 300);
        }
        assert_eq!(machine.bus.read_byte(0x8CE), 0xFF);
        // While the pointer is being drawn it has to stay where it is.
        machine.bus.write_byte(0x8CD, 1);
        assert!(!machine.bus.point_at(0, 0));
    }
}
