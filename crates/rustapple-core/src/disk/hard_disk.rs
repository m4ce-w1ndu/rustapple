//! The hard disk controller card.
//!
//! The card is not a copy of a real one. It offers the interface that ProDOS
//! defines for block devices, through firmware written for this project.

use std::error::Error;
use std::fmt;
use std::ops::Range;

use crate::assembler::assemble;
use crate::cpu::CpuVariant;

/// Bytes in a block.
pub const BLOCK_SIZE: usize = 512;

/// The most blocks a volume can have, since block numbers have 16 bits.
const MAX_BLOCKS: usize = 65_535;

/// Size of the header of a 2IMG file, which carries a description of the image.
const HEADER_SIZE: usize = 64;

/// Error numbers of the ProDOS block interface.
const NO_ERROR: u8 = 0x00;
const IO_ERROR: u8 = 0x27;
const NO_DEVICE: u8 = 0x28;
const WRITE_PROTECTED: u8 = 0x2B;

/// The reason a hard disk image was refused (REQ-DISK-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeError {
    /// The size is not a whole number of blocks, or there are too many.
    Size(usize),
    /// The file is a 2IMG file without blocks in ProDOS order.
    Header,
}

impl fmt::Display for VolumeError {
    /// Explains what is wrong with the image (REQ-DISK-005, REQ-UI-005).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size(size) => write!(
                f,
                "a hard disk image must consist of blocks of {BLOCK_SIZE} bytes, 32 MB at most, \
                 but this one has {size} bytes"
            ),
            Self::Header => write!(f, "the 2IMG file does not hold a volume in ProDOS order"),
        }
    }
}

impl Error for VolumeError {}

/// Offset and bit of the lock in the header of a 2IMG file.
const LOCK_BYTE: usize = 19;
const LOCK_BIT: u8 = 0x80;

/// The contents of a hard disk (REQ-DISK-005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// The whole file, including a header and anything behind the blocks.
    file: Vec<u8>,
    /// Where the blocks are in the file.
    start: usize,
    blocks: u16,
    write_protected: bool,
    /// Whether the data has changed since the host last had it.
    is_changed: bool,
    /// How many blocks have been changed so far.
    changes: u64,
}

impl Volume {
    /// Checks an image file and finds the blocks in it (REQ-DISK-005).
    ///
    /// Files with a 2IMG header are recognised by their first bytes. All others
    /// have to consist of nothing but blocks. A lock in the header makes the
    /// volume write protected.
    ///
    /// # Errors
    ///
    /// Returns [`VolumeError`] if the image cannot be used.
    pub fn new(data: Vec<u8>) -> Result<Self, VolumeError> {
        let mut range = 0..data.len();
        let mut write_protected = false;
        if data.starts_with(b"2IMG") {
            let field = |offset: usize| {
                let bytes = data.get(offset..offset + 4)?;
                let value = u32::from_le_bytes(bytes.try_into().ok()?);
                usize::try_from(value).ok()
            };
            // The header says how the data is ordered, where it starts and how
            // long it is. Some programs leave the length at zero.
            let format = field(12).ok_or(VolumeError::Header)?;
            let start = field(24).ok_or(VolumeError::Header)?;
            let blocks = field(20).ok_or(VolumeError::Header)?;
            if format != 1 || start < HEADER_SIZE {
                return Err(VolumeError::Header);
            }
            let end = blocks
                .checked_mul(BLOCK_SIZE)
                .and_then(|size| start.checked_add(size))
                .ok_or(VolumeError::Header)?;
            if end > data.len() {
                return Err(VolumeError::Header);
            }
            range = start..end;
            write_protected = data[LOCK_BYTE] & LOCK_BIT != 0;
        }
        // Many files hold 65,536 blocks because that is a round number. The last
        // one has no number that fits in 16 bits, so nothing ever uses it.
        let blocks = match range.len() / BLOCK_SIZE {
            count if count == MAX_BLOCKS + 1 => MAX_BLOCKS,
            count => count,
        };
        if !range.len().is_multiple_of(BLOCK_SIZE) || !(1..=MAX_BLOCKS).contains(&blocks) {
            return Err(VolumeError::Size(range.len()));
        }
        Ok(Self {
            file: data,
            start: range.start,
            // The check above makes sure that this fits.
            blocks: blocks as u16,
            write_protected,
            is_changed: false,
            changes: 0,
        })
    }

    /// Returns the number of blocks (REQ-DISK-005).
    pub fn blocks(&self) -> u16 {
        self.blocks
    }

    /// Returns the image as the file it came from, with all changes
    /// (REQ-DISK-004, REQ-DISK-005).
    pub fn as_bytes(&self) -> &[u8] {
        &self.file
    }

