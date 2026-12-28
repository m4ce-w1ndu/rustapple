//! Turns a profile into a machine, or explains why that is not possible.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use rustapple_core::machine::MachineConfig;
use rustapple_core::memory::MemorySize;
use rustapple_core::rom::{Model, SystemRom};
use rustapple_core::slots::{CardKind, StartFrom};

use crate::disks::{Disks, FLOPPY_DRIVES};
use crate::emulator::Emulator;
use crate::macintosh::{MacDisk, Macintosh, read_cd, read_disk, read_rom};
use crate::media::{Media, read_media};
use crate::profile::{Computer, Profile, StartChoice};
use crate::rom_folder::{DISK_ROM, IICI_ROM, MACINTOSH_ROM, QUADRA_ROM, SYSTEM_ROM};

/// A machine that is ready to run, and the files that are in its drives
/// (REQ-UI-013).
#[derive(Debug)]
pub struct Launched {
    /// The machine.
    pub emulator: Emulator,
    /// The files of the disks, first those in the floppy drives and then the
    /// hard disks.
    pub disks: Disks,
}

/// What the launcher has started (REQ-UI-020).
#[derive(Debug)]
pub enum Started {
    /// An Apple II with its disks.
    AppleII(Box<Launched>),
    /// A Macintosh with its disks.
    Macintosh(Box<Macintosh>, Disks),
}

/// A profile together with the folder where ROMs are looked for
/// (REQ-UI-010, REQ-UI-013).
#[derive(Debug, Clone, Copy)]
pub struct Launch<'a> {
    /// The settings.
    pub profile: &'a Profile,
    /// The ROM folder, if the system has one.
    pub rom_folder: Option<&'a Path>,
}

