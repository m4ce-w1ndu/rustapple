//! The Macintosh together with its run state, independent of the window.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::Local;
use rustapple_core::host::AudioOutput;
use rustapple_mac::bus::MemorySize;
use rustapple_mac::clock::SETTINGS;
use rustapple_mac::cpu::Activity;
use rustapple_mac::floppy::Floppy;
use rustapple_mac::keyboard::Keyboard;
use rustapple_mac::machine::{Machine, MachineConfig};
use rustapple_mac::rom::{ROM_SIZE, Rom};
use rustapple_mac::scsi::HardDisk;
use rustapple_mac::video::{CYCLES_PER_LINE, CYCLES_PER_SECOND, LINES_PER_FRAME};
use rustapple_mac::volume;
use slint::platform::Key;

use crate::disks::{DiskHost, DiskStatus, FLOPPY_DRIVES};
use crate::display::FrameImage;
use crate::launch::file_name;

/// Processor cycles in one picture.
const CYCLES_PER_FRAME: u32 = CYCLES_PER_LINE * LINES_PER_FRAME;

/// Real time taken by one picture, about 16.6 milliseconds.
pub const FRAME_TIME: Duration =
    Duration::from_nanos(CYCLES_PER_FRAME as u64 * 1_000_000_000 / CYCLES_PER_SECOND as u64);

/// Seconds from the start of 1904, where the Macintosh begins to count, to the
/// start of 1970.
const SECONDS_TO_1970: i64 = 2_082_844_800;

/// How many pictures the mouse button keeps its state at least.
///
/// The system looks at the button only now and then, so a quick click could go
/// unnoticed.
const BUTTON_FRAMES: u32 = 4;

/// The memory sizes in the order in which they are offered (REQ-MAC-004).
pub const MEMORY_SIZES: [MemorySize; 3] = [MemorySize::One, MemorySize::Two, MemorySize::Four];

/// The number of the Shift key on the Macintosh.
const SHIFT: u8 = 0x38;

/// Reads the ROM of a Macintosh Plus (REQ-MAC-003, REQ-UI-020).
///
/// # Errors
///
/// Returns an explanation if the file cannot be used.
pub fn read_rom(path: &Path) -> Result<Rom, String> {
    let explain = |problem: String| format!("Cannot use {}: {problem}.", file_name(path));
    let size = fs::metadata(path)
        .map_err(|error| explain(format!("it could not be read ({error})")))?
        .len();
    if size != ROM_SIZE as u64 {
        return Err(explain(format!(
            "a Macintosh Plus ROM has {ROM_SIZE} bytes, not {size}"
        )));
    }
    let data =
        fs::read(path).map_err(|error| explain(format!("it could not be read ({error})")))?;
    Rom::from_image(data).map_err(|error| explain(error.to_string()))
}

/// The largest hard disk that fits in memory without trouble. The file system of
/// the Macintosh Plus ends at 2 GB anyway.
const MAX_DISK_SIZE: u64 = 1 << 31;

/// The sizes of floppy disks.
const FLOPPY_400: usize = 400 << 10;
const FLOPPY_800: usize = 800 << 10;

/// A disk for the Macintosh (REQ-MAC-012, REQ-MAC-013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacDisk {
    /// A floppy disk.
    Floppy(Floppy),
    /// A hard disk for the SCSI port.
    HardDisk(HardDisk),
}

