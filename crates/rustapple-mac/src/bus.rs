//! The memory map of the Macintosh Plus and what is connected to it
//! (REQ-MAC-004).

use crate::clock::Clock;
use crate::cpu::Bus;
use crate::iwm::Iwm;
use crate::keyboard::{Event, Keyboard};
use crate::mouse::Mouse;
use crate::rom::{ROM_SIZE, Rom};
use crate::scsi::Scsi;
use crate::serial::Serial;
use crate::via::{Effect, PORT_A, PORT_B, Via, interrupt};
use crate::video::MAIN_SCREEN;

/// The interface adapter runs ten times slower than the processor.
const CYCLES_PER_TICK: u32 = 10;

/// Lines of port A.
mod line_a {
    pub const VOLUME: u8 = 0x07;
    pub const MAIN_SOUND: u8 = 0x08;
    pub const OVERLAY: u8 = 0x10;
    pub const UPPER_HEAD: u8 = 0x20;
    pub const MAIN_SCREEN: u8 = 0x40;
}

/// The line of port B that turns the sound off.
const SOUND_OFF: u8 = 0x80;

/// Where the system software keeps what it knows about the pointer.
pub(crate) mod low_memory {
    /// The address of the picture, which is set together with the pointer.
    pub const SCREEN: usize = 0x824;
    /// The position before and after the speed of the mouse is applied.
    pub const POSITIONS: [usize; 2] = [0x828, 0x82C];
    /// Set while the pointer is being drawn.
    pub const IS_BUSY: usize = 0x8CD;
    /// Asks for the pointer to be drawn at its new place.
    pub const HAS_MOVED: usize = 0x8CE;
    /// Whether the pointer follows the mouse.
    pub const FOLLOWS_MOUSE: usize = 0x8CF;
}

/// The sizes of memory that a Macintosh Plus can have, in megabytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemorySize {
    /// 1 MB, as it was sold.
    One,
    /// 2 MB.
    Two,
    /// 4 MB, the most it can hold.
    #[default]
    Four,
}

impl MemorySize {
    /// Returns the size in bytes (REQ-MAC-004).
    pub fn bytes(self) -> usize {
        match self {
            Self::One => 0x10_0000,
            Self::Two => 0x20_0000,
            Self::Four => 0x40_0000,
        }
    }
}

/// A part of the address space (REQ-MAC-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Ram,
    Rom,
    SerialRead,
    SerialWrite,
    Floppy,
    Scsi,
    Via,
    /// The part of the ROM's area that it does not fill.
    BehindRom,
    /// Nothing.
    Empty,
}

/// Memory and devices (REQ-MAC-004).
#[derive(Debug, Clone)]
pub struct SystemBus {
    ram: Vec<u8>,
    rom: Rom,
    /// The interface adapter.
    pub via: Via,
    /// The clock and the settings.
    pub clock: Clock,
    /// The keyboard.
    pub keyboard: Keyboard,
    /// The mouse.
    pub mouse: Mouse,
    /// The serial controller.
    pub serial: Serial,
    /// The floppy disk controller.
    pub iwm: Iwm,
    /// The SCSI port.
    pub scsi: Scsi,
    /// Processor cycles that have not reached the interface adapter yet.
    cycles: u32,
}

impl SystemBus {
    /// Connects the parts of a machine (REQ-MAC-004).
    pub fn new(rom: Rom, memory: MemorySize, seconds: u32) -> Self {
        let mut bus = Self {
            ram: vec![0; memory.bytes()],
            rom,
            via: Via::new(),
            clock: Clock::new(seconds),
            keyboard: Keyboard::default(),
            mouse: Mouse::default(),
            serial: Serial::default(),
            iwm: Iwm::default(),
            scsi: Scsi::default(),
            cycles: 0,
        };
        bus.follow_ports();
        bus
    }

    /// Resets the devices. Memory, the clock and the settings stay
    /// (REQ-MAC-002, REQ-MAC-004).
    pub fn reset(&mut self) {
        self.via = Via::new();
        self.serial = Serial::default();
        self.keyboard = Keyboard::default();
        self.iwm.reset();
        self.scsi.reset();
        self.follow_ports();
    }

    /// Returns the RAM, in which the picture and the sound are too
    /// (REQ-MAC-007, REQ-MAC-011).
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// Says whether the main picture is shown and not the second one
    /// (REQ-MAC-007).
    pub fn shows_main_screen(&self) -> bool {
        self.via.lines(PORT_A) & line_a::MAIN_SCREEN != 0
    }

