//! The recording format of the floppy disks (REQ-MAC-012).
//!
//! A disk can only hold bytes with the top bit set and few zeros in a row. So
//! six bits at a time are written as one of 64 suitable bytes.

/// Bytes of a sector that programs use as they like.
pub const SECTOR_BYTES: usize = 512;
/// Bytes in front of each sector that belong to the system.
pub const TAG_BYTES: usize = 12;
/// Both together.
const BLOCK_BYTES: usize = TAG_BYTES + SECTOR_BYTES;

/// The bytes that stand for the values from 0 to 63.
const CODES: [u8; 64] = [
    0x96, 0x97, 0x9A, 0x9B, 0x9D, 0x9E, 0x9F, 0xA6, 0xA7, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB2, 0xB3,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCB, 0xCD, 0xCE, 0xCF, 0xD3,
    0xD6, 0xD7, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE5, 0xE6, 0xE7, 0xE9, 0xEA, 0xEB, 0xEC,
    0xED, 0xEE, 0xEF, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

/// The marks in front of the address and the data of a sector.
const ADDRESS_MARK: [u8; 3] = [0xD5, 0xAA, 0x96];
const DATA_MARK: [u8; 3] = [0xD5, 0xAA, 0xAD];
/// The marks behind them.
const END_MARK: [u8; 2] = [0xDE, 0xAA];

/// Bytes between the sectors, and between an address and its data. They let the
/// controller find the start of a byte.
const SECTOR_GAP: usize = 48;
const ADDRESS_GAP: usize = 6;

/// A sector as it is found on a track (REQ-MAC-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sector {
    /// Its number on the track.
    pub number: usize,
    /// The bytes of the system.
    pub tag: [u8; TAG_BYTES],
    /// The contents.
    pub data: [u8; SECTOR_BYTES],
}

/// The running checksum, which also scrambles the data (REQ-MAC-012).
#[derive(Default)]
struct Scrambler([u16; 3]);

impl Scrambler {
    /// Starts a group of three bytes (REQ-MAC-012).
    fn turn(&mut self) {
        self.0[0] = (self.0[0] & 0xFF) << 1;
        self.0[0] |= self.0[0] >> 8;
    }

    /// Adds a plain byte to one sum, with the carry of the sum before it
    /// (REQ-MAC-012).
    fn add(&mut self, sum: usize, before: usize, plain: u8) {
        let carry = self.0[before] >> 8 & 1;
        self.0[before] &= 0xFF;
        self.0[sum] += u16::from(plain) + carry;
    }

    /// Returns the mask for a byte of the group, which depends on all bytes
    /// before it (REQ-MAC-012).
    fn mask(&self, position: usize) -> u8 {
        self.0[[0, 2, 1][position]] as u8
    }

    /// Notes a plain byte of the group (REQ-MAC-012).
    fn note(&mut self, position: usize, plain: u8) {
        match position {
            0 => self.add(2, 0, plain),
            1 => self.add(1, 2, plain),
            _ => self.add(0, 1, plain),
        }
    }

    /// Returns the sums in the order in which they are recorded
    /// (REQ-MAC-012).
    fn sums(&self) -> [u8; 3] {
        [self.0[2] as u8, self.0[1] as u8, self.0[0] as u8]
    }
}

/// Adds three bytes as four codes, the first of which has the upper bits
/// (REQ-MAC-012).
fn push_group(track: &mut Vec<u8>, group: [u8; 3], count: usize) {
    let upper = group[0] >> 2 & 0x30 | group[1] >> 4 & 0x0C | group[2] >> 6;
    track.push(CODES[usize::from(upper)]);
    for byte in &group[..count] {
        track.push(CODES[usize::from(byte & 0x3F)]);
    }
}

/// Records a track (REQ-MAC-012).
///
/// `block` returns the tag and the contents of a sector.
pub fn encode_track<'a>(
    track: usize,
    side: usize,
    sides: usize,
    sectors: usize,
    block: impl Fn(usize) -> (&'a [u8], &'a [u8]),
) -> Vec<u8> {
    let mut bytes = Vec::new();
    // Every second place comes first, so that the computer has some time
    // between two sectors.
    let half = sectors.div_ceil(2);
    let mut order = vec![0; sectors];
    for number in 0..sectors {
        let place = if number < half {
            number * 2
        } else {
            (number - half) * 2 + 1
        };
        order[place] = number;
    }
    for number in order {
        bytes.extend([0xFF; SECTOR_GAP]);
        bytes.extend(ADDRESS_MARK);
        let format = if sides == 2 { 0x22 } else { 0x02 };
        let address = [track & 0x3F, number, side << 5 | track >> 6, format];
        let sum = address.iter().fold(0, |sum, value| sum ^ value);
        bytes.extend(address.iter().chain([&sum]).map(|value| CODES[*value]));
        bytes.extend(END_MARK);
        bytes.extend([0xFF; ADDRESS_GAP]);

        bytes.extend(DATA_MARK);
        bytes.push(CODES[number]);
        let (tag, data) = block(number);
        let plain: Vec<u8> = tag.iter().chain(data).copied().collect();
        let mut scrambler = Scrambler::default();
        for chunk in plain.chunks(3) {
            let mut group = [0; 3];
            scrambler.turn();
            for (position, byte) in chunk.iter().enumerate() {
                let mask = scrambler.mask(position);
                scrambler.note(position, *byte);
                // The mask of the first byte is the sum before its carry goes on.
                group[position] = byte ^ mask;
            }
            push_group(&mut bytes, group, chunk.len());
        }
        push_group(&mut bytes, scrambler.sums(), 3);
        bytes.extend(END_MARK);
    }
    bytes
}