/// Reads the image of a floppy or hard disk (REQ-MAC-012, REQ-MAC-013,
/// REQ-MAC-014).
///
/// The names of such files say little, so the size and the contents decide.
///
/// # Errors
///
/// Returns an explanation if the file cannot be used.
pub fn read_disk(path: &Path) -> Result<MacDisk, String> {
    let explain = |problem: String| format!("Cannot use {}: {problem}.", file_name(path));
    let unreadable = |error| explain(format!("it could not be read ({error})"));
    let metadata = fs::metadata(path).map_err(unreadable)?;
    if metadata.len() > MAX_DISK_SIZE {
        return Err(explain("it is larger than 2 GB".to_owned()));
    }
    // A file that must not be changed behaves like a locked disk.
    let is_protected = metadata.permissions().readonly();
    let data = fs::read(path).map_err(unreadable)?;
    // Floppy disks have the same file system, so their size counts first.
    let is_floppy = matches!(data.len(), FLOPPY_400 | FLOPPY_800);
    if data.starts_with(b"ER") || !is_floppy && volume::is_volume(&data) {
        let mut disk = HardDisk::from_image(data).map_err(|error| explain(error.to_string()))?;
        disk.is_protected = is_protected;
        return Ok(MacDisk::HardDisk(disk));
    }
    let mut disk = Floppy::from_image(data).map_err(|_| {
        explain(
            "it is neither a floppy disk with 400 or 800 KB nor a hard disk of a \
             Macintosh"
                .to_owned(),
        )
    })?;
    disk.is_protected = is_protected;
    Ok(MacDisk::Floppy(disk))
}

/// Returns the local time as the Macintosh counts it (REQ-MAC-006).
fn mac_time() -> u32 {
    let now = Local::now();
    // The counter starts again in 2040, as on the real machine.
    (now.timestamp() + i64::from(now.offset().local_minus_utc()) + SECONDS_TO_1970) as u32
}

/// A Macintosh that can be run, paused and reset (REQ-UI-020).
#[derive(Debug)]
pub struct Macintosh {
    machine: Machine,
    /// Kept for when the machine is switched on again.
    rom: Rom,
    config: MachineConfig,
    is_running: bool,
    /// Pictures since the machine was turned on.
    frames: u64,
    keys: HeldKeys,
    /// The place for the pointer, until the system takes it.
    pointer: Option<(u16, u16)>,
    /// Changes of the mouse button that the system has not seen yet.
    button: VecDeque<bool>,
    /// Pictures until the next change may follow.
    button_wait: u32,
}

impl Macintosh {
    /// Creates a running machine (REQ-MAC-004, REQ-UI-020).
    pub fn new(memory: MemorySize, sample_rate: u32, rom: Rom) -> Self {
        let config = MachineConfig {
            memory,
            sample_rate,
            seconds: mac_time(),
        };
        Self {
            machine: Machine::new(config, rom.clone()),
            rom,
            config,
            is_running: true,
            frames: 0,
            keys: HeldKeys::default(),
            pointer: None,
            button: VecDeque::new(),
            button_wait: 0,
        }
    }

    /// Returns the settings that the battery keeps (REQ-MAC-006).
    pub fn settings(&self) -> &[u8; SETTINGS] {
        &self.machine.bus.clock.memory
    }

    /// Replaces the settings, which the system reads when it starts
    /// (REQ-MAC-006).
    pub fn set_settings(&mut self, settings: [u8; SETTINGS]) {
        self.machine.bus.clock.memory = settings;
    }

    /// Returns the machine itself (REQ-MAINT-002).
    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// Returns the size of the memory in megabytes (REQ-UI-005).
    pub fn megabytes(&self) -> usize {
        self.config.memory.bytes() >> 20
    }

    /// Says whether time passes for the machine (REQ-UI-003).
    pub fn is_running(&self) -> bool {
        self.is_running && !self.is_halted()
    }

    /// Says whether the processor has given up after a second error
    /// (REQ-MAC-002, REQ-UI-005).
    pub fn is_halted(&self) -> bool {
        self.machine.cpu.activity() == Activity::Halted
    }

    /// Returns the cycles since the machine was turned on (REQ-UI-005).
    pub fn cycles(&self) -> u64 {
        self.frames * u64::from(CYCLES_PER_FRAME)
    }

    /// Switches between running and paused (REQ-UI-003).
    pub fn toggle_pause(&mut self) {
        self.release_all();
        self.is_running = !self.is_running;
    }

    /// Presses the reset button. A machine that had given up runs again
    /// (REQ-MAC-002, REQ-UI-003).
    pub fn reset(&mut self) {
        self.keys = HeldKeys::default();
        self.machine.reset();
    }