impl Launch<'_> {
    /// Returns the file with the system ROM, or nothing if the built-in one is
    /// used (REQ-UI-010, REQ-UI-013).
    ///
    /// A file from the ROM folder is used when the profile names none.
    pub fn system_rom(&self) -> Option<PathBuf> {
        if self.profile.start == StartChoice::Basic {
            return None;
        }
        self.chosen_or_found(&self.profile.system_rom, SYSTEM_ROM)
    }

    /// Returns the file with the Disk II ROM, if there is one (REQ-UI-010,
    /// REQ-UI-013).
    pub fn disk_rom(&self) -> Option<PathBuf> {
        self.chosen_or_found(&self.profile.disk_rom, DISK_ROM)
    }

    /// Returns the file with the ROM of the Macintosh, if there is one
    /// (REQ-UI-010, REQ-UI-020).
    pub fn macintosh_rom(&self) -> Option<PathBuf> {
        let name = match self.profile.computer {
            Computer::MacintoshIici => IICI_ROM,
            Computer::Quadra800 => QUADRA_ROM,
            _ => MACINTOSH_ROM,
        };
        self.chosen_or_found(self.profile.macintosh_rom(), name)
    }

    /// Returns the chosen file, or else the one in the ROM folder if it exists
    /// (REQ-UI-010).
    fn chosen_or_found(&self, chosen: &Path, name: &str) -> Option<PathBuf> {
        if !chosen.as_os_str().is_empty() {
            return Some(chosen.to_owned());
        }
        let found = self.rom_folder?.join(name);
        found.is_file().then_some(found)
    }

    /// Returns the model that would be started (REQ-CORE-005, REQ-UI-013).
    ///
    /// A ROM that is missing or unusable counts as a II Plus, so that the
    /// launcher has something to show until another file is chosen.
    pub fn model(&self) -> Model {
        match self.system_rom() {
            None if self.profile.start == StartChoice::Basic => self.profile.model.model(),
            None => Model::AppleIIPlus,
            Some(path) => match read_media(&path) {
                Ok(Media::SystemRom(rom)) => rom.model(),
                _ => Model::AppleIIPlus,
            },
        }
    }

    /// Returns the memory size that would be used (REQ-CORE-015, REQ-UI-013).
    pub fn memory(&self) -> MemorySize {
        self.profile.memory_size(self.model())
    }

    /// Explains what is missing, or returns nothing if the machine can be
    /// started (REQ-UI-013).
    ///
    /// This looks only at the settings and at whether files exist, so it is
    /// quick enough to run after every change.
    pub fn problem(&self) -> Option<String> {
        let profile = self.profile;
        if profile.computer.is_macintosh() {
            let Some(rom) = self.macintosh_rom() else {
                let size = match profile.computer {
                    Computer::MacintoshIici => 512,
                    Computer::Quadra800 => 1024,
                    _ => 128,
                };
                let name = profile.computer.usual_name();
                return Some(format!("Choose the ROM of a {name}, a file of {size} KB."));
            };
            // The files for drives that this model lacks do not matter.
            let mut pairs = Vec::new();
            if profile.computer.has_floppies() {
                pairs.push(&profile.macintosh_floppies);
            }
            pairs.push(&profile.macintosh_disks);
            let cd = profile.computer.has_cd().then_some(&profile.macintosh_cd);
            let files = pairs.iter().copied().flatten().chain(cd);
            return missing_file(std::iter::once(&rom).chain(files))
                .or_else(|| file_used_twice(pairs));
        }
        if profile.start == StartChoice::Basic {
            return None;
        }
        let slots = profile.slots();
        let files = [&profile.system_rom, &profile.disk_rom]
            .into_iter()
            .chain(&profile.floppies)
            .chain(&profile.volumes);
        let mistake = missing_file(files)
            .or_else(|| file_used_twice(vec![&profile.floppies, &profile.volumes]));
        if mistake.is_some() {
            return mistake;
        }
        let message = match profile.start {
            _ if self.system_rom().is_none() => {
                "Choose a system ROM. Disks and other software for the Apple II need Apple's own."
            }
            _ if self.model().is_iie() && slots.card(3) != CardKind::Empty => {
                "Use another slot than 3. The Apple IIe keeps its 80-column firmware there."
            }
            StartChoice::Basic | StartChoice::Rom => return None,
            StartChoice::Floppy => {
                if slots.slot_of(CardKind::DiskII).is_none() {
                    "Put a Disk II controller in one of the slots."
                } else if self.disk_rom().is_none() {
                    "Choose the ROM of the Disk II controller, a file of 256 bytes."
                } else if profile.floppies[0].as_os_str().is_empty() {
                    "Choose a floppy disk for drive 1."
                } else {
                    return None;
                }
            }
            StartChoice::HardDisk => {
                if slots.slot_of(CardKind::HardDisk).is_none() {
                    "Put a hard disk controller in one of the slots."
                } else if profile.volumes[0].as_os_str().is_empty() {
                    "Choose an image for hard disk 1."
                } else {
                    return None;
                }
            }
        };
        Some(message.to_owned())
    }

    /// Creates the computer that the profile asks for (REQ-UI-020).
    ///
    /// # Errors
    ///
    /// Returns an explanation if something is missing or a file cannot be used.
    pub fn start_any(&self, sample_rate: u32) -> Result<Started, String> {
        if self.profile.computer == Computer::AppleIi {
            let launched = self.start(sample_rate)?;
            return Ok(Started::AppleII(Box::new(launched)));
        }
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let rom = read_rom(&self.macintosh_rom().unwrap_or_default())?;
        if rom.computer != self.profile.computer {
            return Err(format!(
                "That is the ROM of a {}. Choose the one of a {}.",
                rom.computer.usual_name(),
                self.profile.computer.usual_name()
            ));
        }
        let rom_has_floppies = rom.computer.has_floppies();
        let mut machine = Macintosh::new(self.profile.macintosh_memory(), sample_rate, rom);
        let mut disks = Disks::new(self.profile.disk_changes);
        let floppies: &[PathBuf] = if rom_has_floppies {
            &self.profile.macintosh_floppies
        } else {
            &[]
        };
        let floppies = floppies.iter().enumerate();
        let hard_disks = self.profile.macintosh_disks.iter().enumerate();
        for (unit, path) in floppies.chain(hard_disks) {
            if !path.as_os_str().is_empty() {
                let drive = machine.insert(read_disk(path)?, unit)?;
                disks.insert(drive, path.clone(), &mut machine);
            }
        }
        let cd = &self.profile.macintosh_cd;
        if self.profile.computer.has_cd() && !cd.as_os_str().is_empty() {
            let drive = machine.insert(read_cd(cd)?, 0)?;
            disks.insert(drive, cd.clone(), &mut machine);
        }
        Ok(Started::Macintosh(Box::new(machine), disks))
    }

    /// Reads all files and creates an Apple II (REQ-UI-013).
    ///
    /// # Errors
    ///
    /// Returns an explanation if something is missing or a file cannot be used.
    pub fn start(&self, sample_rate: u32) -> Result<Launched, String> {
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let profile = self.profile;
        let slots = profile.slots();
        let start_from = match profile.start {
            StartChoice::Basic | StartChoice::Rom => StartFrom::Prompt,
            StartChoice::Floppy => slot_or_first(slots.slot_of(CardKind::DiskII)),
            StartChoice::HardDisk => slot_or_first(slots.slot_of(CardKind::HardDisk)),
        };
        let config = |model| MachineConfig {
            sample_rate,
            memory: Some(profile.memory_size(model)),
            slots,
            start_from,
        };
        let emulator = match self.system_rom() {
            None => {
                let model = profile.model.model();
                Emulator::with_builtin_rom(config(model), model)
            }
            Some(path) => {
                let rom = self.read_system_rom(&path)?;
                Emulator::new(config(rom.model()), rom)
            }
        };

        let mut launched = Launched {
            emulator,
            disks: Disks::new(profile.disk_changes),
        };
        // Software on disks calls Apple's ROM, so the built-in BASIC does not
        // need them.
        if profile.start != StartChoice::Basic {
            self.load_media(&mut launched)?;
        }
        // Each of the files can restart the machine, so it starts for good only
        // now that all of them are in place.
        launched.emulator.restart();
        Ok(launched)
    }

    /// Reads the controller's ROM and all disks (REQ-DISK-002, REQ-DISK-005,
    /// REQ-UI-013).
    fn load_media(&self, launched: &mut Launched) -> Result<(), String> {
        let profile = self.profile;
        if let Some(path) = self.disk_rom() {
            match read(&path)? {
                rom @ Media::DiskRom(_) => launched.emulator.load(rom, 0),
                _ => return Err(format!("{} is not a Disk II ROM.", file_name(&path))),
            };
        }
        for drive in 0..2 {
            let path = &profile.floppies[drive];
            if !path.as_os_str().is_empty() {
                match read(path)? {
                    disk @ Media::Disk(_) => launched.emulator.load(disk, drive),
                    _ => return Err(format!("{} is not a floppy disk.", file_name(path))),
                };
                launched
                    .disks
                    .insert(drive, path.clone(), &mut launched.emulator);
            }
            let path = &profile.volumes[drive];
            if !path.as_os_str().is_empty() {
                match read(path)? {
                    volume @ Media::Volume(_) => launched.emulator.load(volume, drive),
                    _ => return Err(format!("{} is not a hard disk image.", file_name(path))),
                };
                launched
                    .disks
                    .insert(FLOPPY_DRIVES + drive, path.clone(), &mut launched.emulator);
            }
        }
        Ok(())
    }

    /// Reads the system ROM (REQ-CORE-005, REQ-UI-013).
    fn read_system_rom(&self, path: &Path) -> Result<SystemRom, String> {
        match read(path)? {
            Media::SystemRom(rom) => Ok(rom),
            _ => Err(format!("{} is not a system ROM.", file_name(path))),
        }
    }
}

