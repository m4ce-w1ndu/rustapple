//! The expansion slots and what is in them.

use std::fmt;

/// The kinds of card that can be put in a slot (REQ-CORE-016).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardKind {
    /// Nothing.
    #[default]
    Empty,
    /// The Disk II controller with two floppy drives.
    DiskII,
    /// The hard disk controller with two volumes.
    HardDisk,
}

impl fmt::Display for CardKind {
    /// Names the card as the user knows it (REQ-UI-013).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "Empty",
            Self::DiskII => "Disk II controller",
            Self::HardDisk => "Hard disk controller",
        })
    }
}

/// What the machine starts from when it is switched on (REQ-CORE-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartFrom {
    /// Whatever the ROM finds first, as on the real machine. It looks from slot
    /// 7 down to slot 1.
    #[default]
    FirstCard,
    /// The card in this slot, even if there is one in a higher slot.
    Slot(usize),
    /// No card, so that the machine goes straight to its prompt.
    Prompt,
}

/// Number of slots that can hold any card. They are counted from 1.
///
/// Slot 0 of the older models only takes a language card, which is part of the
/// memory size here.
pub const SLOT_COUNT: usize = 7;

/// Which card is in which slot (REQ-CORE-016).
///
/// A machine has at most one card of each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotLayout {
    cards: [CardKind; SLOT_COUNT],
}

impl Default for SlotLayout {
    /// Puts the Disk II controller in slot 6, where nearly all software expects
    /// it (REQ-CORE-016).
    fn default() -> Self {
        let mut layout = Self::empty();
        layout.place(6, CardKind::DiskII);
        layout
    }
}

impl SlotLayout {
    /// Returns a layout without any cards (REQ-CORE-016).
    pub fn empty() -> Self {
        Self {
            cards: [CardKind::Empty; SLOT_COUNT],
        }
    }

    /// Returns the card in a slot (REQ-CORE-016).
    ///
    /// # Panics
    ///
    /// Panics if `slot` is not from 1 to 7.
    pub fn card(&self, slot: usize) -> CardKind {
        self.cards[slot - 1]
    }

    /// Puts a card in a slot (REQ-CORE-016).
    ///
    /// A card that is already in another slot moves, since there is only one of
    /// each kind.
    ///
    /// # Panics
    ///
    /// Panics if `slot` is not from 1 to 7.
    pub fn place(&mut self, slot: usize, card: CardKind) {
        if let Some(previous) = self.slot_of(card) {
            self.cards[previous - 1] = CardKind::Empty;
        }
        self.cards[slot - 1] = card;
    }

    /// Returns the slot a card is in (REQ-CORE-016).
    pub fn slot_of(&self, card: CardKind) -> Option<usize> {
        if card == CardKind::Empty {
            return None;
        }
        let index = self.cards.iter().position(|other| *other == card)?;
        Some(index + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that a card exists only once (REQ-CORE-016).
    #[test]
    fn cards_move_between_slots() {
        let mut layout = SlotLayout::default();
        layout.place(5, CardKind::DiskII);
        assert_eq!(layout.slot_of(CardKind::DiskII), Some(5));
        assert_eq!(layout.card(6), CardKind::Empty);
        assert_eq!(layout.slot_of(CardKind::HardDisk), None);
    }
}