    /// Switches the machine off and on again (REQ-UI-009).
    ///
    /// The settings have a battery and stay as they are.
    pub fn restart(&mut self) {
        let settings = *self.settings();
        let disks = std::mem::take(&mut self.machine.bus.scsi.disks);
        let floppies = [0, 1].map(|drive| self.take_floppy(drive));
        *self = Self::new(
            self.config.memory,
            self.config.sample_rate,
            self.rom.clone(),
        );
        self.set_settings(settings);
        self.machine.bus.scsi.disks = disks;
        for (drive, floppy) in floppies.into_iter().enumerate() {
            if let Some(floppy) = floppy {
                self.machine.bus.iwm.drives[drive].insert(floppy);
            }
        }
    }

    /// Takes a floppy disk out, wherever it is (REQ-MAC-012).
    fn take_floppy(&mut self, drive: usize) -> Option<Floppy> {
        let drive = &mut self.machine.bus.iwm.drives[drive];
        drive.eject();
        drive.take_ejected()
    }

    /// Puts a disk in a drive and returns the drive's number (REQ-MAC-012,
    /// REQ-MAC-013).
    ///
    /// `unit` is 0 or 1 for the first or second drive of its kind.
    ///
    /// # Errors
    ///
    /// Returns an explanation if the drive has a disk. The Macintosh does not
    /// expect a disk to vanish, so only its own programs can eject it.
    pub fn insert(&mut self, disk: MacDisk, unit: usize) -> Result<usize, String> {
        let bus = &mut self.machine.bus;
        match disk {
            MacDisk::Floppy(floppy) => {
                if bus.iwm.drives[unit].disk().is_some() {
                    return Err("Eject the disk in the Macintosh first, for example by \
                         dragging it to the Trash."
                        .to_owned());
                }
                bus.iwm.drives[unit].insert(floppy);
                Ok(unit)
            }
            MacDisk::HardDisk(disk) => {
                if bus.scsi.disks[unit].is_some() {
                    return Err("Another hard disk is connected there. Change it in the \
                         launcher."
                        .to_owned());
                }
                bus.scsi.disks[unit] = Some(disk);
                Ok(FLOPPY_DRIVES + unit)
            }
        }
    }

    /// Returns a drive whose disk the Macintosh has ejected (REQ-MAC-012).
    ///
    /// The disk stays available for saving until [`Macintosh::remove_ejected`]
    /// or [`Macintosh::put_back`] is called.
    pub fn ejected_drive(&mut self) -> Option<usize> {
        let drives = &mut self.machine.bus.iwm.drives;
        drives
            .iter_mut()
            .position(|drive| drive.ejected_mut().is_some())
    }

    /// Forgets an ejected disk (REQ-MAC-012).
    pub fn remove_ejected(&mut self, drive: usize) {
        self.machine.bus.iwm.drives[drive].take_ejected();
    }

    /// Puts an ejected disk back into its drive (REQ-DISK-004, REQ-MAC-012).
    pub fn put_back(&mut self, drive: usize) {
        let drive = &mut self.machine.bus.iwm.drives[drive];
        if let Some(disk) = drive.take_ejected() {
            drive.insert(disk);
        }
    }

    /// Returns a floppy disk that is in a drive or was just ejected
    /// (REQ-DISK-004, REQ-MAC-012).
    fn floppy_mut(&mut self, drive: usize) -> Option<&mut Floppy> {
        let drive = &mut self.machine.bus.iwm.drives[drive];
        if drive.disk().is_some() {
            drive.disk_mut()
        } else {
            drive.ejected_mut()
        }
    }

    /// Returns a hard disk (REQ-DISK-004, REQ-MAC-013).
    fn hard_disk_mut(&mut self, unit: usize) -> Option<&mut HardDisk> {
        self.machine.bus.scsi.disks[unit].as_mut()
    }

    /// Returns the two marks of a disk (REQ-DISK-004).
    fn marks(&mut self, drive: usize) -> Option<(&mut bool, &mut bool)> {
        match drive.checked_sub(FLOPPY_DRIVES) {
            Some(unit) => self
                .hard_disk_mut(unit)
                .map(|disk| (&mut disk.is_changed, &mut disk.is_protected)),
            None => self
                .floppy_mut(drive)
                .map(|disk| (&mut disk.is_changed, &mut disk.is_protected)),
        }
    }