/// Builds a profile from files, such as those named on the command line
/// (REQ-UI-010).
///
/// The first disk decides what to start from. Without one, the machine starts
/// at the prompt of the ROM.
///
/// # Errors
///
/// Returns an explanation if a file cannot be used.
pub fn profile_for_files(files: &[PathBuf]) -> Result<Profile, String> {
    let mut profile = Profile {
        name: "Files from the command line".to_owned(),
        start: StartChoice::Rom,
        ..Profile::default()
    };
    if files
        .iter()
        .any(|path| read_rom(path).is_ok() || read_disk(path).is_ok())
    {
        return macintosh_for_files(files, profile);
    }
    let (mut floppies, mut volumes) = (0, 0);
    for path in files {
        let (list, count, start) = match read(path)? {
            Media::SystemRom(_) => {
                profile.system_rom.clone_from(path);
                continue;
            }
            Media::DiskRom(_) => {
                profile.disk_rom.clone_from(path);
                continue;
            }
            Media::Disk(_) => (&mut profile.floppies, &mut floppies, StartChoice::Floppy),
            Media::Volume(_) => {
                if profile.hard_disk_slot == 0 {
                    profile.hard_disk_slot = 7;
                }
                (&mut profile.volumes, &mut volumes, StartChoice::HardDisk)
            }
        };
        if let Some(place) = list.get_mut(*count) {
            place.clone_from(path);
            *count += 1;
        }
        if profile.start == StartChoice::Rom {
            profile.start = start;
        }
    }
    Ok(profile)
}

