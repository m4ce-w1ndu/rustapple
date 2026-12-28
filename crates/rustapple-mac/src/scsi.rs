//! The SCSI port of the first Macintosh computers (REQ-MAC-013).
//!
//! The controller is an NCR 5380. It does little by itself: the program moves
//! almost every signal of the bus, and the disk answers.

use crate::disk::DiskBus;

/// Signals of the bus, as in the register for the bus status.
mod signal {
    pub const SEL: u8 = 0x02;
    pub const REQ: u8 = 0x20;
    pub const BSY: u8 = 0x40;
    pub const RST: u8 = 0x80;
}

/// Bits of the register with which the program moves signals.
mod initiator {
    pub const SEL: u8 = 0x04;
    pub const BSY: u8 = 0x08;
    pub const ACK: u8 = 0x10;
    pub const ARBITRATES: u8 = 0x40;
    pub const RST: u8 = 0x80;
}

/// Bits of the mode register.
const ARBITRATE: u8 = 0x01;
const DMA: u8 = 0x02;

/// The controller and the bus (REQ-MAC-013).
#[derive(Debug, Clone, Default)]
pub struct Scsi {
    /// The disks at the other end of the bus.
    pub bus: DiskBus,
    output: u8,
    initiator: u8,
    mode: u8,
    target: u8,
    /// Whether the controller has passed on a byte from the program and asks for
    /// the next one. It does that even if the disk wants no more, and the system
    /// waits for it to be sure that the last byte has arrived.
    has_sent: bool,
}

impl Scsi {
    /// Sets the controller and the bus back (REQ-MAC-002, REQ-MAC-013).
    pub fn reset(&mut self) {
        let mut bus = std::mem::take(&mut self.bus);
        bus.release();
        *self = Self {
            bus,
            ..Self::default()
        };
    }

    /// Returns the signals of the bus (REQ-MAC-013).
    fn bus_status(&self) -> u8 {
        let mut status = self.bus.phase() << 2;
        let is_acknowledged = self.initiator & initiator::ACK != 0;
        if !self.bus.is_free() {
            status |= signal::BSY;
            // The disk asks for each byte and waits for the answer. It does
            // nothing before the program has ended the selection.
            if !is_acknowledged && self.initiator & initiator::SEL == 0 {
                status |= signal::REQ;
            }
        }
        for (own, line) in [
            (initiator::SEL, signal::SEL),
            (initiator::BSY, signal::BSY),
            (initiator::RST, signal::RST),
        ] {
            if self.initiator & own != 0 {
                status |= line;
            }
        }
        status
    }

    /// Says whether the bus is in the phase that the program expects
    /// (REQ-MAC-013).
    fn phase_matches(&self) -> bool {
        self.bus_status() >> 2 & 7 == self.target & 7
    }

    /// Says whether a byte can be moved without the handshake
    /// (REQ-MAC-013).
    fn wants_dma(&self) -> bool {
        self.mode & DMA != 0 && self.phase_matches() && self.bus_status() & signal::REQ != 0
    }

    /// Changes the signals of the program (REQ-MAC-013).
    fn set_initiator(&mut self, value: u8) {
        let old = std::mem::replace(&mut self.initiator, value);
        if value & initiator::RST != 0 {
            self.bus.release();
            return;
        }
        if old & !value & initiator::ACK != 0 {
            self.bus.finish_byte(self.output);
        }
        self.select();
    }

    /// Lets a disk answer to its number (REQ-MAC-013).
    ///
    /// The program puts the number on the bus, holds SEL and lets go of BSY.
    fn select(&mut self) {
        let is_selecting = self.initiator & initiator::SEL != 0
            && self.initiator & initiator::BSY == 0
            && self.mode & ARBITRATE == 0;
        if is_selecting && self.bus.is_free() {
            self.bus.select(self.output);
        }
    }

    /// Returns the byte on the bus (REQ-MAC-013).
    fn data(&self) -> u8 {
        self.bus.data().unwrap_or(self.output)
    }

    /// Reads a register, or a byte of data without the handshake
    /// (REQ-MAC-013).
    pub fn read(&mut self, register: u8, is_dma: bool) -> u8 {
        if is_dma {
            let value = self.data();
            if self.wants_dma() {
                self.bus.finish_byte(value);
            }
            return value;
        }
        match register & 7 {
            0 | 6 => self.data(),
            1 => {
                let arbitrates = if self.mode & ARBITRATE != 0 {
                    initiator::ARBITRATES
                } else {
                    0
                };
                self.initiator & !0x60 | arbitrates
            }
            2 => self.mode,
            3 => self.target,
            4 => self.bus_status(),
            5 => {
                let mut status = 0;
                if self.has_sent || self.wants_dma() {
                    status |= 0x40;
                }
                if self.phase_matches() {
                    status |= 0x08;
                } else if self.mode & DMA != 0 && !self.bus.is_free() {
                    status |= 0x10;
                }
                if self.initiator & initiator::ACK != 0 {
                    status |= 0x01;
                }
                status
            }
            _ => 0,
        }
    }