    /// Makes one picture and its sound if the machine is running
    /// (REQ-MAC-007, REQ-MAC-009, REQ-MAC-011).
    pub fn run_frame(&mut self, video: &mut FrameImage, audio: &mut impl AudioOutput) {
        if !self.is_running() {
            return;
        }
        if let Some((x, y)) = self.pointer
            && self.machine.bus.point_at(x, y)
        {
            self.pointer = None;
        }
        self.button_wait = self.button_wait.saturating_sub(1);
        // A click belongs to the place where the pointer was, so it waits until
        // the pointer is there.
        if self.button_wait == 0
            && self.pointer.is_none()
            && let Some(is_pressed) = self.button.pop_front()
        {
            self.machine.bus.mouse.is_pressed = is_pressed;
            self.button_wait = BUTTON_FRAMES;
        }
        self.machine.run_frame();
        self.frames += 1;
        video.show_macintosh(self.machine.frame());
        audio.queue_samples(&self.machine.sound.take_samples());
    }

    /// Moves the pointer to a pixel of the screen (REQ-MAC-009).
    pub fn point_at(&mut self, x: u16, y: u16) {
        if self.is_running() {
            self.pointer = Some((x, y));
        }
    }

    /// Presses or releases the mouse button (REQ-MAC-009).
    ///
    /// Releasing also works while the machine is paused, so that the button
    /// cannot get stuck.
    pub fn change_button(&mut self, is_pressed: bool) {
        if self.is_running() || !is_pressed {
            self.button.push_back(is_pressed);
        }
    }

    /// Passes a key press or release to the machine and says whether the
    /// Macintosh has the key (REQ-MAC-008).
    pub fn change_key(&mut self, text: &str, is_down: bool) -> bool {
        let keyboard = &mut self.machine.bus.keyboard;
        if !is_down {
            self.keys.release(text, keyboard)
        } else if self.is_running() {
            self.keys.press(text, &mut self.machine.bus.keyboard)
        } else {
            false
        }
    }

    /// Lets go of all keys and the mouse button, because the window will not
    /// hear of their release (REQ-MAC-008, REQ-MAC-009).
    pub fn release_all(&mut self) {
        self.keys.release_all(&mut self.machine.bus.keyboard);
        self.button.push_back(false);
    }
}

impl DiskHost for Macintosh {
    /// Reads the marks of a disk (REQ-DISK-004, REQ-UI-005).
    fn disk_status(&mut self, drive: usize) -> DiskStatus {
        self.marks(drive)
            .map(|(is_changed, is_protected)| DiskStatus {
                is_changed: *is_changed,
                is_protected: *is_protected,
            })
            .unwrap_or_default()
    }

    /// Locks a disk or opens it (REQ-DISK-004).
    fn set_protected(&mut self, drive: usize, protected: bool) {
        if let Some((_, is_protected)) = self.marks(drive) {
            *is_protected = protected;
        }
    }

    /// Returns the image in the format of the file (REQ-DISK-004).
    fn disk_contents(&mut self, drive: usize) -> Option<Cow<'_, [u8]>> {
        match drive.checked_sub(FLOPPY_DRIVES) {
            Some(unit) => self
                .hard_disk_mut(unit)
                .map(|disk| Cow::Borrowed(disk.to_image())),
            None => self
                .floppy_mut(drive)
                .map(|disk| Cow::Owned(disk.to_image())),
        }
    }

    /// Clears the mark of a disk (REQ-DISK-004).
    fn mark_saved(&mut self, drive: usize) {
        if let Some((is_changed, _)) = self.marks(drive) {
            *is_changed = false;
        }
    }

    /// Returns the count of a hard disk (REQ-DISK-004).
    fn changes(&mut self, drive: usize) -> u64 {
        drive
            .checked_sub(FLOPPY_DRIVES)
            .and_then(|unit| self.hard_disk_mut(unit))
            .map_or(0, |disk| disk.changes())
    }

    /// Returns the drive that is turning (REQ-DISK-004, REQ-UI-005).
    fn active_drive(&self) -> Option<usize> {
        let drives = &self.machine.bus.iwm.drives;
        drives.iter().position(|drive| drive.is_turning())
    }
}

