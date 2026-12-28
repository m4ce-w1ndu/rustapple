//! The CD-ROM drive on the SCSI bus (REQ-MAC-025).

use crate::disk::{Answer, BAD_ADDRESS, UNKNOWN_COMMAND, number};

/// Bytes in a block of a disc, unless the program chooses others.
const DISC_BLOCK: usize = 2048;

/// The answer if there is no disc.
const NO_DISC: (u8, u8) = (0x02, 0x3A);

/// Blocks of a disc before the first one that programs can read. Places in
/// minutes, seconds and frames include them.
const LEAD_IN: usize = 150;

/// The drive, with or without a disc (REQ-MAC-025).
#[derive(Debug, Clone)]
pub struct CdDrive {
    disc: Option<Vec<u8>>,
    /// The size of the blocks that the program reads.
    block_bytes: usize,
    /// Whether the program keeps the drive from opening.
    pub is_locked: bool,
}

impl Default for CdDrive {
    /// Returns a drive without a disc (REQ-MAC-025).
    fn default() -> Self {
        Self {
            disc: None,
            block_bytes: DISC_BLOCK,
            is_locked: false,
        }
    }
}

/// Returns a block as minutes, seconds and frames (REQ-MAC-025).
fn time(block: usize) -> [u8; 3] {
    let frames = block + LEAD_IN;
    [
        (frames / 75 / 60) as u8,
        (frames / 75 % 60) as u8,
        (frames % 75) as u8,
    ]
}

