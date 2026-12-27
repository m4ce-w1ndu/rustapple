//! The soft switches that select what the video circuit shows.

/// The state of the display soft switches at `$C050` to `$C057`
/// (REQ-CORE-007).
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
}

impl Default for DisplaySwitches {
    /// Starts in full screen text on page one (REQ-CORE-007).
    fn default() -> Self {
        Self {
            text: true,
            mixed: false,
            page2: false,
            hires: false,
        }
    }
}

impl DisplaySwitches {
    /// Applies an access to a switch address (REQ-CORE-007).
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
            }
        );

        for address in [0xC051, 0xC052, 0xC054, 0xC056] {
            switches.access(address);
        }
        assert_eq!(switches, DisplaySwitches::default());
    }
}