/// The keys that are held down, by their numbers on the Macintosh
/// (REQ-MAC-008).
#[derive(Debug, Default)]
struct HeldKeys(Vec<u8>);

impl HeldKeys {
    /// Presses a key and says whether the Macintosh has it (REQ-MAC-008).
    ///
    /// The host reports characters, which its own layout has found already. The
    /// Macintosh gets the keys that give the same character on a US keyboard.
    /// If Shift has to be different for that, it changes just for the moment of
    /// the key press, which is when the system looks at it.
    fn press(&mut self, text: &str, keyboard: &mut Keyboard) -> bool {
        let Some((code, needs_shift)) = locate(text) else {
            return false;
        };
        // The host repeats keys that are held, and so does the Macintosh.
        if self.0.contains(&code) {
            return true;
        }
        let has_shift = self.0.contains(&SHIFT);
        let other_shift = needs_shift.filter(|needed| *needed != has_shift);
        if let Some(needed) = other_shift {
            keyboard.change_key(SHIFT, needed);
        }
        keyboard.change_key(code, true);
        if other_shift.is_some() {
            keyboard.change_key(SHIFT, has_shift);
        }
        self.0.push(code);
        true
    }

    /// Releases a key and says whether the Macintosh has it (REQ-MAC-008).
    ///
    /// If Shift was released first, the host may report another character than
    /// it did for the press. Then it is not known which key is meant, so all
    /// except the modifiers are released.
    fn release(&mut self, text: &str, keyboard: &mut Keyboard) -> bool {
        let Some((code, _)) = locate(text) else {
            return false;
        };
        let is_held = self.0.contains(&code);
        self.0.retain(|held| {
            let is_meant = *held == code || !is_held && !is_modifier(*held);
            if is_meant {
                keyboard.change_key(*held, false);
            }
            !is_meant
        });
        true
    }

    /// Releases every key (REQ-MAC-008).
    fn release_all(&mut self, keyboard: &mut Keyboard) {
        for code in self.0.drain(..) {
            keyboard.change_key(code, false);
        }
    }
}

/// Says whether a key only changes the meaning of others (REQ-MAC-008).
fn is_modifier(code: u8) -> bool {
    matches!(code, 0x37 | SHIFT | 0x3A)
}

/// The characters of the US keyboard without and with Shift, each with the
/// number of its key.
const CHARACTERS: [(char, char, u8); 47] = [
    ('a', 'A', 0x00),
    ('s', 'S', 0x01),
    ('d', 'D', 0x02),
    ('f', 'F', 0x03),
    ('h', 'H', 0x04),
    ('g', 'G', 0x05),
    ('z', 'Z', 0x06),
    ('x', 'X', 0x07),
    ('c', 'C', 0x08),
    ('v', 'V', 0x09),
    ('b', 'B', 0x0B),
    ('q', 'Q', 0x0C),
    ('w', 'W', 0x0D),
    ('e', 'E', 0x0E),
    ('r', 'R', 0x0F),
    ('y', 'Y', 0x10),
    ('t', 'T', 0x11),
    ('1', '!', 0x12),
    ('2', '@', 0x13),
    ('3', '#', 0x14),
    ('4', '$', 0x15),
    ('6', '^', 0x16),
    ('5', '%', 0x17),
    ('=', '+', 0x18),
    ('9', '(', 0x19),
    ('7', '&', 0x1A),
    ('-', '_', 0x1B),
    ('8', '*', 0x1C),
    ('0', ')', 0x1D),
    (']', '}', 0x1E),
    ('o', 'O', 0x1F),
    ('u', 'U', 0x20),
    ('[', '{', 0x21),
    ('i', 'I', 0x22),
    ('p', 'P', 0x23),
    ('l', 'L', 0x25),
    ('j', 'J', 0x26),
    ('\'', '"', 0x27),
    ('k', 'K', 0x28),
    (';', ':', 0x29),
    ('\\', '|', 0x2A),
    (',', '<', 0x2B),
    ('/', '?', 0x2C),
    ('n', 'N', 0x2D),
    ('m', 'M', 0x2E),
    ('.', '>', 0x2F),
    ('`', '~', 0x32),
];

