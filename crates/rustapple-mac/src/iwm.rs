//! The floppy disk controller and its two drives (REQ-MAC-012).

use crate::floppy::{Floppy, TRACKS, sectors_on};
use crate::video::CYCLES_PER_SECOND;

/// Processor cycles in which a byte passes the head, in 1/16 cycles. A bit takes
/// two microseconds.
const BYTE_TIME: u64 = CYCLES_PER_SECOND as u64 * 16 * 16 / 1_000_000;

/// How many bytes the program may be late without missing one.
const PATIENCE: u64 = 2;

/// Pulses of the speed signal in a turn of the disk.
const PULSES_PER_TURN: u64 = 60;

/// The bits of the status register.
const SENSE: u8 = 0x80;
const IS_ON: u8 = 0x20;

/// The bits of the register that is read while writing.
const IS_READY: u8 = 0x80;
const HAS_KEPT_UP: u8 = 0x40;

/// A drive for disks with 800 KB (REQ-MAC-012).
#[derive(Debug, Clone, Default)]
pub struct Drive {
    disk: Option<Floppy>,
    /// A disk that the drive has pushed out and nobody has taken yet.
    ejected: Option<Floppy>,
    track: usize,
    /// Whether the head moves towards track 0.
    moves_out: bool,
    is_turning: bool,
    /// The two sides of the track under the heads, or nothing if they have to
    /// be read again.
    surface: Option<[Vec<u8>; 2]>,
    /// The byte under the heads.
    position: usize,
    /// When that byte arrived, in 1/16 cycles.
    arrival: u64,
    /// The side that is being written.
    writing: Option<usize>,
}

impl Drive {
    /// Puts a disk in (REQ-MAC-012).
    pub fn insert(&mut self, disk: Floppy) {
        self.disk = Some(disk);
        self.surface = None;
    }

    /// Returns the disk in the drive (REQ-MAC-012).
    pub fn disk(&self) -> Option<&Floppy> {
        self.disk.as_ref()
    }

    /// Returns the disk in the drive for changes that do not concern its
    /// contents (REQ-MAC-012).
    pub fn disk_mut(&mut self) -> Option<&mut Floppy> {
        self.disk.as_mut()
    }

    /// Returns a disk that the program has ejected and that nobody has taken yet
    /// (REQ-MAC-012).
    pub fn ejected_mut(&mut self) -> Option<&mut Floppy> {
        self.ejected.as_mut()
    }

    /// Takes a disk that the program has ejected (REQ-MAC-012).
    pub fn take_ejected(&mut self) -> Option<Floppy> {
        self.ejected.take()
    }

    /// Pushes the disk out (REQ-MAC-012).
    pub fn eject(&mut self) {
        self.finish_writing();
        if let Some(disk) = self.disk.take() {
            self.ejected = Some(disk);
        }
        self.surface = None;
        self.is_turning = false;
    }

    /// Says whether the disk turns (REQ-MAC-012, REQ-UI-005).
    pub fn is_turning(&self) -> bool {
        self.is_turning
    }

    /// Follows a command, which consists of the lines SEL, CA0 and CA1, and of
    /// CA2 as its value (REQ-MAC-012).
    fn command(&mut self, command: u8, value: bool) {
        match (command, value) {
            (0, _) => self.moves_out = value,
            (2, false) => {
                self.finish_writing();
                self.track = if self.moves_out {
                    self.track.saturating_sub(1)
                } else {
                    (self.track + 1).min(TRACKS - 1)
                };
                self.surface = None;
            }
            (4, _) => self.is_turning = !value,
            (6, true) => self.eject(),
            _ => {}
        }
    }

    /// Answers a question about the drive. Most answers are 0 for yes
    /// (REQ-MAC-012).
    fn sense(&self, question: u8, time: u64) -> bool {
        match question {
            0x0 => self.moves_out,
            0x1 => self.disk.is_none(),
            // The step is always finished.
            0x2 => true,
            0x3 => self.disk.as_ref().is_some_and(|disk| !disk.is_protected),
            0x4 => !self.is_turning,
            0x5 => self.track != 0,
            0x7 => self.is_turning && self.speed_pulse(time),
            // Two sides.
            0xC => true,
            // The drive is ready, and it exists.
            0xD..=0xF => false,
            _ => false,
        }
    }

    /// Returns the signal that shows how fast the disk turns
    /// (REQ-MAC-012).
    fn speed_pulse(&self, time: u64) -> bool {
        // The disk turns slower where there are more sectors on it, so that all
        // bytes have the same length.
        let turns_per_minute = match sectors_on(self.track) {
            12 => 394,
            11 => 429,
            10 => 472,
            9 => 525,
            _ => 590,
        };
        let pulse = u64::from(CYCLES_PER_SECOND) * 16 * 60 / turns_per_minute / PULSES_PER_TURN;
        time % pulse < pulse / 2
    }

