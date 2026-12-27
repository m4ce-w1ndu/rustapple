//! Images of floppy disks with 400 or 800 KB (REQ-MAC-012).

use std::error::Error;
use std::fmt;

use crate::gcr::{SECTOR_BYTES, TAG_BYTES, decode_track, encode_track};

/// Tracks on each side.
pub const TRACKS: usize = 80;
/// Sectors on one side of a disk.
const SECTORS_PER_SIDE: usize = 800;
/// The size of the contents of one side.
const SIDE_BYTES: usize = SECTORS_PER_SIDE * SECTOR_BYTES;

/// The header of an image made by Disk Copy 4.2.
const HEADER_BYTES: usize = 84;
/// Where the header has the sizes and the checksums of the contents and tags.
const DATA_SIZE: usize = 0x40;
const TAG_SIZE: usize = 0x44;
const DATA_SUM: usize = 0x48;
const TAG_SUM: usize = 0x4C;
/// Where the header has a number that is always the same.
const MAGIC: usize = 0x52;

/// Why a file cannot be used as a floppy disk (REQ-MAC-012).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloppyError(usize);

impl fmt::Display for FloppyError {
    /// Explains the problem to the user (REQ-MAC-012).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a Macintosh Plus floppy disk has 400 or 800 KB, which does not fit {} bytes",
            self.0
        )
    }
}

impl Error for FloppyError {}

/// A floppy disk (REQ-MAC-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Floppy {
    data: Vec<u8>,
    /// The bytes that the system keeps for each sector.
    tags: Vec<u8>,
    /// The header if the image has one.
    header: Option<Vec<u8>>,
    /// Whether programs are kept from writing.
    pub is_protected: bool,
    /// Whether it differs from its file.
    pub is_changed: bool,
}

/// Returns the number of sectors on a track. The outer ones are longer
/// (REQ-MAC-012).
pub fn sectors_on(track: usize) -> usize {
    12 - track / 16
}

/// Returns the first sector of a track, counted on one side
/// (REQ-MAC-012).
fn first_sector(track: usize) -> usize {
    (0..track).map(sectors_on).sum()
}

/// Reads a number from a header (REQ-MAC-012).
fn number(data: &[u8], offset: usize) -> usize {
    data[offset..offset + 4]
        .iter()
        .fold(0, |value, byte| value << 8 | usize::from(*byte))
}

/// Calculates the checksum of Disk Copy (REQ-MAC-012).
fn checksum(data: &[u8]) -> u32 {
    data.as_chunks::<2>().0.iter().fold(0, |sum: u32, word| {
        sum.wrapping_add(u16::from_be_bytes(*word).into())
            .rotate_right(1)
    })
}

impl Floppy {
    /// Reads an image, either the plain contents or a file from Disk Copy 4.2
    /// (REQ-MAC-012).
    ///
    /// # Errors
    ///
    /// Returns an error if the size does not fit a disk.
    pub fn from_image(mut image: Vec<u8>) -> Result<Self, FloppyError> {
        let size = image.len();
        let mut header = None;
        let mut tags = Vec::new();
        if size > HEADER_BYTES && image[MAGIC..MAGIC + 2] == [1, 0] {
            let (data_size, tag_size) = (number(&image, DATA_SIZE), number(&image, TAG_SIZE));
            if size
                >= HEADER_BYTES
                    .saturating_add(data_size)
                    .saturating_add(tag_size)
            {
                header = Some(image.drain(..HEADER_BYTES).collect());
                tags = image.split_off(data_size);
                tags.truncate(tag_size);
            }
        }
        if ![SIDE_BYTES, 2 * SIDE_BYTES].contains(&image.len()) {
            return Err(FloppyError(size));
        }
        tags.resize(image.len() / SECTOR_BYTES * TAG_BYTES, 0);
        Ok(Self {
            data: image,
            tags,
            header,
            is_protected: false,
            is_changed: false,
        })
    }

