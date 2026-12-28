//! Keeps the files of the inserted disks and saves changes to them.

use std::borrow::Cow;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rustapple_core::disk::DiskFormat;
use rustapple_mac::blank_volume;

use crate::launch::{file_name, is_same_file};
use crate::profile::DiskChanges;

/// The number of floppy drives, which come first when all drives are counted.
pub const FLOPPY_DRIVES: usize = 2;

/// The number of the CD-ROM drive, which only a Macintosh has.
pub const CD_DRIVE: usize = 4;

/// The number of all drives: two for floppy disks, two hard disks and one for
/// CDs.
pub const DRIVES: usize = 5;

/// Megabytes of a new hard disk for the Macintosh. Mac OS 8.1 and some programs
/// fit, and the file can still be saved quickly.
const NEW_HARD_DISK: usize = 250;

/// Returns the name of a drive, counted from 0 (REQ-UI-005).
pub fn drive_name(drive: usize) -> String {
    if drive == CD_DRIVE {
        return "CD-ROM drive".to_owned();
    }
    match drive.checked_sub(FLOPPY_DRIVES) {
        None => format!("Drive {}", drive + 1),
        Some(unit) => format!("Hard disk {}", unit + 1),
    }
}

/// What to say about tracks that a sector image cannot hold (REQ-DISK-004).
const LOST_DATA: &str =
    "Tracks in a format of their own are left out. Only a .nib file can hold those.";

/// What the window shows about a disk (REQ-DISK-004, REQ-UI-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiskStatus {
    /// Whether it has changes that are not in the file.
    pub is_changed: bool,
    /// Whether programs cannot write to it.
    pub is_protected: bool,
}

/// A machine whose disks can be saved (REQ-DISK-004, REQ-UI-020).
///
/// Drives are counted from 0, with the hard disks behind the floppy drives. An
/// empty drive has nothing to save, so none of the functions fail.
pub trait DiskHost {
    /// Returns what the window shows about a disk (REQ-DISK-004, REQ-UI-005).
    fn disk_status(&mut self, drive: usize) -> DiskStatus;

    /// Allows or forbids writing to a disk (REQ-DISK-004).
    fn set_protected(&mut self, drive: usize, protected: bool);

    /// Returns the contents of the image file (REQ-DISK-004).
    fn disk_contents(&mut self, drive: usize) -> Option<Cow<'_, [u8]>>;

    /// Notes that the file has the same contents as the disk (REQ-DISK-004).
    fn mark_saved(&mut self, drive: usize);

    /// Returns a number that grows while a hard disk is written to
    /// (REQ-DISK-004).
    fn changes(&mut self, drive: usize) -> u64;

    /// Returns the floppy drive that is turning (REQ-UI-005).
    fn active_drive(&self) -> Option<usize>;

    /// Says whether something on the disk does not fit in its file
    /// (REQ-DISK-004).
    fn has_lost_data(&mut self, _drive: usize) -> bool {
        false
    }
}

/// The files that belong to the inserted disks (REQ-DISK-004).
///
/// The emulated disks live in memory. This type decides when their contents go
/// back to the files.
#[derive(Debug, Default)]
pub struct Disks {
    files: [Option<PathBuf>; DRIVES],
    policy: DiskChanges,
    /// The change counts of the hard disks at the last look.
    last_changes: [u64; DRIVES],
    /// Drives whose file could not be saved, so that it is not tried again and
    /// again.
    failed: [bool; DRIVES],
}

impl Disks {
    /// Creates empty drives with a rule for changes (REQ-DISK-004).
    pub fn new(policy: DiskChanges) -> Self {
        Self {
            policy,
            ..Self::default()
        }
    }

    /// Notes which file has been put into a drive and protects it if the user
    /// wants that (REQ-DISK-004).
    pub fn insert(&mut self, drive: usize, file: PathBuf, machine: &mut dyn DiskHost) {
        self.files[drive] = Some(file);
        self.failed[drive] = false;
        self.last_changes[drive] = 0;
        if self.policy == DiskChanges::Protect {
            machine.set_protected(drive, true);
        }
    }

