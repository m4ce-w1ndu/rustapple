//! The SCSI port with its hard disks (REQ-MAC-013, REQ-MAC-014).
//!
//! The controller is an NCR 5380. It does little by itself: the program moves
//! almost every signal of the bus, and the disk answers.

use std::error::Error;
use std::fmt;

use crate::volume;

/// Bytes in a block.
const BLOCK_BYTES: usize = 512;

/// Disks that can be connected.
pub const DISKS: usize = 2;

/// Signals of the bus, as in the register for the bus status.
mod signal {
    pub const SEL: u8 = 0x02;
    pub const IO: u8 = 0x04;
    pub const CD: u8 = 0x08;
    pub const MSG: u8 = 0x10;
    pub const REQ: u8 = 0x20;
    pub const BSY: u8 = 0x40;
    pub const RST: u8 = 0x80;
}

/// Bits of the register with which the program moves signals.
mod initiator {
    pub const SEL: u8 = 0x04;
    pub const BSY: u8 = 0x08;
    pub const ACK: u8 = 0x10;
    pub const ARBITRATES: u8 = 0x40;
    pub const RST: u8 = 0x80;
}

/// Bits of the mode register.
const ARBITRATE: u8 = 0x01;
const DMA: u8 = 0x02;

/// Results of a command.
const GOOD: u8 = 0x00;
const CHECK_CONDITION: u8 = 0x02;

/// Reasons for a failure, each with the sense key and the additional code.
const UNKNOWN_COMMAND: (u8, u8) = (0x05, 0x20);
const BAD_ADDRESS: (u8, u8) = (0x05, 0x21);
const NO_SUCH_UNIT: (u8, u8) = (0x05, 0x25);
const IS_PROTECTED: (u8, u8) = (0x07, 0x27);

/// Why a file cannot be used as a hard disk (REQ-MAC-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardDiskError {
    /// It does not consist of whole blocks.
    Size(usize),
    /// It has neither a driver nor a file system of the Macintosh.
    Unknown,
}

impl fmt::Display for HardDiskError {
    /// Explains the problem to the user (REQ-MAC-013).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(size) => write!(f, "{size} bytes are not a whole number of blocks"),
            Self::Unknown => f.write_str("it is not a hard disk of a Macintosh"),
        }
    }
}

impl Error for HardDiskError {}

/// A hard disk (REQ-MAC-013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardDisk {
    data: Vec<u8>,
    /// Bytes at the beginning that are not in the file (REQ-MAC-014).
    hidden: usize,
    /// Whether programs are kept from writing.
    pub is_protected: bool,
    /// Whether it differs from its file.
    pub is_changed: bool,
    /// How often it was written to.
    changes: u64,
}

impl HardDisk {
    /// Reads an image of a whole disk, which begins with the block that lists
    /// the drivers, or one with only a file system, which gets a driver
    /// (REQ-MAC-013, REQ-MAC-014).
    ///
    /// # Errors
    ///
    /// Returns an error if the file is no such image.
    pub fn from_image(data: Vec<u8>) -> Result<Self, HardDiskError> {
        if data.is_empty() || !data.len().is_multiple_of(BLOCK_BYTES) {
            return Err(HardDiskError::Size(data.len()));
        }
        let (data, hidden) = if data.starts_with(b"ER") {
            (data, 0)
        } else if volume::is_volume(&data) {
            let mut whole = volume::front(data.len());
            whole.extend(data);
            (whole, volume::FRONT_BYTES)
        } else {
            return Err(HardDiskError::Unknown);
        };
        Ok(Self {
            data,
            hidden,
            is_protected: false,
            is_changed: false,
            changes: 0,
        })
    }

    /// Returns how often a program has changed the disk. This shows whether it is
    /// still being used (REQ-MAC-013, REQ-DISK-004).
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Returns the file for the disk, without a driver that it did not have
    /// before (REQ-MAC-013, REQ-MAC-014).
    pub fn to_image(&self) -> &[u8] {
        &self.data[self.hidden..]
    }

    /// Returns the bytes of some blocks, or nothing if the disk ends before them
    /// (REQ-MAC-013).
    fn range(&self, block: usize, count: usize) -> Option<std::ops::Range<usize>> {
        let range = block * BLOCK_BYTES..(block + count) * BLOCK_BYTES;
        (range.end <= self.data.len()).then_some(range)
    }
}

