//! Reads disk images and ROMs from files and tells them apart.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use rustapple_core::disk::controller::BOOT_ROM_SIZE;
use rustapple_core::disk::hard_disk::{Volume, VolumeError};
use rustapple_core::disk::{DiskFormat, DiskImage, DiskSizeError};
use rustapple_core::rom::SystemRom;

/// The largest file worth reading.
///
/// A hard disk of 32 MB with a header comes closest.
const MAX_FILE_SIZE: u64 = 33 * 1024 * 1024;

/// The contents of a file the emulator can use (REQ-CORE-005, REQ-UI-004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    /// A disk for one of the drives.
    Disk(DiskImage),
    /// A volume for the hard disk controller.
    Volume(Volume),
    /// The system ROM of any supported model.
    SystemRom(SystemRom),
    /// The boot ROM of the Disk II controller.
    DiskRom(Vec<u8>),
}

/// The reason a file could not be used (REQ-UI-005).
#[derive(Debug)]
pub enum MediaError {
    /// The file could not be read.
    Unreadable(io::Error),
    /// The file has a disk image's name but the wrong size.
    BadDisk(DiskSizeError),
    /// The file has a hard disk image's name but cannot be one.
    BadVolume(VolumeError),
    /// The file is none of the supported kinds.
    Unknown,
}

impl fmt::Display for MediaError {
    /// Explains the problem for the status bar (REQ-UI-005).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "it could not be read ({error})"),
            Self::BadDisk(error) => write!(f, "{error}"),
            Self::BadVolume(error) => write!(f, "{error}"),
            Self::Unknown => write!(
                f,
                "it is not a disk image, a 12K or 16K system ROM or a \
                 {BOOT_ROM_SIZE} byte Disk II ROM"
            ),
        }
    }
}

impl std::error::Error for MediaError {}

/// Reads a file and finds out what it is (REQ-CORE-005, REQ-DISK-001,
/// REQ-DISK-005, REQ-UI-004).
///
/// Disk images are known by their extension. A `.po` file can hold either kind
/// of disk, so there the size of a floppy disk decides. ROM files have no common
/// extension, but the two kinds differ in size.
///
/// # Errors
///
/// Returns [`MediaError`] if the file cannot be read or used.
pub fn read_media(path: &Path) -> Result<Media, MediaError> {
    let metadata = fs::metadata(path).map_err(MediaError::Unreadable)?;
    if metadata.len() > MAX_FILE_SIZE {
        return Err(MediaError::Unknown);
    }
    let data = fs::read(path).map_err(MediaError::Unreadable)?;
    let mut media = recognise(path, data)?;
    // A file that must not be changed behaves like a disk without a notch.
    if metadata.permissions().readonly() {
        match &mut media {
            Media::Disk(disk) => disk.set_write_protected(true),
            Media::Volume(volume) => volume.set_write_protected(true),
            Media::SystemRom(_) | Media::DiskRom(_) => {}
        }
    }
    Ok(media)
}

/// Finds out what the contents of a file are (REQ-CORE-005, REQ-DISK-001,
/// REQ-DISK-005, REQ-UI-004).
fn recognise(path: &Path, data: Vec<u8>) -> Result<Media, MediaError> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let is_floppy_size = data.len() == DiskFormat::ProDosOrder.image_size();
    let is_volume = extension.is_some_and(|extension| {
        ["hdv", "2mg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
            || extension.eq_ignore_ascii_case("po") && !is_floppy_size
    });
    if is_volume {
        return Volume::new(data)
            .map(Media::Volume)
            .map_err(MediaError::BadVolume);
    }
    if let Some(format) = extension.and_then(DiskFormat::from_extension) {
        return DiskImage::new(format, data)
            .map(Media::Disk)
            .map_err(MediaError::BadDisk);
    }
    if data.len() == BOOT_ROM_SIZE {
        return Ok(Media::DiskRom(data));
    }
    SystemRom::from_image(&data)
        .map(Media::SystemRom)
        .map_err(|_| MediaError::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a file of zeros, reads it as media and deletes it again
    /// (REQ-MAINT-002).
    fn read_zeros(name: &str, size: usize) -> Result<Media, MediaError> {
        let name = format!("rustapple-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::write(&path, vec![0; size]).unwrap();
        let media = read_media(&path);
        fs::remove_file(&path).unwrap();
        media
    }

    /// Checks that each kind of file is recognised (REQ-UI-004).
    #[test]
    fn files_are_recognised() {
        assert!(matches!(read_zeros("a.DSK", 143_360), Ok(Media::Disk(_))));
        assert!(matches!(
            read_zeros("b.rom", 12_288),
            Ok(Media::SystemRom(_))
        ));
        assert!(matches!(read_zeros("c.bin", 256), Ok(Media::DiskRom(_))));
    }

    /// Checks the three kinds of failure (REQ-UI-005).
    #[test]
    fn unusable_files_are_explained() {
        assert!(matches!(
            read_zeros("d.dsk", 100),
            Err(MediaError::BadDisk(_))
        ));
        assert!(matches!(read_zeros("e.txt", 100), Err(MediaError::Unknown)));
        assert!(matches!(
            read_media(Path::new("/no/such/file")),
            Err(MediaError::Unreadable(_))
        ));
    }
}