/// Reads codes from a track, which has no beginning and no end
/// (REQ-MAC-012).
struct Reader<'a> {
    track: &'a [u8],
    position: usize,
}

impl Reader<'_> {
    /// Returns the next byte (REQ-MAC-012).
    fn byte(&mut self) -> u8 {
        let byte = self.track[self.position % self.track.len()];
        self.position += 1;
        byte
    }

    /// Returns the next value, or nothing if the byte is no code
    /// (REQ-MAC-012).
    fn value(&mut self) -> Option<u8> {
        let byte = self.byte();
        CODES.binary_search(&byte).ok().map(|value| value as u8)
    }

    /// Returns up to three bytes from their codes (REQ-MAC-012).
    fn group(&mut self, count: usize) -> Option<[u8; 3]> {
        let upper = self.value()?;
        let mut group = [0; 3];
        for (position, byte) in group.iter_mut().enumerate().take(count) {
            *byte = self.value()? | upper << (2 + 2 * position) & 0xC0;
        }
        Some(group)
    }

    /// Reads the data behind its mark, or nothing if it is damaged
    /// (REQ-MAC-012).
    fn sector(&mut self, number: usize) -> Option<Sector> {
        self.value()?;
        let mut plain = [0; BLOCK_BYTES];
        let mut scrambler = Scrambler::default();
        for chunk in plain.chunks_mut(3) {
            let group = self.group(chunk.len())?;
            scrambler.turn();
            for (position, byte) in chunk.iter_mut().enumerate() {
                *byte = group[position] ^ scrambler.mask(position);
                scrambler.note(position, *byte);
            }
        }
        if self.group(3)? != scrambler.sums() {
            return None;
        }
        let (tag, data) = plain.split_at(TAG_BYTES);
        Some(Sector {
            number,
            tag: tag.try_into().ok()?,
            data: data.try_into().ok()?,
        })
    }
}

/// Finds all undamaged sectors on a track (REQ-MAC-012).
pub fn decode_track(track: &[u8]) -> Vec<Sector> {
    let mut sectors = Vec::new();
    let mut number = None;
    let mut last = [0; 3];
    let mut reader = Reader { track, position: 0 };
    // The data of the last sector can continue at the start of the buffer.
    while reader.position < track.len() + 32 {
        last = [last[1], last[2], reader.byte()];
        if last == ADDRESS_MARK {
            reader.value();
            number = reader.value().map(usize::from);
        } else if last == DATA_MARK
            && let Some(number) = number.take()
        {
            sectors.extend(reader.sector(number));
        }
    }
    sectors
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a track survives recording, wherever it begins, and that
    /// damage is noticed (REQ-MAC-012).
    #[test]
    fn track_can_be_read_back() {
        let data: Vec<u8> = (0..12 * SECTOR_BYTES)
            .map(|index| (index * index / 7 + index / 512) as u8)
            .collect();
        let tags: Vec<u8> = (0..12 * TAG_BYTES)
            .map(|index| (index * 37) as u8)
            .collect();
        let mut track = encode_track(70, 1, 2, 12, |number| {
            (
                &tags[number * TAG_BYTES..][..TAG_BYTES],
                &data[number * SECTOR_BYTES..][..SECTOR_BYTES],
            )
        });
        assert!(track.iter().all(|byte| byte & 0x80 != 0));
        track.rotate_left(1_000);
        let sectors = decode_track(&track);
        assert_eq!(sectors.len(), 12);
        for sector in sectors {
            let number = sector.number;
            assert_eq!(
                sector.data[..],
                data[number * SECTOR_BYTES..][..SECTOR_BYTES]
            );
            assert_eq!(sector.tag[..], tags[number * TAG_BYTES..][..TAG_BYTES]);
        }
        let place = track.iter().position(|byte| *byte == 0xAD).unwrap() + 100;
        track[place] = if track[place] == 0x96 { 0x97 } else { 0x96 };
        assert_eq!(decode_track(&track).len(), 11);
    }
}
