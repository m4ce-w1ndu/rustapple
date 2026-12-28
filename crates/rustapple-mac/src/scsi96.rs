//! The SCSI port of the Quadra computers (REQ-MAC-022).
//!
//! The controller is an NCR 53C96. Unlike the older one, it carries out whole
//! steps by itself, such as calling a disk and sending it a command, and then
//! asks for an interrupt.

use std::collections::VecDeque;

use crate::disk::DiskBus;

/// Bytes that the queue of the controller holds.
const QUEUE_BYTES: usize = 16;

/// Bytes that move at once with the fast handshake.
const PORT_BYTES: usize = 2;

/// Reasons for an interrupt.
mod cause {
    /// The function is complete.
    pub const DONE: u8 = 0x08;
    /// A disk asks for the next step.
    pub const SERVICE: u8 = 0x10;
    /// The disk has left the bus, or none has answered.
    pub const DISCONNECTED: u8 = 0x20;
    pub const ILLEGAL: u8 = 0x40;
    pub const RESET: u8 = 0x80;
}

/// Bits of the status register besides the phase.
mod status {
    /// The counter has reached zero.
    pub const COUNTED: u8 = 0x10;
    pub const INTERRUPT: u8 = 0x80;
}

/// Phases as the bus shows them.
const COMMAND: u8 = 2;
const MESSAGE_OUT: u8 = 6;

/// The bit of a command that moves its bytes with the fast handshake.
const FAST: u8 = 0x80;

/// The controller (REQ-MAC-022).
#[derive(Debug, Clone, Default)]
pub struct Scsi96 {
    /// The disks at the other end of the bus.
    pub bus: DiskBus,
    queue: VecDeque<u8>,
    /// The number of bytes to move, as written and as counted.
    start_count: u16,
    count: u32,
    has_counted: bool,
    command: u8,
    /// The disk to call.
    target: u8,
    causes: u8,
    step: u8,
    /// The configuration, which has no effect except for the first register.
    settings: [u8; 3],
    /// Whether bytes move with the fast handshake.
    is_fast: bool,
    /// Whether these come from the disk, and in which phase.
    reads: Option<u8>,
    /// What is still to be sent to a disk that was called.
    call: Option<Call>,
}

/// A disk was called and gets a message and a command (REQ-MAC-022).
#[derive(Debug, Clone, Copy)]
struct Call {
    /// Bytes of messages that are still to come.
    messages: usize,
    /// Bytes of the command so far.
    command_bytes: usize,
    /// The unit of the disk that the message has named.
    unit: u8,
}

impl Scsi96 {
    /// Sets the controller and the bus back (REQ-MAC-002, REQ-MAC-022).
    pub fn reset(&mut self) {
        let mut bus = std::mem::take(&mut self.bus);
        bus.reset();
        *self = Self {
            bus,
            ..Self::default()
        };
    }

    /// Says whether the controller asks for an interrupt (REQ-MAC-022).
    pub fn is_interrupting(&self) -> bool {
        self.causes != 0
    }

    /// Says whether the program can move a byte with the fast handshake
    /// (REQ-MAC-022).
    pub fn wants_data(&self) -> bool {
        self.is_fast
            && match self.reads {
                Some(_) => self.queue.len() >= PORT_BYTES,
                None => self.count != 0,
            }
    }

    /// Ends a step with an interrupt (REQ-MAC-022).
    fn finish(&mut self, causes: u8) {
        self.is_fast = false;
        self.reads = None;
        self.causes |= causes;
    }

    /// Sends the bytes in the queue to the disk as long as it takes them
    /// (REQ-MAC-022).
    fn send_queue(&mut self) {
        let phase = self.bus.phase();
        while self.bus.phase() == phase
            && !self.bus.is_free()
            && let Some(byte) = self.queue.pop_front()
        {
            self.bus.finish_byte(byte);
        }
    }

    /// Moves a byte from the disk to the queue (REQ-MAC-022).
    fn receive(&mut self) {
        if let Some(byte) = self.bus.data() {
            self.queue.push_back(byte);
            self.bus.finish_byte(byte);
        }
    }

