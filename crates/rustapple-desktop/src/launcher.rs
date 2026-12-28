//! The decisions behind the launcher.

use std::path::PathBuf;

use rustapple_core::memory::MemorySize;
use rustapple_core::slots::{CardKind, SLOT_COUNT};
use slint::{ModelRc, SharedString, VecModel};

use crate::launch::{Launch, Started, file_name};
use crate::profile::{Computer, DiskChanges, ModelChoice, Profile, ProfileStore, StartChoice};
use crate::rom_folder::{DISK_ROM, IICI_ROM, MACINTOSH_ROM, QUADRA_ROM, SYSTEM_ROM};
use crate::ui::{FileChoice, LauncherState, SlotView};

/// The ways to start in the order of the cards (REQ-UI-013).
const STARTS: [StartChoice; 4] = [
    StartChoice::Basic,
    StartChoice::Floppy,
    StartChoice::HardDisk,
    StartChoice::Rom,
];

/// The rules for changed disks in the order of the choices (REQ-DISK-004).
const DISK_CHANGES: [DiskChanges; 3] = [DiskChanges::Ask, DiskChanges::Save, DiskChanges::Protect];

/// The files in the order of the list (REQ-UI-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// The system ROM.
    SystemRom,
    /// The ROM of the Disk II controller.
    DiskRom,
    /// The floppy disk in drive 0 or 1.
    Floppy(usize),
    /// The hard disk 0 or 1.
    Volume(usize),
    /// The ROM of the Macintosh.
    MacintoshRom,
    /// The floppy disk in drive 0 or 1 of the Macintosh.
    MacintoshFloppy(usize),
    /// The hard disk 0 or 1 of the Macintosh.
    MacintoshDisk(usize),
    /// The CD in the drive of the Macintosh.
    MacintoshCd,
}

impl FileKind {
    /// All files (REQ-UI-013).
    pub const ALL: [Self; 12] = [
        Self::SystemRom,
        Self::DiskRom,
        Self::Floppy(0),
        Self::Floppy(1),
        Self::Volume(0),
        Self::Volume(1),
        Self::MacintoshRom,
        Self::MacintoshFloppy(0),
        Self::MacintoshFloppy(1),
        Self::MacintoshDisk(0),
        Self::MacintoshDisk(1),
        Self::MacintoshCd,
    ];

    /// Names the file for the list and the file dialog (REQ-UI-013).
    pub fn title(self) -> String {
        match self {
            Self::SystemRom => "System ROM".to_owned(),
            Self::DiskRom => "Disk II ROM".to_owned(),
            Self::Floppy(drive) | Self::MacintoshFloppy(drive) => {
                format!("Floppy disk in drive {}", drive + 1)
            }
            Self::Volume(unit) | Self::MacintoshDisk(unit) => format!("Hard disk {}", unit + 1),
            Self::MacintoshRom => "Macintosh ROM".to_owned(),
            Self::MacintoshCd => "CD-ROM".to_owned(),
        }
    }
}

/// The profile being edited, with the saved ones around it (REQ-UI-013,
/// REQ-UI-014).
///
/// Nothing here draws or asks anything, so all of it can be tested without a
/// window.
#[derive(Debug)]
pub struct Launcher {
    draft: Profile,
    saved: Vec<Profile>,
    /// The saved profile that the draft comes from.
    selected: Option<usize>,
    store: ProfileStore,
    rom_folder: Option<PathBuf>,
    /// The outcome of the last action, if there is something to say.
    message: String,
}

impl Launcher {
    /// Reads the saved profiles and starts with a new one (REQ-UI-013,
    /// REQ-UI-014).
    pub fn new(store: ProfileStore, rom_folder: Option<PathBuf>) -> Self {
        Self {
            draft: Profile::default(),
            saved: store.load(),
            selected: None,
            store,
            rom_folder,
            message: String::new(),
        }
    }

    /// Returns the profile being edited (REQ-UI-013).
    pub fn draft(&self) -> &Profile {
        &self.draft
    }

    /// Replaces the profile being edited, for example by one made from the
    /// command line (REQ-UI-010).
    pub fn edit(&mut self, profile: Profile) {
        self.draft = profile;
        self.selected = None;
        self.message.clear();
    }

    /// Continues with a saved profile (REQ-UI-014).
    pub fn select(&mut self, index: usize) {
        if let Some(profile) = self.saved.get(index) {
            self.draft = profile.clone();
            self.selected = Some(index);
            self.message.clear();
        }
    }