/// What the disk is doing on the bus (REQ-MAC-013).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Phase {
    /// Nobody uses the bus.
    #[default]
    Free,
    /// The bytes of a command arrive.
    Command(Vec<u8>),
    /// The disk sends data.
    DataIn(Vec<u8>, usize),
    /// Blocks for a place on the disk arrive. The numbers are the first byte on
    /// the disk and how many bytes there will be.
    DataOut(Vec<u8>, usize, usize),
    /// The disk sends the result.
    Status,
    /// The disk says that the command is complete.
    Message,
}

/// The controller and the bus (REQ-MAC-013).
#[derive(Debug, Clone, Default)]
pub struct Scsi {
    /// The disks with the numbers from 0.
    pub disks: [Option<HardDisk>; DISKS],
    output: u8,
    initiator: u8,
    mode: u8,
    target: u8,
    /// Whether the controller has passed on a byte from the program and asks for
    /// the next one. It does that even if the disk wants no more, and the system
    /// waits for it to be sure that the last byte has arrived.
    has_sent: bool,
    /// The disk that is connected.
    selected: usize,
    phase: Phase,
    status: u8,
    /// Why the last command failed.
    sense: (u8, u8),
}

impl Scsi {
    /// Sets the controller and the bus back (REQ-MAC-002, REQ-MAC-013).
    pub fn reset(&mut self) {
        let disks = std::mem::take(&mut self.disks);
        *self = Self {
            disks,
            ..Self::default()
        };
    }

    /// Returns the signals of the bus (REQ-MAC-013).
    fn bus_status(&self) -> u8 {
        let phase = match self.phase {
            Phase::Free => 0,
            Phase::Command(_) => signal::CD,
            Phase::DataIn(..) => signal::IO,
            Phase::DataOut(..) => 0,
            Phase::Status => signal::CD | signal::IO,
            Phase::Message => signal::MSG | signal::CD | signal::IO,
        };
        let mut status = phase;
        let is_acknowledged = self.initiator & initiator::ACK != 0;
        if self.phase != Phase::Free {
            status |= signal::BSY;
            // The disk asks for each byte and waits for the answer. It does
            // nothing before the program has ended the selection.
            if !is_acknowledged && self.initiator & initiator::SEL == 0 {
                status |= signal::REQ;
            }
        }
        for (own, line) in [
            (initiator::SEL, signal::SEL),
            (initiator::BSY, signal::BSY),
            (initiator::RST, signal::RST),
        ] {
            if self.initiator & own != 0 {
                status |= line;
            }
        }
        status
    }

    /// Says whether the bus is in the phase that the program expects
    /// (REQ-MAC-013).
    fn phase_matches(&self) -> bool {
        self.bus_status() >> 2 & 7 == self.target & 7
    }

    /// Says whether a byte can be moved without the handshake
    /// (REQ-MAC-013).
    fn wants_dma(&self) -> bool {
        self.mode & DMA != 0 && self.phase_matches() && self.bus_status() & signal::REQ != 0
    }

    /// Returns the byte on the bus (REQ-MAC-013).
    fn data(&self) -> u8 {
        match &self.phase {
            Phase::DataIn(data, position) => data[*position],
            Phase::Status => self.status,
            Phase::Message => 0,
            _ => self.output,
        }
    }

    /// Ends the transfer of a byte and goes on to the next one or the next phase
    /// (REQ-MAC-013).
    fn finish_byte(&mut self, value: u8) {
        match &mut self.phase {
            Phase::Free => {}
            Phase::Command(bytes) => {
                bytes.push(value);
                let length = match bytes[0] >> 5 {
                    0 => 6,
                    5 => 12,
                    _ => 10,
                };
                if bytes.len() == length {
                    let command = std::mem::take(bytes);
                    self.execute(&command);
                }
            }
            Phase::DataIn(data, position) => {
                *position += 1;
                if *position == data.len() {
                    self.phase = Phase::Status;
                }
            }
            Phase::DataOut(data, place, length) => {
                data.push(value);
                if data.len() == *length {
                    let (data, place) = (std::mem::take(data), *place);
                    self.store(place, &data);
                    self.phase = Phase::Status;
                }
            }
            Phase::Status => self.phase = Phase::Message,
            Phase::Message => self.phase = Phase::Free,
        }
    }