    /// Calls a disk and sends it the messages and the command that are in the
    /// queue or still to come (REQ-MAC-022).
    fn select(&mut self, messages: usize) {
        self.step = 0;
        if !self.bus.is_free() || !self.bus.select(1 << (self.target & 7)) {
            self.finish(cause::DISCONNECTED);
            return;
        }
        self.call = Some(Call {
            messages,
            command_bytes: 0,
            unit: 0,
        });
        self.is_fast = self.command & FAST != 0;
        while self.call.is_some()
            && let Some(byte) = self.queue.pop_front()
        {
            self.send(byte);
        }
        if !self.is_fast && self.call.is_some() {
            self.end_call();
        }
    }

    /// Ends the step that has called a disk (REQ-MAC-022).
    fn end_call(&mut self) {
        self.call = None;
        self.step = 4;
        self.finish(cause::DONE | cause::SERVICE);
    }

    /// Sends a byte to the disk (REQ-MAC-022).
    ///
    /// The disks here know no messages. The first one only names the unit, which
    /// older commands also hold in their second byte.
    fn send(&mut self, byte: u8) {
        let Some(call) = &mut self.call else {
            let phase = self.bus.phase();
            self.bus.finish_byte(byte);
            if self.is_fast && self.bus.phase() != phase {
                self.finish(cause::SERVICE);
            }
            return;
        };
        if call.messages != 0 {
            call.messages -= 1;
            if byte & 0x80 != 0 {
                call.unit = byte & 7;
            }
            return;
        }
        let unit = if call.command_bytes == 1 {
            call.unit << 5
        } else {
            0
        };
        call.command_bytes += 1;
        self.bus.finish_byte(byte | unit);
        if self.phase() != COMMAND {
            self.end_call();
        }
    }

    /// Returns the phase of the bus (REQ-MAC-022).
    fn phase(&self) -> u8 {
        if self.call.is_some_and(|call| call.messages != 0) {
            MESSAGE_OUT
        } else {
            self.bus.phase()
        }
    }

    /// Starts to move bytes in the phase of the bus (REQ-MAC-022).
    fn transfer(&mut self) {
        if self.bus.is_free() {
            return self.finish(cause::ILLEGAL);
        }
        if self.command & FAST != 0 {
            self.is_fast = true;
            if self.bus.data().is_some() {
                self.reads = Some(self.bus.phase());
                self.fill();
                return;
            }
            // The queue may hold the first bytes already.
            while self.is_fast
                && let Some(byte) = self.queue.pop_front()
            {
                self.send(byte);
            }
            return;
        }
        if self.bus.data().is_some() {
            self.receive();
        } else {
            self.send_queue();
        }
        self.finish(cause::SERVICE);
    }

    /// Fetches bytes from the disk while the queue has room (REQ-MAC-022).
    ///
    /// The step ends at once if the disk goes on to another phase too early.
    /// Otherwise it ends when the program has taken the last word. An odd byte
    /// stays in the queue.
    fn fill(&mut self) {
        let Some(phase) = self.reads else {
            return;
        };
        while self.count != 0 && self.queue.len() < QUEUE_BYTES {
            if self.bus.phase() != phase || self.bus.is_free() {
                return self.finish(cause::SERVICE);
            }
            self.receive();
            self.count -= 1;
            self.has_counted = self.count == 0;
        }
        if self.queue.len() < PORT_BYTES {
            self.finish(cause::SERVICE);
        }
    }