    /// Saves the draft under its name (REQ-UI-014).
    pub fn save(&mut self) {
        self.message = match self.store.save(&self.draft) {
            Ok(()) => format!("Saved {}.", self.draft.name),
            Err(error) => format!("Cannot save the machine: {error}."),
        };
        self.reload();
    }

    /// Deletes the selected profile. The draft stays as it is (REQ-UI-014).
    pub fn delete(&mut self) {
        let Some(profile) = self.selected.and_then(|index| self.saved.get(index)) else {
            return;
        };
        self.message = match self.store.delete(&profile.name) {
            Ok(()) => format!("Deleted {}.", profile.name),
            Err(error) => format!("Cannot delete the machine: {error}."),
        };
        self.reload();
    }

    /// Reads the saved profiles again and finds the draft among them
    /// (REQ-UI-014).
    fn reload(&mut self) {
        self.saved = self.store.load();
        self.selected = self
            .saved
            .iter()
            .position(|profile| profile.name == self.draft.name);
    }

    /// Changes the name (REQ-UI-014).
    pub fn rename(&mut self, name: &str) {
        name.clone_into(&mut self.draft.name);
        self.message.clear();
    }

    /// Chooses the computer by its place in the row (REQ-UI-020).
    ///
    /// The name follows as long as the user has not typed one.
    pub fn set_computer(&mut self, index: usize) {
        let Some(computer) = Computer::ALL.get(index) else {
            return;
        };
        if self.draft.name == self.draft.computer.usual_name() {
            computer.usual_name().clone_into(&mut self.draft.name);
        }
        self.draft.computer = *computer;
        self.message.clear();
    }

    /// Chooses what to start from, by its place in the row (REQ-UI-013).
    ///
    /// The card that this needs is added if it is missing.
    pub fn set_start(&mut self, index: usize) {
        let Some(start) = STARTS.get(index) else {
            return;
        };
        self.draft.start = *start;
        self.message.clear();
        if *start == StartChoice::Floppy && self.draft.disk_slot == 0 {
            self.draft.set_slot(self.free_slot(6), CardKind::DiskII);
        }
        if *start == StartChoice::HardDisk && self.draft.hard_disk_slot == 0 {
            self.draft.set_slot(self.free_slot(7), CardKind::HardDisk);
        }
    }

    /// Returns the usual slot of a card, or the highest free one if another card
    /// is there (REQ-UI-013).
    fn free_slot(&self, usual: usize) -> usize {
        let slots = self.draft.slots();
        std::iter::once(usual)
            .chain((1..=SLOT_COUNT).rev())
            .find(|slot| slots.card(*slot) == CardKind::Empty)
            .unwrap_or(usual)
    }

    /// Chooses the model of the built-in ROM (REQ-UI-013).
    pub fn set_model(&mut self, index: usize) {
        if let Some(model) = ModelChoice::ALL.get(index) {
            self.draft.model = *model;
            self.message.clear();
        }
    }

    /// Says whether the profile describes a Macintosh (REQ-UI-020).
    fn is_macintosh(&self) -> bool {
        self.draft.computer.is_macintosh()
    }

    /// Chooses the memory by its place among the model's sizes (REQ-CORE-015,
    /// REQ-MAC-004, REQ-UI-013).
    pub fn set_memory(&mut self, index: usize) {
        if self.is_macintosh() {
            if let Some(size) = self.draft.computer.megabytes().get(index) {
                self.draft.set_macintosh_memory(*size);
                self.message.clear();
            }
            return;
        }
        if let Some(size) = MemorySize::choices(self.launch().model()).get(index) {
            self.draft.memory = size.kilobytes();
            self.message.clear();
        }
    }

    /// Puts a card in a slot, or takes it out for slot 0 (REQ-CORE-016,
    /// REQ-UI-013).
    ///
    /// If the slot holds the other card, the two change places. Dropping one
    /// without a word would be a surprise.
    pub fn place(&mut self, card: CardKind, slot: usize) {
        let slots = self.draft.slots();
        self.message.clear();
        let old = slots.slot_of(card);
        if let Some(old) = old {
            self.draft.set_slot(old, CardKind::Empty);
        }
        if (1..=SLOT_COUNT).contains(&slot) {
            let other = slots.card(slot);
            self.draft.set_slot(slot, card);
            if let Some(old) = old.filter(|old| *old != slot && other != CardKind::Empty) {
                self.draft.set_slot(old, other);
            }
        }
    }

