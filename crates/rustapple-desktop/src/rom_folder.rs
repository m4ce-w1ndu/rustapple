//! Finds the ROM files that are loaded when the program starts.

use std::env;
use std::path::{Path, PathBuf};

/// Names a different ROM folder, for example on removable media.
const FOLDER_VARIABLE: &str = "RUSTAPPLE_ROM_DIR";

/// Name of the system ROM in the folder.
pub const SYSTEM_ROM: &str = "system.rom";

/// Name of the Disk II controller's ROM in the folder.
pub const DISK_ROM: &str = "disk2.rom";

/// Returns the folder where the user keeps ROM files (REQ-UI-010).
///
/// This is `rustapple-ii/roms` in the place that the operating system sets
/// aside for settings, unless an environment variable names another folder.
/// Returns nothing if the system has no such place.
pub fn rom_folder() -> Option<PathBuf> {
    match env::var_os(FOLDER_VARIABLE) {
        Some(folder) => Some(PathBuf::from(folder)),
        None => Some(dirs::config_dir()?.join("rustapple-ii").join("roms")),
    }
}

/// Returns the ROM files that exist in a folder (REQ-UI-010).
///
/// Missing files are not an error, because the program can start without them.
pub fn find_roms(folder: &Path) -> Vec<PathBuf> {
    [SYSTEM_ROM, DISK_ROM]
        .iter()
        .map(|name| folder.join(name))
        .filter(|path| path.is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Checks that only known names are found and that a missing folder is
    /// harmless (REQ-UI-010).
    #[test]
    fn known_files_are_found() {
        let folder = env::temp_dir().join(format!("rustapple-roms-{}", std::process::id()));
        assert!(find_roms(&folder).is_empty());
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("disk2.rom"), [0; 256]).unwrap();
        fs::write(folder.join("other.rom"), [0; 256]).unwrap();
        let found = find_roms(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [folder.join("disk2.rom")]);
    }
}