    /// Carries out a command of the program (REQ-MAC-022).
    fn execute(&mut self, command: u8) {
        self.command = command;
        if command & FAST != 0 {
            // Zero stands for the largest number.
            self.count = match self.start_count {
                0 => 0x1_0000,
                count => u32::from(count),
            };
            self.has_counted = false;
        }
        match command & 0x7F {
            0x00 => {}
            0x01 => self.queue.clear(),
            0x02 => self.reset(),
            0x03 => {
                self.bus.reset();
                self.call = None;
                // The program can ask not to be told.
                if self.settings[0] & 0x40 == 0 {
                    self.finish(cause::RESET);
                }
            }
            0x10 => self.transfer(),
            // Fetch the result and the last message.
            0x11 => {
                self.receive();
                self.receive();
                self.finish(cause::DONE);
            }
            // The message was accepted, so the disk leaves.
            0x12 => self.finish(cause::DISCONNECTED),
            // Move bytes that nobody wants.
            0x18 => {
                let phase = self.bus.phase();
                while self.count != 0 && self.bus.phase() == phase && !self.bus.is_free() {
                    let byte = self.bus.data().unwrap_or(0);
                    self.bus.finish_byte(byte);
                    self.count -= 1;
                }
                self.has_counted = self.count == 0;
                self.finish(cause::SERVICE);
            }
            // Signals that the disks do not know, and calls from disks, which
            // never come.
            0x1A | 0x1B | 0x44 | 0x45 => {}
            0x41 => self.select(0),
            0x42 => self.select(1),
            0x46 => self.select(3),
            _ => self.finish(cause::ILLEGAL),
        }
    }

    /// Reads a register (REQ-MAC-022).
    pub fn read(&mut self, register: u8) -> u8 {
        match register & 0x0F {
            0 => self.count as u8,
            1 => (self.count >> 8) as u8,
            2 => self.read_fast().unwrap_or(0),
            3 => self.command,
            4 => {
                let counted = if self.has_counted { status::COUNTED } else { 0 };
                let interrupt = if self.is_interrupting() {
                    status::INTERRUPT
                } else {
                    0
                };
                self.phase() | counted | interrupt
            }
            5 => std::mem::take(&mut self.causes),
            6 => self.step,
            7 => self.queue.len() as u8 | self.step << 5,
            8 => self.settings[0],
            11 => self.settings[1],
            12 => self.settings[2],
            _ => 0,
        }
    }

    /// Writes a register (REQ-MAC-022).
    pub fn write(&mut self, register: u8, value: u8) {
        match register & 0x0F {
            0 => self.start_count = self.start_count & 0xFF00 | u16::from(value),
            1 => self.start_count = self.start_count & 0x00FF | u16::from(value) << 8,
            // The disk takes what it is waiting for at once.
            2 if self.is_fast && self.bus.data().is_none() => self.send(value),
            2 if self.queue.len() < QUEUE_BYTES => self.queue.push_back(value),
            3 => self.execute(value),
            4 => self.target = value,
            8 => self.settings[0] = value,
            11 => self.settings[1] = value,
            12 => self.settings[2] = value,
            // The rest sets times, which do not matter here.
            _ => {}
        }
    }

    /// Takes the next byte from the queue, if there is one (REQ-MAC-022).
    pub fn read_fast(&mut self) -> Option<u8> {
        let byte = self.queue.pop_front();
        self.fill();
        byte
    }

