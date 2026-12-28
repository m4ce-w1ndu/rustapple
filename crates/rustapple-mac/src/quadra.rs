//! The Quadra 800: its memory map and the whole machine (REQ-MAC-024).

use crate::adb::{Adb, Event};
use crate::bus::low_memory;
use crate::clock::Clock;
use crate::cpu::{Bus, Cpu, Model};
use crate::dafb::Dafb;
use crate::iwm::Iwm;
use crate::palette::Picture;
use crate::rom::Rom;
use crate::scsi96::Scsi96;
use crate::serial::Serial;
use crate::sound_chip::SoundChip;
use crate::via::{Effect, PORT_A, PORT_B, Via, interrupt};

/// Processor cycles in a second.
pub const CYCLES_PER_SECOND: u32 = 33_333_333;

/// Processor cycles in a picture, of which a second has 66.67.
pub const CYCLES_PER_PICTURE: u32 = 500_000;

/// Processor cycles between two beats of the clock that counts sixtieths of a
/// second.
const CYCLES_PER_BEAT: u32 = 554_170;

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
const MODEL: u8 = 0x12;

/// What the last long word of the area for devices says, which tells the ROM the
/// family of the computer.
const FAMILY: u32 = 0xA55A_2BAD;

/// Lines of port A of the second adapter for the slots. They are low if the
/// device asks for attention.
const PICTURE_SLOT: u8 = 0x40;

/// Interrupts that the second adapter collects.
mod source {
    /// The SCSI port wants to move data.
    pub const SCSI_DATA: u8 = 0x01;
    /// The picture, or a card in a slot.
    pub const SLOT: u8 = 0x02;
    /// The SCSI port wants attention.
    pub const SCSI: u8 = 0x08;
    /// The sound chip wants more samples.
    pub const SOUND: u8 = 0x10;
}

/// Lines of port B for the keyboard bus.
const ADB_LINE: u8 = 0x08;
const ADB_STATE: u8 = 0x30;

/// The line of port A that chooses the upper head of the floppy drives.
const UPPER_HEAD: u8 = 0x20;

/// Banks of memory that the controller can place.
const BANKS: usize = 10;

/// Bytes that a bank can have at most.
const LARGEST_BANK: u32 = 0x0400_0000;

/// Settings chosen when a machine is created (REQ-MAC-024).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuadraConfig {
    /// Megabytes of memory: 8, 40, 72 or 136, of which 8 are on the board.
    pub megabytes: usize,
    /// Audio samples per second.
    pub sample_rate: u32,
    /// The time, in seconds since the start of 1904.
    pub seconds: u32,
}

impl Default for QuadraConfig {
    /// Describes a machine with 8 MB and 44.1 kHz sound (REQ-MAC-024).
    fn default() -> Self {
        Self {
            megabytes: 8,
            sample_rate: 44_100,
            seconds: 0,
        }
    }
}

/// A part of the address space (REQ-MAC-024).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    /// A place in the memory.
    Ram(usize),
    /// Memory that is not there. It answers, but keeps nothing.
    NoRam,
    /// A place in the ROM.
    Rom(u32),
    /// A place in the memory of the picture.
    PictureMemory(usize),
    Via,
    SecondVia,
    Serial,
    /// The SCSI port, with or without the fast handshake.
    Scsi(bool),
    Sound,
    Floppy,
    /// The network, which is missing.
    Network,
    /// Registers with 32 bits: those of the picture chip, of the memory
    /// controller and of the controller for the devices.
    Picture,
    MemoryControl,
    DeviceControl,
    Family,
    /// Nothing, not even an answer.
    Empty,
}

/// A bank of memory and where the controller has placed it (REQ-MAC-024).
#[derive(Debug, Clone, Copy, Default)]
struct Bank {
    bytes: u32,
    /// Where it begins in the memory of this emulator.
    offset: usize,
    /// Its first address.
    base: u32,
}