/// Fills a profile with files for the Macintosh (REQ-UI-010, REQ-UI-020).
fn macintosh_for_files(files: &[PathBuf], mut profile: Profile) -> Result<Profile, String> {
    profile.computer = Computer::MacintoshPlus;
    let (mut floppies, mut hard_disks) = (0, 0);
    for path in files {
        if let Ok(rom) = read_rom(path) {
            profile.computer = rom.computer;
            profile.macintosh_rom_mut().clone_from(path);
            continue;
        }
        let (list, count) = match read_disk(path)? {
            MacDisk::Floppy(_) => (&mut profile.macintosh_floppies, &mut floppies),
            MacDisk::HardDisk(_) => (&mut profile.macintosh_disks, &mut hard_disks),
            MacDisk::Cd(_) => {
                // Only one of the models has a drive for it.
                profile.computer = Computer::Quadra800;
                profile.macintosh_cd.clone_from(path);
                continue;
            }
        };
        if let Some(place) = list.get_mut(*count) {
            place.clone_from(path);
            *count += 1;
        }
    }
    Ok(profile)
}

/// Names a chosen file that does not exist (REQ-UI-013).
fn missing_file<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> Option<String> {
    files
        .into_iter()
        .find(|path| !path.as_os_str().is_empty() && !path.is_file())
        .map(|path| format!("{} cannot be found.", file_name(path)))
}

/// Names a file that is chosen for both drives of a pair (REQ-DISK-004,
/// REQ-UI-013).
fn file_used_twice(pairs: Vec<&[PathBuf; 2]>) -> Option<String> {
    pairs
        .into_iter()
        .find(|pair| !pair[0].as_os_str().is_empty() && is_same_file(&pair[0], &pair[1]))
        .map(|pair| {
            format!(
                "{} can only be in one drive at a time.",
                file_name(&pair[0])
            )
        })
}

/// Says whether two paths lead to the same file (REQ-DISK-004).
///
/// The same disk in two drives would be saved twice, and one set of changes
/// would be lost.
pub fn is_same_file(first: &Path, second: &Path) -> bool {
    match (first.canonicalize(), second.canonicalize()) {
        (Ok(first), Ok(second)) => first == second,
        _ => false,
    }
}

