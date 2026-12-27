//! The beginning of a hard disk for files that hold only a file system
//! (REQ-MAC-014).
//!
//! A real disk begins with a list of drivers, a map of its parts and a driver.
//! Without them the ROM ignores the disk. This module makes these blocks, with a
//! driver written for this project.

/// Bytes in a block.
const BLOCK_BYTES: usize = 512;

/// Blocks before the file system. The driver relies on this number.
const FRONT_BLOCKS: usize = 64;

/// Bytes before the file system.
pub const FRONT_BYTES: usize = FRONT_BLOCKS * BLOCK_BYTES;

/// Where the driver begins.
const DRIVER_BLOCK: usize = 32;

/// The driver, made from `driver/driver.s`.
const DRIVER: &[u8] = include_bytes!("../driver/driver.bin");

/// Where the driver keeps the size of the file system.
const SIZE_PLACE: usize = 4;

/// Says whether data is a file system that the Macintosh Plus can read from a
/// hard disk (REQ-MAC-014).
pub fn is_volume(data: &[u8]) -> bool {
    data.get(2 * BLOCK_BYTES..)
        .is_some_and(|block| block.starts_with(b"BD"))
}

/// Makes the blocks that come before a file system (REQ-MAC-014).
pub fn front(volume_bytes: usize) -> Vec<u8> {
    let blocks = (volume_bytes / BLOCK_BYTES) as u32;
    let driver_blocks = DRIVER.len().div_ceil(BLOCK_BYTES) as u32;
    let mut front = vec![0; FRONT_BYTES];
    let mut put = |place: usize, bytes: &[u8]| {
        front[place..place + bytes.len()].copy_from_slice(bytes);
    };

    // The list of drivers with its only entry.
    put(0, b"ER");
    put(2, &(BLOCK_BYTES as u16).to_be_bytes());
    put(4, &(blocks + FRONT_BLOCKS as u32).to_be_bytes());
    put(16, &1u16.to_be_bytes());
    put(18, &(DRIVER_BLOCK as u32).to_be_bytes());
    put(22, &(driver_blocks as u16).to_be_bytes());
    put(24, &1u16.to_be_bytes());

    // The map lists itself as well.
    let parts: [(&[u8], &[u8], u32, u32); 3] = [
        (b"Apple", b"Apple_partition_map", 1, DRIVER_BLOCK as u32 - 1),
        (
            b"Macintosh",
            b"Apple_Driver",
            DRIVER_BLOCK as u32,
            (FRONT_BLOCKS - DRIVER_BLOCK) as u32,
        ),
        (b"RustApple", b"Apple_HFS", FRONT_BLOCKS as u32, blocks),
    ];
    for (index, (name, kind, start, length)) in parts.into_iter().enumerate() {
        let entry = (index + 1) * BLOCK_BYTES;
        put(entry, b"PM");
        put(entry + 4, &(parts.len() as u32).to_be_bytes());
        put(entry + 8, &start.to_be_bytes());
        put(entry + 12, &length.to_be_bytes());
        put(entry + 16, name);
        put(entry + 48, kind);
        put(entry + 84, &length.to_be_bytes());
        // Valid, in use, readable and writable.
        put(entry + 88, &0x33u32.to_be_bytes());
    }

    let driver = DRIVER_BLOCK * BLOCK_BYTES;
    put(driver, DRIVER);
    put(driver + SIZE_PLACE, &blocks.to_be_bytes());
    front
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the ROM finds the driver and the driver finds the file system
    /// (REQ-MAC-014).
    #[test]
    fn front_leads_to_the_volume() {
        let front = front(100 * BLOCK_BYTES);
        assert_eq!(front.len(), FRONT_BYTES);
        assert_eq!(front[18..22], [0, 0, 0, DRIVER_BLOCK as u8]);
        let driver = &front[DRIVER_BLOCK * BLOCK_BYTES..];
        assert_eq!(driver[SIZE_PLACE..SIZE_PLACE + 4], [0, 0, 0, 100]);
        // The driver starts with a jump over that number.
        assert_eq!(driver[..2], [0x60, 0x06]);
        let entry = &front[3 * BLOCK_BYTES..];
        assert_eq!(
            (&entry[..2], &entry[8..12]),
            (&b"PM"[..], &[0, 0, 0, 64][..])
        );
        assert!(entry[48..].starts_with(b"Apple_HFS"));
    }
}
