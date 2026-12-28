//! The file for the settings that a Macintosh keeps with its battery
//! (REQ-MAC-006).

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustapple_mac::clock::SETTINGS;

use crate::profile::Computer;

/// Names a different folder, for example for tests.
const FOLDER_VARIABLE: &str = "RUSTAPPLE_MACINTOSH_SETTINGS";

/// The settings as they are in the file (REQ-MAC-006).
///
/// All profiles with the same model share them, as if they used the same
/// computer.
#[derive(Debug, Clone)]
pub struct ParameterMemory {
    file: Option<PathBuf>,
    saved: [u8; SETTINGS],
}

impl ParameterMemory {
    /// Uses the file for a model among the user's settings (REQ-MAC-006).
    pub fn open(computer: Computer) -> Self {
        let folder = match env::var_os(FOLDER_VARIABLE) {
            Some(folder) => Some(PathBuf::from(folder)),
            None => dirs::config_dir().map(|dir| dir.join("rustapple-ii")),
        };
        let name = match computer {
            Computer::MacintoshIici => "maciici-settings.bin",
            Computer::Quadra800 => "quadra800-settings.bin",
            _ => "macplus-settings.bin",
        };
        Self::at(folder.map(|folder| folder.join(name)).as_deref())
    }

    /// Uses a given file. If it does not exist or is damaged, the settings are
    /// empty, and the Macintosh chooses its own (REQ-MAC-006).
    pub fn at(file: Option<&Path>) -> Self {
        let saved = file
            .and_then(|file| fs::read(file).ok())
            .and_then(|data| data.try_into().ok())
            .unwrap_or([0; SETTINGS]);
        Self {
            file: file.map(Path::to_owned),
            saved,
        }
    }

    /// Returns the settings for a machine that is switched on, or nothing if none
    /// were saved. Then the machine keeps those that it has when it is new
    /// (REQ-MAC-006, REQ-MAC-024).
    pub fn settings(&self) -> Option<[u8; SETTINGS]> {
        (self.saved != [0; SETTINGS]).then_some(self.saved)
    }

    /// Saves the settings if they have changed (REQ-MAC-006).
    ///
    /// # Errors
    ///
    /// Returns the error of the operating system. The same settings are not
    /// tried again, so that the user hears of a problem only once.
    pub fn save(&mut self, settings: &[u8; SETTINGS]) -> io::Result<()> {
        if self.saved == *settings {
            return Ok(());
        }
        self.saved = *settings;
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        // A crash in the middle must not leave half a file.
        let temporary = file.with_extension("tmp");
        fs::write(&temporary, settings)?;
        fs::rename(temporary, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that settings survive the end of the program and that a damaged
    /// file is ignored (REQ-MAC-006).
    #[test]
    fn settings_are_kept() {
        let folder = env::temp_dir().join(format!("rustapple-settings-{}", std::process::id()));
        let file = folder.join("settings.bin");
        let mut memory = ParameterMemory::at(Some(&file));
        assert_eq!(memory.settings(), None);
        memory.save(&[5; SETTINGS]).unwrap();
        assert_eq!(
            ParameterMemory::at(Some(&file)).settings(),
            Some([5; SETTINGS])
        );
        fs::write(&file, [1, 2, 3]).unwrap();
        assert_eq!(ParameterMemory::at(Some(&file)).settings(), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