    /// Chooses a file, or none with an empty path (REQ-UI-013).
    pub fn set_file(&mut self, kind: FileKind, path: PathBuf) {
        self.message.clear();
        *match kind {
            FileKind::SystemRom => &mut self.draft.system_rom,
            FileKind::DiskRom => &mut self.draft.disk_rom,
            FileKind::Floppy(drive) => &mut self.draft.floppies[drive],
            FileKind::Volume(unit) => &mut self.draft.volumes[unit],
            FileKind::MacintoshRom => self.draft.macintosh_rom_mut(),
            FileKind::MacintoshFloppy(drive) => &mut self.draft.macintosh_floppies[drive],
            FileKind::MacintoshDisk(unit) => &mut self.draft.macintosh_disks[unit],
            FileKind::MacintoshCd => &mut self.draft.macintosh_cd,
        } = path;
    }

    /// Shows a message, for example why a disk could not be created
    /// (REQ-UI-013).
    pub fn say(&mut self, message: String) {
        self.message = message;
    }

    /// Chooses what happens when a program writes to a disk (REQ-DISK-004,
    /// REQ-UI-013).
    pub fn set_disk_changes(&mut self, index: usize) {
        if let Some(choice) = DISK_CHANGES.get(index) {
            self.draft.disk_changes = *choice;
            self.message.clear();
        }
    }

    /// Creates the machine (REQ-UI-013, REQ-UI-020). If that fails, the reason is shown.
    pub fn start(&mut self, sample_rate: u32) -> Option<Started> {
        match self.launch().start_any(sample_rate) {
            Ok(started) => {
                self.message.clear();
                Some(started)
            }
            Err(reason) => {
                self.message = reason;
                None
            }
        }
    }