    /// Writes blocks to the disk (REQ-MAC-013).
    fn store(&mut self, place: usize, data: &[u8]) {
        if let Some(disk) = &mut self.disks[self.selected] {
            let old = &mut disk.data[place..place + data.len()];
            if old != data {
                old.copy_from_slice(data);
                disk.is_changed = true;
                disk.changes += 1;
            }
        }
    }

    /// Ends a command with an error (REQ-MAC-013).
    fn fail(&mut self, sense: (u8, u8)) {
        self.sense = sense;
        self.status = CHECK_CONDITION;
        self.phase = Phase::Status;
    }

    /// Answers a command with data, of which the program may want only a part
    /// (REQ-MAC-013).
    fn send(&mut self, mut data: Vec<u8>, wanted: usize) {
        data.truncate(wanted);
        if !data.is_empty() {
            self.phase = Phase::DataIn(data, 0);
        }
    }

    /// Follows a command (REQ-MAC-013).
    fn execute(&mut self, command: &[u8]) {
        let Some(disk) = &self.disks[self.selected] else {
            self.phase = Phase::Free;
            return;
        };
        let number = |bytes: &[u8]| {
            bytes
                .iter()
                .fold(0, |value, byte| value << 8 | usize::from(*byte))
        };
        // Short commands have 21 bits for the block, and 0 stands for 256 of
        // them.
        let is_short = command.len() == 6;
        let (block, count) = if is_short {
            let count = usize::from(command[4]);
            (
                number(&command[1..4]) & 0x1F_FFFF,
                if count == 0 { 256 } else { count },
            )
        } else {
            (number(&command[2..6]), number(&command[7..9]))
        };
        let wanted = usize::from(command[4]);
        let has_unit = command[1] >> 5 == 0;
        self.status = GOOD;
        self.phase = Phase::Status;
        match command[0] {
            // Is it ready, rezero, seek, reserve, release, start or stop,
            // lock, verify and flush need no work.
            0x00 | 0x01 | 0x0B | 0x16 | 0x17 | 0x1B | 0x1E | 0x2B | 0x2F | 0x35 if has_unit => {}
            // Format. The contents may stay.
            0x04 if has_unit => {}
            0x03 => {
                let mut answer = vec![0; 18];
                (answer[0], answer[2], answer[7]) = (0x70, self.sense.0, 10);
                answer[12] = self.sense.1;
                self.sense = (0, 0);
                // The oldest programs leave the length at 0 and mean 4.
                self.send(answer, if wanted == 0 { 4 } else { wanted });
            }
            0x12 => {
                // 7F says that there is no such unit.
                let kind = if has_unit { 0x00 } else { 0x7F };
                let mut answer = vec![kind, 0, 1, 1, 31, 0, 0, 0];
                answer.extend(b"RUSTAPLEHARD DISK       1.0 ");
                self.send(answer, wanted);
            }
            _ if !has_unit => self.fail(NO_SUCH_UNIT),
            0x08 | 0x28 => match disk.range(block, count) {
                Some(range) => {
                    let data = disk.data[range].to_vec();
                    self.send(data, usize::MAX);
                }
                None => self.fail(BAD_ADDRESS),
            },
            0x0A | 0x2A | 0x2E => match disk.range(block, count) {
                Some(_) if disk.is_protected => self.fail(IS_PROTECTED),
                Some(range) if !range.is_empty() => {
                    self.phase = Phase::DataOut(Vec::new(), range.start, range.len());
                }
                Some(_) => {}
                None => self.fail(BAD_ADDRESS),
            },
            0x1A => {
                let blocks = (disk.data.len() / BLOCK_BYTES) as u32;
                let protected = if disk.is_protected { 0x80 } else { 0 };
                let mut answer = vec![11, 0, protected, 8, 0];
                answer.extend(&blocks.to_be_bytes()[1..]);
                answer.extend((BLOCK_BYTES as u32).to_be_bytes());
                self.send(answer, wanted);
            }
            0x25 => {
                let last = (disk.data.len() / BLOCK_BYTES - 1) as u32;
                let mut answer = last.to_be_bytes().to_vec();
                answer.extend((BLOCK_BYTES as u32).to_be_bytes());
                self.send(answer, usize::MAX);
            }
            _ => self.fail(UNKNOWN_COMMAND),
        }
    }

