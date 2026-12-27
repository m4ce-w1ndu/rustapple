//! Disk images and drives.

use std::error::Error;
use std::fmt;

/// Tracks on a standard 5.25 inch disk.
const TRACKS: usize = 35;

/// Bytes in one track of a sector image: 16 sectors of 256 bytes.
const SECTOR_TRACK_SIZE: usize = 16 * 256;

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
}

/// One disk drive, which may hold a disk (REQ-DISK-002).
///
/// The head position and motor belong here too, and will be added with the
/// controller that moves them (REQ-DISK-003).
#[derive(Debug, Clone, Default)]
pub struct DiskDrive {
    disk: Option<DiskImage>,
}

impl DiskDrive {
    /// Inserts a disk and returns the one it replaces, if any
    /// (REQ-DISK-002).
    pub fn insert(&mut self, disk: DiskImage) -> Option<DiskImage> {
        self.disk.replace(disk)
    }

    /// Takes the disk out and returns it, leaving the drive empty
    /// (REQ-DISK-002, REQ-DISK-004).
    pub fn eject(&mut self) -> Option<DiskImage> {
        self.disk.take()
    }

    /// Returns the inserted disk, if any (REQ-DISK-002).
    pub fn disk(&self) -> Option<&DiskImage> {
        self.disk.as_ref()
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
}
