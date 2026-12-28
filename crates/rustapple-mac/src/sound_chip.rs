//! The sound chip of the later Macintosh computers (REQ-MAC-020).

/// Samples that the chip plays in a second.
const SAMPLES_PER_SECOND: u32 = 22_257;

/// How much of a constant level is left after each sample. The speaker cannot
/// hold one.
const DECAY: f32 = 0.999;

/// Bytes in each of the two queues.
const QUEUE_BYTES: usize = 0x400;

/// Registers behind the memory of the chip.
mod register {
    pub const VERSION: u32 = 0x800;
    pub const MODE: u32 = 0x801;
    pub const QUEUE_MODE: u32 = 0x803;
    pub const QUEUE_STATUS: u32 = 0x804;
    pub const VOLUME: u32 = 0x806;
    pub const VOICES: u32 = 0x810;
}

/// The chip (REQ-MAC-020).
///
/// It plays either two queues that the program fills or up to four short waves
/// that repeat.
#[derive(Debug, Clone)]
pub struct SoundChip {
    memory: Box<[u8; 0x800]>,
    registers: [u8; 0x30],
    /// Where the program writes and the chip reads next in each queue.
    write_places: [usize; 2],
    read_places: [usize; 2],
    lengths: [usize; 2],
    /// The queues that have become half empty or empty.
    status: u8,
    phases: [u32; 4],
    /// The last sample unless the chip was silent, and what the speaker made of
    /// it.
    last_level: Option<f32>,
    last_output: f32,
    sample_rate: u32,
    /// Parts of a sample of the chip that have passed.
    time: u64,
    /// The part of the next sample of the host that has passed.
    host_time: u32,
    samples: Vec<f32>,
}

impl SoundChip {
    /// Creates the chip for a rate of the host (REQ-MAC-020).
    pub fn new(sample_rate: u32) -> Self {
        Self {
            memory: Box::new([0; 0x800]),
            registers: [0; 0x30],
            write_places: [0; 2],
            read_places: [0; 2],
            lengths: [0; 2],
            status: 0,
            phases: [0; 4],
            last_level: None,
            last_output: 0.0,
            sample_rate,
            time: 0,
            host_time: 0,
            samples: Vec::new(),
        }
    }

    /// Returns a register by its address (REQ-MAC-020).
    fn register(&self, address: u32) -> u8 {
        let index = address.wrapping_sub(register::VERSION) as usize;
        self.registers.get(index).copied().unwrap_or(0)
    }

    /// Reads a byte (REQ-MAC-020).
    pub fn read(&mut self, address: u32) -> u8 {
        match address & 0xFFF {
            address @ 0..0x800 => self.memory[address as usize],
            register::VERSION => 0,
            register::QUEUE_STATUS => std::mem::take(&mut self.status),
            address => self.register(address),
        }
    }

    /// Writes a byte (REQ-MAC-020).
    pub fn write(&mut self, address: u32, value: u8) {
        let address = address & 0xFFF;
        if address < 0x800 {
            if self.register(register::MODE) & 3 == 1 {
                self.push(address as usize / QUEUE_BYTES, value);
            } else {
                self.memory[address as usize] = value;
            }
            return;
        }
        let index = (address - register::VERSION) as usize;
        let Some(place) = self.registers.get_mut(index) else {
            return;
        };
        let old = std::mem::replace(place, value);
        let is_cleared = address == register::QUEUE_MODE && value & 0x80 != 0;
        if is_cleared || address == register::MODE && old != value {
            self.write_places = [0; 2];
            self.read_places = [0; 2];
            self.lengths = [0; 2];
            self.phases = [0; 4];
            self.status = 0;
        }
    }

    /// Adds a byte to a queue (REQ-MAC-020).
    fn push(&mut self, queue: usize, value: u8) {
        if self.lengths[queue] == QUEUE_BYTES {
            // The chip tells the program that the queue is full.
            self.status |= 2 << (queue * 2);
            return;
        }
        self.memory[queue * QUEUE_BYTES + self.write_places[queue]] = value;
        self.write_places[queue] = (self.write_places[queue] + 1) % QUEUE_BYTES;
        self.lengths[queue] += 1;
    }

    /// Takes a byte from a queue. An empty one repeats its last byte
    /// (REQ-MAC-020).
    ///
    /// Returns the byte and whether the program should send more.
    fn pull(&mut self, queue: usize) -> (u8, bool) {
        let place = self.read_places[queue];
        let start = queue * QUEUE_BYTES;
        if self.lengths[queue] == 0 {
            return (
                self.memory[start + (place + QUEUE_BYTES - 1) % QUEUE_BYTES],
                false,
            );
        }
        self.read_places[queue] = (place + 1) % QUEUE_BYTES;
        self.lengths[queue] -= 1;
        let has_news = match self.lengths[queue] {
            0 => 2,
            length if length == QUEUE_BYTES / 2 - 1 => 1,
            _ => 0,
        };
        self.status |= has_news << (queue * 2);
        (self.memory[start + place], has_news != 0)
    }