    /// Returns the file for the disk, in the format that it came in
    /// (REQ-MAC-012).
    pub fn to_image(&self) -> Vec<u8> {
        let Some(mut image) = self.header.clone() else {
            return self.data.clone();
        };
        let tag_size = number(&image, TAG_SIZE).min(self.tags.len());
        let tags = &self.tags[..tag_size];
        image[DATA_SUM..DATA_SUM + 4].copy_from_slice(&checksum(&self.data).to_be_bytes());
        // Disk Copy leaves the first tag out.
        let sum = checksum(tags.get(TAG_BYTES..).unwrap_or_default());
        image[TAG_SUM..TAG_SUM + 4].copy_from_slice(&sum.to_be_bytes());
        image.extend(&self.data);
        image.extend(tags);
        image
    }

    /// Returns the number of sides (REQ-MAC-012).
    pub fn sides(&self) -> usize {
        self.data.len() / SIDE_BYTES
    }

    /// Returns the place of a sector in the image (REQ-MAC-012).
    fn place(&self, track: usize, side: usize, sector: usize) -> usize {
        first_sector(track) * self.sides() + side * sectors_on(track) + sector
    }

    /// Returns what the head reads from a track. A side without data only gives
    /// noise (REQ-MAC-012).
    pub fn read_track(&self, track: usize, side: usize) -> Vec<u8> {
        if side >= self.sides() {
            return vec![0xFF; 8_000];
        }
        encode_track(track, side, self.sides(), sectors_on(track), |sector| {
            let place = self.place(track, side, sector);
            (
                &self.tags[place * TAG_BYTES..][..TAG_BYTES],
                &self.data[place * SECTOR_BYTES..][..SECTOR_BYTES],
            )
        })
    }

    /// Takes over the sectors that are on a track after writing
    /// (REQ-MAC-012).
    pub fn write_track(&mut self, track: usize, side: usize, bytes: &[u8]) {
        if side >= self.sides() || self.is_protected {
            return;
        }
        for sector in decode_track(bytes) {
            if sector.number >= sectors_on(track) {
                continue;
            }
            let place = self.place(track, side, sector.number);
            let data = &mut self.data[place * SECTOR_BYTES..][..SECTOR_BYTES];
            let tag = &mut self.tags[place * TAG_BYTES..][..TAG_BYTES];
            if *data != sector.data || *tag != sector.tag {
                data.copy_from_slice(&sector.data);
                tag.copy_from_slice(&sector.tag);
                self.is_changed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks both sizes, both formats and the way through a track
    /// (REQ-MAC-012).
    #[test]
    fn images_are_read_and_written() {
        assert!(Floppy::from_image(vec![0; 1_000]).is_err());
        assert_eq!(first_sector(TRACKS), SECTORS_PER_SIDE);
        for sides in [1, 2] {
            let image: Vec<u8> = (0..sides * SIDE_BYTES).map(|i| (i / 300) as u8).collect();
            let mut disk = Floppy::from_image(image.clone()).unwrap();
            assert_eq!(disk.sides(), sides);
            let last = disk.read_track(79, sides - 1);
            disk.write_track(79, sides - 1, &last);
            assert!(!disk.is_changed);
            let first = disk.read_track(0, 0);
            disk.write_track(79, sides - 1, &first);
            assert!(disk.is_changed);
            let saved = disk.to_image();
            assert_eq!(
                saved[saved.len() - 8 * SECTOR_BYTES..],
                image[..8 * SECTOR_BYTES]
            );
        }

        let mut file = vec![0; HEADER_BYTES];
        file[DATA_SIZE..DATA_SIZE + 4].copy_from_slice(&(SIDE_BYTES as u32).to_be_bytes());
        file[TAG_SIZE..TAG_SIZE + 4].copy_from_slice(&9_600_u32.to_be_bytes());
        file[MAGIC] = 1;
        file.resize(HEADER_BYTES + SIDE_BYTES + 9_600, 0);
        assert_eq!(Floppy::from_image(file.clone()).unwrap().to_image(), file);
    }
}
