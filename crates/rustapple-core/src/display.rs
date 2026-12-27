//! The soft switches that select what the video circuit shows.

/// The state of the display soft switches (REQ-CORE-007).
///
/// The last three exist only on the Apple IIe and stay off on other models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySwitches {
    /// Shows text instead of graphics.
    pub text: bool,
    /// Shows four lines of text below the graphics.
    pub mixed: bool,
    /// Takes the picture from the second display page.
    pub page2: bool,
    /// Selects high resolution when graphics are shown.
    pub hires: bool,
    /// Shows 80 columns of text, or allows double resolution graphics.
    pub columns_80: bool,
    /// Replaces flashing characters with inverse lowercase letters.
    pub alternate_characters: bool,
    /// Doubles the horizontal resolution of graphics if 80 columns are on.
    pub double_resolution: bool,
}

impl Default for DisplaySwitches {
    /// Starts in full screen text on page one (REQ-CORE-007).
    fn default() -> Self {
        Self {
            text: true,
            mixed: false,
            page2: false,
            hires: false,
            columns_80: false,
            alternate_characters: false,
            double_resolution: false,
        }
    }
}

impl DisplaySwitches {
    /// Applies an access to `$C050` to `$C057` (REQ-CORE-007).
    ///
    /// The switches come in pairs. The even address turns a switch off and the
    /// odd address turns it on. Other addresses are ignored.
    pub fn access(&mut self, address: u16) {
        let on = address & 1 != 0;
        match address {
            0xC050 | 0xC051 => self.text = on,
            0xC052 | 0xC053 => self.mixed = on,
            0xC054 | 0xC055 => self.page2 = on,
            0xC056 | 0xC057 => self.hires = on,
            _ => {}
        }
    }

    /// Applies an access to a switch that only the Apple IIe has: a write to
    /// `$C00C` to `$C00F`, or any access to `$C05E` and `$C05F` (REQ-CORE-007).
    pub fn access_iie(&mut self, address: u16) {
        let on = address & 1 != 0;
        match address {
            0xC00C | 0xC00D => self.columns_80 = on,
            0xC00E | 0xC00F => self.alternate_characters = on,
            // This pair was an output of the game port on older models. The
            // game port signal is active when the display mode is off.
            0xC05E | 0xC05F => self.double_resolution = !on,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that each address pair controls its own switch (REQ-CORE-007).
    #[test]
    fn address_pairs_set_and_clear_switches() {
        let mut switches = DisplaySwitches::default();
        for address in [0xC050, 0xC053, 0xC055, 0xC057] {
            switches.access(address);
        }
        assert_eq!(
            switches,
            DisplaySwitches {
                text: false,
                mixed: true,
                page2: true,
                hires: true,
                ..DisplaySwitches::default()
            }
        );

        for address in [0xC051, 0xC052, 0xC054, 0xC056] {
            switches.access(address);
        }
        assert_eq!(switches, DisplaySwitches::default());
    }

    /// Checks the switches of the IIe, one of which works the other way round
    /// (REQ-CORE-007).
    #[test]
    fn iie_switches() {
        let mut switches = DisplaySwitches::default();
        for address in [0xC00D, 0xC00F, 0xC05E] {
            switches.access_iie(address);
        }
        assert!(switches.columns_80);
        assert!(switches.alternate_characters);
        assert!(switches.double_resolution);
        switches.access_iie(0xC05F);
        assert!(!switches.double_resolution);
    }
}