    /// Reads the track if that has not happened yet, and lets the disk turn
    /// (REQ-MAC-012).
    ///
    /// Returns whether a new byte is there. If the program is a little late, the
    /// disk waits. Real programs count on the exact speed of the processor,
    /// which is not reproduced to the last cycle here.
    fn turn(&mut self, time: u64) -> bool {
        let Some(disk) = &self.disk else {
            return false;
        };
        let surface = self
            .surface
            .get_or_insert_with(|| [0, 1].map(|side| disk.read_track(self.track, side)));
        self.position %= surface[0].len();
        let bytes = time.saturating_sub(self.arrival) / BYTE_TIME;
        if bytes == 0 || !self.is_turning {
            return false;
        }
        let bytes = if bytes <= PATIENCE { 1 } else { bytes };
        self.arrival += bytes * BYTE_TIME;
        self.position = (self.position + bytes as usize) % surface[0].len();
        true
    }

    /// Returns the byte under a head, or 0 if the program has it already
    /// (REQ-MAC-012).
    fn read(&mut self, side: usize, time: u64) -> u8 {
        if !self.turn(time) {
            return 0;
        }
        match &self.surface {
            Some(surface) => surface[side][self.position % surface[side].len()],
            None => 0,
        }
    }

    /// Writes a byte under a head (REQ-MAC-012).
    fn write(&mut self, side: usize, value: u8, time: u64) {
        if self.writing.is_none() {
            // Brings the disk to the place where writing begins.
            self.turn(time);
            self.arrival = time;
            self.writing = Some(side);
        } else {
            // The controller has asked for this byte in time, so the disk moves
            // by exactly one.
            self.arrival += BYTE_TIME;
            self.position += 1;
        }
        if let Some(surface) = &mut self.surface {
            let length = surface[side].len();
            surface[side][self.position % length] = value;
        }
    }

    /// Says whether the controller can take the next byte, and whether the last
    /// ones came in time (REQ-MAC-012).
    fn write_status(&self, time: u64) -> u8 {
        let bytes = time.saturating_sub(self.arrival) / BYTE_TIME;
        match bytes {
            0 => HAS_KEPT_UP,
            1..=PATIENCE => HAS_KEPT_UP | IS_READY,
            _ => IS_READY,
        }
    }

    /// Takes the written sectors over into the image (REQ-MAC-012).
    fn finish_writing(&mut self) {
        let Some(side) = self.writing.take() else {
            return;
        };
        if let (Some(disk), Some(surface)) = (&mut self.disk, &self.surface) {
            disk.write_track(self.track, side, &surface[side]);
        }
    }
}

/// The controller (REQ-MAC-012).
///
/// It has eight switches. Every access to one of its sixteen addresses turns one
/// of them on or off, whether it is a read or a write.
#[derive(Debug, Clone, Default)]
pub struct Iwm {
    switches: u8,
    mode: u8,
    /// The drives, with the built-in one first.
    pub drives: [Drive; 2],
    /// The line of the interface adapter that selects the head.
    pub is_upper_head: bool,
    /// The time in 1/16 cycles.
    time: u64,
}

/// The switches from bit 0 to 7. The first three are the lines CA0 to CA2.
mod switch {
    pub const STROBE: u8 = 0x08;
    pub const ENABLE: u8 = 0x10;
    pub const SECOND_DRIVE: u8 = 0x20;
    pub const Q6: u8 = 0x40;
    pub const Q7: u8 = 0x80;
}

impl Iwm {
    /// Sets the chip back. The drives do not notice (REQ-MAC-002,
    /// REQ-MAC-012).
    pub fn reset(&mut self) {
        self.set_switches(0);
        self.mode = 0;
    }

    /// Lets time pass (REQ-MAC-012).
    pub fn advance(&mut self, cycles: u32) {
        self.time += u64::from(cycles) * 16;
    }

    /// Says whether a switch is on (REQ-MAC-012).
    fn is_on(&self, switch: u8) -> bool {
        self.switches & switch != 0
    }

    /// Returns the selected drive (REQ-MAC-012).
    fn drive(&mut self) -> &mut Drive {
        &mut self.drives[usize::from(self.is_on(switch::SECOND_DRIVE))]
    }

    /// Changes the switches and does what follows from it (REQ-MAC-012).
    fn set_switches(&mut self, switches: u8) {
        let risen = switches & !self.switches;
        if self.is_on(switch::Q7) && switches & switch::Q7 == 0 {
            self.drive().finish_writing();
        }
        self.switches = switches;
        if risen & switch::STROBE != 0 && self.is_on(switch::ENABLE) {
            let command = (switches & 3) << 1 | u8::from(self.is_upper_head);
            self.drive().command(command, switches & 4 != 0);
        }
    }

