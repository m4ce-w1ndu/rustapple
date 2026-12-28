//! The Macintosh IIci: its memory map and the whole machine (REQ-MAC-018).

use crate::adb::{Adb, Event};
use crate::bus::low_memory;
use crate::clock::Clock;
use crate::cpu::{Bus, Cpu, Model};
use crate::iwm::Iwm;
use crate::palette::{Palette, Picture};
use crate::rom::Rom;
use crate::scsi::Scsi;
use crate::serial::Serial;
use crate::sound_chip::SoundChip;
use crate::via::{Effect, PORT_A, PORT_B, Via, interrupt};
use crate::video_controller::{VideoController, source};

/// Processor cycles in a second.
pub const CYCLES_PER_SECOND: u32 = 25_000_000;

/// Processor cycles in a picture, of which a second has 66.67.
pub const CYCLES_PER_PICTURE: u32 = 375_000;

/// The part of these in which the beam goes back, 45 of 525 lines.
const CYCLES_PER_BLANK: u32 = CYCLES_PER_PICTURE / 525 * 45;

/// Processor cycles between two beats of the clock that counts sixtieths of a
/// second.
const CYCLES_PER_BEAT: u32 = 415_628;

/// The clock rates of the interface adapter and of the floppy controller.
const ADAPTER_RATE: u32 = 783_360;
const FLOPPY_RATE: u32 = 7_833_600;

/// Processor cycles that an access to the interface adapter takes, because it
/// has to wait for the much slower clock of that chip. Programs use this to
/// measure time.
const ADAPTER_WAIT: u32 = 40;

/// The size of the picture.
pub const WIDTH: usize = 640;
/// Lines of the picture.
pub const HEIGHT: usize = 480;

/// The lines of port A that tell the ROM which computer this is.
const MODEL: u8 = 0x47;

/// Lines of port B for the keyboard bus.
const ADB_LINE: u8 = 0x08;
const ADB_STATE: u8 = 0x30;

/// The line of port A that chooses the upper head of the floppy drives.
const UPPER_HEAD: u8 = 0x20;

/// Bytes between the starts of the two banks of memory.
const BANK_WINDOW: u32 = 0x0400_0000;

/// Settings chosen when a machine is created (REQ-MAC-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IiciConfig {
    /// Megabytes of memory: 2, 8, 32 or 128, half in each bank.
    pub megabytes: usize,
    /// Audio samples per second.
    pub sample_rate: u32,
    /// The time, in seconds since the start of 1904.
    pub seconds: u32,
}

impl Default for IiciConfig {
    /// Describes a machine with 8 MB and 44.1 kHz sound (REQ-MAC-018).
    fn default() -> Self {
        Self {
            megabytes: 8,
            sample_rate: 44_100,
            seconds: 0,
        }
    }
}

/// A part of the address space (REQ-MAC-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    /// A place in the memory.
    Ram(usize),
    /// A place in the ROM.
    Rom(u32),
    Via,
    Serial,
    /// The SCSI port, with or without the handshake done by the hardware.
    Scsi(bool),
    Sound,
    Floppy,
    Palette,
    Video,
    /// Nothing, not even an answer.
    Empty,
}

/// Counts events with another rate than the processor (REQ-MAC-018).
#[derive(Debug, Clone, Copy, Default)]
struct Divider(u64);

impl Divider {
    /// Returns how many events happen in some cycles (REQ-MAC-018).
    fn count(&mut self, cycles: u32, rate: u32) -> u32 {
        self.0 += u64::from(cycles) * u64::from(rate);
        let count = self.0 / u64::from(CYCLES_PER_SECOND);
        self.0 %= u64::from(CYCLES_PER_SECOND);
        count as u32
    }
}

/// Memory and devices (REQ-MAC-018).
#[derive(Debug, Clone)]
pub struct IiciBus {
    ram: Vec<u8>,
    rom: Rom,
    /// Whether the ROM is at address 0, as after a reset.
    has_overlay: bool,
    /// The interface adapter.
    pub via: Via,
    /// The clock and the settings.
    pub clock: Clock,
    /// The keyboard and the mouse.
    pub adb: Adb,
    /// The serial controller.
    pub serial: Serial,
    /// The floppy disk controller.
    pub iwm: Iwm,
    /// The SCSI port.
    pub scsi: Scsi,
    /// The sound chip.
    pub sound: SoundChip,
    /// The controller for the picture and the interrupts.
    pub video: VideoController,
    /// The colours.
    pub palette: Palette,
    adapter_time: Divider,
    floppy_time: Divider,
    has_fault: bool,
    /// Cycles that the processor has waited for devices.
    waited: u32,
    /// Cycles that the devices have not been told about yet.
    pending: u32,
}