    /// Notes that a drive is empty (REQ-DISK-004).
    pub fn eject(&mut self, drive: usize) {
        self.files[drive] = None;
    }

    /// Returns the name of the file in a drive, or nothing (REQ-UI-005).
    pub fn name(&self, drive: usize) -> String {
        self.files[drive]
            .as_deref()
            .map_or_else(String::new, file_name)
    }

    /// Finds the drive that a file is in (REQ-DISK-004).
    pub fn drive_with(&self, file: &Path) -> Option<usize> {
        self.files.iter().position(|other| {
            other
                .as_ref()
                .is_some_and(|other| is_same_file(other, file))
        })
    }

    /// Returns the drives with unsaved changes among some drives
    /// (REQ-DISK-004).
    pub fn unsaved(&self, drives: &[usize], machine: &mut dyn DiskHost) -> Vec<usize> {
        let mut unsaved = drives.to_vec();
        unsaved.retain(|drive| machine.disk_status(*drive).is_changed);
        unsaved
    }

    /// Returns the question about unsaved changes in some drives
    /// (REQ-DISK-004).
    pub fn question(&self, drives: &[usize], machine: &mut dyn DiskHost) -> String {
        let names: Vec<_> = drives.iter().map(|drive| self.name(*drive)).collect();
        let mut question = format!(
            "A program has written to {}. Without saving, the changes are lost.",
            names.join(" and ")
        );
        if drives.iter().any(|drive| machine.has_lost_data(*drive)) {
            question = format!("{question} {LOST_DATA}");
        }
        question
    }

    /// Says whether changes are saved without asking (REQ-DISK-004).
    pub fn saves_by_itself(&self) -> bool {
        self.policy == DiskChanges::Save
    }

    /// Writes a disk to its file and returns what to tell the user
    /// (REQ-DISK-004).
    ///
    /// # Errors
    ///
    /// Returns an explanation if the file cannot be written. The changes stay
    /// in memory then.
    pub fn save(&mut self, drive: usize, machine: &mut dyn DiskHost) -> Result<String, String> {
        let Some(file) = &self.files[drive] else {
            return Err(format!("{} is empty.", drive_name(drive)));
        };
        let name = file_name(file);
        let explain = |error: io::Error| format!("Cannot save {name}: {error}.");
        let mut message = format!("Saved {name}.");
        if machine.has_lost_data(drive) {
            message = format!("Saved {name}. {LOST_DATA}");
        }
        let result = match machine.disk_contents(drive) {
            Some(contents) => replace_file(file, &contents),
            None => Ok(()),
        };
        if result.is_ok() {
            machine.mark_saved(drive);
        }
        self.failed[drive] = result.is_err();
        result.map(|()| message).map_err(explain)
    }

    /// Saves disks that a program has finished writing to, if the user wants
    /// that (REQ-DISK-004).
    ///
    /// This is called about once a second. A floppy disk is saved when it has
    /// stopped turning, and a hard disk when nothing was written since the last
    /// call. Returns an explanation if a file cannot be saved.
    pub fn save_idle(&mut self, machine: &mut dyn DiskHost) -> Option<String> {
        if !self.saves_by_itself() {
            return None;
        }
        let mut problem = None;
        for drive in 0..DRIVES {
            let changes = machine.changes(drive);
            let has_grown = std::mem::replace(&mut self.last_changes[drive], changes) != changes;
            let is_busy = has_grown || machine.active_drive() == Some(drive);
            if !is_busy && !self.failed[drive] && machine.disk_status(drive).is_changed {
                problem = self.save(drive, machine).err().or(problem);
            }
        }
        problem
    }
}

/// Creates the image of a blank floppy disk and returns its path
/// (REQ-DISK-006).
///
/// The extension decides about the format. Without one that is known, `.dsk` is
/// added. The disk is not formatted, just like one fresh from the box.
///
/// # Errors
///
/// Returns an explanation if the file exists or cannot be written.
pub fn create_blank(path: &Path) -> Result<PathBuf, String> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let mut path = path.to_owned();
    let format = match extension.and_then(DiskFormat::from_extension) {
        Some(format) => format,
        None => {
            path.as_mut_os_string().push(".dsk");
            DiskFormat::DosOrder
        }
    };
    create_file(path, || vec![0; format.image_size()])
}