    /// Writes a register, or a byte of data without the handshake
    /// (REQ-MAC-013).
    pub fn write(&mut self, register: u8, is_dma: bool, value: u8) {
        if is_dma {
            self.output = value;
            if self.wants_dma() {
                self.bus.finish_byte(value);
                self.has_sent = true;
            }
            return;
        }
        match register & 7 {
            0 => self.output = value,
            1 => self.set_initiator(value),
            2 => {
                self.mode = value;
                self.has_sent &= value & DMA != 0;
                self.select();
            }
            3 => self.target = value,
            // The rest starts transfers, which are always ready here.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::{BAD_ADDRESS, BLOCK_BYTES, CHECK_CONDITION, GOOD, HardDisk, HardDiskError};
    use crate::volume;

    /// Returns a port with a small disk whose blocks begin with their number
    /// (REQ-MAINT-002).
    fn port() -> Scsi {
        let mut image: Vec<u8> = (0..64 * BLOCK_BYTES)
            .map(|index| (index / BLOCK_BYTES) as u8)
            .collect();
        image[..2].copy_from_slice(b"ER");
        let mut scsi = Scsi::default();
        scsi.bus.disks[0] = Some(HardDisk::from_image(image).unwrap());
        scsi
    }

    /// Selects a disk as the system does and says whether it answers
    /// (REQ-MAINT-002).
    fn select(scsi: &mut Scsi, id: u8) -> bool {
        scsi.write(0, false, 0x80);
        scsi.write(2, false, ARBITRATE);
        assert_ne!(scsi.read(1, false) & initiator::ARBITRATES, 0);
        scsi.write(1, false, initiator::SEL | initiator::BSY);
        scsi.write(0, false, 0x80 | 1 << id);
        scsi.write(2, false, 0);
        scsi.write(1, false, initiator::SEL | 1);
        let answers = scsi.read(4, false) & signal::BSY != 0;
        scsi.write(1, false, 0);
        answers
    }

    /// Sends bytes with the handshake (REQ-MAINT-002).
    fn send(scsi: &mut Scsi, bytes: &[u8]) {
        for byte in bytes {
            assert_ne!(scsi.read(4, false) & signal::REQ, 0);
            scsi.write(0, false, *byte);
            scsi.write(1, false, 1 | initiator::ACK);
            assert_eq!(scsi.read(4, false) & signal::REQ, 0);
            scsi.write(1, false, 1);
        }
        scsi.write(1, false, 0);
    }

    /// Receives a byte with the handshake (REQ-MAINT-002).
    fn receive(scsi: &mut Scsi) -> u8 {
        let value = scsi.read(0, false);
        scsi.write(1, false, initiator::ACK);
        scsi.write(1, false, 0);
        value
    }

    /// Reads the result and the last message (REQ-MAINT-002).
    fn finish(scsi: &mut Scsi) -> u8 {
        assert_eq!(scsi.read(4, false) >> 2 & 7, 3);
        let status = receive(scsi);
        assert_eq!((scsi.read(4, false) >> 2 & 7, receive(scsi)), (7, 0));
        assert_eq!(scsi.read(4, false), 0);
        status
    }

    /// Checks reading and writing blocks, with and without the handshake
    /// (REQ-MAC-013).
    #[test]
    fn blocks_are_read_and_written() {
        let mut scsi = port();
        assert!(!select(&mut scsi, 3));
        assert!(select(&mut scsi, 0));
        send(&mut scsi, &[0x0A, 0, 0, 5, 1, 0]);
        scsi.write(3, false, 0);
        scsi.write(2, false, DMA);
        for _ in 0..BLOCK_BYTES {
            assert_ne!(scsi.read(5, false) & 0x40, 0);
            scsi.write(0, true, 0xC3);
        }
        // The phase is over, but the controller still asks for a byte.
        assert_eq!(scsi.read(5, false) & 0x48, 0x40);
        scsi.write(2, false, 0);
        assert_eq!(scsi.read(5, false) & 0x40, 0);
        assert_eq!(finish(&mut scsi), GOOD);
        assert!(scsi.bus.disks[0].as_ref().unwrap().is_changed);

        assert!(select(&mut scsi, 0));
        send(&mut scsi, &[0x28, 0, 0, 0, 0, 5, 0, 0, 2, 0]);
        scsi.write(3, false, 1);
        scsi.write(2, false, DMA);
        let data: Vec<u8> = (0..2 * BLOCK_BYTES).map(|_| scsi.read(6, true)).collect();
        assert!(data[..BLOCK_BYTES].iter().all(|byte| *byte == 0xC3));
        assert!(data[BLOCK_BYTES..].iter().all(|byte| *byte == 6));
        scsi.write(2, false, 0);
        assert_eq!(finish(&mut scsi), GOOD);
    }

    /// Checks that a failure is reported and can be asked about
    /// (REQ-MAC-013).
    #[test]
    fn failures_are_explained() {
        let mut scsi = port();
        select(&mut scsi, 0);
        send(&mut scsi, &[0x08, 0, 0, 64, 1, 0]);
        assert_eq!(finish(&mut scsi), CHECK_CONDITION);
        select(&mut scsi, 0);
        send(&mut scsi, &[0x03, 0, 0, 0, 18, 0]);
        let answer: Vec<u8> = (0..18).map(|_| receive(&mut scsi)).collect();
        assert_eq!((answer[2], answer[12]), BAD_ADDRESS);
        assert_eq!(finish(&mut scsi), GOOD);
        assert_eq!(
            HardDisk::from_image(vec![0; 512]),
            Err(HardDiskError::Unknown)
        );
    }

    /// Checks that a file system gets a driver, which never reaches its file
    /// (REQ-MAC-014).
    #[test]
    fn volumes_get_a_driver() {
        let mut image = vec![7; 8 * BLOCK_BYTES];
        image[2 * BLOCK_BYTES..][..2].copy_from_slice(b"BD");
        let mut scsi = port();
        scsi.bus.disks[0] = Some(HardDisk::from_image(image.clone()).unwrap());
        select(&mut scsi, 0);
        send(&mut scsi, &[0x08, 0, 0, 0, 1, 0]);
        assert_eq!([receive(&mut scsi), receive(&mut scsi)], *b"ER");
        scsi.reset();
        scsi.bus.store(volume::FRONT_BYTES, &[9]);
        image[0] = 9;
        assert_eq!(scsi.bus.disks[0].as_ref().unwrap().to_image(), image);
    }
}