/// Cycles that the devices may lag behind the processor. They catch up at the
/// latest when the program uses one of them, so only an interrupt can be late by
/// this little.
const LARGEST_LAG: u32 = 64;

impl IiciBus {
    /// Connects the parts of a machine (REQ-MAC-018).
    fn new(rom: Rom, config: IiciConfig) -> Self {
        let mut bus = Self {
            // Finding an address depends on a power of two.
            ram: vec![0; config.megabytes.next_power_of_two() << 20],
            rom,
            has_overlay: true,
            via: Via::new(),
            clock: Clock::new(config.seconds),
            adb: Adb::default(),
            serial: Serial::default(),
            iwm: Iwm::default(),
            scsi: Scsi::default(),
            sound: SoundChip::new(config.sample_rate),
            video: VideoController::default(),
            palette: Palette::default(),
            adapter_time: Divider::default(),
            floppy_time: Divider::default(),
            has_fault: false,
            waited: 0,
            pending: 0,
        };
        bus.follow_ports();
        bus
    }

    /// Resets the devices. Memory, the clock and the settings stay
    /// (REQ-MAC-002, REQ-MAC-018).
    fn reset(&mut self) {
        self.via = Via::new();
        self.serial = Serial::default();
        self.adb = Adb::default();
        self.video = VideoController::default();
        self.iwm.reset();
        self.scsi.reset();
        self.follow_ports();
    }

    /// Returns the memory (REQ-MAINT-002).
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// Notes that time has passed, and tells the devices now and then
    /// (REQ-MAC-018).
    fn pass(&mut self, cycles: u32) {
        self.pending += cycles;
        if self.pending >= LARGEST_LAG {
            self.catch_up();
        }
    }

    /// Lets the devices catch up with the processor (REQ-MAC-018).
    fn catch_up(&mut self) {
        let cycles = std::mem::take(&mut self.pending);
        if cycles != 0 {
            self.advance(cycles);
        }
    }

    /// Reads several bytes at once if they are in memory or in the ROM
    /// (REQ-MAC-018).
    fn read_some<const N: usize>(&mut self, address: u32) -> Option<[u8; N]> {
        match self.region(address) {
            Region::Ram(index) => self.ram[index..].first_chunk().copied(),
            Region::Rom(place) => {
                self.has_overlay &= address >> 28 == 0;
                self.rom.read_some(place)
            }
            _ => None,
        }
    }

    /// Writes several bytes at once if they are in memory, and says whether that
    /// was possible (REQ-MAC-018).
    fn write_some<const N: usize>(&mut self, address: u32, bytes: [u8; N]) -> bool {
        if let Region::Ram(index) = self.region(address)
            && let Some(place) = self.ram[index..].first_chunk_mut()
        {
            *place = bytes;
            return true;
        }
        false
    }

    /// Lets time pass for the devices (REQ-MAC-018).
    fn advance(&mut self, cycles: u32) {
        self.iwm
            .advance(self.floppy_time.count(cycles, FLOPPY_RATE));
        if self.sound.advance(cycles, CYCLES_PER_SECOND) {
            self.video.raise(source::SOUND);
        }
        let ticks = self.adapter_time.count(cycles, ADAPTER_RATE);
        if ticks == 0 {
            return;
        }
        self.via.advance(ticks);
        let Some(event) = self.adb.advance(ticks, !self.via.is_shifting_in()) else {
            return;
        };
        self.follow_ports();
        match event {
            Event::Taken => self.via.raise(interrupt::SHIFT),
            Event::Sent(byte) => self.via.shift_in(byte),
        }
    }

    /// Exchanges the levels between the ports and the devices on them
    /// (REQ-MAC-018).
    fn follow_ports(&mut self) {
        let lines = self.via.lines(PORT_B);
        self.clock.follow(lines);
        self.adb.set_state((lines & ADB_STATE) >> 4);
        self.iwm.is_upper_head = self.via.lines(PORT_A) & UPPER_HEAD != 0;
        self.via.inputs[PORT_A] = MODEL;
        let call = if self.adb.is_line_high() { ADB_LINE } else { 0 };
        self.via.inputs[PORT_B] = 0xF6 | call | self.clock.data_line();
    }