/// Returns a number below 100 with a decimal digit in each half (REQ-MAC-025).
fn decimal(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

impl CdDrive {
    /// Says whether a file has the size of a disc with programs and data
    /// (REQ-MAC-025).
    pub fn accepts(data: &[u8]) -> bool {
        !data.is_empty() && data.len().is_multiple_of(DISC_BLOCK)
    }

    /// Puts a disc into the drive (REQ-MAC-025).
    pub fn insert(&mut self, disc: Vec<u8>) {
        self.disc = Some(disc);
    }

    /// Takes the disc out (REQ-MAC-025).
    pub fn eject(&mut self) {
        self.disc = None;
        self.is_locked = false;
    }

    /// Says whether there is a disc (REQ-MAC-025).
    pub fn has_disc(&self) -> bool {
        self.disc.is_some()
    }

    /// Goes back to the usual size of blocks (REQ-MAC-002, REQ-MAC-025).
    pub fn reset(&mut self) {
        self.block_bytes = DISC_BLOCK;
        self.is_locked = false;
    }

    /// Takes the settings that a program sends, of which only the size of the
    /// blocks matters (REQ-MAC-025).
    pub fn set_mode(&mut self, data: &[u8]) {
        if let Some(bytes) = data.get(9..12).filter(|_| data[3] >= 8) {
            let bytes = number(bytes);
            if matches!(bytes, 512 | DISC_BLOCK) {
                self.block_bytes = bytes;
            }
        }
    }

    /// Lists the settings (REQ-MAC-025).
    fn mode(&self, page: u8) -> Vec<u8> {
        let blocks = self.disc.as_ref().map_or(0, Vec::len) / self.block_bytes;
        let mut answer = vec![0, 1, 0x80, 8, 0];
        answer.extend(&(blocks as u32).to_be_bytes()[1..]);
        answer.extend((self.block_bytes as u32).to_be_bytes());
        if matches!(page, 0x01 | 0x3F) {
            answer.extend([0x01, 6, 0, 3, 0, 0, 0, 0]);
        }
        if matches!(page, 0x0E | 0x3F) {
            answer.extend([0x0E, 14, 4, 0, 0, 0, 0, 75, 1, 0xFF, 2, 0xFF, 0, 0, 0, 0]);
        }
        // The driver looks here for a drive that works with the Macintosh.
        if matches!(page, 0x30 | 0x3F) {
            answer.extend([0x30, 22]);
            answer.extend(b"APPLE COMPUTER, INC   ");
        }
        answer[0] = answer.len() as u8 - 1;
        answer
    }

    /// Lists the only track and the end of the disc (REQ-MAC-025).
    fn contents(&self, disc: &[u8], in_time: bool, first: u8) -> Vec<u8> {
        let mut answer = vec![0, 0, 1, 1];
        for (track, block) in [(1, 0), (0xAA, disc.len() / DISC_BLOCK)] {
            if track < first {
                continue;
            }
            answer.extend([0, 0x14, track, 0]);
            if in_time {
                answer.push(0);
                answer.extend(time(block));
            } else {
                answer.extend((block as u32).to_be_bytes());
            }
        }
        answer[1] = answer.len() as u8 - 2;
        answer
    }

    /// Lists the contents in the way of the first drives for the Macintosh
    /// (REQ-MAC-025).
    fn old_contents(disc: &[u8], question: u8) -> Vec<u8> {
        match question >> 6 {
            0 => vec![1, 1, 0, 0],
            1 => {
                let mut answer = time(disc.len() / DISC_BLOCK).map(decimal).to_vec();
                answer.push(0);
                answer
            }
            _ => {
                let mut answer = vec![0x14];
                answer.extend(time(0).map(decimal));
                answer
            }
        }
    }

    /// Follows a command (REQ-MAC-025).
    pub(crate) fn execute(&mut self, command: &[u8]) -> Answer {
        let wanted = usize::from(command[4]);
        match command[0] {
            0x12 => {
                let mut answer = vec![5, 0x80, 2, 2, 31, 0, 0, 0];
                answer.extend(b"MATSHITACD-ROM CR-8005  1.0k");
                return Answer::Data(answer, wanted);
            }
            0x15 => return Answer::Settings(wanted),
            0x1A => return Answer::Data(self.mode(command[2] & 0x3F), wanted),
            0x1E => {
                self.is_locked = command[4] & 1 != 0;
                return Answer::Done;
            }
            // Open the drive.
            0x1B if command[4] & 3 == 2 => {
                self.eject();
                return Answer::Done;
            }
            0xC0 => {
                self.eject();
                return Answer::Done;
            }
            _ => {}
        }
        let Some(disc) = &self.disc else {
            return Answer::Failure(NO_DISC);
        };
        match command[0] {
            // Is it ready, rezero, seek, start, verify and stop playing.
            0x00 | 0x01 | 0x0B | 0x1B | 0x2B | 0x2F | 0x4B => Answer::Done,
            0x08 | 0x28 | 0xA8 => {
                let (block, count) = match command[0] {
                    0x08 => (
                        number(&command[1..4]) & 0x1F_FFFF,
                        if wanted == 0 { 256 } else { wanted },
                    ),
                    0x28 => (number(&command[2..6]), number(&command[7..9])),
                    _ => (number(&command[2..6]), number(&command[6..10])),
                };
                let start = block * self.block_bytes;
                disc.get(start..start + count * self.block_bytes)
                    .map_or(Answer::Failure(BAD_ADDRESS), |data| {
                        Answer::Data(data.to_vec(), usize::MAX)
                    })
            }
            0x25 => {
                let last = (disc.len() / self.block_bytes - 1) as u32;
                let mut answer = last.to_be_bytes().to_vec();
                answer.extend((self.block_bytes as u32).to_be_bytes());
                Answer::Data(answer, usize::MAX)
            }
            0x43 => {
                let answer = self.contents(disc, command[1] & 2 != 0, command[6]);
                Answer::Data(answer, number(&command[7..9]))
            }
            0xC1 => {
                let wanted = number(&command[7..9]);
                Answer::Data(Self::old_contents(disc, command[9]), wanted)
            }
            _ => Answer::Failure(UNKNOWN_COMMAND),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the data of an answer (REQ-MAINT-002).
    fn data(answer: Answer) -> Vec<u8> {
        match answer {
            Answer::Data(mut data, wanted) => {
                data.truncate(wanted);
                data
            }
            _ => panic!("{answer:?}"),
        }
    }

    /// Checks reading with both sizes of blocks (REQ-MAC-025).
    #[test]
    fn discs_are_read() {
        let mut drive = CdDrive::default();
        let is_ready = [0x00, 0, 0, 0, 0, 0];
        assert_eq!(drive.execute(&is_ready), Answer::Failure(NO_DISC));
        let disc: Vec<u8> = (0..8 * 2048).map(|place| (place / 512) as u8).collect();
        assert!(CdDrive::accepts(&disc) && !CdDrive::accepts(&disc[1..]));
        drive.insert(disc);
        assert_eq!(drive.execute(&is_ready), Answer::Done);
        let read = [0x08, 0, 0, 5, 1, 0];
        let block = data(drive.execute(&read));
        assert_eq!((block.len(), block[0], block[2047]), (2048, 20, 23));
        drive.set_mode(&[0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0]);
        assert_eq!(data(drive.execute(&read)), [5; 512]);
        let size = data(drive.execute(&[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(size, [0, 0, 0, 31, 0, 0, 2, 0]);
        let end = [0x08, 0, 0, 32, 1, 0];
        assert_eq!(drive.execute(&end), Answer::Failure(BAD_ADDRESS));
        assert_eq!(drive.execute(&[0x1B, 0, 0, 0, 2, 0]), Answer::Done);
        assert!(!drive.has_disc());
    }

    /// Checks the table of contents, whose times begin after two seconds
    /// (REQ-MAC-025).
    #[test]
    fn contents_are_listed() {
        let mut drive = CdDrive::default();
        drive.insert(vec![0; 75 * 2048]);
        let answer = data(drive.execute(&[0x43, 2, 0, 0, 0, 0, 0, 0, 99, 0]));
        assert_eq!(answer[..4], [0, 18, 1, 1]);
        assert_eq!(answer[4..12], [0, 0x14, 1, 0, 0, 0, 2, 0]);
        assert_eq!(answer[12..], [0, 0x14, 0xAA, 0, 0, 0, 3, 0]);
    }
}
