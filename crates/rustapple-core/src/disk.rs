//! Disk images and drives.

pub mod controller;
mod encoding;
pub mod hard_disk;

use std::error::Error;
use std::fmt;

use encoding::{decode_track, encode_track};

/// Tracks on a standard 5.25 inch disk.
const TRACKS: usize = 35;

/// Sectors on each track.
const SECTORS: usize = 16;

/// Bytes in a sector.
const SECTOR_SIZE: usize = 256;

/// Bytes in one track of a sector image.
const SECTOR_TRACK_SIZE: usize = SECTORS * SECTOR_SIZE;

/// Where DOS 3.3 keeps each sector of a track in an image.
///
/// Sectors that a program reads in sequence are spread out on the disk, to
/// give the program time to handle one before the next arrives.
const DOS_ORDER: [u8; SECTORS] = [0, 7, 14, 6, 13, 5, 12, 4, 11, 3, 10, 2, 9, 1, 8, 15];

/// Where ProDOS keeps each sector of a track in an image.
const PRODOS_ORDER: [u8; SECTORS] = [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15];

/// Bytes in one track of a nibble image.
const NIBBLE_TRACK_SIZE: usize = 6656;

/// The layout of a disk image file (REQ-DISK-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskFormat {
    /// Decoded sectors in DOS 3.3 order.
    DosOrder,
    /// Decoded sectors in ProDOS order.
    ProDosOrder,
    /// Encoded bytes as the drive head reads them.
    Nibble,
}

impl DiskFormat {
    /// Finds the format for a file name extension, ignoring case
    /// (REQ-DISK-001).
    ///
    /// A `.dsk` file does not say which sector order it uses. DOS order is by
    /// far the most common, so it is assumed.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "dsk" | "do" => Some(Self::DosOrder),
            "po" => Some(Self::ProDosOrder),
            "nib" => Some(Self::Nibble),
            _ => None,
        }
    }

    /// Returns the exact size of an image in this format (REQ-DISK-001).
    pub fn image_size(self) -> usize {
        match self {
            Self::DosOrder | Self::ProDosOrder => TRACKS * SECTOR_TRACK_SIZE,
            Self::Nibble => TRACKS * NIBBLE_TRACK_SIZE,
        }
    }
}

/// The reason a disk image was refused (REQ-DISK-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSizeError {
    /// Size the format requires, in bytes.
    pub expected: usize,
    /// Size of the refused image, in bytes.
    pub actual: usize,
}

impl fmt::Display for DiskSizeError {
    /// Explains the size mismatch in plain words (REQ-DISK-001).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the disk image must be {} bytes, but this one has {}",
            self.expected, self.actual
        )
    }
}

impl Error for DiskSizeError {}

/// The contents of one disk (REQ-DISK-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskImage {
    format: DiskFormat,
    data: Vec<u8>,
    write_protected: bool,
    /// Whether the data has changed since the host last had it.
    is_changed: bool,
    /// The tracks that hold something this format cannot store, one bit each.
    lost_tracks: u64,
}