    /// Finds out what is at an address (REQ-MAC-018).
    fn region(&self, address: u32) -> Region {
        match address >> 28 {
            0 if self.has_overlay => Region::Rom(address),
            0..=3 if address < 2 * BANK_WINDOW => {
                // Both banks have the same size, a power of two, and repeat in
                // their windows.
                let half = self.ram.len() / 2;
                let bank = (address / BANK_WINDOW) as usize;
                Region::Ram(bank * half + (address as usize & (half - 1)))
            }
            4 => Region::Rom(address),
            5 => match address >> 13 & 0x1F {
                // The ROM reads the last byte before the serial controller, so
                // something has to answer there.
                0 | 1 => Region::Via,
                2 => Region::Serial,
                3 | 9 => Region::Scsi(true),
                8 => Region::Scsi(false),
                10 => Region::Sound,
                11 => Region::Floppy,
                18 => Region::Palette,
                19 => Region::Video,
                _ => Region::Empty,
            },
            _ => Region::Empty,
        }
    }

    /// Reads a register of a device (REQ-MAC-018).
    fn read_device(&mut self, region: Region, address: u32) -> u8 {
        self.catch_up();
        match region {
            Region::Via => {
                self.waited += ADAPTER_WAIT;
                self.via.read((address >> 9 & 0x0F) as u8)
            }
            Region::Serial => {
                let channel = usize::from(address & 0x02 == 0);
                if address & 0x04 != 0 {
                    0
                } else {
                    self.serial.read_control(channel)
                }
            }
            Region::Scsi(is_dma) => self.scsi.read((address >> 4 & 7) as u8, is_dma),
            Region::Sound => self.sound.read(address),
            Region::Floppy => self.iwm.read((address >> 9 & 0x0F) as u8),
            Region::Palette if address & 0x04 != 0 => self.palette.read(),
            Region::Video => self.video.read(address),
            Region::Empty => {
                self.has_fault = true;
                0xFF
            }
            _ => 0,
        }
    }
}

impl Bus for IiciBus {
    /// Reads a byte from memory or a device (REQ-MAC-018).
    fn read_byte(&mut self, address: u32) -> u8 {
        match self.region(address) {
            Region::Ram(index) => self.ram[index],
            Region::Rom(place) => {
                // The first use of the real place of the ROM reveals the memory.
                self.has_overlay &= address >> 28 == 0;
                self.rom.read(place)
            }
            region => self.read_device(region, address),
        }
    }

    /// Reads a word (REQ-MAC-018).
    fn read_word(&mut self, address: u32) -> u16 {
        if let Some(bytes) = self.read_some(address) {
            return u16::from_be_bytes(bytes);
        }
        u16::from_be_bytes([
            self.read_byte(address),
            self.read_byte(address.wrapping_add(1)),
        ])
    }

    /// Reads a long word (REQ-MAC-018).
    fn read_long(&mut self, address: u32) -> u32 {
        if let Some(bytes) = self.read_some(address) {
            return u32::from_be_bytes(bytes);
        }
        let high = u32::from(self.read_word(address));
        high << 16 | u32::from(self.read_word(address.wrapping_add(2)))
    }

    /// Writes a byte to memory or a device (REQ-MAC-018).
    fn write_byte(&mut self, address: u32, value: u8) {
        let region = self.region(address);
        if !matches!(region, Region::Ram(_) | Region::Rom(_)) {
            self.catch_up();
        }
        match region {
            Region::Ram(index) => self.ram[index] = value,
            Region::Rom(_) => {}
            Region::Via => {
                self.waited += ADAPTER_WAIT;
                match self.via.write((address >> 9 & 0x0F) as u8, value) {
                    Effect::Ports => self.follow_ports(),
                    Effect::ShiftWritten(byte) => self.adb.write(byte),
                    Effect::None => {}
                }
            }
            Region::Serial => {
                let channel = usize::from(address & 0x02 == 0);
                if address & 0x04 == 0 {
                    self.serial.write_control(channel, value);
                }
            }
            Region::Scsi(is_dma) => {
                self.scsi.write((address >> 4 & 7) as u8, is_dma, value);
            }
            Region::Sound => self.sound.write(address, value),
            Region::Floppy => self.iwm.write((address >> 9 & 0x0F) as u8, value),
            Region::Palette => match address & 0x0F {
                0 => self.palette.select(value),
                4 => self.palette.write(value),
                _ => {}
            },
            Region::Video => self.video.write(address, value),
            Region::Empty => self.has_fault = true,
        }
    }