/// Creates the image of a blank disk for the Macintosh with 800 KB and returns
/// its path (REQ-DISK-006, REQ-MAC-012).
///
/// # Errors
///
/// Returns an explanation if the file exists or cannot be written.
pub fn create_blank_macintosh(path: &Path) -> Result<PathBuf, String> {
    let mut path = path.to_owned();
    if path.extension().is_none() {
        path.set_extension("dsk");
    }
    create_file(path, || vec![0; 819_200])
}

/// Creates the image of an empty hard disk for the Macintosh and returns its
/// path (REQ-DISK-006, REQ-MAC-026).
///
/// It is formatted, because Apple's programs for that only accept Apple's disks.
/// `seconds` is the time in the way of the Macintosh.
///
/// # Errors
///
/// Returns an explanation if the file exists or cannot be written.
pub fn create_hard_disk(path: &Path, seconds: u32) -> Result<PathBuf, String> {
    let mut path = path.to_owned();
    if path.extension().is_none() {
        path.set_extension("hda");
    }
    create_file(path, || {
        blank_volume::create(NEW_HARD_DISK, "Macintosh HD", seconds)
    })
}

/// Creates a file with some contents and returns its path (REQ-DISK-006).
fn create_file(path: PathBuf, contents: impl FnOnce() -> Vec<u8>) -> Result<PathBuf, String> {
    // Some file dialogs create the file or offer to replace one. An existing
    // disk is never erased here, but an empty file may be filled.
    let is_taken = fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 0);
    if is_taken {
        let name = file_name(&path);
        return Err(format!("{name} already exists. Choose another name."));
    }
    fs::write(&path, contents())
        .map_err(|error| format!("Cannot create {}: {error}.", file_name(&path)))?;
    Ok(path)
}