    /// Changes the signals of the program (REQ-MAC-013).
    fn set_initiator(&mut self, value: u8) {
        let old = std::mem::replace(&mut self.initiator, value);
        if value & initiator::RST != 0 {
            self.phase = Phase::Free;
            return;
        }
        if old & !value & initiator::ACK != 0 {
            self.finish_byte(self.output);
        }
        self.select();
    }

    /// Lets a disk answer to its number (REQ-MAC-013).
    ///
    /// The program puts the number on the bus, holds SEL and lets go of BSY.
    fn select(&mut self) {
        let is_selecting = self.initiator & initiator::SEL != 0
            && self.initiator & initiator::BSY == 0
            && self.mode & ARBITRATE == 0;
        if !is_selecting || self.phase != Phase::Free {
            return;
        }
        let called = (0..DISKS).find(|id| self.output >> id & 1 != 0 && self.disks[*id].is_some());
        if let Some(id) = called {
            self.selected = id;
            self.phase = Phase::Command(Vec::new());
        }
    }

    /// Reads a register, or a byte of data without the handshake
    /// (REQ-MAC-013).
    pub fn read(&mut self, register: u8, is_dma: bool) -> u8 {
        if is_dma {
            let value = self.data();
            if self.wants_dma() {
                self.finish_byte(value);
            }
            return value;
        }
        match register & 7 {
            0 | 6 => self.data(),
            1 => {
                let arbitrates = if self.mode & ARBITRATE != 0 {
                    initiator::ARBITRATES
                } else {
                    0
                };
                self.initiator & !0x60 | arbitrates
            }
            2 => self.mode,
            3 => self.target,
            4 => self.bus_status(),
            5 => {
                let mut status = 0;
                if self.has_sent || self.wants_dma() {
                    status |= 0x40;
                }
                if self.phase_matches() {
                    status |= 0x08;
                } else if self.mode & DMA != 0 && self.phase != Phase::Free {
                    status |= 0x10;
                }
                if self.initiator & initiator::ACK != 0 {
                    status |= 0x01;
                }
                status
            }
            _ => 0,
        }
    }