    /// Writes a word (REQ-MAC-018).
    fn write_word(&mut self, address: u32, value: u16) {
        if self.write_some(address, value.to_be_bytes()) {
            return;
        }
        for (byte, offset) in value.to_be_bytes().into_iter().zip(0..) {
            self.write_byte(address.wrapping_add(offset), byte);
        }
    }

    /// Writes a long word (REQ-MAC-018).
    fn write_long(&mut self, address: u32, value: u32) {
        if !self.write_some(address, value.to_be_bytes()) {
            self.write_word(address, (value >> 16) as u16);
            self.write_word(address.wrapping_add(2), value as u16);
        }
    }

    /// Says whether nothing has answered (REQ-MAC-018).
    fn take_fault(&mut self) -> bool {
        std::mem::take(&mut self.has_fault)
    }

    /// Returns 4 for the serial controller, 2 for the picture, the sound and
    /// the SCSI port, and 1 for the interface adapter (REQ-MAC-018).
    fn interrupt_level(&self) -> u8 {
        if self.serial.is_interrupting() {
            4
        } else if self.video.is_interrupting() {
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

/// A Macintosh IIci (REQ-MAC-018).
#[derive(Debug, Clone)]
pub struct Iici {
    /// The processor.
    pub cpu: Cpu,
    /// Memory and devices.
    pub bus: IiciBus,
    picture: Picture,
    /// Cycles since the last picture, beat and second.
    picture_cycles: u32,
    beat_cycles: u32,
    second_cycles: u32,
}

impl Iici {
    /// Creates a machine and turns it on (REQ-MAC-002, REQ-MAC-018).
    pub fn new(config: IiciConfig, rom: Rom) -> Self {
        let mut machine = Self {
            cpu: Cpu::new(Model::M68030),
            bus: IiciBus::new(rom, config),
            picture: Picture {
                width: WIDTH,
                height: HEIGHT,
                rgba: [0, 0, 0, 0xFF].repeat(WIDTH * HEIGHT),
            },
            picture_cycles: 0,
            beat_cycles: 0,
            second_cycles: 0,
        };
        machine.reset();
        machine
    }

    /// Presses the reset button (REQ-MAC-002).
    pub fn reset(&mut self) {
        self.bus.has_overlay = true;
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
    }

    /// Returns the last finished picture (REQ-MAC-018).
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Moves the pointer to a place on the screen and says whether that was
    /// possible (REQ-MAC-009, REQ-MAC-018).
    ///
    /// This tells the system the position directly, as on the Macintosh Plus. It
    /// fails until the system says that its picture is the built-in one.
    pub fn point_at(&mut self, x: u16, y: u16) -> bool {
        use low_memory::{FOLLOWS_MOUSE, HAS_MOVED, IS_BUSY, POSITIONS, SCREEN};
        if self.bus.has_overlay || self.bus.video.pixel_bits().is_none() {
            return false;
        }
        let Some(base) = self.cpu.place_of(&mut self.bus, 0) else {
            return false;
        };
        let Region::Ram(base) = self.bus.region(base) else {
            return false;
        };
        let Some(screen) = self.bus.ram[base + SCREEN..].first_chunk() else {
            return false;
        };
        let screen = u32::from_be_bytes(*screen);
        // Memory that nobody has prepared yet has zeros there.
        if screen == 0 || self.cpu.place_of(&mut self.bus, screen) != Some(0) {
            return false;
        }
        let ram = &mut self.bus.ram;
        if ram[base + IS_BUSY] != 0 {
            return false;
        }
        for position in POSITIONS {
            let place = base + position;
            ram[place..place + 2].copy_from_slice(&y.to_be_bytes());
            ram[place + 2..place + 4].copy_from_slice(&x.to_be_bytes());
        }
        ram[base + HAS_MOVED] = ram[base + FOLLOWS_MOUSE];
        true
    }

    /// Executes one instruction and lets time pass for everything else
    /// (REQ-MAC-018). Returns whether a picture was finished.
    pub fn step(&mut self) -> bool {
        let cycles = self.cpu.step(&mut self.bus) + std::mem::take(&mut self.bus.waited);
        self.bus.pass(cycles);
        self.second_cycles += cycles;
        if self.second_cycles >= CYCLES_PER_SECOND {
            self.second_cycles -= CYCLES_PER_SECOND;
            self.bus.clock.seconds = self.bus.clock.seconds.wrapping_add(1);
            self.bus.via.raise(interrupt::SECOND);
        }
        self.beat_cycles += cycles;
        if self.beat_cycles >= CYCLES_PER_BEAT {
            self.beat_cycles -= CYCLES_PER_BEAT;
            self.bus.via.raise(interrupt::VERTICAL_BLANK);
        }
        let was_blank = self.picture_cycles < CYCLES_PER_BLANK;
        self.picture_cycles += cycles;
        if was_blank && self.picture_cycles >= CYCLES_PER_BLANK {
            self.bus.video.start_picture();
        }
        if self.picture_cycles < CYCLES_PER_PICTURE {
            return false;
        }
        self.picture_cycles -= CYCLES_PER_PICTURE;
        self.finish_picture();
        true
    }

    /// Runs until the next picture is finished (REQ-MAC-018).
    pub fn run_frame(&mut self) {
        while !self.step() {}
    }

    /// Copies the picture, which is at the start of the first bank
    /// (REQ-MAC-018).
    fn finish_picture(&mut self) {
        self.bus.video.finish_picture();
        match self.bus.video.pixel_bits() {
            Some(bits) => {
                let line_bytes = WIDTH * bits as usize / 8;
                self.bus
                    .palette
                    .draw(&mut self.picture, &self.bus.ram, line_bytes, bits);
            }
            None => self.picture.rgba = [0, 0, 0, 0xFF].repeat(WIDTH * HEIGHT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::iici_test_rom;

    /// A program that turns the picture on, sets a colour, writes to it, and
    /// reads from an empty slot (REQ-MAINT-002).
    const PROGRAM: &[u16] = &[
        0x4FF8, 0x3000, // LEA    $3000,A7
        0x41FA, 0x0038, // LEA    handler(PC),A0
        0x21C8, 0x0008, // MOVE.L A0,$8
        0x13FC, 0x0003, 0x50F2, 0x6010, // MOVE.B #3,$50F26010
        0x13FC, 0x0007, 0x50F2, 0x4000, // MOVE.B #7,$50F24000
        0x13FC, 0x0011, 0x50F2, 0x4004, // MOVE.B #$11,$50F24004
        0x13FC, 0x0022, 0x50F2, 0x4004, // MOVE.B #$22,$50F24004
        0x11FC, 0x0007, 0x0000, // MOVE.B #7,$0
        0x4A39, 0xF900, 0x0000, // TST.B  $F9000000
        0x5278, 0x2000, // ADDQ   #1,$2000
        0x60FE, // BRA    *
        0x31EF, 0x0006, 0x2002, // handler: MOVE 6(A7),$2002
        0x4E72, 0x2700, // STOP   #$2700
    ];

    /// Checks the way from the program to the picture, and that empty slots
    /// raise an exception (REQ-MAC-018).
    #[test]
    fn program_draws_and_notices_empty_slots() {
        let mut machine = Iici::new(IiciConfig::default(), iici_test_rom(PROGRAM));
        assert!(!machine.point_at(1, 1));
        for _ in 0..2 {
            machine.run_frame();
        }
        assert_eq!(machine.picture().rgba[..4], [0x11, 0x22, 0, 0xFF]);
        assert_eq!(machine.bus.ram()[0x2000..0x2004], [0, 0, 0xB0, 0x08]);
    }

    /// Checks that each bank repeats in its window, which is how the ROM finds
    /// their sizes (REQ-MAC-018).
    #[test]
    fn banks_repeat() {
        let config = IiciConfig {
            megabytes: 2,
            ..IiciConfig::default()
        };
        let mut bus = IiciBus::new(iici_test_rom(&[]), config);
        assert_eq!(bus.read_long(4), 0x4080_002A);
        // Using the ROM at its own place reveals the memory.
        assert_eq!(bus.read_word(0x4080_0008), 0x067C);
        bus.write_long(0x10, 0x1234_5678);
        bus.write_byte(BANK_WINDOW + 0x10, 0x9A);
        assert_eq!(bus.read_long(0x10_0010), 0x1234_5678);
        assert_eq!(bus.read_byte(BANK_WINDOW + 0x30_0010), 0x9A);
        assert!(!bus.take_fault());
        bus.read_byte(0x9000_0000);
        assert!(bus.take_fault());
    }
}
