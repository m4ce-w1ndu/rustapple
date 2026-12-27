//! The well-known parts of the Apple II's address space.

/// A named range of addresses (REQ-DEBUG-005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// The name used in the memory explorer.
    pub name: &'static str,
    /// The first address.
    pub start: u16,
    /// The last address.
    pub end: u16,
    /// What the range is for, in one sentence.
    pub purpose: &'static str,
}

/// All regions in the order of their addresses, without gaps (REQ-DEBUG-005).
#[rustfmt::skip]
pub const REGIONS: &[Region] = &[
    Region { name: "Zero page", start: 0x0000, end: 0x00FF, purpose: "Fast variables and pointers, reached with short instructions." },
    Region { name: "Stack", start: 0x0100, end: 0x01FF, purpose: "Return addresses and saved registers. It grows downwards." },
    Region { name: "Input buffer", start: 0x0200, end: 0x02FF, purpose: "The line that is being typed." },
    Region { name: "Page three", start: 0x0300, end: 0x03FF, purpose: "Free space for short routines, with vectors at the end." },
    Region { name: "Text page 1", start: 0x0400, end: 0x07FF, purpose: "The text and lo-res screen." },
    Region { name: "Text page 2", start: 0x0800, end: 0x0BFF, purpose: "A second text screen. BASIC programs usually start here." },
    Region { name: "Free memory", start: 0x0C00, end: 0x1FFF, purpose: "Room for programs." },
    Region { name: "Hi-res page 1", start: 0x2000, end: 0x3FFF, purpose: "The hi-res screen." },
    Region { name: "Hi-res page 2", start: 0x4000, end: 0x5FFF, purpose: "A second hi-res screen." },
    Region { name: "Upper memory", start: 0x6000, end: 0xBFFF, purpose: "Room for programs. DOS sits at the top if it is loaded." },
    Region { name: "Soft switches", start: 0xC000, end: 0xC0FF, purpose: "Keyboard, speaker, screen modes and cards." },
    Region { name: "Card ROM", start: 0xC100, end: 0xCFFF, purpose: "Programs on the cards, or the firmware of the IIe." },
    Region { name: "System ROM", start: 0xD000, end: 0xFFFF, purpose: "BASIC and system routines, or the language card's RAM." },
];

/// Returns the region an address belongs to (REQ-DEBUG-005).
pub fn region(address: u16) -> &'static Region {
    REGIONS
        .iter()
        .find(|region| address <= region.end)
        .expect("the regions cover all addresses")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that the regions follow each other and cover everything
    /// (REQ-DEBUG-005).
    #[test]
    fn regions_have_no_gaps() {
        let mut next = 0;
        for region in REGIONS {
            assert_eq!(u32::from(region.start), next, "{}", region.name);
            next = u32::from(region.end) + 1;
        }
        assert_eq!(next, 0x1_0000);
        assert_eq!(region(0x01FF).name, "Stack");
    }
}