    /// Joins the draft with the ROM folder (REQ-UI-010, REQ-UI-013).
    fn launch(&self) -> Launch<'_> {
        Launch {
            profile: &self.draft,
            rom_folder: self.rom_folder.as_deref(),
        }
    }

    /// Describes one file for the list (REQ-UI-010, REQ-UI-013).
    fn file(&self, kind: FileKind) -> FileChoice {
        let slots = self.draft.slots();
        let launch = self.launch();
        let has = |card| slots.slot_of(card).is_some();
        let found = |found: Option<PathBuf>, name: &str, otherwise: &str| match found {
            Some(_) => format!("Using {name} from the ROM folder"),
            None => otherwise.to_owned(),
        };
        let (rom_name, rom_hint) = match self.draft.computer {
            Computer::MacintoshIici => (IICI_ROM, "From your own Macintosh IIci, 512 KB"),
            Computer::Quadra800 => (QUADRA_ROM, "From your own Quadra 800, 1 MB"),
            _ => (MACINTOSH_ROM, "From your own Macintosh Plus, 128 KB"),
        };
        let (path, needed, hint) = match kind {
            FileKind::SystemRom => (
                &self.draft.system_rom,
                true,
                found(
                    launch.system_rom(),
                    SYSTEM_ROM,
                    "From your own Apple II, 12 to 32 KB",
                ),
            ),
            FileKind::DiskRom => (
                &self.draft.disk_rom,
                has(CardKind::DiskII),
                found(
                    launch.disk_rom(),
                    DISK_ROM,
                    "From your own controller, 256 bytes",
                ),
            ),
            FileKind::Floppy(drive) => (
                &self.draft.floppies[drive],
                has(CardKind::DiskII),
                "A .dsk, .do, .po or .nib file".to_owned(),
            ),
            FileKind::Volume(unit) => (
                &self.draft.volumes[unit],
                has(CardKind::HardDisk),
                "A .hdv, .po or .2mg file".to_owned(),
            ),
            FileKind::MacintoshRom => (
                self.draft.macintosh_rom(),
                true,
                found(launch.macintosh_rom(), rom_name, rom_hint),
            ),
            FileKind::MacintoshFloppy(drive) => (
                &self.draft.macintosh_floppies[drive],
                self.draft.computer.has_floppies(),
                "An image with 400 or 800 KB".to_owned(),
            ),
            FileKind::MacintoshDisk(unit) => (
                &self.draft.macintosh_disks[unit],
                true,
                "An image of a disk or of its file system".to_owned(),
            ),
            FileKind::MacintoshCd => (
                &self.draft.macintosh_cd,
                self.draft.computer.has_cd(),
                "An .iso file, for example of Mac OS 8.1".to_owned(),
            ),
        };
        let is_used = match kind {
            FileKind::MacintoshRom
            | FileKind::MacintoshFloppy(_)
            | FileKind::MacintoshDisk(_)
            | FileKind::MacintoshCd => self.is_macintosh(),
            _ => !self.is_macintosh() && self.draft.start != StartChoice::Basic,
        };
        FileChoice {
            title: kind.title().into(),
            file: file_name(path).into(),
            hint: hint.into(),
            hard_disk: matches!(kind, FileKind::Volume(_) | FileKind::MacintoshDisk(_)),
            rom: matches!(
                kind,
                FileKind::SystemRom | FileKind::DiskRom | FileKind::MacintoshRom
            ),
            cd: kind == FileKind::MacintoshCd,
            can_create: matches!(kind, FileKind::MacintoshDisk(_)) && path.as_os_str().is_empty(),
            needed: needed && is_used,
        }
    }

    /// Describes the slots, with the one for memory first (REQ-CORE-015,
    /// REQ-CORE-016, REQ-UI-013).
    ///
    /// Memory cards are not chosen here. They follow from the memory size, and
    /// showing them makes clear what the size means.
    fn slots(&self) -> Vec<SlotView> {
        let size = self.launch().memory();
        let (label, card) = match (self.launch().model().is_iie(), size) {
            (false, MemorySize::K48) => ("Slot 0", ""),
            (false, _) => ("Slot 0", "Language card"),
            (true, MemorySize::K48 | MemorySize::K64) => ("Auxiliary", ""),
            (true, MemorySize::K128) => ("Auxiliary", "64 KB card"),
            (true, _) => ("Auxiliary", "Memory expansion"),
        };
        let view = |label: SharedString, card: &str| SlotView {
            label,
            card: if card.is_empty() { "Empty" } else { card }.into(),
            used: !card.is_empty(),
        };
        let layout = self.draft.slots();
        let others = (1..=SLOT_COUNT).map(|slot| {
            let card = match layout.card(slot) {
                CardKind::Empty => "",
                CardKind::DiskII => "Disk II",
                CardKind::HardDisk => "Hard disk",
            };
            view(slint::format!("Slot {slot}"), card)
        });
        std::iter::once(view(label.into(), card))
            .chain(others)
            .collect()
    }

    /// Brings the launcher view up to date (REQ-UI-013, REQ-UI-014,
    /// REQ-UI-019).
    pub fn show(&self, state: &LauncherState<'_>) {
        let launch = self.launch();
        let (model, memory) = (launch.model(), launch.memory());
        let sizes = MemorySize::choices(model);
        let position = |found: Option<usize>| found.map_or(-1, |index| index as i32);

        state.set_profiles(strings(self.saved.iter().map(|profile| &profile.name)));
        state.set_profile(position(self.selected));
        state.set_name(self.draft.name.as_str().into());
        state.set_message(self.message.as_str().into());
        let start = STARTS.iter().position(|start| *start == self.draft.start);
        state.set_start(position(start));
        let choice = ModelChoice::ALL.iter().position(|m| *m == self.draft.model);
        state.set_model(position(choice));
        state.set_memory_sizes(strings(sizes.iter().map(|size| match size {
            MemorySize::K1088 => "1 MB".to_owned(),
            _ => format!("{} KB", size.kilobytes()),
        })));
        state.set_memory(position(sizes.iter().position(|size| *size == memory)));
        state.set_memory_note(memory_note(memory, model.is_iie()).into());
        let files = FileKind::ALL.map(|kind| self.file(kind)).to_vec();
        state.set_files(ModelRc::new(VecModel::from(files)));
        let changes = DISK_CHANGES
            .iter()
            .position(|choice| *choice == self.draft.disk_changes);
        state.set_disk_changes(position(changes));
        state.set_disk_slot(self.draft.disk_slot as i32);
        state.set_hard_disk_slot(self.draft.hard_disk_slot as i32);
        state.set_slots(ModelRc::new(VecModel::from(self.slots())));
        state.set_problem(launch.problem().unwrap_or_default().into());
        let start = match self.draft.start {
            StartChoice::Basic => "RustApple BASIC".to_owned(),
            StartChoice::Rom => "the prompt of the ROM".to_owned(),
            StartChoice::Floppy => file_name(&self.draft.floppies[0]),
            StartChoice::HardDisk => file_name(&self.draft.volumes[0]),
        };
        let kilobytes = memory.kilobytes();
        state.set_summary(slint::format!("{model}, {kilobytes} KB, starts {start}"));
        state.set_macintosh(self.is_macintosh());
        let computer = Computer::ALL
            .iter()
            .position(|computer| *computer == self.draft.computer);
        state.set_computer(position(computer));
        state.set_computer_note(
            match self.draft.computer {
                Computer::AppleIi => "The II Plus and the IIe, with BASIC built in.",
                Computer::MacintoshPlus => "Black and white. Runs System 7 and older.",
                Computer::MacintoshIici => "256 colours. Runs System 6.0.4 to 7.5.5.",
                Computer::Quadra800 => "Fast, with a CD-ROM drive. Runs System 7.5 to Mac OS 8.1.",
            }
            .into(),
        );
        if self.is_macintosh() {
            self.show_macintosh(state);
        }
    }

    /// Replaces what is different for a Macintosh (REQ-MAC-004, REQ-UI-020).
    fn show_macintosh(&self, state: &LauncherState<'_>) {
        let computer = self.draft.computer;
        let (sizes, megabytes) = (computer.megabytes(), self.draft.macintosh_memory());
        state.set_memory_sizes(strings(sizes.iter().map(|size| format!("{size} MB"))));
        let position = sizes.iter().position(|size| *size == megabytes);
        state.set_memory(position.map_or(-1, |index| index as i32));
        state.set_memory_note(
            match (computer, megabytes) {
                (Computer::MacintoshIici, 2) => "Enough for System 6 in black and white",
                (Computer::MacintoshIici, 8) => "The most that System 6 can use",
                (Computer::MacintoshIici, _) => {
                    "Needs 32-bit addressing in the Memory control panel"
                }
                (Computer::Quadra800, 8) => "As it was sold. Enough for System 7.5",
                (Computer::Quadra800, 40) => "Plenty for Mac OS 8.1",
                (Computer::Quadra800, 72) => "For many programs at the same time",
                (Computer::Quadra800, _) => "The most that a Quadra 800 can hold",
                (_, 1) => "As it was sold. Enough for System 6",
                (_, 2) => "Enough for System 7",
                _ => "The most that a Macintosh Plus can hold",
            }
            .into(),
        );
        // The floppy drives come before the hard disks when it starts, and a CD
        // is used only if no hard disk has a system.
        let floppies = computer
            .has_floppies()
            .then_some(&self.draft.macintosh_floppies);
        let cd = computer.has_cd().then_some(&self.draft.macintosh_cd);
        let start = floppies
            .into_iter()
            .flatten()
            .chain(&self.draft.macintosh_disks)
            .chain(cd)
            .find(|path| !path.as_os_str().is_empty())
            .map_or("waits for a disk".to_owned(), |path| {
                format!("starts {}", file_name(path))
            });
        state.set_summary(slint::format!(
            "{}, {megabytes} MB, {start}",
            computer.usual_name()
        ));
    }
}