/// Returns the name of a file without its folder (REQ-UI-005).
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(OsStr::new(""))
        .to_string_lossy()
        .into_owned()
}

/// Reads a file and puts its name in front of any error (REQ-UI-005).
fn read(path: &Path) -> Result<Media, String> {
    read_media(path).map_err(|error| format!("Cannot use {}: {error}.", file_name(path)))
}

/// Starts from a slot if a card has one (REQ-CORE-018).
fn slot_or_first(slot: Option<usize>) -> StartFrom {
    slot.map_or(StartFrom::FirstCard, StartFrom::Slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macintosh::tests::looping_rom;
    use crate::profile::ModelChoice;
    use std::fs;

    /// Checks that the built-in BASIC needs no files and takes the chosen
    /// memory (REQ-UI-013).
    #[test]
    fn basic_starts_without_files() {
        let profile = Profile {
            model: ModelChoice::Iie,
            memory: 576,
            ..Profile::default()
        };
        let launch = Launch {
            profile: &profile,
            rom_folder: None,
        };
        let launched = launch.start(44_100).unwrap();
        assert_eq!(launched.emulator.model(), Model::AppleIIe);
        let memory = launched.emulator.machine().bus.memory.size();
        assert_eq!(memory, MemorySize::K576);
    }

    /// Checks that each missing part is named in turn until the machine starts
    /// (REQ-UI-013).
    #[test]
    fn missing_parts_are_named() {
        let folder = std::env::temp_dir().join(format!("rustapple-launch-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut profile = Profile {
            start: StartChoice::Floppy,
            disk_slot: 0,
            ..Profile::default()
        };
        let problem = |profile: &Profile| {
            let launch = Launch {
                profile,
                rom_folder: Some(&folder),
            };
            launch.problem().unwrap_or_default()
        };
        assert!(problem(&profile).contains("system ROM"));
        fs::write(folder.join(SYSTEM_ROM), vec![0xEA; 0x3000]).unwrap();
        assert!(problem(&profile).contains("Disk II controller in"));
        profile.disk_slot = 6;
        assert!(problem(&profile).contains("256 bytes"));
        fs::write(folder.join(DISK_ROM), [0; 256]).unwrap();
        assert!(problem(&profile).contains("drive 1"));
        profile.floppies[0] = folder.join("game.dsk");
        assert_eq!(problem(&profile), "game.dsk cannot be found.");
        fs::write(&profile.floppies[0], [0; 10]).unwrap();
        assert_eq!(problem(&profile), "");

        let launch = |profile: &Profile| {
            Launch {
                profile,
                rom_folder: Some(&folder),
            }
            .start(44_100)
        };
        assert!(launch(&profile).unwrap_err().contains("143360 bytes"));
        fs::write(&profile.floppies[0], vec![0; 143_360]).unwrap();
        assert_eq!(launch(&profile).unwrap().disks.name(0), "game.dsk");
        profile.floppies[1] = folder.join("./game.dsk");
        assert!(problem(&profile).contains("one drive at a time"));
        profile.floppies[1] = PathBuf::new();

        // The same files on the command line give the same machine.
        let files = [folder.join(SYSTEM_ROM), profile.floppies[0].clone()];
        let from_files = profile_for_files(&files).unwrap();
        assert_eq!(from_files.start, StartChoice::Floppy);
        assert_eq!(from_files.floppies, profile.floppies);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Checks that a Macintosh starts from the ROM folder and from the command
    /// line, and that a wrong file is explained (REQ-MAC-003, REQ-UI-010,
    /// REQ-UI-020).
    #[test]
    fn macintosh_needs_only_its_rom() {
        let folder = std::env::temp_dir().join(format!("rustapple-mac-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut profile = Profile {
            computer: Computer::MacintoshPlus,
            macintosh_memory: 1,
            ..Profile::default()
        };
        let start = |profile: &Profile| {
            Launch {
                profile,
                rom_folder: Some(&folder),
            }
            .start_any(44_100)
        };
        assert!(start(&profile).unwrap_err().contains("128 KB"));
        let rom = folder.join(MACINTOSH_ROM);
        fs::write(&rom, looping_rom(Computer::MacintoshPlus)).unwrap();
        let Ok(Started::Macintosh(mac, _)) = start(&profile) else {
            panic!("the Macintosh should start");
        };
        assert_eq!(mac.megabytes(), 1);
        let from_files = profile_for_files(std::slice::from_ref(&rom)).unwrap();
        assert_eq!(from_files.computer, Computer::MacintoshPlus);
        assert_eq!(from_files.macintosh_rom, rom);

        let floppy = folder.join("System Tools.img");
        fs::write(&floppy, vec![0; 819_200]).unwrap();
        let from_files = profile_for_files(&[floppy.clone(), rom]).unwrap();
        assert_eq!(from_files.macintosh_floppies[0], floppy);
        let Ok(Started::Macintosh(_, disks)) = start(&from_files) else {
            panic!("the Macintosh should start with a disk");
        };
        assert_eq!(disks.name(0), "System Tools.img");
        profile.macintosh_disks[0] = floppy;
        assert!(start(&profile).is_ok(), "the kind follows from the file");
        profile.macintosh_disks[0] = folder.join("none");
        assert!(start(&profile).unwrap_err().contains("cannot be found"));
        profile.macintosh_disks[0] = PathBuf::new();

        // The other model needs a ROM of its own.
        profile.computer = Computer::MacintoshIici;
        assert!(start(&profile).unwrap_err().contains("512 KB"));
        profile.iici_rom.clone_from(&from_files.macintosh_rom);
        assert!(start(&profile).unwrap_err().contains("of a Macintosh Plus"));
        profile.iici_rom = PathBuf::new();
        let rom = folder.join(IICI_ROM);
        fs::write(&rom, looping_rom(Computer::MacintoshIici)).unwrap();
        let Ok(Started::Macintosh(mac, _)) = start(&profile) else {
            panic!("the Macintosh IIci should start");
        };
        assert_eq!((mac.megabytes(), mac.picture_size()), (8, (640, 480)));
        assert_eq!(mac.frame_time().as_millis(), 15);
        assert_eq!(profile_for_files(&[rom]).unwrap().computer, mac.computer());

        // The Quadra 800 has a CD-ROM drive and ignores the floppy disks.
        profile.computer = Computer::Quadra800;
        assert!(start(&profile).unwrap_err().contains("1024 KB"));
        fs::write(folder.join(QUADRA_ROM), looping_rom(Computer::Quadra800)).unwrap();
        profile.macintosh_floppies[0] = folder.join("none");
        profile.macintosh_cd = folder.join("disc.iso");
        assert!(
            start(&profile)
                .unwrap_err()
                .contains("disc.iso cannot be found")
        );
        let mut disc = vec![0; 0x10000];
        disc[..4].copy_from_slice(b"ER\x08\x00");
        fs::write(&profile.macintosh_cd, disc).unwrap();
        let Ok(Started::Macintosh(mut mac, disks)) = start(&profile) else {
            panic!("the Quadra 800 should start");
        };
        assert!(mac.has_cd());
        assert_eq!((mac.megabytes(), disks.name(4)), (40, "disc.iso".into()));
        let from_files = profile_for_files(std::slice::from_ref(&profile.macintosh_cd)).unwrap();
        assert_eq!(from_files.computer, Computer::Quadra800);
        profile.macintosh_floppies[0] = PathBuf::new();
        profile.computer = Computer::MacintoshPlus;

        profile.macintosh_rom = folder.join("other.bin");
        fs::write(&profile.macintosh_rom, [0; 100]).unwrap();
        assert!(start(&profile).unwrap_err().contains("not 100"));
        fs::remove_dir_all(folder).unwrap();
    }
}
