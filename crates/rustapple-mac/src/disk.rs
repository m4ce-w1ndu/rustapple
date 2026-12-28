//! The disks on the SCSI bus, whichever controller connects them
//! (REQ-MAC-013, REQ-MAC-014, REQ-MAC-025).

use std::error::Error;
use std::fmt;

use crate::cd_drive::CdDrive;
use crate::volume;

/// Bytes in a block.
pub(crate) const BLOCK_BYTES: usize = 512;

/// Disks that can be connected.
pub const DISKS: usize = 2;

/// Results of a command.
pub(crate) const GOOD: u8 = 0x00;
pub(crate) const CHECK_CONDITION: u8 = 0x02;

/// Reasons for a failure, each with the sense key and the additional code.
pub(crate) const UNKNOWN_COMMAND: (u8, u8) = (0x05, 0x20);
pub(crate) const BAD_ADDRESS: (u8, u8) = (0x05, 0x21);
const NO_SUCH_UNIT: (u8, u8) = (0x05, 0x25);
const IS_PROTECTED: (u8, u8) = (0x07, 0x27);

/// The number of the CD-ROM drive on the bus.
const CD_ID: usize = 3;

/// What a drive does in response to a command (REQ-MAC-025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Nothing more.
    Done,
    /// It sends data, of which the program wants at most some bytes.
    Data(Vec<u8>, usize),
    /// It takes some bytes with settings.
    Settings(usize),
    /// It cannot, for a reason.
    Failure((u8, u8)),
}

/// Reads a number from bytes, with the highest first (REQ-MAC-013).
pub(crate) fn number(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0, |value, byte| value << 8 | usize::from(*byte))
}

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
    /// Some bytes with settings arrive.
    Settings(Vec<u8>, usize),
    /// The disk sends the result.
    Status,
    /// The disk says that the command is complete.
    Message,
}

/// The disks and what is happening on the bus (REQ-MAC-013).
#[derive(Debug, Clone, Default)]
pub struct DiskBus {
    /// The disks with the numbers from 0.
    pub disks: [Option<HardDisk>; DISKS],
    /// The CD-ROM drive, if there is one.
    pub cd: Option<CdDrive>,
    /// The disk that is connected.
    selected: usize,
    phase: Phase,
    status: u8,
    /// Why the last command failed.
    sense: (u8, u8),
}

impl DiskBus {
    /// Ends whatever is happening (REQ-MAC-013).
    pub fn release(&mut self) {
        self.phase = Phase::Free;
    }

    /// Resets everything on the bus. Disks and discs stay where they are
    /// (REQ-MAC-013, REQ-MAC-025).
    pub fn reset(&mut self) {
        self.release();
        if let Some(drive) = &mut self.cd {
            drive.reset();
        }
    }

    /// Says whether nobody uses the bus (REQ-MAC-013).
    pub fn is_free(&self) -> bool {
        self.phase == Phase::Free
    }

    /// Returns the phase as the bus shows it, with a bit each for messages,
    /// commands and the direction to the computer (REQ-MAC-013).
    pub fn phase(&self) -> u8 {
        match self.phase {
            Phase::Free | Phase::DataOut(..) | Phase::Settings(..) => 0,
            Phase::DataIn(..) => 1,
            Phase::Command(_) => 2,
            Phase::Status => 3,
            Phase::Message => 7,
        }
    }

    /// Calls the disks whose bits are set and says whether one answers
    /// (REQ-MAC-013).
    pub fn select(&mut self, ids: u8) -> bool {
        let is_there = |id: usize| match self.disks.get(id) {
            Some(disk) => disk.is_some(),
            None => id == CD_ID && self.cd.is_some(),
        };
        let called = (0..=CD_ID).find(|id| ids >> id & 1 != 0 && is_there(*id));
        if let Some(id) = called {
            self.selected = id;
            self.phase = Phase::Command(Vec::new());
        }
        called.is_some()
    }

    /// Returns the byte that a disk puts on the bus, if it sends one
    /// (REQ-MAC-013).
    pub fn data(&self) -> Option<u8> {
        match &self.phase {
            Phase::DataIn(data, position) => Some(data[*position]),
            Phase::Status => Some(self.status),
            Phase::Message => Some(0),
            _ => None,
        }
    }

    /// Ends the transfer of a byte and goes on to the next one or the next phase
    /// (REQ-MAC-013).
    pub fn finish_byte(&mut self, value: u8) {
        match &mut self.phase {
            Phase::Free => {}
            Phase::Command(bytes) => {
                bytes.push(value);
                let length = match bytes[0] >> 5 {
                    0 => 6,
                    5 => 12,
                    // The makers of drives choose these.
                    6 | 7 => 10,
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
            Phase::Settings(data, length) => {
                data.push(value);
                if data.len() == *length {
                    if let Some(drive) = &mut self.cd {
                        drive.set_mode(data);
                    }
                    self.phase = Phase::Status;
                }
            }
            Phase::Status => self.phase = Phase::Message,
            Phase::Message => self.phase = Phase::Free,
        }
    }

    /// Writes blocks to the disk (REQ-MAC-013).
    pub(crate) fn store(&mut self, place: usize, data: &[u8]) {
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

    /// Sends why the last command failed (REQ-MAC-013).
    fn explain(&mut self, wanted: usize) {
        let mut answer = vec![0; 18];
        (answer[0], answer[2], answer[7]) = (0x70, self.sense.0, 10);
        answer[12] = self.sense.1;
        self.sense = (0, 0);
        // The oldest programs leave the length at 0 and mean 4.
        self.send(answer, if wanted == 0 { 4 } else { wanted });
    }

    /// Lets the CD-ROM drive follow a command (REQ-MAC-025).
    fn execute_on_cd(&mut self, command: &[u8]) {
        let has_unit = command[1] >> 5 == 0 || command[0] == 0x12;
        if command[0] == 0x03 {
            return self.explain(usize::from(command[4]));
        }
        let Some(drive) = self.cd.as_mut().filter(|_| has_unit) else {
            return self.fail(NO_SUCH_UNIT);
        };
        match drive.execute(command) {
            Answer::Done | Answer::Settings(0) => {}
            Answer::Data(data, wanted) => self.send(data, wanted),
            Answer::Settings(bytes) => self.phase = Phase::Settings(Vec::new(), bytes),
            Answer::Failure(sense) => self.fail(sense),
        }
    }

    /// Follows a command (REQ-MAC-013).
    fn execute(&mut self, command: &[u8]) {
        self.status = GOOD;
        self.phase = Phase::Status;
        if self.selected == CD_ID {
            return self.execute_on_cd(command);
        }
        let Some(disk) = &self.disks[self.selected] else {
            self.phase = Phase::Free;
            return;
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
        match command[0] {
            // Is it ready, rezero, seek, reserve, release, start or stop,
            // lock, verify and flush need no work.
            0x00 | 0x01 | 0x0B | 0x16 | 0x17 | 0x1B | 0x1E | 0x2B | 0x2F | 0x35 if has_unit => {}
            // Format. The contents may stay.
            0x04 if has_unit => {}
            0x03 => {
                self.explain(wanted);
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
}
