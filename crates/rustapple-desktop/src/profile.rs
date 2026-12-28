//! Machine profiles and the folder they are kept in.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustapple_core::memory::MemorySize;
use rustapple_core::rom::Model;
use rustapple_core::slots::{CardKind, SLOT_COUNT, SlotLayout};
use serde::{Deserialize, Serialize};

/// Names a different profile folder.
const FOLDER_VARIABLE: &str = "RUSTAPPLE_PROFILE_DIR";

/// The computers that can be emulated (REQ-UI-020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Computer {
    /// A member of the Apple II family.
    #[default]
    AppleIi,
    /// A Macintosh Plus.
    MacintoshPlus,
    /// A Macintosh IIci.
    MacintoshIici,
    /// A Quadra 800.
    #[serde(rename = "quadra-800")]
    Quadra800,
}

impl Computer {
    /// All computers in the order in which they are offered (REQ-UI-020).
    pub const ALL: [Self; 4] = [
        Self::AppleIi,
        Self::MacintoshPlus,
        Self::MacintoshIici,
        Self::Quadra800,
    ];

    /// Returns the name of a new profile (REQ-UI-020).
    pub fn usual_name(self) -> &'static str {
        match self {
            Self::AppleIi => "RustApple BASIC",
            Self::MacintoshPlus => "Macintosh Plus",
            Self::MacintoshIici => "Macintosh IIci",
            Self::Quadra800 => "Quadra 800",
        }
    }

    /// Says whether it is any Macintosh (REQ-UI-020).
    pub fn is_macintosh(self) -> bool {
        self != Self::AppleIi
    }

    /// Says whether it has floppy drives that can be used (REQ-MAC-012,
    /// REQ-MAC-024).
    pub fn has_floppies(self) -> bool {
        self != Self::Quadra800
    }

    /// Says whether it has a CD-ROM drive (REQ-MAC-025).
    pub fn has_cd(self) -> bool {
        self == Self::Quadra800
    }

    /// Returns the sizes of memory in megabytes that a Macintosh can have
    /// (REQ-MAC-004, REQ-MAC-018, REQ-MAC-024).
    pub fn megabytes(self) -> &'static [usize] {
        match self {
            Self::AppleIi => &[],
            Self::MacintoshPlus => &[1, 2, 4],
            Self::MacintoshIici => &[2, 8, 32, 128],
            Self::Quadra800 => &[8, 40, 72, 136],
        }
    }
}

/// What a machine starts from (REQ-UI-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartChoice {
    /// The BASIC that comes with the program.
    #[default]
    Basic,
    /// The floppy disk in drive 1.
    Floppy,
    /// The first hard disk volume.
    HardDisk,
    /// The prompt of a ROM that the user supplies.
    Rom,
}

/// What happens to the file when a program writes to a disk (REQ-DISK-004,
/// REQ-UI-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskChanges {
    /// The user decides before a disk with changes is taken away.
    #[default]
    Ask,
    /// The file is saved soon after the program has finished writing.
    Save,
    /// The disk is write protected, so the program cannot change it.
    Protect,
}

/// The models that the built-in ROM can be (REQ-CORE-017, REQ-UI-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelChoice {
    /// An Apple II Plus.
    #[default]
    IiPlus,
    /// An Apple IIe.
    Iie,
    /// An enhanced Apple IIe.
    IieEnhanced,
}

impl ModelChoice {
    /// All choices in the order in which they are offered (REQ-UI-013).
    pub const ALL: [Self; 3] = [Self::IiPlus, Self::Iie, Self::IieEnhanced];

    /// Returns the model of the core (REQ-CORE-005).
    pub fn model(self) -> Model {
        match self {
            Self::IiPlus => Model::AppleIIPlus,
            Self::Iie => Model::AppleIIe,
            Self::IieEnhanced => Model::AppleIIeEnhanced,
        }
    }
}

/// Everything the launcher can set (REQ-UI-013, REQ-UI-014).
///
/// An empty path means that nothing was chosen. Fields that are missing in a
/// file get their default, so older files stay readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The name shown in the list.
    pub name: String,
    /// Which computer it is. The next settings are for the Apple II.
    pub computer: Computer,
    /// What to start from.
    pub start: StartChoice,
    /// The model for the built-in ROM. Other ROMs bring their own.
    pub model: ModelChoice,
    /// Size of the memory in kilobytes, or zero for the model's usual size.
    pub memory: u32,
    /// Slot of the Disk II controller, or zero for none.
    pub disk_slot: usize,
    /// Slot of the hard disk controller, or zero for none.
    pub hard_disk_slot: usize,
    /// The system ROM.
    pub system_rom: PathBuf,
    /// The ROM of the Disk II controller.
    pub disk_rom: PathBuf,
    /// The disks in the two floppy drives.
    pub floppies: [PathBuf; 2],
    /// The two hard disk volumes.
    pub volumes: [PathBuf; 2],
    /// What to do when a program writes to a disk.
    pub disk_changes: DiskChanges,
    /// The ROM of the Macintosh Plus.
    pub macintosh_rom: PathBuf,
    /// Size of the Macintosh Plus's memory in megabytes.
    pub macintosh_memory: usize,
    /// The ROM of the Macintosh IIci.
    pub iici_rom: PathBuf,
    /// Size of the Macintosh IIci's memory in megabytes.
    pub iici_memory: usize,
    /// The ROM of the Quadra 800.
    pub quadra_rom: PathBuf,
    /// Size of the Quadra 800's memory in megabytes.
    pub quadra_memory: usize,
    /// The disks in the two floppy drives of the Macintosh.
    pub macintosh_floppies: [PathBuf; 2],
    /// The two hard disks of the Macintosh.
    pub macintosh_disks: [PathBuf; 2],
    /// The disc in the CD-ROM drive of the Macintosh.
    pub macintosh_cd: PathBuf,
}

