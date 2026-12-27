//! Disk images and drives.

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
}
