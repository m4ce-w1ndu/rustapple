//! Disk images and drives.

mod encoding;

use std::error::Error;
use std::fmt;

use encoding::encode_track;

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
        Ok(Self { format, data })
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
    /// Index of the byte under the head.
    position: usize,
}

impl DiskDrive {
    /// Inserts a disk and returns the one it replaces, if any
    /// (REQ-DISK-002).
    pub fn insert(&mut self, disk: DiskImage) -> Option<DiskImage> {
        self.track.clear();
        self.disk.replace(disk)
    }

    /// Takes the disk out and returns it, leaving the drive empty
    /// (REQ-DISK-002, REQ-DISK-004).
    pub fn eject(&mut self) -> Option<DiskImage> {
        self.track.clear();
        self.disk.take()
    }

    /// Returns the inserted disk, if any (REQ-DISK-002).
    pub fn disk(&self) -> Option<&DiskImage> {
        self.disk.as_ref()
    }

    /// Moves the head after a change of the stepper magnets (REQ-DISK-003).
    ///
    /// `magnets` has one bit for each of the four magnets. They sit half a
    /// track apart, and the head moves towards one that is next to it. With
    /// magnets on both sides, or none, it stays where it is.
    #[allow(dead_code)]
    fn step(&mut self, magnets: u8) {
        let is_on = |position: u8| magnets & 1 << (position % 4) != 0;
        let inward = is_on(self.half_track + 1);
        // Adding three is the same as going back one, without going below zero.
        let outward = is_on(self.half_track + 3);
        let previous = self.half_track;
        if inward && !outward && self.half_track < LAST_HALF_TRACK {
            self.half_track += 1;
        } else if outward && !inward {
            // At track zero the head hits a stop.
            self.half_track = self.half_track.saturating_sub(1);
        }
        if self.half_track / 2 != previous / 2 {
            self.track.clear();
        }
    }

    /// Turns the disk by one byte and returns what is under the head
    /// (REQ-DISK-003).
    #[allow(dead_code)]
    fn next_byte(&mut self) -> Option<u8> {
        let disk = self.disk.as_ref()?;
        if self.track.is_empty() {
            self.track = disk.track(usize::from(self.half_track / 2));
        }
        // Tracks can differ in length, so the position may be past the end.
        self.position = (self.position + 1) % self.track.len();
        Some(self.track[self.position])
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