/// Keys with a name, and their numbers on the Macintosh.
///
/// Control stands for Command, which programs use in the same way. On macOS
/// Slint already reports the Command key as Control.
const NAMED_KEYS: [(Key, u8); 14] = [
    (Key::Return, 0x24),
    (Key::Tab, 0x30),
    (Key::Backtab, 0x30),
    (Key::Backspace, 0x33),
    (Key::Control, 0x37),
    (Key::ControlR, 0x37),
    (Key::Shift, SHIFT),
    (Key::ShiftR, SHIFT),
    (Key::Alt, 0x3A),
    (Key::RightArrow, 0x42),
    (Key::LeftArrow, 0x46),
    (Key::DownArrow, 0x48),
    (Key::UpArrow, 0x4D),
    (Key::Space, 0x31),
];

/// Finds the key for a text from the host and whether it needs Shift, if that
/// matters (REQ-MAC-008).
fn locate(text: &str) -> Option<(u8, Option<bool>)> {
    let mut characters = text.chars();
    let character = characters.next()?;
    // Input methods can deliver whole words, which are not key presses.
    if characters.next().is_some() {
        return None;
    }
    let named = NAMED_KEYS
        .iter()
        .find(|(key, _)| char::from(*key) == character)
        .map(|(_, code)| (*code, None));
    named.or_else(|| {
        CHARACTERS
            .iter()
            .find(|(plain, shifted, _)| [*plain, *shifted].contains(&character))
            .map(|(_, shifted, code)| (*code, Some(*shifted == character)))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Returns the image of a ROM that only loops, for tests (REQ-MAINT-002).
    pub(crate) fn looping_rom() -> Vec<u8> {
        let mut data = vec![0; ROM_SIZE];
        data[4..10].copy_from_slice(&[0x00, 0x40, 0x00, 0x2A, 0x00, 0x75]);
        data[0x2A..0x2C].copy_from_slice(&[0x60, 0xFE]);
        let sum = data[4..].chunks(2).fold(0_u32, |sum, word| {
            sum + (u32::from(word[0]) << 8 | u32::from(word[1]))
        });
        data[..4].copy_from_slice(&sum.to_be_bytes());
        data
    }

    /// Keeps the sound it gets (REQ-MAINT-002).
    #[derive(Default)]
    struct Recorder(usize);

    impl AudioOutput for Recorder {
        /// Counts the samples (REQ-MAINT-002).
        fn queue_samples(&mut self, samples: &[f32]) {
            self.0 += samples.len();
        }
    }

    /// Returns what the keyboard receives for some presses and releases
    /// (REQ-MAINT-002).
    fn sent(changes: &[(&str, bool)]) -> Vec<(u8, bool)> {
        let (mut keys, mut keyboard) = (HeldKeys::default(), Keyboard::default());
        for (text, is_down) in changes {
            if *is_down {
                keys.press(text, &mut keyboard);
            } else {
                keys.release(text, &mut keyboard);
            }
        }
        keyboard.waiting().collect()
    }

    /// Checks that a picture, sound and time come from the machine, and that a
    /// paused one stands still (REQ-MAC-007, REQ-MAC-011, REQ-UI-003).
    #[test]
    fn machine_runs_and_pauses() {
        let rom = Rom::from_image(looping_rom()).unwrap();
        let mut mac = Macintosh::new(MemorySize::One, 44_100, rom);
        let (mut video, mut audio) = (FrameImage::default(), Recorder::default());
        mac.run_frame(&mut video, &mut audio);
        mac.run_frame(&mut video, &mut audio);
        assert!(video.take().is_some());
        assert!(audio.0 > 1_000);
        assert_eq!(mac.cycles(), 2 * 352 * 370);
        mac.toggle_pause();
        mac.run_frame(&mut video, &mut audio);
        assert!(video.take().is_none());
        assert!(!mac.change_key("a", true));
        mac.machine.bus.clock.memory[7] = 9;
        mac.restart();
        assert_eq!((mac.cycles(), mac.machine.bus.clock.memory[7]), (0, 9));
        assert!(mac.is_running());
    }

    /// Checks that disks stay through a restart, that a full drive refuses
    /// another disk, and that an ejected one can be saved or put back
    /// (REQ-DISK-004, REQ-MAC-012, REQ-MAC-013).
    #[test]
    fn disks_are_kept_until_they_are_saved() {
        let rom = Rom::from_image(looping_rom()).unwrap();
        let mut mac = Macintosh::new(MemorySize::One, 44_100, rom);
        let floppy = || MacDisk::Floppy(Floppy::from_image(vec![1; 819_200]).unwrap());
        assert_eq!(mac.insert(floppy(), 1), Ok(1));
        assert!(mac.insert(floppy(), 1).unwrap_err().contains("Trash"));
        let mut image = vec![0; 1024];
        image[..2].copy_from_slice(b"ER");
        let hard_disk = HardDisk::from_image(image).unwrap();
        assert_eq!(mac.insert(MacDisk::HardDisk(hard_disk), 0), Ok(2));
        mac.set_protected(2, true);
        mac.restart();
        assert!(mac.disk_status(2).is_protected);
        assert_eq!(mac.ejected_drive(), None);

        mac.machine.bus.iwm.drives[1].eject();
        assert_eq!(mac.ejected_drive(), Some(1));
        assert_eq!(mac.disk_contents(1).unwrap().len(), 819_200);
        mac.put_back(1);
        assert_eq!(mac.ejected_drive(), None);
        mac.machine.bus.iwm.drives[1].eject();
        mac.remove_ejected(1);
        assert!(mac.disk_contents(1).is_none());
    }

    /// Checks that even a very short click is held for some pictures
    /// (REQ-MAC-009).
    #[test]
    fn quick_click_is_seen() {
        let rom = Rom::from_image(looping_rom()).unwrap();
        let mut mac = Macintosh::new(MemorySize::One, 44_100, rom);
        mac.change_button(true);
        mac.change_button(false);
        let pressed = (0..10)
            .filter(|_| {
                mac.run_frame(&mut FrameImage::default(), &mut Recorder::default());
                mac.machine.bus.mouse.is_pressed
            })
            .count();
        assert_eq!(pressed, BUTTON_FRAMES as usize);
    }

    /// Checks that Shift is only changed where another layout needs it
    /// (REQ-MAC-008).
    #[test]
    fn characters_become_keys() {
        assert_eq!(
            sent(&[("a", true), ("a", true), ("a", false)]),
            [(0x00, true), (0x00, false)]
        );
        // A slash is on a key with Shift on some keyboards, but not here.
        let shift = char::from(Key::Shift).to_string();
        assert_eq!(
            sent(&[(&shift, true), ("/", true)]),
            [(SHIFT, true), (SHIFT, false), (0x2C, true), (SHIFT, true)]
        );
        assert_eq!(
            sent(&[("!", true)]),
            [(SHIFT, true), (0x12, true), (SHIFT, false)]
        );
        // The release of "7" belongs to the slash, whose Shift is up already.
        assert_eq!(
            sent(&[("/", true), ("7", false)]),
            [(0x2C, true), (0x2C, false)]
        );
        assert_eq!(sent(&[("é", true), ("", true)]), []);
    }

    /// Checks that Control becomes Command and stays down (REQ-MAC-008).
    #[test]
    fn control_is_command() {
        let control = char::from(Key::Control).to_string();
        assert_eq!(
            sent(&[(&control, true), ("q", true), ("q", false)]),
            [(0x37, true), (0x0C, true), (0x0C, false)]
        );
    }
}
