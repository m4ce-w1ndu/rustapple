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

/// The value of every disk byte, or `NOT_A_VALUE`.
const VALUES: [u8; 256] = values();

/// Marks bytes that do not stand for a six-bit value.
const NOT_A_VALUE: u8 = 0xFF;

/// Turns the table of disk bytes around (REQ-DISK-004).
const fn values() -> [u8; 256] {
    let mut table = [NOT_A_VALUE; 256];
    let mut value = 0;
    while value < DISK_BYTES.len() {
        table[DISK_BYTES[value] as usize] = value as u8;
        value += 1;
    }
    table
}

/// Disk bytes in the data field of a sector, with its checksum.
const DATA_FIELD_SIZE: usize = LOW_BITS_SIZE + SECTOR_SIZE + 1;

/// How far behind its header a sector's data can start.
///
/// Programs give up after about 32 bytes. The markers and a longer gap are
/// allowed for.
const DATA_SEARCH: usize = 48;

/// Finds the sectors on a track and returns their contents by their number in
/// the header (REQ-DISK-004).
///
/// The track is a ring, so a sector may continue at its start. A sector that is
/// missing or damaged is left out.
pub(super) fn decode_track(track: u8, ring: &[u8]) -> [Option<[u8; SECTOR_SIZE]>; SECTORS] {
    let mut sectors = [None; SECTORS];
    if ring.is_empty() {
        return sectors;
    }
    let at = |position: usize| ring[position % ring.len()];
    let has = |position, marker: [u8; 3]| (0..3).all(|i| at(position + i) == marker[i]);
    for start in 0..ring.len() {
        if !has(start, [0xD5, 0xAA, 0x96]) {
            continue;
        }
        let header = |index: usize| {
            let position = start + 3 + index * 2;
            (at(position) << 1 | 1) & at(position + 1)
        };
        let [volume, found, number, sum] = [0, 1, 2, 3].map(header);
        if volume ^ found ^ number != sum || found != track || usize::from(number) >= SECTORS {
            continue;
        }
        // A rewritten sector can leave the start of the old one in front of it,
        // so the search goes on until the checksum is right.
        let data = (start + 11..start + 11 + DATA_SEARCH)
            .filter(|position| has(*position, [0xD5, 0xAA, 0xAD]))
            .find_map(|position| decode_sector_data(|index| at(position + 3 + index)));
        if data.is_some() {
            sectors[usize::from(number)] = data;
        }
    }
    sectors
}

/// Turns 343 disk bytes back into a sector, or into nothing if the checksum is
/// wrong (REQ-DISK-004).
///
/// This undoes what `push_sector_data` does.
fn decode_sector_data(disk_byte: impl Fn(usize) -> u8) -> Option<[u8; SECTOR_SIZE]> {
    let mut values = [0; DATA_FIELD_SIZE];
    let mut previous = 0;
    for (index, entry) in values.iter_mut().enumerate() {
        let value = VALUES[usize::from(disk_byte(index))];
        if value == NOT_A_VALUE {
            return None;
        }
        previous ^= value;
        *entry = previous;
    }
    if values[DATA_FIELD_SIZE - 1] != 0 {
        return None;
    }
    Some(std::array::from_fn(|index| {
        let low = values[index % LOW_BITS_SIZE] >> (index / LOW_BITS_SIZE * 2);
        values[LOW_BITS_SIZE + index] << 2 | (low & 0x01) << 1 | (low & 0x02) >> 1
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a track with different bytes in every sector (REQ-MAINT-002).
    fn sectors() -> Vec<u8> {
        (0..SECTORS * SECTOR_SIZE)
            .map(|index| (index * 7 + index / SECTOR_SIZE) as u8)
            .collect()
    }

    /// Checks that a sector is found under its own header and decodes to the
    /// original bytes, wherever the track starts (REQ-DISK-003, REQ-DISK-004).
    #[test]
    fn encoded_track_can_be_read_back() {
        let sectors = sectors();
        let order = std::array::from_fn(|index| (index as u8 * 7) % 16);
        let mut track = encode_track(17, &sectors, &order);
        // Volume 254, track 17, sector 1 and their checksum.
        let header = [
            0xD5, 0xAA, 0x96, 0xFF, 0xFE, 0xAA, 0xBB, 0xAA, 0xAB, 0xFF, 0xEE,
        ];
        assert!(track.windows(header.len()).any(|window| window == header));

        for turn in [0, 200, 1000] {
            track.rotate_left(turn);
            for (found, place) in decode_track(17, &track).iter().zip(order) {
                let start = usize::from(place) * SECTOR_SIZE;
                assert_eq!(found.unwrap(), sectors[start..start + SECTOR_SIZE]);
            }
        }
        // Headers of another track do not count.
        assert!(decode_track(16, &track).iter().all(Option::is_none));
    }

    /// Checks that a damaged sector is left out and does not affect the others
    /// (REQ-DISK-004).
    #[test]
    fn damaged_sector_is_left_out() {
        let order = std::array::from_fn(|index| index as u8);
        let mut track = encode_track(0, &sectors(), &order);
        // Somewhere in the data of sector 0.
        track[100] = if track[100] == 0x96 { 0x97 } else { 0x96 };
        let found = decode_track(0, &track);
        assert!(found[0].is_none());
        assert!(found[1..].iter().all(Option::is_some));
        assert!(decode_track(0, &[]).iter().all(Option::is_none));
    }
}