/// Fills in the lists that never change (REQ-UI-013).
pub fn show_choices(state: &LauncherState<'_>) {
    state.set_computers(strings([
        "Apple II",
        "Macintosh Plus",
        "Macintosh IIci",
        "Quadra 800",
    ]));
    state.set_models(strings(
        ModelChoice::ALL.map(|model| model.model().to_string()),
    ));
    let slots = (1..=SLOT_COUNT).map(|slot| format!("Slot {slot}"));
    state.set_slot_names(strings(
        std::iter::once("Not installed".to_owned()).chain(slots),
    ));
}

/// Turns texts into a list for Slint (REQ-UI-019).
pub fn strings(texts: impl IntoIterator<Item = impl AsRef<str>>) -> ModelRc<SharedString> {
    let texts = texts.into_iter().map(|text| text.as_ref().into());
    ModelRc::new(VecModel::from_iter(texts))
}

/// Explains a memory size (REQ-CORE-015, REQ-UI-013).
fn memory_note(size: MemorySize, is_iie: bool) -> &'static str {
    match size {
        MemorySize::K48 => "Main memory without a language card",
        MemorySize::K64 if is_iie => "Main memory without an auxiliary card",
        MemorySize::K64 => "Main memory and a 16 KB language card",
        MemorySize::K128 => "Main and auxiliary memory, for double hi-res",
        MemorySize::K576 => "128 KB and seven more auxiliary banks",
        MemorySize::K1088 => "128 KB and fifteen more auxiliary banks",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Returns a launcher that keeps its profiles in a folder of its own
    /// (REQ-MAINT-002).
    fn launcher(folder: &Path) -> Launcher {
        Launcher::new(ProfileStore::at(folder), None)
    }

    /// Checks that a choice brings the card it needs and that cards change
    /// places (REQ-UI-013).
    #[test]
    fn cards_follow_the_choices() {
        let mut launcher = launcher(Path::new("/no/such/folder"));
        launcher.set_start(2);
        assert_eq!(launcher.draft().hard_disk_slot, 7);
        launcher.place(CardKind::HardDisk, 6);
        assert_eq!(launcher.draft().hard_disk_slot, 6);
        assert_eq!(launcher.draft().disk_slot, 7);
        launcher.place(CardKind::DiskII, 0);
        assert_eq!(launcher.draft().disk_slot, 0);
        assert!(!launcher.file(FileKind::Floppy(0)).needed);
        assert!(launcher.file(FileKind::Volume(0)).needed);
        launcher.set_start(1);
        assert_eq!(launcher.draft().disk_slot, 7);
        assert_eq!(launcher.draft().hard_disk_slot, 6);
    }

    /// Checks that memory cards appear in their slot (REQ-UI-013).
    #[test]
    fn memory_is_shown_as_a_card() {
        let mut launcher = launcher(Path::new("/no/such/folder"));
        assert_eq!(launcher.slots()[0].card, "Language card");
        launcher.set_memory(0);
        assert_eq!(launcher.slots()[0].card, "Empty");
        launcher.set_model(2);
        launcher.set_memory(2);
        assert_eq!(launcher.draft().memory, 576);
        assert_eq!(launcher.slots()[0].card, "Memory expansion");
    }

    /// Checks saving, selecting and deleting through the launcher
    /// (REQ-UI-014).
    #[test]
    fn profiles_can_be_managed() {
        let folder =
            std::env::temp_dir().join(format!("rustapple-launcher-{}", std::process::id()));
        let mut launcher = launcher(&folder);
        launcher.rename("Second");
        launcher.save();
        launcher.rename("First");
        launcher.set_start(3);
        launcher.save();
        assert_eq!(launcher.selected, Some(0));
        launcher.select(1);
        assert_eq!(launcher.draft().start, StartChoice::Basic);
        launcher.delete();
        assert_eq!((launcher.saved.len(), launcher.selected), (1, None));
        assert!(launcher.start(44_100).is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Checks that a failed start says why (REQ-UI-013).
    #[test]
    fn failure_is_explained() {
        let mut launcher = launcher(Path::new("/no/such/folder"));
        launcher.set_start(3);
        assert!(launcher.start(44_100).is_none());
        assert!(launcher.message.contains("system ROM"));
    }

    /// Checks that choosing a Macintosh changes the files, the memory and the
    /// name, unless the user has given one (REQ-UI-020).
    #[test]
    fn computer_changes_the_settings() {
        let mut launcher = launcher(Path::new("/no/such/folder"));
        launcher.set_computer(1);
        assert_eq!(launcher.draft().name, "Macintosh Plus");
        launcher.set_memory(0);
        assert_eq!(launcher.draft().macintosh_memory, 1);
        assert_eq!(launcher.draft().memory, 0);
        launcher.set_start(1);
        let needed = FileKind::ALL.map(|kind| launcher.file(kind).needed);
        assert_eq!(needed[..6], [false; 6]);
        assert_eq!(needed[6..], [true, true, true, true, true, false]);
        launcher.set_computer(3);
        assert_eq!(launcher.draft().name, "Quadra 800");
        let needed = FileKind::ALL.map(|kind| launcher.file(kind).needed);
        assert_eq!(needed[6..], [true, false, false, true, true, true]);
        launcher.set_memory(3);
        assert_eq!(launcher.draft().quadra_memory, 136);
        assert_eq!(launcher.draft().macintosh_memory, 1);
        launcher.rename("Mine");
        launcher.set_computer(0);
        assert_eq!(launcher.draft().name, "Mine");
        assert!(!launcher.file(FileKind::MacintoshRom).needed);
    }
}