impl DiskImage {
    /// Checks and wraps the bytes of an image file (REQ-DISK-001).
    ///
    /// # Errors
    ///
    /// Returns [`DiskSizeError`] if the size does not fit the format.
    pub fn new(format: DiskFormat, data: Vec<u8>) -> Result<Self, DiskSizeError> {
        let expected = format.image_size();
        if data.len() != expected {
            return Err(DiskSizeError {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            format,
            data,
            write_protected: false,
            is_changed: false,
            lost_tracks: 0,
        })
    }

    /// Returns the layout of the image (REQ-DISK-001).
    pub fn format(&self) -> DiskFormat {
        self.format
    }

    /// Returns the image in the same layout as its file (REQ-DISK-001,
    /// REQ-DISK-004).
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Says whether the disk refuses to be written (REQ-DISK-004).
    pub fn is_write_protected(&self) -> bool {
        self.write_protected
    }

    /// Covers or opens the notch that allows writing (REQ-DISK-004).
    pub fn set_write_protected(&mut self, protected: bool) {
        self.write_protected = protected;
    }

    /// Says whether the host should save the image (REQ-DISK-004).
    pub fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Notes that the host has saved the image (REQ-DISK-004).
    pub fn mark_saved(&mut self) {
        self.is_changed = false;
    }

    /// Says whether a program has written something that a sector image cannot
    /// hold, such as a copy-protected track (REQ-DISK-004).
    pub fn has_lost_data(&self) -> bool {
        self.lost_tracks != 0
    }

    /// Takes over a track that has been written (REQ-DISK-004).
    ///
    /// For sector images the track is decoded. Sectors that cannot be read keep
    /// their old contents, since the image has no way to store the raw bytes.
    fn store_track(&mut self, track: usize, bytes: &[u8]) {
        let size = self.data.len() / TRACKS;
        let data = &mut self.data[track * size..(track + 1) * size];
        let order = match self.format {
            DiskFormat::DosOrder => &DOS_ORDER,
            DiskFormat::ProDosOrder => &PRODOS_ORDER,
            DiskFormat::Nibble => {
                if data != bytes {
                    data.copy_from_slice(bytes);
                    self.is_changed = true;
                }
                return;
            }
        };
        // A program may still be in the middle of the track. When it is done,
        // the track is stored again and the mark disappears.
        self.lost_tracks &= !(1 << track);
        for (sector, place) in decode_track(track as u8, bytes).iter().zip(order) {
            let Some(sector) = sector else {
                self.lost_tracks |= 1 << track;
                continue;
            };
            let start = usize::from(*place) * SECTOR_SIZE;
            let old = &mut data[start..start + SECTOR_SIZE];
            if old != sector {
                old.copy_from_slice(sector);
                self.is_changed = true;
            }
        }
    }

    /// Returns a track as the bytes that pass under the drive head
    /// (REQ-DISK-001, REQ-DISK-003).
    ///
    /// # Panics
    ///
    /// Panics if the disk has no such track.
    pub fn track(&self, track: usize) -> Vec<u8> {
        assert!(track < TRACKS, "track outside the disk");
        let size = self.data.len() / TRACKS;
        let data = &self.data[track * size..(track + 1) * size];
        match self.format {
            DiskFormat::DosOrder => encode_track(track as u8, data, &DOS_ORDER),
            DiskFormat::ProDosOrder => encode_track(track as u8, data, &PRODOS_ORDER),
            DiskFormat::Nibble => data.to_vec(),
        }
    }
}

/// How far behind the head an old marker is looked for, in bytes.
const MARKER_REACH: usize = 24;

/// The innermost position of the head, in half tracks.
const LAST_HALF_TRACK: u8 = (TRACKS as u8 - 1) * 2;

/// One disk drive, which may hold a disk (REQ-DISK-002, REQ-DISK-003).
#[derive(Debug, Clone, Default)]
pub struct DiskDrive {
    disk: Option<DiskImage>,
    /// Position of the head. Software uses every second one.
    half_track: u8,
    /// The encoded track under the head, or empty if it has to be read again.
    track: Vec<u8>,
    /// Whether the track has been written and the image does not know it yet.
    track_changed: bool,
    /// Index of the byte under the head.
    position: usize,
}

impl DiskDrive {
    /// Inserts a disk and returns the one it replaces, if any
    /// (REQ-DISK-002).
    pub fn insert(&mut self, disk: DiskImage) -> Option<DiskImage> {
        self.leave_track();
        self.disk.replace(disk)
    }

    /// Takes the disk out and returns it, leaving the drive empty
    /// (REQ-DISK-002, REQ-DISK-004).
    pub fn eject(&mut self) -> Option<DiskImage> {
        self.leave_track();
        self.disk.take()
    }

    /// Returns the inserted disk, if any (REQ-DISK-002).
    pub fn disk(&self) -> Option<&DiskImage> {
        self.disk.as_ref()
    }

    /// Returns the inserted disk with everything that has been written so far
    /// (REQ-DISK-002, REQ-DISK-004).
    pub fn disk_mut(&mut self) -> Option<&mut DiskImage> {
        self.store_track();
        self.disk.as_mut()
    }

    /// Brings the image up to date with the track under the head
    /// (REQ-DISK-004).
    ///
    /// The track itself stays as it was written, because the program may be in
    /// the middle of it.
    fn store_track(&mut self) {
        if !std::mem::take(&mut self.track_changed) {
            return;
        }
        if let Some(disk) = &mut self.disk {
            disk.store_track(usize::from(self.half_track / 2), &self.track);
        }
    }