    /// Turns the switch of an address on or off (REQ-MAC-012).
    fn touch(&mut self, address: u8) {
        let switch = 1 << (address >> 1 & 7);
        self.set_switches(if address & 1 != 0 {
            self.switches | switch
        } else {
            self.switches & !switch
        });
    }

    /// Reads one of the sixteen addresses (REQ-MAC-012).
    pub fn read(&mut self, address: u8) -> u8 {
        self.touch(address);
        let (time, side) = (self.time, usize::from(self.is_upper_head));
        let is_enabled = self.is_on(switch::ENABLE);
        match (self.is_on(switch::Q7), self.is_on(switch::Q6)) {
            (false, false) if is_enabled => self.drive().read(side, time),
            (false, true) => {
                let question = (self.switches & 7) << 1 | side as u8;
                let answer = !is_enabled || self.drive().sense(question, time);
                let sense = if answer { SENSE } else { 0 };
                let enabled = if is_enabled { IS_ON } else { 0 };
                sense | enabled | self.mode & 0x1F
            }
            (true, false) => self.drive().write_status(time),
            _ => 0xFF,
        }
    }

    /// Writes to one of the sixteen addresses (REQ-MAC-012).
    pub fn write(&mut self, address: u8, value: u8) {
        self.touch(address);
        if !self.is_on(switch::Q6) || !self.is_on(switch::Q7) {
            return;
        }
        if self.is_on(switch::ENABLE) {
            let (time, side) = (self.time, usize::from(self.is_upper_head));
            self.drive().write(side, value, time);
        } else {
            self.mode = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcr::decode_track;

    /// Asks a question about the first drive (REQ-MAINT-002).
    fn sense(iwm: &mut Iwm, question: u8) -> bool {
        iwm.is_upper_head = question & 1 != 0;
        for line in 0..3 {
            iwm.read(line << 1 | question >> (line + 1) & 1);
        }
        iwm.read(13);
        iwm.read(14) & SENSE != 0
    }

    /// Gives the first drive a command (REQ-MAINT-002).
    fn command(iwm: &mut Iwm, command: u8) {
        sense(iwm, command);
        iwm.read(7);
        iwm.read(6);
    }

    /// Checks the mode register, the head, the motor and ejecting
    /// (REQ-MAC-012).
    #[test]
    fn drive_follows_commands() {
        let mut iwm = Iwm::default();
        iwm.read(13);
        iwm.write(15, 0x1F);
        assert_eq!(iwm.read(14) & 0x3F, 0x1F);
        iwm.read(9);
        assert!(sense(&mut iwm, 0x1), "no disk");
        assert!(!sense(&mut iwm, 0x5), "track 0");
        iwm.drives[0].insert(Floppy::from_image(vec![0; 819_200]).unwrap());
        assert!(!sense(&mut iwm, 0x1));
        command(&mut iwm, 0x0);
        command(&mut iwm, 0x2);
        assert!(sense(&mut iwm, 0x5));
        command(&mut iwm, 0x8);
        command(&mut iwm, 0x2);
        assert!(!sense(&mut iwm, 0x5));
        command(&mut iwm, 0x4);
        assert!(!sense(&mut iwm, 0x4));
        command(&mut iwm, 0xE);
        assert!(sense(&mut iwm, 0x1));
        assert!(iwm.drives[0].take_ejected().is_some());
    }

    /// Checks that bytes arrive at the right speed and that a sector can be
    /// replaced (REQ-MAC-012).
    #[test]
    fn bytes_are_read_and_written() {
        let mut iwm = Iwm::default();
        iwm.drives[0].insert(Floppy::from_image(vec![0x55; 409_600]).unwrap());
        iwm.read(9);
        command(&mut iwm, 0x4);
        iwm.is_upper_head = false;
        iwm.read(12);
        let mut track = Vec::new();
        for _ in 0..25_000 * 60 / 20 {
            iwm.advance(20);
            track.extend(Some(iwm.read(14)).filter(|byte| *byte != 0));
        }
        // A byte takes 125.3 cycles.
        assert!(track.len().abs_diff(1_500_000 * 10 / 1_253) <= 2);
        assert!(decode_track(&track).len() >= 11);

        // Writes the first sector of another disk over the whole track.
        let other = Floppy::from_image(vec![0xAA; 409_600]).unwrap();
        for byte in other.read_track(0, 0) {
            iwm.read(13);
            iwm.write(15, byte);
            while iwm.read(12) & IS_READY == 0 {
                iwm.advance(20);
            }
        }
        iwm.advance(400);
        assert_eq!(iwm.read(12) & HAS_KEPT_UP, 0);
        iwm.read(14);
        let disk = iwm.drives[0].disk().unwrap();
        assert!(disk.is_changed);
        assert_eq!(disk.to_image()[..12 * 512], [0xAA; 12 * 512]);
        assert_eq!(disk.to_image()[12 * 512], 0x55);
    }
}