impl Default for Profile {
    /// Describes an Apple II Plus with the built-in BASIC and one Disk II
    /// controller (REQ-UI-013).
    fn default() -> Self {
        Self {
            name: Computer::default().usual_name().to_owned(),
            computer: Computer::default(),
            start: StartChoice::default(),
            model: ModelChoice::default(),
            memory: 0,
            disk_slot: 6,
            hard_disk_slot: 0,
            system_rom: PathBuf::new(),
            disk_rom: PathBuf::new(),
            floppies: Default::default(),
            volumes: Default::default(),
            disk_changes: DiskChanges::default(),
            macintosh_rom: PathBuf::new(),
            macintosh_memory: 4,
            iici_rom: PathBuf::new(),
            iici_memory: 8,
            quadra_rom: PathBuf::new(),
            quadra_memory: 40,
            macintosh_floppies: Default::default(),
            macintosh_disks: Default::default(),
            macintosh_cd: PathBuf::new(),
        }
    }
}

impl Profile {
    /// Returns the memory size, adjusted to what a model can have
    /// (REQ-CORE-015, REQ-UI-013).
    pub fn memory_size(&self, model: Model) -> MemorySize {
        MemorySize::choices(model)
            .iter()
            .copied()
            .find(|size| size.kilobytes() == self.memory)
            .unwrap_or(MemorySize::usual(model))
    }

    /// Returns the megabytes of the chosen Macintosh, or its usual ones if the
    /// file contains nonsense (REQ-MAC-004, REQ-MAC-018, REQ-UI-020).
    pub fn macintosh_memory(&self) -> usize {
        let (chosen, usual) = match self.computer {
            Computer::MacintoshIici => (self.iici_memory, 8),
            Computer::Quadra800 => (self.quadra_memory, 40),
            _ => (self.macintosh_memory, 4),
        };
        let is_possible = self.computer.megabytes().contains(&chosen);
        if is_possible { chosen } else { usual }
    }

    /// Changes the memory of the chosen Macintosh (REQ-MAC-004, REQ-MAC-018,
    /// REQ-UI-020).
    pub fn set_macintosh_memory(&mut self, megabytes: usize) {
        *match self.computer {
            Computer::MacintoshIici => &mut self.iici_memory,
            Computer::Quadra800 => &mut self.quadra_memory,
            _ => &mut self.macintosh_memory,
        } = megabytes;
    }

    /// Returns the ROM file of the chosen Macintosh (REQ-UI-020).
    pub fn macintosh_rom(&self) -> &PathBuf {
        match self.computer {
            Computer::MacintoshIici => &self.iici_rom,
            Computer::Quadra800 => &self.quadra_rom,
            _ => &self.macintosh_rom,
        }
    }

    /// Returns the ROM file of the chosen Macintosh for changes (REQ-UI-020).
    pub fn macintosh_rom_mut(&mut self) -> &mut PathBuf {
        match self.computer {
            Computer::MacintoshIici => &mut self.iici_rom,
            Computer::Quadra800 => &mut self.quadra_rom,
            _ => &mut self.macintosh_rom,
        }
    }

    /// Returns the cards in their slots (REQ-CORE-016, REQ-UI-013).
    ///
    /// Numbers that are no slot count as none, since the file can be edited by
    /// hand.
    pub fn slots(&self) -> SlotLayout {
        let mut layout = SlotLayout::empty();
        for (slot, card) in [
            (self.disk_slot, CardKind::DiskII),
            (self.hard_disk_slot, CardKind::HardDisk),
        ] {
            if (1..=SLOT_COUNT).contains(&slot) {
                layout.place(slot, card);
            }
        }
        layout
    }

    /// Puts a card in a slot or empties it (REQ-CORE-016, REQ-UI-013).
    pub fn set_slot(&mut self, slot: usize, card: CardKind) {
        let mut layout = self.slots();
        layout.place(slot, card);
        self.disk_slot = layout.slot_of(CardKind::DiskII).unwrap_or(0);
        self.hard_disk_slot = layout.slot_of(CardKind::HardDisk).unwrap_or(0);
    }
}

