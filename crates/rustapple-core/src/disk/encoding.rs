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
#[rustfmt::skip]
const DISK_BYTES: [u8; 64] = [
    0x96, 0x97, 0x9A, 0x9B, 0x9D, 0x9E, 0x9F, 0xA6, 0xA7, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB2, 0xB3,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCB, 0xCD, 0xCE, 0xCF, 0xD3,
    0xD6, 0xD7, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE5, 0xE6, 0xE7, 0xE9, 0xEA, 0xEB, 0xEC,
    0xED, 0xEE, 0xEF, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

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