    /// Says whether the volume refuses to be written (REQ-DISK-004).
    pub fn is_write_protected(&self) -> bool {
        self.write_protected
    }

    /// Allows or forbids writing (REQ-DISK-004).
    pub fn set_write_protected(&mut self, protected: bool) {
        self.write_protected = protected;
    }

    /// Says whether the host should save the image (REQ-DISK-004).
    pub fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Returns how many blocks have been changed so far (REQ-DISK-004).
    ///
    /// If this number stands still, the program has probably finished, and it is
    /// a good moment to save.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Notes that the host has saved the image (REQ-DISK-004).
    pub fn mark_saved(&mut self) {
        self.is_changed = false;
    }

    /// Returns where a block is in the file, or nothing past the end
    /// (REQ-DISK-005).
    fn place(&self, number: u16) -> Option<Range<usize>> {
        let start = self.start + usize::from(number) * BLOCK_SIZE;
        (number < self.blocks).then_some(start..start + BLOCK_SIZE)
    }

    /// Replaces a block and says whether it exists (REQ-DISK-004,
    /// REQ-DISK-005).
    fn write_block(&mut self, number: u16, bytes: &[u8]) -> bool {
        let Some(place) = self.place(number) else {
            return false;
        };
        let old = &mut self.file[place];
        if old != bytes {
            old.copy_from_slice(bytes);
            self.is_changed = true;
            self.changes += 1;
        }
        true
    }

    /// Returns a block, or nothing past the end (REQ-DISK-005).
    fn block(&self, number: u16) -> Option<&[u8]> {
        self.file.get(self.place(number)?)
    }
}

/// The controller card and its two volumes (REQ-DISK-005).
#[derive(Debug, Clone)]
pub struct HardDisk {
    volumes: [Option<Volume>; 2],
    firmware: Vec<u8>,
    /// Index of the volume that the program has named.
    selected: usize,
    block: u16,
    error: u8,
    /// The next byte of the block to hand out.
    position: usize,
    /// The bytes of a block on their way to the disk, while one is written.
    incoming: Option<Vec<u8>>,
}

impl HardDisk {
    /// Creates a card for a slot, without volumes (REQ-CORE-016,
    /// REQ-DISK-005).
    ///
    /// The firmware contains addresses that depend on the slot, so it is
    /// assembled for it.
    ///
    /// # Panics
    ///
    /// Panics if the firmware has a mistake, which the tests rule out.
    pub fn new(slot: usize) -> Self {
        let source = format!("SLOT = {slot}\n{}", include_str!("../../rom/hard_disk.s"));
        let program =
            assemble(CpuVariant::Nmos6502, &source).expect("the firmware should assemble");
        let mut firmware = program.segments[0].bytes.clone();
        firmware.resize(256, 0);
        // The last bytes describe the card: it has two volumes that can be
        // asked for their size, read, written and formatted, and the driver
        // starts at this offset.
        firmware[0xFE] = 0x1F;
        firmware[0xFF] = program.symbol("driver").expect("it is defined") as u8;
        Self {
            volumes: [None, None],
            firmware,
            selected: 0,
            block: 0,
            error: NO_ERROR,
            position: 0,
            incoming: None,
        }
    }

    /// Connects a volume and returns the one it replaces (REQ-DISK-005).
    ///
    /// # Panics
    ///
    /// Panics if `index` is not 0 or 1.
    pub fn insert(&mut self, index: usize, volume: Volume) -> Option<Volume> {
        self.volumes[index].replace(volume)
    }

    /// Disconnects a volume (REQ-DISK-005).
    ///
    /// # Panics
    ///
    /// Panics if `index` is not 0 or 1.
    pub fn eject(&mut self, index: usize) -> Option<Volume> {
        self.volumes[index].take()
    }

    /// Returns a volume, if there is one (REQ-DISK-005).
    pub fn volume(&self, index: usize) -> Option<&Volume> {
        self.volumes.get(index)?.as_ref()
    }

    /// Returns a volume for saving or protecting it (REQ-DISK-004).
    pub fn volume_mut(&mut self, index: usize) -> Option<&mut Volume> {
        self.volumes.get_mut(index)?.as_mut()
    }

    /// Reads the firmware (REQ-DISK-005).
    ///
    /// Without a first volume the card hides. The machine would otherwise try
    /// to start from it and never get to the floppy drives.
    pub fn read_rom(&self, offset: u8) -> Option<u8> {
        self.volumes[0]
            .as_ref()
            .map(|_| self.firmware[usize::from(offset)])
    }