/// The folder with the saved profiles (REQ-UI-014).
#[derive(Debug, Clone)]
pub struct ProfileStore {
    folder: Option<PathBuf>,
}

impl ProfileStore {
    /// Uses the folder among the user's settings (REQ-UI-014).
    pub fn open() -> Self {
        let folder = match env::var_os(FOLDER_VARIABLE) {
            Some(folder) => Some(PathBuf::from(folder)),
            None => dirs::config_dir().map(|dir| dir.join("rustapple-ii").join("profiles")),
        };
        Self { folder }
    }

    /// Uses a given folder (REQ-MAINT-002).
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
        }
    }

    /// Reads all profiles in the order of their names (REQ-UI-014).
    ///
    /// Files that cannot be understood are left out, so that one damaged file
    /// does not make the others unreachable.
    pub fn load(&self) -> Vec<Profile> {
        let Some(entries) = self.folder.as_ref().and_then(|dir| fs::read_dir(dir).ok()) else {
            return Vec::new();
        };
        let mut profiles: Vec<Profile> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "toml")
            })
            .filter_map(|path| toml::from_str(&fs::read_to_string(path).ok()?).ok())
            .collect();
        profiles.sort_by_key(|profile| profile.name.to_lowercase());
        profiles
    }

    /// Saves a profile and replaces one of the same name (REQ-UI-014).
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written.
    pub fn save(&self, profile: &Profile) -> io::Result<()> {
        let path = self.path(&profile.name)?;
        let text = toml::to_string_pretty(profile).map_err(io::Error::other)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Writing to a second file first means that a full disk cannot destroy
        // the old one.
        let temporary = path.with_extension("new");
        fs::write(&temporary, text)?;
        fs::rename(temporary, path)
    }

    /// Deletes the profile with a name (REQ-UI-014).
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such file or it cannot be deleted.
    pub fn delete(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path(name)?)
    }

    /// Returns the file for a profile name (REQ-UI-014).
    ///
    /// Characters that some systems do not allow in file names are replaced.
    /// The name inside the file stays as the user typed it.
    fn path(&self, name: &str) -> io::Result<PathBuf> {
        let folder = self
            .folder
            .as_ref()
            .ok_or_else(|| io::Error::other("this system has no folder for settings"))?;
        let mut file: String = name
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        if file.is_empty() {
            return Err(io::Error::other("the profile needs a name"));
        }
        file.push_str(".toml");
        Ok(folder.join(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that profiles survive saving, are sorted and can be deleted
    /// (REQ-UI-014).
    #[test]
    fn profiles_are_kept() {
        let folder = env::temp_dir().join(format!("rustapple-profiles-{}", std::process::id()));
        let store = ProfileStore::at(&folder);
        assert!(store.load().is_empty());

        let mut games = Profile {
            name: "Games: 1/2".to_owned(),
            start: StartChoice::Floppy,
            floppies: [PathBuf::from("/disks/a b.dsk"), PathBuf::new()],
            ..Profile::default()
        };
        games.set_slot(7, CardKind::HardDisk);
        let basic = Profile {
            name: "a first one".to_owned(),
            ..Profile::default()
        };
        store.save(&games).unwrap();
        store.save(&basic).unwrap();
        fs::write(folder.join("damaged.toml"), "start = 5").unwrap();
        assert_eq!(store.load(), [basic, games.clone()]);
        store.delete(&games.name).unwrap();
        assert_eq!(store.load().len(), 1);
        assert!(
            store
                .save(&Profile {
                    name: " ".to_owned(),
                    ..games
                })
                .is_err()
        );
        fs::remove_dir_all(folder).unwrap();
    }

    /// Checks that a short file is completed and that nonsense numbers are
    /// harmless (REQ-UI-014).
    #[test]
    fn files_can_be_edited_by_hand() {
        let profile: Profile =
            toml::from_str("name = \"x\"\nmemory = 5\ndisk_slot = 99\nmacintosh_memory = 3")
                .unwrap();
        assert_eq!(profile.memory_size(Model::AppleIIPlus), MemorySize::K64);
        assert_eq!(profile.memory_size(Model::AppleIIe), MemorySize::K128);
        assert_eq!(profile.slots(), SlotLayout::empty());
        assert_eq!(profile.start, StartChoice::Basic);
        // Files from before the Macintosh do not name a computer.
        assert_eq!(profile.computer, Computer::AppleIi);
        assert_eq!(profile.macintosh_memory(), 4);
        let profile: Profile =
            toml::from_str("computer = \"macintosh-iici\"\niici_memory = 32").unwrap();
        assert_eq!(profile.macintosh_memory(), 32);
        let profile: Profile =
            toml::from_str("computer = \"quadra-800\"\nquadra_memory = 9").unwrap();
        assert_eq!(profile.macintosh_memory(), 40);
    }
}