    /// Stores the track and forgets it, so that it is read again
    /// (REQ-DISK-003, REQ-DISK-004).
    fn leave_track(&mut self) {
        self.store_track();
        self.track.clear();
    }

    /// Says whether the disk refuses to be written (REQ-DISK-004).
    fn is_write_protected(&self) -> bool {
        self.disk.as_ref().is_none_or(DiskImage::is_write_protected)
    }

    /// Moves the head after a change of the stepper magnets (REQ-DISK-003).
    ///
    /// `magnets` has one bit for each of the four magnets. They sit half a
    /// track apart, and the head moves towards one that is next to it. With
    /// magnets on both sides, or none, it stays where it is.
    fn step(&mut self, magnets: u8) {
        let is_on = |position: u8| magnets & 1 << (position % 4) != 0;
        let inward = is_on(self.half_track + 1);
        // Adding three is the same as going back one, without going below zero.
        let outward = is_on(self.half_track + 3);
        let previous = self.half_track;
        let mut position = previous;
        if inward && !outward && self.half_track < LAST_HALF_TRACK {
            position += 1;
        } else if outward && !inward {
            // At track zero the head hits a stop.
            position = position.saturating_sub(1);
        }
        if position / 2 != previous / 2 {
            // What was written belongs to the old track.
            self.leave_track();
        }
        self.half_track = position;
    }

    /// Turns the disk by one byte and returns what is under the head
    /// (REQ-DISK-003).
    fn next_byte(&mut self) -> Option<u8> {
        self.turn()?;
        Some(self.track[self.position])
    }

    /// Moves the head to the next byte, unless there is no disk
    /// (REQ-DISK-003).
    fn turn(&mut self) -> Option<()> {
        let disk = self.disk.as_ref()?;
        if self.track.is_empty() {
            self.track = disk.track(usize::from(self.half_track / 2));
        }
        // Tracks can differ in length, so the position may be past the end.
        self.position = (self.position + 1) % self.track.len();
        Some(())
    }

    /// Turns the disk by one byte and writes it (REQ-DISK-004).
    ///
    /// A protected disk turns as well but keeps its contents.
    fn write_byte(&mut self, byte: u8) {
        if self.turn().is_some() && !self.is_write_protected() {
            self.track[self.position] = byte;
            self.track_changed = true;
        }
    }

