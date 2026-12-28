//! The folder where the launcher looks for ROM files.

use std::env;
use std::path::PathBuf;

/// Names a different ROM folder, for example on removable media.
const FOLDER_VARIABLE: &str = "RUSTAPPLE_ROM_DIR";

/// Name of the system ROM in the folder.
pub const SYSTEM_ROM: &str = "system.rom";

/// Name of the Disk II controller's ROM in the folder.
pub const DISK_ROM: &str = "disk2.rom";

/// Name of the Macintosh Plus ROM in the folder.
pub const MACINTOSH_ROM: &str = "macplus.rom";

/// Name of the Macintosh IIci ROM in the folder.
pub const IICI_ROM: &str = "maciici.rom";

/// Name of the Quadra 800 ROM in the folder.
pub const QUADRA_ROM: &str = "quadra800.rom";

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