/// Replaces the contents of a file as a whole (REQ-DISK-004).
///
/// The new contents go to a second file first, which then takes the place of
/// the old one. If the power fails or the disk is full, one of the two is still
/// complete.
fn replace_file(file: &Path, contents: &[u8]) -> io::Result<()> {
    // Following links first keeps a link from being replaced by a file.
    let file = file.canonicalize()?;
    let permissions = fs::metadata(&file)?.permissions();
    if permissions.readonly() {
        return Err(io::Error::other("the file is write protected"));
    }
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".rustapple-new");
    let temporary = file.with_file_name(name);
    let result = fs::File::create(&temporary)
        .and_then(|mut new| {
            new.write_all(contents)?;
            new.sync_all()
        })
        .and_then(|()| fs::set_permissions(&temporary, permissions))
        .and_then(|()| fs::rename(&temporary, &file));
    if result.is_err() {
        // Nothing is lost by this: the old file is still in place.
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::Emulator;
    use crate::macintosh::{MacDisk, read_disk};
    use crate::media::read_media;
    use rustapple_core::machine::MachineConfig;
    use rustapple_core::rom::Model;

    /// Creates a machine with a floppy disk and a hard disk from files in a new
    /// folder (REQ-MAINT-002).
    fn setup(test: &str, policy: DiskChanges) -> (PathBuf, Emulator, Disks) {
        let name = format!("rustapple-disks-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        let mut emulator = Emulator::with_builtin_rom(MachineConfig::default(), Model::AppleIIPlus);
        let mut disks = Disks::new(policy);
        for (drive, name, size) in [(0, "a.dsk", 143_360), (2, "b.hdv", 1024)] {
            let file = folder.join(name);
            fs::write(&file, vec![0; size]).unwrap();
            emulator.load(read_media(&file).unwrap(), 0);
            disks.insert(drive, file, &mut emulator);
        }
        (folder, emulator, disks)
    }

    /// Writes a block of `$55` to the hard disk as the firmware does
    /// (REQ-MAINT-002).
    fn write_block(emulator: &mut Emulator) {
        let card = &mut emulator.machine_mut().bus.hard_disk;
        for address in 0..3 {
            card.access(address, Some(0));
        }
        card.access(3, Some(2));
        for _ in 0..512 {
            card.access(4, Some(0x55));
        }
    }

    /// Checks that nothing is saved without permission and that saving writes
    /// the file and clears the mark (REQ-DISK-004).
    #[test]
    fn files_change_only_when_allowed() {
        let (folder, mut emulator, mut disks) = setup("ask", DiskChanges::Ask);
        write_block(&mut emulator);
        assert_eq!(disks.unsaved(&[0, 1, 2, 3], &mut emulator), [2]);
        let question = disks.question(&[2], &mut emulator);
        assert!(question.contains("b.hdv") && !question.contains(".nib"));
        for _ in 0..3 {
            assert_eq!(disks.save_idle(&mut emulator), None);
        }
        assert_eq!(fs::read(folder.join("b.hdv")).unwrap(), [0; 1024]);

        assert_eq!(disks.save(2, &mut emulator).unwrap(), "Saved b.hdv.");
        let saved = fs::read(folder.join("b.hdv")).unwrap();
        assert_eq!((saved[511], saved[512], saved.len()), (0x55, 0, 1024));
        assert!(disks.unsaved(&[2], &mut emulator).is_empty());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        assert!(disks.save(1, &mut emulator).is_err());
        assert_eq!(disks.drive_with(&folder.join("a.dsk")), Some(0));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Checks that a hard disk is saved by itself once it is idle, and that a
    /// failure is reported once and keeps the changes (REQ-DISK-004).
    #[test]
    fn idle_disks_are_saved() {
        let (folder, mut emulator, mut disks) = setup("save", DiskChanges::Save);
        write_block(&mut emulator);
        assert_eq!(disks.save_idle(&mut emulator), None);
        assert!(emulator.disk_status(2).is_changed);
        assert_eq!(disks.save_idle(&mut emulator), None);
        assert!(!emulator.disk_status(2).is_changed);
        assert_eq!(fs::read(folder.join("b.hdv")).unwrap()[0], 0x55);

        fs::remove_dir_all(folder).unwrap();
        emulator.machine_mut().bus.hard_disk.access(1, Some(1));
        emulator.machine_mut().bus.hard_disk.access(3, Some(2));
        for _ in 0..512 {
            emulator.machine_mut().bus.hard_disk.access(4, Some(1));
        }
        disks.save_idle(&mut emulator);
        assert!(disks.save_idle(&mut emulator).unwrap().contains("b.hdv"));
        assert_eq!(disks.save_idle(&mut emulator), None);
        assert!(emulator.disk_status(2).is_changed);
    }

    /// Checks the formats of blank disks and that no disk is erased
    /// (REQ-DISK-006).
    #[test]
    fn blank_disks_are_created() {
        let (folder, _, _) = setup("blank", DiskChanges::Ask);
        for (name, created, size) in [
            ("new.nib", "new.nib", 232_960),
            ("my.disk", "my.disk.dsk", 143_360),
        ] {
            let path = create_blank(&folder.join(name)).unwrap();
            assert_eq!(path, folder.join(created));
            assert_eq!(fs::metadata(path).unwrap().len(), size);
        }
        let path = create_hard_disk(&folder.join("system"), 0).unwrap();
        assert_eq!(path, folder.join("system.hda"));
        assert!(matches!(read_disk(&path), Ok(MacDisk::HardDisk(_))));
        assert!(create_hard_disk(&path, 0).is_err());
        assert!(create_blank(&folder.join("a.dsk")).is_err());
        assert!(create_blank(Path::new("/no/such/folder/x")).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    /// Checks that protected disks refuse writing (REQ-DISK-004).
    #[test]
    fn protected_disks_stay_as_they_are() {
        let (folder, mut emulator, _) = setup("protect", DiskChanges::Protect);
        write_block(&mut emulator);
        assert!(emulator.disk_status(0).is_protected);
        let expected = DiskStatus {
            is_changed: false,
            is_protected: true,
        };
        assert_eq!(emulator.disk_status(2), expected);
        emulator.set_protected(2, false);
        write_block(&mut emulator);
        assert!(emulator.disk_status(2).is_changed);
        fs::remove_dir_all(folder).unwrap();
    }
}