    /// Erases the start of a sector's data shortly before the head
    /// (REQ-DISK-004).
    ///
    /// Programs rewrite the data of a sector right behind its header. On a real
    /// disk they always hit the same place. Here the head can be a few bytes
    /// late, since it moves in whole bytes, and the old start marker would
    /// survive in front of the new one.
    fn erase_old_marker(&mut self) {
        let length = self.track.len();
        if length < MARKER_REACH || self.is_write_protected() {
            return;
        }
        let marker = [0xD5, 0xAA, 0xAD];
        let at = |back: usize| (self.position + length - back) % length;
        let found = (2..MARKER_REACH)
            .find(|back| (0..3).all(|index| self.track[at(back - index)] == marker[index]));
        if let Some(found) = found {
            for place in (0..=found).map(at) {
                self.track[place] = 0xFF;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the recognised extensions and the image sizes (REQ-DISK-001).
    #[test]
    fn formats_are_found_by_extension() {
        for (extension, format, size) in [
            ("dsk", DiskFormat::DosOrder, 143_360),
            ("DO", DiskFormat::DosOrder, 143_360),
            ("po", DiskFormat::ProDosOrder, 143_360),
            ("nib", DiskFormat::Nibble, 232_960),
        ] {
            assert_eq!(DiskFormat::from_extension(extension), Some(format));
            assert_eq!(format.image_size(), size);
        }
        assert_eq!(DiskFormat::from_extension("txt"), None);
    }

    /// Checks that only an image of the right size is accepted
    /// (REQ-DISK-001).
    #[test]
    fn image_size_is_checked() {
        assert!(DiskImage::new(DiskFormat::DosOrder, vec![0; 143_360]).is_ok());
        assert_eq!(
            DiskImage::new(DiskFormat::Nibble, vec![0; 143_360]),
            Err(DiskSizeError {
                expected: 232_960,
                actual: 143_360,
            })
        );
    }

    /// Checks that a written track ends up in the image when the head leaves,
    /// for each format, and that protection holds (REQ-DISK-004).
    #[test]
    fn written_tracks_reach_the_image() {
        for format in [
            DiskFormat::DosOrder,
            DiskFormat::ProDosOrder,
            DiskFormat::Nibble,
        ] {
            let old = DiskImage::new(format, vec![0; format.image_size()]).unwrap();
            let new = DiskImage::new(format, vec![0xD6; format.image_size()]).unwrap();
            for protected in [false, true] {
                let mut drive = DiskDrive::default();
                let mut disk = old.clone();
                disk.set_write_protected(protected);
                drive.insert(disk);
                for byte in new.track(0) {
                    drive.write_byte(byte);
                }
                // On to track one.
                drive.step(0b0010);
                drive.step(0b0100);
                assert_eq!(drive.half_track, 2);
                let disk = drive.eject().unwrap();
                assert_eq!(disk.is_changed(), !protected);
                assert!(!disk.has_lost_data());
                let expected = if protected { 0 } else { 0xD6 };
                assert_eq!(disk.as_bytes()[..4096], [expected; 4096]);
                assert_eq!(disk.as_bytes()[format.image_size() - 1], 0);
            }
        }
    }

    /// Checks that a track without sectors is reported and changes nothing
    /// (REQ-DISK-004).
    #[test]
    fn unreadable_tracks_are_reported() {
        let image = DiskImage::new(DiskFormat::DosOrder, vec![7; 143_360]).unwrap();
        let mut drive = DiskDrive::default();
        drive.insert(image);
        for _ in 0..7000 {
            drive.write_byte(0xFF);
        }
        let disk = drive.disk_mut().unwrap();
        assert!(disk.has_lost_data() && !disk.is_changed());
    }

    /// Checks inserting, replacing and ejecting a disk (REQ-DISK-002).
    #[test]
    fn drive_gives_back_its_disk() {
        let first = DiskImage::new(DiskFormat::DosOrder, vec![1; 143_360]).unwrap();
        let second = DiskImage::new(DiskFormat::DosOrder, vec![2; 143_360]).unwrap();
        let mut drive = DiskDrive::default();

        assert_eq!(drive.insert(first.clone()), None);
        assert_eq!(drive.insert(second.clone()), Some(first));
        assert_eq!(drive.disk(), Some(&second));
        assert_eq!(drive.eject(), Some(second));
        assert_eq!(drive.disk(), None);
    }

    /// Checks that nibble images are used as they are and sector images are
    /// encoded to a realistic length (REQ-DISK-003).
    #[test]
    fn tracks_match_the_format() {
        let mut data = vec![0xFF; 232_960];
        data[NIBBLE_TRACK_SIZE] = 0xD5;
        let nibble = DiskImage::new(DiskFormat::Nibble, data).unwrap();
        assert_eq!(nibble.track(1)[0], 0xD5);

        // At 300 turns a minute a track has room for about 6,380 disk bytes.
        let sectors = DiskImage::new(DiskFormat::DosOrder, vec![0; 143_360]).unwrap();
        assert!((6_200..6_500).contains(&sectors.track(0).len()));
    }

    /// Checks that switching the magnets in turn moves the head both ways and
    /// that it stops at track zero (REQ-DISK-003).
    #[test]
    fn head_follows_the_magnets() {
        let mut drive = DiskDrive::default();
        for magnet in [1, 2, 3, 0] {
            drive.step(1 << magnet);
        }
        assert_eq!(drive.half_track, 4);
        for magnet in [3, 2, 1, 0, 3, 2] {
            drive.step(1 << magnet);
        }
        assert_eq!(drive.half_track, 0);
    }

    /// Checks that the disk comes round again and that an empty drive reads
    /// nothing (REQ-DISK-003).
    #[test]
    fn disk_turns_under_the_head() {
        let mut drive = DiskDrive::default();
        assert_eq!(drive.next_byte(), None);
        let data = (0..232_960).map(|index| (index % 251) as u8).collect();
        drive.insert(DiskImage::new(DiskFormat::Nibble, data).unwrap());
        let first = drive.next_byte();
        for _ in 1..NIBBLE_TRACK_SIZE {
            drive.next_byte();
        }
        assert_eq!(drive.next_byte(), first);
    }
}