    /// Says whether the main sound buffer is used (REQ-MAC-011).
    pub fn plays_main_sound(&self) -> bool {
        self.via.lines(PORT_A) & line_a::MAIN_SOUND != 0
    }

    /// Returns the volume from 0 to 7 (REQ-MAC-011).
    pub fn volume(&self) -> u8 {
        if self.via.lines(PORT_B) & SOUND_OFF != 0 {
            0
        } else {
            self.via.lines(PORT_A) & line_a::VOLUME
        }
    }

    /// Lets time pass for the devices (REQ-MAC-005, REQ-MAC-008,
    /// REQ-MAC-012).
    pub fn advance(&mut self, cycles: u32) {
        self.iwm.advance(cycles);
        self.cycles += cycles;
        let ticks = self.cycles / CYCLES_PER_TICK;
        if ticks == 0 {
            return;
        }
        self.cycles %= CYCLES_PER_TICK;
        self.via.advance(ticks);
        match self.keyboard.advance(ticks, self.via.is_shifting_in()) {
            Some(Event::Taken) => self.via.raise(interrupt::SHIFT),
            Some(Event::Sent(byte)) => self.via.shift_in(byte),
            None => {}
        }
    }

    /// Reports a step of the mouse, if it has moved (REQ-MAC-009).
    pub fn step_mouse(&mut self) {
        let steps = self.mouse.step();
        self.serial.set_carriers(steps);
        self.follow_ports();
    }

    /// Moves the pointer to a place on the screen and says whether that was
    /// possible (REQ-MAC-009).
    ///
    /// The pointer of the host can enter and leave the picture anywhere, but the
    /// real mouse can only report steps, and the system changes their length with
    /// the speed. So this tells the system the position directly. It fails until
    /// the system has prepared its pointer. Writing earlier could disturb the
    /// memory test.
    pub fn point_at(&mut self, x: u16, y: u16) -> bool {
        use low_memory::{FOLLOWS_MOUSE, HAS_MOVED, IS_BUSY, POSITIONS, SCREEN};
        let screen = (self.ram.len() - MAIN_SCREEN) as u32;
        let has_overlay = self.via.lines(PORT_A) & line_a::OVERLAY != 0;
        if has_overlay || self.ram[SCREEN..SCREEN + 4] != screen.to_be_bytes() {
            return false;
        }
        if self.ram[IS_BUSY] != 0 {
            return false;
        }
        for position in POSITIONS {
            self.ram[position..position + 2].copy_from_slice(&y.to_be_bytes());
            self.ram[position + 2..position + 4].copy_from_slice(&x.to_be_bytes());
        }
        self.ram[HAS_MOVED] = self.ram[FOLLOWS_MOUSE];
        true
    }

    /// Lets a second pass on the clock (REQ-MAC-006).
    pub fn count_second(&mut self) {
        self.clock.seconds = self.clock.seconds.wrapping_add(1);
        self.via.raise(interrupt::SECOND);
    }

    /// Exchanges the levels between the ports and the devices on them
    /// (REQ-MAC-005, REQ-MAC-006, REQ-MAC-009).
    fn follow_ports(&mut self) {
        self.clock.follow(self.via.lines(PORT_B));
        self.iwm.is_upper_head = self.via.lines(PORT_A) & line_a::UPPER_HEAD != 0;
        // The other lines are pulled up as long as nothing drives them.
        self.via.inputs[PORT_B] = 0xC6 | self.mouse.lines() | self.clock.data_line();
    }

    /// Finds out what is at an address (REQ-MAC-004).
    ///
    /// After a reset, the ROM also appears at address 0, where the processor
    /// looks for its first instruction. The RAM is at `$600000` meanwhile.
    fn region(&self, address: u32) -> Region {
        let has_overlay = self.via.lines(PORT_A) & line_a::OVERLAY != 0;
        match address >> 20 {
            0x0..=0x3 if has_overlay => Region::Rom,
            0x0..=0x3 => Region::Ram,
            0x4 if address & 0xF_FFFF < ROM_SIZE as u32 => Region::Rom,
            0x4 => Region::BehindRom,
            0x5 if address & 0x8_0000 != 0 => Region::Scsi,
            0x6 | 0x7 if has_overlay => Region::Ram,
            0x8 | 0x9 => Region::SerialRead,
            0xA | 0xB => Region::SerialWrite,
            0xD => Region::Floppy,
            0xE if address & 0x8_0000 != 0 => Region::Via,
            _ => Region::Empty,
        }
    }