    /// Writes a register, or a byte of data without the handshake
    /// (REQ-MAC-013).
    pub fn write(&mut self, register: u8, is_dma: bool, value: u8) {
        if is_dma {
            self.output = value;
            if self.wants_dma() {
                self.finish_byte(value);
                self.has_sent = true;
            }
            return;
        }
        match register & 7 {
            0 => self.output = value,
            1 => self.set_initiator(value),
            2 => {
                self.mode = value;
                self.has_sent &= value & DMA != 0;
                self.select();
            }
            3 => self.target = value,
            // The rest starts transfers, which are always ready here.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a port with a small disk whose blocks begin with their number
    /// (REQ-MAINT-002).
    fn port() -> Scsi {
        let mut image: Vec<u8> = (0..64 * BLOCK_BYTES)
            .map(|index| (index / BLOCK_BYTES) as u8)
            .collect();
        image[..2].copy_from_slice(b"ER");
        let mut scsi = Scsi::default();
        scsi.disks[0] = Some(HardDisk::from_image(image).unwrap());
        scsi
    }

    /// Selects a disk as the system does and says whether it answers
    /// (REQ-MAINT-002).
    fn select(scsi: &mut Scsi, id: u8) -> bool {
        scsi.write(0, false, 0x80);
        scsi.write(2, false, ARBITRATE);
        assert_ne!(scsi.read(1, false) & initiator::ARBITRATES, 0);
        scsi.write(1, false, initiator::SEL | initiator::BSY);
        scsi.write(0, false, 0x80 | 1 << id);
        scsi.write(2, false, 0);
        scsi.write(1, false, initiator::SEL | 1);
        let answers = scsi.read(4, false) & signal::BSY != 0;
        scsi.write(1, false, 0);
        answers
    }

    /// Sends bytes with the handshake (REQ-MAINT-002).
    fn send(scsi: &mut Scsi, bytes: &[u8]) {
        for byte in bytes {
            assert_ne!(scsi.read(4, false) & signal::REQ, 0);
            scsi.write(0, false, *byte);
            scsi.write(1, false, 1 | initiator::ACK);
            assert_eq!(scsi.read(4, false) & signal::REQ, 0);
            scsi.write(1, false, 1);
        }
        scsi.write(1, false, 0);
    }

    /// Receives a byte with the handshake (REQ-MAINT-002).
    fn receive(scsi: &mut Scsi) -> u8 {
        let value = scsi.read(0, false);
        scsi.write(1, false, initiator::ACK);
        scsi.write(1, false, 0);
        value
    }

    /// Reads the result and the last message (REQ-MAINT-002).
    fn finish(scsi: &mut Scsi) -> u8 {
        assert_eq!(scsi.read(4, false) >> 2 & 7, 3);
        let status = receive(scsi);
        assert_eq!((scsi.read(4, false) >> 2 & 7, receive(scsi)), (7, 0));
        assert_eq!(scsi.read(4, false), 0);
        status
    }

    /// Checks reading and writing blocks, with and without the handshake
    /// (REQ-MAC-013).
    #[test]
    fn blocks_are_read_and_written() {
        let mut scsi = port();
        assert!(!select(&mut scsi, 3));
        assert!(select(&mut scsi, 0));
        send(&mut scsi, &[0x0A, 0, 0, 5, 1, 0]);
        scsi.write(3, false, 0);
        scsi.write(2, false, DMA);
        for _ in 0..BLOCK_BYTES {
            assert_ne!(scsi.read(5, false) & 0x40, 0);
            scsi.write(0, true, 0xC3);
        }
        // The phase is over, but the controller still asks for a byte.
        assert_eq!(scsi.read(5, false) & 0x48, 0x40);
        scsi.write(2, false, 0);
        assert_eq!(scsi.read(5, false) & 0x40, 0);
        assert_eq!(finish(&mut scsi), GOOD);
        assert!(scsi.disks[0].as_ref().unwrap().is_changed);

        assert!(select(&mut scsi, 0));
        send(&mut scsi, &[0x28, 0, 0, 0, 0, 5, 0, 0, 2, 0]);
        scsi.write(3, false, 1);
        scsi.write(2, false, DMA);
        let data: Vec<u8> = (0..2 * BLOCK_BYTES).map(|_| scsi.read(6, true)).collect();
        assert!(data[..BLOCK_BYTES].iter().all(|byte| *byte == 0xC3));
        assert!(data[BLOCK_BYTES..].iter().all(|byte| *byte == 6));
        scsi.write(2, false, 0);
        assert_eq!(finish(&mut scsi), GOOD);
    }

    /// Checks that a failure is reported and can be asked about
    /// (REQ-MAC-013).
    #[test]
    fn failures_are_explained() {
        let mut scsi = port();
        select(&mut scsi, 0);
        send(&mut scsi, &[0x08, 0, 0, 64, 1, 0]);
        assert_eq!(finish(&mut scsi), CHECK_CONDITION);
        select(&mut scsi, 0);
        send(&mut scsi, &[0x03, 0, 0, 0, 18, 0]);
        let answer: Vec<u8> = (0..18).map(|_| receive(&mut scsi)).collect();
        assert_eq!((answer[2], answer[12]), BAD_ADDRESS);
        assert_eq!(finish(&mut scsi), GOOD);
        assert_eq!(
            HardDisk::from_image(vec![0; 512]),
            Err(HardDiskError::Unknown)
        );
    }

    /// Checks that a file system gets a driver, which never reaches its file
    /// (REQ-MAC-014).
    #[test]
    fn volumes_get_a_driver() {
        let mut image = vec![7; 8 * BLOCK_BYTES];
        image[2 * BLOCK_BYTES..][..2].copy_from_slice(b"BD");
        let mut scsi = port();
        scsi.disks[0] = Some(HardDisk::from_image(image.clone()).unwrap());
        select(&mut scsi, 0);
        send(&mut scsi, &[0x08, 0, 0, 0, 1, 0]);
        assert_eq!([receive(&mut scsi), receive(&mut scsi)], *b"ER");
        scsi.reset();
        scsi.store(volume::FRONT_BYTES, &[9]);
        image[0] = 9;
        assert_eq!(scsi.disks[0].as_ref().unwrap().to_image(), image);
    }
}