    /// Writes a byte with the fast handshake, and says whether the disk wanted
    /// it (REQ-MAC-022).
    pub fn write_fast(&mut self, value: u8) -> bool {
        let is_wanted = self.wants_data() && self.reads.is_none();
        if is_wanted {
            self.count -= 1;
            self.has_counted = self.count == 0;
            self.send(value);
            if self.has_counted && self.is_fast {
                if self.call.is_some() {
                    self.end_call();
                } else {
                    self.finish(cause::SERVICE);
                }
            }
        }
        is_wanted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA_IN: u8 = 1;
    use crate::disk::{BLOCK_BYTES, HardDisk};

    /// Returns a port with a small disk whose blocks begin with their number
    /// (REQ-MAINT-002).
    fn port() -> Scsi96 {
        let mut image: Vec<u8> = (0..64 * BLOCK_BYTES)
            .map(|index| (index / BLOCK_BYTES) as u8)
            .collect();
        image[..2].copy_from_slice(b"ER");
        let mut scsi = Scsi96::default();
        scsi.bus.disks[0] = Some(HardDisk::from_image(image).unwrap());
        scsi
    }

    /// Sends a command to a disk and returns why the controller interrupts
    /// (REQ-MAINT-002).
    fn call(scsi: &mut Scsi96, id: u8, command: &[u8]) -> u8 {
        scsi.write(3, 0x01);
        scsi.write(4, id);
        scsi.write(2, 0x80);
        for byte in command {
            scsi.write(2, *byte);
        }
        scsi.write(3, 0x42);
        assert!(scsi.is_interrupting());
        scsi.read(5)
    }

    /// Reads the result of a command and lets the disk go (REQ-MAINT-002).
    fn finish(scsi: &mut Scsi96) -> [u8; 2] {
        assert_eq!(scsi.read(4) & 7, 3);
        scsi.write(3, 0x11);
        assert_eq!(scsi.read(5), cause::DONE);
        let result = [scsi.read(2), scsi.read(2)];
        scsi.write(3, 0x12);
        assert_eq!(scsi.read(5), cause::DISCONNECTED);
        result
    }

    /// Checks writing and reading blocks with the fast handshake
    /// (REQ-MAC-022).
    #[test]
    fn blocks_are_moved() {
        let mut scsi = port();
        assert_eq!(call(&mut scsi, 3, &[0; 6]), cause::DISCONNECTED);
        let causes = call(&mut scsi, 0, &[0x0A, 0, 0, 5, 1, 0]);
        assert_eq!(causes, cause::DONE | cause::SERVICE);
        assert_eq!(scsi.read(4) & 7, 0);
        scsi.write(0, 0x00);
        scsi.write(1, 0x02);
        scsi.write(3, 0x90);
        for _ in 0..BLOCK_BYTES {
            assert!(scsi.write_fast(0xC3));
        }
        assert!(!scsi.write_fast(0));
        assert_eq!(scsi.read(4), 0x93);
        assert_eq!(scsi.read(5), cause::SERVICE);
        assert_eq!(finish(&mut scsi), [0, 0]);

        call(&mut scsi, 0, &[0x28, 0, 0, 0, 0, 5, 0, 0, 2, 0]);
        assert_eq!(scsi.read(4) & 7, DATA_IN);
        // The first block with the fast handshake, and one byte without.
        scsi.write(3, 0x90);
        let data: Vec<u8> = std::iter::from_fn(|| scsi.read_fast()).collect();
        assert_eq!(data, [0xC3; BLOCK_BYTES]);
        assert_eq!(scsi.read(5), cause::SERVICE);
        scsi.write(3, 0x10);
        assert_eq!((scsi.read(7) & 0x1F, scsi.read(2)), (1, 6));
        assert_eq!(scsi.read(5), cause::SERVICE);
        // The rest ends before the counter does.
        scsi.write(3, 0x90);
        assert_eq!(std::iter::from_fn(|| scsi.read_fast()).count(), 511);
        assert_eq!(scsi.read(4), 0x83);
        scsi.read(5);
        assert_eq!(finish(&mut scsi), [0, 0]);
    }

    /// Checks a command whose last byte comes with the fast handshake, as the
    /// system sends it (REQ-MAC-022).
    #[test]
    fn command_can_follow_the_call() {
        let mut scsi = port();
        for (command, phases) in [(0xC1, vec![2]), (0xC2, vec![6, 2])] {
            scsi.write(4, 0);
            scsi.write(0, 1);
            scsi.write(1, 0);
            scsi.write(3, command);
            assert!(scsi.wants_data() && !scsi.is_interrupting());
            for phase in phases {
                assert_eq!(scsi.read(4) & 7, phase);
                if phase == 6 {
                    scsi.write(2, 0x80);
                }
            }
            for byte in [0x08, 0, 0, 7, 1] {
                scsi.write(2, byte);
                assert_eq!(scsi.read(7) & 0x1F, 0);
            }
            assert!(scsi.write_fast(0));
            assert!(!scsi.wants_data());
            assert_eq!(scsi.read(4) & 7, DATA_IN);
            assert_eq!(scsi.read(5), cause::DONE | cause::SERVICE);
            scsi.write(3, 0x90);
            scsi.write(3, 0x10);
            assert_eq!(scsi.read(2), 7);
            scsi.reset();
        }
    }
}