    /// Returns the place in the RAM for an address (REQ-MAC-004).
    ///
    /// Smaller memories repeat, which is how the system finds their size.
    fn ram_index(&self, address: u32) -> usize {
        let offset = if address < 0x40_0000 {
            address
        } else {
            address & 0x1F_FFFF
        };
        offset as usize % self.ram.len()
    }

    /// Returns the register of the SCSI port and whether an access leaves the
    /// handshake to the hardware (REQ-MAC-013).
    fn scsi_register(address: u32) -> (u8, bool) {
        ((address >> 4 & 7) as u8, address & 0x200 != 0)
    }

    /// Returns the channel and whether data is meant for an address of the
    /// serial controller (REQ-MAC-010).
    fn serial_port(address: u32) -> (usize, bool) {
        let channel = if address & 0x02 != 0 { 0 } else { 1 };
        (channel, address & 0x04 != 0)
    }
}

impl Bus for SystemBus {
    /// Reads a byte from memory or a device (REQ-MAC-004).
    fn read_byte(&mut self, address: u32) -> u8 {
        match self.region(address) {
            Region::Ram => self.ram[self.ram_index(address)],
            Region::Rom => self.rom.read(address),
            Region::Via => {
                let register = (address >> 9 & 0x0F) as u8;
                self.via.read(register)
            }
            Region::Floppy => self.iwm.read((address >> 9 & 0x0F) as u8),
            Region::Scsi => {
                let (register, is_dma) = Self::scsi_register(address);
                self.scsi.read(register, is_dma)
            }
            Region::SerialRead => match Self::serial_port(address) {
                (_, true) => 0,
                (channel, false) => self.serial.read_control(channel),
            },
            // The system reads two places here. If both are the same, it takes the
            // machine for one without a SCSI port.
            Region::BehindRom => (address >> 17) as u8,
            Region::SerialWrite | Region::Empty => 0xFF,
        }
    }

    /// Reads a word (REQ-MAC-004).
    ///
    /// Devices have eight data lines, so they see one access.
    fn read_word(&mut self, address: u32) -> u16 {
        match self.region(address) {
            Region::Ram | Region::Rom => {
                u16::from_be_bytes([self.read_byte(address), self.read_byte(address | 1)])
            }
            _ => u16::from(self.read_byte(address)) * 0x0101,
        }
    }

    /// Writes a byte to memory or a device (REQ-MAC-004).
    fn write_byte(&mut self, address: u32, value: u8) {
        match self.region(address) {
            Region::Ram => {
                let index = self.ram_index(address);
                self.ram[index] = value;
            }
            Region::Via => match self.via.write((address >> 9 & 0x0F) as u8, value) {
                Effect::Ports => self.follow_ports(),
                Effect::ShiftWritten(command) => self.keyboard.command(command),
                Effect::None => {}
            },
            Region::Floppy => self.iwm.write((address >> 9 & 0x0F) as u8, value),
            Region::Scsi => {
                let (register, is_dma) = Self::scsi_register(address);
                self.scsi.write(register, is_dma, value);
            }
            Region::SerialWrite => {
                if let (channel, false) = Self::serial_port(address) {
                    self.serial.write_control(channel, value);
                }
            }
            Region::Rom | Region::BehindRom | Region::SerialRead | Region::Empty => {}
        }
    }

    /// Writes a word (REQ-MAC-004).
    fn write_word(&mut self, address: u32, value: u16) {
        let [high, low] = value.to_be_bytes();
        if self.region(address) == Region::Ram {
            self.write_byte(address, high);
            self.write_byte(address | 1, low);
        } else {
            self.write_byte(address, high);
        }
    }

    /// Returns 2 for the serial controller and 1 for the interface adapter
    /// (REQ-MAC-005, REQ-MAC-009).
    fn interrupt_level(&self) -> u8 {
        if self.serial.is_interrupting() {
            2
        } else {
            u8::from(self.via.is_interrupting())
        }
    }

    /// Resets the devices for the RESET instruction (REQ-MAC-002).
    fn reset_devices(&mut self) {
        self.reset();
    }
}