    /// Accesses one of the card's 16 addresses (REQ-DISK-005).
    ///
    /// `value` is what the processor writes, or nothing for a read.
    pub fn access(&mut self, address: u16, value: Option<u8>) -> Option<u8> {
        let [low, high] = self.block.to_le_bytes();
        match (address & 0x0F, value) {
            (0, Some(unit)) => self.selected = usize::from(unit >> 7),
            (1, Some(value)) => self.block = u16::from_le_bytes([value, high]),
            (2, Some(value)) => self.block = u16::from_le_bytes([low, value]),
            (3, Some(command)) => {
                self.position = 0;
                self.incoming = None;
                self.error = self.execute(command);
            }
            (3, None) => return Some(self.error),
            (4, None) => return Some(self.next_byte()),
            (4, Some(byte)) => self.take_byte(byte),
            (offset @ (5 | 6), None) => {
                let blocks = self.volumes[self.selected]
                    .as_ref()
                    .map_or(0, Volume::blocks);
                return Some(blocks.to_le_bytes()[usize::from(offset - 5)]);
            }
            _ => {}
        }
        None
    }

    /// Checks a command and returns its error number (REQ-DISK-005).
    fn execute(&mut self, command: u8) -> u8 {
        let Some(volume) = &self.volumes[self.selected] else {
            return NO_DEVICE;
        };
        match command {
            0 => NO_ERROR,
            1 if volume.block(self.block).is_some() => NO_ERROR,
            2 | 3 if volume.is_write_protected() => WRITE_PROTECTED,
            2 if volume.block(self.block).is_some() => {
                self.incoming = Some(Vec::with_capacity(BLOCK_SIZE));
                NO_ERROR
            }
            // An image has nothing to prepare. The program that formats a disk
            // writes the empty directory itself.
            3 => NO_ERROR,
            _ => IO_ERROR,
        }
    }

    /// Collects a byte and writes the block once it is complete
    /// (REQ-DISK-004, REQ-DISK-005).
    ///
    /// A block is never half written, even if the program is interrupted.
    fn take_byte(&mut self, byte: u8) {
        let Some(incoming) = &mut self.incoming else {
            return;
        };
        incoming.push(byte);
        if incoming.len() == BLOCK_SIZE {
            if let Some(volume) = &mut self.volumes[self.selected] {
                volume.write_block(self.block, incoming);
            }
            self.incoming = None;
        }
    }

    /// Returns the next byte of the selected block (REQ-DISK-005).
    fn next_byte(&mut self) -> u8 {
        let block = self.volumes[self.selected]
            .as_ref()
            .and_then(|volume| volume.block(self.block));
        let byte = block.map_or(0, |block| block[self.position]);
        self.position = (self.position + 1) % BLOCK_SIZE;
        byte
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the sizes that are accepted and how a header is read
    /// (REQ-DISK-005).
    #[test]
    fn images_are_checked() {
        assert_eq!(Volume::new(vec![0; 1024]).unwrap().blocks(), 2);
        assert_eq!(Volume::new(vec![0; 1 << 25]).unwrap().blocks(), 65_535);
        assert_eq!(Volume::new(vec![0; 700]), Err(VolumeError::Size(700)));
        assert_eq!(Volume::new(Vec::new()), Err(VolumeError::Size(0)));

        let mut image = vec![0; 64 + 512 + 10];
        image[..4].copy_from_slice(b"2IMG");
        image[12] = 1;
        image[20] = 1;
        image[24] = 64;
        image[64] = 0xAB;
        let volume = Volume::new(image.clone()).unwrap();
        assert_eq!((volume.blocks(), volume.block(0).unwrap()[0]), (1, 0xAB));
        assert!(volume.block(1).is_none() && !volume.is_write_protected());
        // The whole file comes back, and the lock is respected.
        assert_eq!(volume.as_bytes(), image);
        image[LOCK_BYTE] = LOCK_BIT;
        assert!(Volume::new(image.clone()).unwrap().is_write_protected());
        // DOS order, and a length that runs past the end of the file.
        image[12] = 0;
        assert_eq!(Volume::new(image.clone()), Err(VolumeError::Header));
        image[12] = 1;
        image[23] = 0xFF;
        assert_eq!(Volume::new(image), Err(VolumeError::Header));
    }

    /// Checks that the firmware identifies itself in every slot and hides
    /// without a volume (REQ-DISK-005).
    #[test]
    fn firmware_is_recognised() {
        for slot in 1..=7 {
            let mut card = HardDisk::new(slot);
            assert_eq!(card.read_rom(1), None);
            card.insert(0, Volume::new(vec![0; 512]).unwrap());
            let bytes = [1, 3, 5, 7].map(|offset| card.read_rom(offset).unwrap());
            assert_eq!(bytes, [0x20, 0x00, 0x03, 0x3C]);
        }
    }
}