    /// Plays one sample, unless the chip is off, and says whether the program
    /// should send more (REQ-MAC-020).
    ///
    /// The four waves are added. The ROM uses only a quarter of the range for
    /// each of them, so that they do not become too loud.
    fn play(&mut self) -> (Option<f32>, bool) {
        let level = |byte: u8| (f32::from(byte) - 128.0) / 128.0;
        match self.register(register::MODE) & 3 {
            1 => {
                let (left, wants_left) = self.pull(0);
                let (right, wants_right) = self.pull(1);
                // Without the second bit, only the first queue is used.
                let is_stereo = self.register(register::VERSION + 2) & 2 != 0;
                let sample = if is_stereo {
                    (level(left) + level(right)) / 2.0
                } else {
                    level(left)
                };
                (Some(sample), wants_left || is_stereo && wants_right)
            }
            2 => {
                let mut sum = 0.0;
                for voice in 0..4 {
                    let base = register::VOICES + voice as u32 * 8;
                    let step = (0..4).fold(0, |step, index| {
                        step << 8 | u32::from(self.register(base + 4 + index))
                    });
                    self.phases[voice] = self.phases[voice].wrapping_add(step);
                    let place = self.phases[voice] >> 15 & 0x1FF;
                    sum += level(self.memory[voice * 0x200 + place as usize]);
                }
                (Some(sum), false)
            }
            _ => (None, false),
        }
    }

    /// Lets time pass, of which `rate` units make a second, and says whether the
    /// program should send more (REQ-MAC-020).
    pub fn advance(&mut self, time: u32, rate: u32) -> bool {
        let mut wants_more = false;
        self.time += u64::from(time) * u64::from(SAMPLES_PER_SECOND);
        while self.time >= u64::from(rate) {
            self.time -= u64::from(rate);
            let (sample, wants) = self.play();
            wants_more |= wants;
            let volume = f32::from(self.register(register::VOLUME) >> 5) / 7.0;
            let level = sample.map(|sample| sample * volume);
            // Where a sound begins, its level makes no noise by itself.
            let step = level
                .zip(self.last_level)
                .map_or(0.0, |(new, old)| new - old);
            let output = step + DECAY * self.last_output;
            (self.last_level, self.last_output) = (level, output);
            self.host_time += self.sample_rate;
            while self.host_time >= SAMPLES_PER_SECOND {
                self.host_time -= SAMPLES_PER_SECOND;
                self.samples.push(output.clamp(-1.0, 1.0));
            }
        }
        wants_more
    }

    /// Returns the samples since the last call, each from -1 to 1
    /// (REQ-MAC-020).
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a queue is played in order and asks for more
    /// (REQ-MAC-020).
    #[test]
    fn queue_is_played() {
        let mut chip = SoundChip::new(SAMPLES_PER_SECOND);
        chip.write(register::MODE, 1);
        chip.write(register::VOLUME, 0xE0);
        for index in 0..600 {
            chip.write(0, if index == 0 { 0 } else { 0x80 });
        }
        assert!(!chip.advance(80, SAMPLES_PER_SECOND));
        assert!(chip.advance(20, SAMPLES_PER_SECOND));
        assert_eq!(chip.read(register::QUEUE_STATUS), 1);
        assert_eq!(chip.read(register::QUEUE_STATUS), 0);
        let samples = chip.take_samples();
        assert_eq!((samples.len(), samples[0]), (100, 0.0));
        assert!((samples[1] - 1.0).abs() < 0.01);
    }

    /// Checks that a wave repeats with its own speed (REQ-MAC-020).
    #[test]
    fn wave_is_repeated() {
        let mut chip = SoundChip::new(SAMPLES_PER_SECOND);
        for voice in 0..4 {
            for index in 0..0x200 {
                chip.write(voice * 0x200 + index, if index < 0x100 { 0x3F } else { 0 });
            }
        }
        chip.write(register::MODE, 2);
        chip.write(register::VOLUME, 0xE0);
        // A step of 256 changes the half with every sample.
        for voice in 0..4 {
            chip.write(register::VOICES + voice * 8 + 5, 0x80);
        }
        chip.advance(4, SAMPLES_PER_SECOND);
        let samples = chip.take_samples();
        assert!(samples[1] > 0.95 && samples[2].abs() < 0.01 && samples[3] > 0.9);
    }
}
