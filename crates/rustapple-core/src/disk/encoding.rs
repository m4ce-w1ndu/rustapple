//! The byte patterns that DOS 3.3 and ProDOS record on a disk.
//!
//! The drive finds its place on a track only through the data itself, so
//! plain bytes cannot be recorded as they are. Each sector is written as
//! "disk bytes" that always start with a one bit and never have more than two
//! zero bits in a row, between markers that cannot occur in data.

use super::{SECTOR_SIZE, SECTORS};

/// The volume number written in every sector header. DOS uses 254 by default.
const VOLUME: u8 = 254;

/// The disk bytes that stand for the 64 possible six-bit values.
const DISK_BYTES: [u8; 64] = disk_bytes();

/// Finds the disk bytes from the limits of the drive (REQ-DISK-003,
/// REQ-MAINT-005).
///
/// The electronics need a one in bit 7, two neighbouring ones somewhere in the
/// other bits, and at most one pair of neighbouring zeros. `$AA` and `$D5` are
/// kept free for markers. Exactly 64 values pass, and they are used in order.
const fn disk_bytes() -> [u8; 64] {
    let mut table = [0; 64];
    let mut count = 0;
    let mut byte: u8 = 0x80;
    loop {
        let ones = byte & (byte << 1) & 0x7E;
        let zeros = !byte & (!byte << 1) & 0xFE;
        if ones != 0 && zeros.count_ones() <= 1 && byte != 0xAA && byte != 0xD5 {
            table[count] = byte;
            count += 1;
        }
        if byte == 0xFF {
            assert!(count == table.len());
            return table;
        }
        byte += 1;
    }
}

/// Bytes at the start of a sector's data that hold leftover low bits.
const LOW_BITS_SIZE: usize = 86;

/// Encodes a track of 16 sectors as the drive would read it (REQ-DISK-001,
/// REQ-DISK-003).
///
/// `order` gives, for each sector on the disk, its place in the image.
pub(super) fn encode_track(track: u8, sectors: &[u8], order: &[u8; SECTORS]) -> Vec<u8> {
    let mut output = Vec::with_capacity(6400);
    // The controller locks on to the data during these gaps. The program also
    // needs them as time to work between sectors.
    push_gap(&mut output, 48);
    for (number, place) in (0..).zip(order) {
        output.extend([0xD5, 0xAA, 0x96]);
        for value in [VOLUME, track, number, VOLUME ^ track ^ number] {
            output.extend(encode_header_byte(value));
        }
        output.extend([0xDE, 0xAA, 0xEB]);
        push_gap(&mut output, 6);

        let start = usize::from(*place) * SECTOR_SIZE;
        output.extend([0xD5, 0xAA, 0xAD]);
        push_sector_data(&mut output, &sectors[start..start + SECTOR_SIZE]);
        output.extend([0xDE, 0xAA, 0xEB]);
        push_gap(&mut output, 27);
    }
    output
}

/// Adds sync bytes between recorded fields (REQ-DISK-003).
fn push_gap(output: &mut Vec<u8>, length: usize) {
    output.resize(output.len() + length, 0xFF);
}

/// Splits a header value into two disk bytes (REQ-DISK-003).
///
/// The first holds the odd bits and the second the even bits. All other bits
/// are ones, so any value gives legal disk bytes.
fn encode_header_byte(value: u8) -> [u8; 2] {
    [value >> 1 | 0xAA, value | 0xAA]
}

/// Adds the 256 bytes of a sector as 343 disk bytes (REQ-DISK-003).
///
/// Every byte is split into its upper six bits and its lower two. The low
/// pairs are packed three to a value and come first. Each value is combined
/// with the one before it, which lets the reader check the sum as it goes. The
/// last value is repeated at the end as the checksum.
fn push_sector_data(output: &mut Vec<u8>, data: &[u8]) {
    let mut values = [0; LOW_BITS_SIZE + SECTOR_SIZE];
    for (index, byte) in data.iter().enumerate() {
        // DOS stores the two bits in reverse order.
        let low = (byte & 0x01) << 1 | (byte & 0x02) >> 1;
        values[index % LOW_BITS_SIZE] |= low << (index / LOW_BITS_SIZE * 2);
        values[LOW_BITS_SIZE + index] = byte >> 2;
    }
    let mut previous = 0;
    for value in values {
        output.push(DISK_BYTES[usize::from(previous ^ value)]);
        previous = value;
    }
    output.push(DISK_BYTES[usize::from(previous)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes sector data the way DOS does, and checks the checksum
    /// (REQ-MAINT-002).
    fn decode(disk_bytes: &[u8]) -> Vec<u8> {
        let mut previous = 0;
        let values: Vec<u8> = disk_bytes
            .iter()
            .map(|byte| {
                let value = DISK_BYTES.iter().position(|entry| entry == byte).unwrap();
                previous ^= value as u8;
                previous
            })
            .collect();
        assert_eq!(values[342], 0, "the checksum should cancel out");
        (0..SECTOR_SIZE)
            .map(|index| {
                let low = values[index % LOW_BITS_SIZE] >> (index / LOW_BITS_SIZE * 2);
                values[LOW_BITS_SIZE + index] << 2 | (low & 0x01) << 1 | (low & 0x02) >> 1
            })
            .collect()
    }

    /// Checks that a sector is found under its own header and decodes to the
    /// original bytes (REQ-DISK-003).
    #[test]
    fn encoded_sector_can_be_read_back() {
        let sectors: Vec<u8> = (0..SECTORS * SECTOR_SIZE)
            .map(|index| (index * 7 + index / SECTOR_SIZE) as u8)
            .collect();
        let mut order = [0; SECTORS];
        order[1] = 7;
        let track = encode_track(17, &sectors, &order);

        // Volume 254, track 17, sector 1 and their checksum.
        let header = [
            0xD5, 0xAA, 0x96, 0xFF, 0xFE, 0xAA, 0xBB, 0xAA, 0xAB, 0xFF, 0xEE,
        ];
        let found = track
            .windows(header.len())
            .position(|window| window == header)
            .unwrap();
        // Skip the header, its end marker, the gap and the data marker.
        let data = found + header.len() + 3 + 6 + 3;
        assert_eq!(decode(&track[data..data + 343]), sectors[0x700..0x800]);
    }
}