/// Returns the clock of a new machine (REQ-MAC-024).
///
/// Its settings are marked as valid and choose addresses with 32 bits. Mac OS 8
/// would otherwise choose them itself, but it has to restart for that, which
/// ejects the CD that it came from.
fn new_clock(seconds: u32) -> Clock {
    let mut clock = Clock::new(seconds);
    clock.memory[0x0C..0x10].copy_from_slice(b"NuMc");
    clock.memory[0x8A] = 0x05;
    // The ROM chooses the first hard disk to start from only if the settings are
    // not valid, and looks at no disk without a choice.
    clock.memory[0x77..0x7C].copy_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xDF]);
    clock
}

/// Counts events with another rate than the processor (REQ-MAC-024).
#[derive(Debug, Clone, Copy, Default)]
struct Divider(u64);

impl Divider {
    /// Returns how many events happen in some cycles (REQ-MAC-024).
    fn count(&mut self, cycles: u32, rate: u32) -> u32 {
        self.0 += u64::from(cycles) * u64::from(rate);
        let count = self.0 / u64::from(CYCLES_PER_SECOND);
        self.0 %= u64::from(CYCLES_PER_SECOND);
        count as u32
    }
}

/// Memory and devices (REQ-MAC-024).
#[derive(Debug, Clone)]
pub struct QuadraBus {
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
    pub scsi: Scsi96,
    /// The sound chip.
    pub sound: SoundChip,
    /// The picture chip.
    pub video: Dafb,
    /// The adapter that collects the interrupts of the devices.
    pub second_via: Via,
    banks: [Bank; BANKS],
    /// Registers of the memory controller and of that for the devices, which
    /// mostly only remember what was written.
    memory_control: [u32; 16],
    device_control: [u32; 16],
    /// Whether the picture chip asked for an interrupt before.
    had_picture: bool,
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

impl QuadraBus {
    /// Connects the parts of a machine (REQ-MAC-024).
    fn new(rom: Rom, config: QuadraConfig) -> Self {
        let mut banks = [Bank::default(); BANKS];
        let extra = config.megabytes.saturating_sub(8) as u32 / 2;
        let mut offset = 0;
        for (bank, megabytes) in banks.iter_mut().zip([8, 0, extra, extra]) {
            bank.bytes = megabytes << 20;
            bank.offset = offset;
            offset += bank.bytes as usize;
        }
        let mut bus = Self {
            ram: vec![0; offset],
            rom,
            has_overlay: true,
            via: Via::new(),
            clock: new_clock(config.seconds),
            adb: Adb::default(),
            serial: Serial::default(),
            iwm: Iwm::default(),
            scsi: Scsi96::default(),
            sound: SoundChip::new(config.sample_rate),
            video: Dafb::default(),
            second_via: Via::new(),
            banks,
            memory_control: [0; 16],
            device_control: [0; 16],
            had_picture: false,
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
    /// (REQ-MAC-002, REQ-MAC-024).
    fn reset(&mut self) {
        self.via = Via::new();
        self.serial = Serial::default();
        self.adb = Adb::default();
        self.second_via = Via::new();
        self.video = Dafb::default();
        self.iwm.reset();
        self.scsi.reset();
        self.follow_ports();
    }

    /// Returns the memory (REQ-MAINT-002).
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// Notes that time has passed, and tells the devices now and then
    /// (REQ-MAC-024).
    fn pass(&mut self, cycles: u32) {
        self.pending += cycles;
        if self.pending >= LARGEST_LAG {
            self.catch_up();
        }
    }

    /// Lets the devices catch up with the processor (REQ-MAC-024).
    fn catch_up(&mut self) {
        let cycles = std::mem::take(&mut self.pending);
        if cycles != 0 {
            self.advance(cycles);
        }
    }

    /// Reads several bytes at once if they are in memory or in the ROM
    /// (REQ-MAC-024).
    fn read_some<const N: usize>(&mut self, address: u32) -> Option<[u8; N]> {
        match self.region(address) {
            Region::Ram(index) => self.ram[index..].first_chunk().copied(),
            Region::PictureMemory(index) => self.video.memory[index..].first_chunk().copied(),
            Region::Rom(place) => {
                self.has_overlay &= address >> 28 == 0;
                self.rom.read_some(place)
            }
            _ => None,
        }
    }

    /// Writes several bytes at once if they are in memory, and says whether that
    /// was possible (REQ-MAC-024).
    fn write_some<const N: usize>(&mut self, address: u32, bytes: [u8; N]) -> bool {
        let memory = match self.region(address) {
            Region::Ram(index) => &mut self.ram[index..],
            Region::PictureMemory(index) => &mut self.video.memory[index..],
            _ => return false,
        };
        let place = memory.first_chunk_mut();
        if let Some(place) = place {
            *place = bytes;
            return true;
        }
        false
    }

    /// Lets time pass for the devices (REQ-MAC-024).
    fn advance(&mut self, cycles: u32) {
        self.iwm
            .advance(self.floppy_time.count(cycles, FLOPPY_RATE));
        if self.sound.advance(cycles, CYCLES_PER_SECOND) {
            self.second_via.raise(source::SOUND);
        }
        let ticks = self.adapter_time.count(cycles, ADAPTER_RATE);
        if ticks == 0 {
            return;
        }
        self.via.advance(ticks);
        self.second_via.advance(ticks);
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
    /// (REQ-MAC-024).
    fn follow_ports(&mut self) {
        let lines = self.via.lines(PORT_B);
        self.clock.follow(lines);
        self.adb.set_state((lines & ADB_STATE) >> 4);
        self.iwm.is_upper_head = self.via.lines(PORT_A) & UPPER_HEAD != 0;
        self.via.inputs[PORT_A] = MODEL;
        let call = if self.adb.is_line_high() { ADB_LINE } else { 0 };
        self.via.inputs[PORT_B] = 0xF6 | call | self.clock.data_line();
    }

    /// Passes the wishes of the devices on to the second adapter
    /// (REQ-MAC-024).
    fn collect(&mut self) {
        let via = &mut self.second_via;
        via.follow(source::SCSI, self.scsi.is_interrupting());
        via.follow(source::SCSI_DATA, self.scsi.wants_data());
        let has_picture = self.video.is_interrupting();
        if has_picture && !self.had_picture {
            self.second_via.raise(source::SLOT);
        }
        self.had_picture = has_picture;
        let slots = if has_picture { !PICTURE_SLOT } else { 0xFF };
        self.second_via.inputs[PORT_A] = slots;
    }

    /// Finds the place of an address in the memory (REQ-MAC-024).
    ///
    /// Each bank begins where the program has placed it. While the ROM looks for
    /// memory, banks are farther apart than they are large and repeat.
    fn memory_region(&self, address: u32) -> Region {
        self.banks
            .iter()
            .filter(|bank| bank.bytes != 0 && bank.base <= address)
            .max_by_key(|bank| bank.base)
            .filter(|bank| address - bank.base < LARGEST_BANK)
            .map_or(Region::NoRam, |bank| {
                Region::Ram(bank.offset + ((address - bank.base) & (bank.bytes - 1)) as usize)
            })
    }

    /// Finds out what is at an address (REQ-MAC-024).
    fn region(&self, address: u32) -> Region {
        match address >> 28 {
            0 if self.has_overlay => Region::Rom(address),
            0..=3 => self.memory_region(address),
            4 => Region::Rom(address),
            5 if address >= 0x5FFF_FFFC => Region::Family,
            5 => match address >> 13 & 0x1F {
                0 => Region::Via,
                1 => Region::SecondVia,
                4 | 5 => Region::Network,
                6 => Region::Serial,
                7 => Region::MemoryControl,
                8 => Region::Scsi(address & 0x100 != 0),
                10 => Region::Sound,
                12 => Region::DeviceControl,
                15 => Region::Floppy,
                _ => Region::Empty,
            },
            0xF => match address >> 20 {
                0xF90 => Region::PictureMemory(address as usize & 0xF_FFFF),
                // There is a place for more memory.
                0xF91 => Region::NoRam,
                0xF98 => Region::Picture,
                _ => Region::Empty,
            },
            _ => Region::Empty,
        }
    }

    /// Reads a register with 32 bits, if there is one (REQ-MAC-024).
    fn read_register(&mut self, address: u32) -> Option<u32> {
        let index = (address >> 2 & 0x0F) as usize;
        let region = self.region(address);
        let value = match region {
            Region::Picture => self.video.read(address),
            Region::MemoryControl => self.memory_control[index],
            Region::DeviceControl => self.device_control[index],
            Region::Family => FAMILY,
            _ => return None,
        };
        Some(value)
    }

    /// Writes a register with 32 bits, and says whether there is one
    /// (REQ-MAC-024).
    fn write_register(&mut self, address: u32, value: u32) -> bool {
        let index = (address >> 2 & 0x0F) as usize;
        match self.region(address) {
            Region::Picture => {
                self.video.write(address, value);
                self.collect();
            }
            Region::MemoryControl => {
                self.memory_control[index] = value;
                // The registers for the banks follow the first one and count in
                // steps of 4 MB.
                if let Some(bank) = index.checked_sub(1).and_then(|i| self.banks.get_mut(i)) {
                    bank.base = (value & 0xFF) << 22;
                }
            }
            Region::DeviceControl => self.device_control[index] = value,
            Region::Family => {}
            _ => return false,
        }
        true
    }

    /// Reads a register of a device (REQ-MAC-024).
    fn read_device(&mut self, region: Region, address: u32) -> u8 {
        self.catch_up();
        let value = match region {
            Region::Via => {
                self.waited += ADAPTER_WAIT;
                self.via.read((address >> 9 & 0x0F) as u8)
            }
            Region::SecondVia => {
                self.waited += ADAPTER_WAIT;
                self.second_via.read((address >> 9 & 0x0F) as u8)
            }
            Region::Serial => {
                let channel = usize::from(address & 0x02 == 0);
                if address & 0x04 != 0 {
                    0
                } else {
                    self.serial.read_control(channel)
                }
            }
            Region::Scsi(false) => self.scsi.read((address >> 4) as u8),
            Region::Scsi(true) => self.scsi.read_fast().unwrap_or_else(|| {
                self.has_fault = true;
                0
            }),
            Region::Sound => self.sound.read(address),
            Region::Floppy | Region::Network => 0,
            Region::NoRam => 0xFF,
            Region::Empty => {
                self.has_fault = true;
                0xFF
            }
            _ => self
                .read_register(address & !3)
                .map_or(0, |value| value.to_be_bytes()[address as usize & 3]),
        };
        self.collect();
        value
    }
}

impl Bus for QuadraBus {
    /// Reads a byte from memory or a device (REQ-MAC-024).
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

    /// Reads a word (REQ-MAC-024).
    fn read_word(&mut self, address: u32) -> u16 {
        if let Some(bytes) = self.read_some(address) {
            return u16::from_be_bytes(bytes);
        }
        u16::from_be_bytes([
            self.read_byte(address),
            self.read_byte(address.wrapping_add(1)),
        ])
    }

    /// Reads a long word (REQ-MAC-024).
    fn read_long(&mut self, address: u32) -> u32 {
        if let Some(bytes) = self.read_some(address) {
            return u32::from_be_bytes(bytes);
        }
        if let Some(value) = self.read_register(address) {
            return value;
        }
        let high = u32::from(self.read_word(address));
        high << 16 | u32::from(self.read_word(address.wrapping_add(2)))
    }

    /// Writes a byte to memory or a device (REQ-MAC-024).
    fn write_byte(&mut self, address: u32, value: u8) {
        let region = self.region(address);
        match region {
            Region::Ram(index) => return self.ram[index] = value,
            Region::PictureMemory(index) => return self.video.memory[index] = value,
            Region::Rom(_) | Region::NoRam => return,
            _ => self.catch_up(),
        }
        match region {
            Region::Via => {
                self.waited += ADAPTER_WAIT;
                match self.via.write((address >> 9 & 0x0F) as u8, value) {
                    Effect::Ports => self.follow_ports(),
                    Effect::ShiftWritten(byte) => self.adb.write(byte),
                    Effect::None => {}
                }
            }
            Region::SecondVia => {
                self.waited += ADAPTER_WAIT;
                self.second_via.write((address >> 9 & 0x0F) as u8, value);
            }
            Region::Serial => {
                let channel = usize::from(address & 0x02 == 0);
                if address & 0x04 == 0 {
                    self.serial.write_control(channel, value);
                }
            }
            Region::Scsi(false) => self.scsi.write((address >> 4) as u8, value),
            Region::Scsi(true) => self.has_fault |= !self.scsi.write_fast(value),
            Region::Sound => self.sound.write(address, value),
            Region::Floppy | Region::Network => {}
            Region::Empty => {
                self.has_fault = true;
            }
            // The lowest byte is the only one that a program writes alone.
            _ if address & 3 == 3 => {
                self.write_register(address & !3, u32::from(value));
            }
            _ => {}
        }
        self.collect();
    }

    /// Writes a word (REQ-MAC-024).
    fn write_word(&mut self, address: u32, value: u16) {
        if self.write_some(address, value.to_be_bytes()) {
            return;
        }
        // Half of a register is used where the upper half has no bits.
        if address & 3 == 2 && self.write_register(address & !3, u32::from(value)) {
            return;
        }
        for (byte, offset) in value.to_be_bytes().into_iter().zip(0..) {
            self.write_byte(address.wrapping_add(offset), byte);
        }
    }

    /// Writes a long word (REQ-MAC-024).
    fn write_long(&mut self, address: u32, value: u32) {
        if !self.write_some(address, value.to_be_bytes()) && !self.write_register(address, value) {
            self.write_word(address, (value >> 16) as u16);
            self.write_word(address.wrapping_add(2), value as u16);
        }
    }

    /// Says whether nothing has answered (REQ-MAC-024).
    fn take_fault(&mut self) -> bool {
        std::mem::take(&mut self.has_fault)
    }

    /// Returns 4 for the serial controller, 2 for the second adapter and 1 for
    /// the first one (REQ-MAC-024).
    fn interrupt_level(&self) -> u8 {
        if self.serial.is_interrupting() {
            4
        } else if self.second_via.is_interrupting() {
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

/// A Quadra 800 (REQ-MAC-024).
#[derive(Debug, Clone)]
pub struct Quadra {
    /// The processor.
    pub cpu: Cpu,
    /// Memory and devices.
    pub bus: QuadraBus,
    picture: Picture,
    /// Cycles since the last picture, beat and second.
    picture_cycles: u32,
    beat_cycles: u32,
    second_cycles: u32,
}

impl Quadra {
    /// Creates a machine and turns it on (REQ-MAC-002, REQ-MAC-024).
    pub fn new(config: QuadraConfig, rom: Rom) -> Self {
        let mut machine = Self {
            cpu: Cpu::new(Model::M68040),
            bus: QuadraBus::new(rom, config),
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

    /// Returns the last finished picture (REQ-MAC-024).
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Moves the pointer to a place on the screen and says whether that was
    /// possible (REQ-MAC-009, REQ-MAC-024).
    ///
    /// This tells the system the position directly, as on the Macintosh Plus. It
    /// fails until the system says that its picture is the built-in one.
    pub fn point_at(&mut self, x: u16, y: u16) -> bool {
        use low_memory::{FOLLOWS_MOUSE, HAS_MOVED, IS_BUSY, POSITIONS, SCREEN};
        if self.bus.has_overlay || self.bus.video.pixel_bits().is_none() {
            return false;
        }
        let start = 0xF900_0000 + self.bus.video.start() as u32;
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
        // The system keeps an address with 32 bits there, even while programs use
        // only 24 of them.
        let is_ours = screen == start || self.cpu.place_of(&mut self.bus, screen) == Some(start);
        // Memory that nobody has prepared yet has zeros there.
        if screen == 0 || !is_ours {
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
    /// (REQ-MAC-024). Returns whether a picture was finished.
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
        self.picture_cycles += cycles;
        if self.picture_cycles < CYCLES_PER_PICTURE {
            return false;
        }
        self.picture_cycles -= CYCLES_PER_PICTURE;
        self.finish_picture();
        true
    }

    /// Runs until the next picture is finished (REQ-MAC-024).
    pub fn run_frame(&mut self) {
        while !self.step() {}
    }

    /// Copies the picture (REQ-MAC-023, REQ-MAC-024).
    fn finish_picture(&mut self) {
        let video = &mut self.bus.video;
        video.finish_picture();
        let (start, line_bytes) = (video.start(), video.line_bytes());
        match video.pixel_bits().zip(video.memory.get(start..)) {
            Some((bits @ 1..=8, memory)) if memory.len() >= line_bytes * HEIGHT => {
                video
                    .palette
                    .draw(&mut self.picture, memory, line_bytes, bits);
            }
            _ => self.picture.rgba = [0, 0, 0, 0xFF].repeat(WIDTH * HEIGHT),
        }
        self.bus.collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::quadra_test_rom;

    /// A program that turns the picture on, sets a colour, writes to it, and
    /// reads from an empty slot (REQ-MAINT-002).
    const PROGRAM: &[u16] = &[
        0x4FF8, 0x3000, // LEA    $3000,A7
        0x41FA, 0x0044, // LEA    handler(PC),A0
        0x21C8, 0x0008, // MOVE.L A0,$8
        0x23FC, 0x0000, 0x00A0, 0xF980, 0x0008, // MOVE.L #160,$F9800008
        0x23FC, 0x0000, 0x0018, 0xF980, 0x0220, // MOVE.L #$18,$F9800220
        0x23FC, 0x0000, 0x0007, 0xF980, 0x0200, // MOVE.L #7,$F9800200
        0x7011, // MOVEQ  #$11,D0
        0x23C0, 0xF980, 0x0210, // MOVE.L D0,$F9800210
        0x7022, // MOVEQ  #$22,D0
        0x23C0, 0xF980, 0x0210, // MOVE.L D0,$F9800210
        0x13FC, 0x0007, 0xF900, 0x0000, // MOVE.B #7,$F9000000
        0x4A39, 0xFA00, 0x0000, // TST.B  $FA000000
        0x60FE, // BRA    *
        0x31FC, 0x1234, 0x2002, // handler: MOVE #$1234,$2002
        0x4E72, 0x2700, // STOP   #$2700
    ];

    /// Checks the way from the program to the picture, and that empty slots
    /// raise an exception (REQ-MAC-023, REQ-MAC-024).
    #[test]
    fn program_draws_and_notices_empty_slots() {
        let mut machine = Quadra::new(QuadraConfig::default(), quadra_test_rom(PROGRAM));
        assert!(!machine.point_at(1, 1));
        for _ in 0..2 {
            machine.run_frame();
        }
        assert_eq!(machine.picture().rgba[..4], [0x11, 0x22, 0, 0xFF]);
        assert_eq!(machine.bus.ram()[0x2002..0x2004], [0x12, 0x34]);
    }

    /// Checks that banks lie where the program places them, and that places
    /// without memory answer but keep nothing (REQ-MAC-024).
    #[test]
    fn banks_can_be_placed() {
        let config = QuadraConfig {
            megabytes: 40,
            ..QuadraConfig::default()
        };
        let mut bus = QuadraBus::new(quadra_test_rom(&[]), config);
        assert_eq!(bus.ram().len(), 40 << 20);
        // Using the ROM at its own place reveals the memory.
        assert_eq!(bus.read_word(0x4080_0008), 0x067C);
        for (index, base) in [(2, 32), (3, 2), (4, 6)] {
            bus.write_long(0x50F0_E000 + index * 4, base);
        }
        bus.write_long(0x10, 0x1234_5678);
        bus.write_long(0x0080_0010, 0x9ABC_DEF0);
        assert_eq!(bus.read_long(0x10), 0x1234_5678);
        assert_eq!(bus.read_long(0x0080_0010), 0x9ABC_DEF0);
        assert_eq!(bus.ram()[(8 << 20) + 0x10], 0x9A);
        assert!(!bus.take_fault());
        bus.read_byte(0x50F2_6000);
        assert!(bus.take_fault());
    }

    /// Checks that a new machine has valid settings with addresses of 32 bits and
    /// a disk to start from (REQ-MAC-024).
    #[test]
    fn new_settings_are_complete() {
        let clock = new_clock(5);
        assert_eq!(clock.seconds, 5);
        assert_eq!(&clock.memory[0x0C..0x10], b"NuMc");
        assert_eq!(clock.memory[0x8A], 0x05);
        assert_eq!(clock.memory[0x77..0x7C], [0x01, 0xFF, 0xFF, 0xFF, 0xDF]);
    }
}
