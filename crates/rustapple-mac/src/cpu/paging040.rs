//! The memory management of the 68040, which is simpler and faster than that of
//! the 68030 (REQ-MAC-021).
//!
//! The tables always have three levels, and pages have 4 or 8 KB. Two pairs of
//! registers describe areas that are not translated, one for programs and one
//! for data.

use super::alu::Size;
use super::paging::{Entry, Paging};
use super::{Bus, Cpu, Exception, Fault};

/// Bits of an entry in a table, and of the status register.
mod bit {
    pub const RESIDENT: u32 = 0x01;
    pub const TRANSPARENT: u32 = 0x02;
    pub const PROTECTED: u32 = 0x04;
    pub const USED: u32 = 0x08;
    pub const MODIFIED: u32 = 0x10;
    pub const SUPERVISOR: u32 = 0x80;
    /// What a page entry has in common with the status register.
    pub const SHARED: u32 = 0x07F4;
    pub const BUS_ERROR: u32 = 0x0800;
}

/// Bits of the control register.
const IS_ACTIVE: u32 = 0x8000;
const HAS_LARGE_PAGES: u32 = 0x4000;

/// Bits of an address that no page is smaller than.
const PAGE_BITS: u32 = 12;

/// The bit of an address space that stands for the supervisor.
const SUPERVISOR: u32 = 4;

/// What the tables say about a page (REQ-MAC-021).
#[derive(Debug, Clone, Copy)]
struct Page {
    /// Where the address is in the memory of the machine.
    place: u32,
    /// The bits of the page, with the protection of the tables above.
    status: u32,
}

/// Says whether a register describes an area that includes an address
/// (REQ-MAC-021).
fn includes(area: u32, address: u32, space: u32) -> bool {
    let mask = !(area >> 16 & 0xFF) & 0xFF;
    let has_state = match area >> 13 & 3 {
        0 => space & SUPERVISOR == 0,
        1 => space & SUPERVISOR != 0,
        _ => true,
    };
    area & 0x8000 != 0 && has_state && (address >> 24 ^ area >> 24) & mask == 0
}

/// Reads an entry and marks it as used (REQ-MAC-021).
fn read_entry(bus: &mut impl Bus, place: u32, marks: bool) -> Result<u32, u32> {
    let entry = bus.read_long(place);
    if bus.take_fault() {
        return Err(bit::BUS_ERROR);
    }
    // Entries of the upper levels are valid if the second bit is set, and those
    // of pages with either.
    if marks && entry & 3 != 0 && entry & bit::USED == 0 {
        bus.write_long(place, entry | bit::USED);
    }
    Ok(entry)
}

impl Paging {
    /// Returns the area that includes an address (REQ-MAC-021).
    fn area(&self, address: u32, space: u32) -> Option<u32> {
        let areas = if space & 3 == 2 {
            self.program_areas
        } else {
            self.transparent
        };
        areas
            .into_iter()
            .find(|area| includes(*area, address, space))
    }

    /// Follows the tables to an address. If that fails, the result is what the
    /// status register shows (REQ-MAC-021).
    fn find(
        &self,
        bus: &mut impl Bus,
        address: u32,
        space: u32,
        is_read: bool,
        marks: bool,
    ) -> Result<Page, u32> {
        let root = if space & SUPERVISOR != 0 {
            self.supervisor_root[1]
        } else {
            self.user_root[1]
        };
        let has_large_pages = self.control & HAS_LARGE_PAGES != 0;
        let mut table = root & !0x1FF;
        let mut protection = 0;
        for shift in [25, 18] {
            let place = table + (address >> shift & 0x7F) * 4;
            let entry = read_entry(bus, place, marks)?;
            if entry & 2 == 0 {
                return Err(0);
            }
            protection |= entry & bit::PROTECTED;
            table = entry & !0x1FF;
            if shift == 18 {
                table = entry & if has_large_pages { !0x7F } else { !0xFF };
            }
        }
        let (bits, index) = if has_large_pages {
            (13, address >> 13 & 0x1F)
        } else {
            (12, address >> 12 & 0x3F)
        };
        let mut place = table + index * 4;
        let mut entry = read_entry(bus, place, false)?;
        if entry & 3 == 2 {
            // The real entry is elsewhere, shared by several tables.
            place = entry & !3;
            entry = read_entry(bus, place, false)?;
        }
        if entry & bit::RESIDENT == 0 {
            return Err(0);
        }
        let status = entry | protection;
        let is_refused = status & bit::SUPERVISOR != 0 && space & SUPERVISOR == 0;
        let mut marked = entry | bit::USED;
        if !is_read && status & bit::PROTECTED == 0 && !is_refused {
            marked |= bit::MODIFIED;
        }
        if marks && marked != entry {
            bus.write_long(place, marked);
        }
        let inside = (1 << bits) - 1;
        Ok(Page {
            place: entry & !inside | address & inside,
            status: marked | protection,
        })
    }
}

impl Cpu {
    /// Returns where an address is in the memory of the machine
    /// (REQ-MAC-021).
    pub(super) fn translate_040(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        space: u32,
        is_read: bool,
    ) -> Result<u32, Exception> {
        let page = address >> PAGE_BITS;
        let (slot, entry) = self.paging.entry(page, space);
        let is_known = entry.is_valid && entry.page == page && entry.space == space;
        let offset = address & ((1 << PAGE_BITS) - 1);
        if is_known && (is_read || entry.can_write) {
            return Ok(entry.place | offset);
        }
        let fault = Exception::Bus(Fault {
            address,
            is_read,
            size,
            space,
            is_refused: true,
        });
        if space == 7 {
            return Ok(address);
        }
        let (place, can_write) = if let Some(area) = self.paging.area(address, space) {
            let can_write = area & bit::PROTECTED == 0;
            if !can_write && !is_read {
                return Err(fault);
            }
            (address, can_write)
        } else if self.paging.control & IS_ACTIVE == 0 {
            (address, true)
        } else {
            let found = self.paging.find(bus, address, space, is_read, true);
            let page = found.map_err(|_| fault)?;
            let is_refused = page.status & bit::SUPERVISOR != 0 && space & SUPERVISOR == 0;
            let is_protected = page.status & bit::PROTECTED != 0;
            if is_refused || is_protected && !is_read {
                return Err(fault);
            }
            self.cycles += 8;
            // A page that was not changed yet has to be marked first.
            let is_marked = page.status & bit::MODIFIED != 0;
            (page.place, !is_protected && is_marked)
        };
        self.paging.entries[slot] = Entry {
            is_valid: true,
            space,
            page,
            place: place - offset,
            can_write,
        };
        Ok(place)
    }

    /// Returns the place of an address without any effect on the program
    /// (REQ-MAC-021).
    pub(super) fn place_of_040(&self, bus: &mut impl Bus, address: u32, space: u32) -> Option<u32> {
        let is_active = self.paging.control & IS_ACTIVE != 0;
        if !is_active || self.paging.area(address, space).is_some() {
            return Some(address);
        }
        let page = self.paging.find(bus, address, space, true, false);
        page.ok().map(|page| page.place)
    }

    /// PFLUSH and PTEST (REQ-MAC-021).
    pub(super) fn group_paging_040(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        self.need_supervisor()?;
        match self.opcode >> 3 & 0x1F {
            // Forgetting more than asked for only costs time.
            0..=3 => self.paging.clear(),
            action @ (0x09 | 0x0D) => {
                let address = self.a[self.low_register()];
                let is_read = action == 0x0D;
                self.paging.status = if self.paging.area(address, self.dfc).is_some() {
                    bit::TRANSPARENT | bit::RESIDENT
                } else {
                    match self.paging.find(bus, address, self.dfc, is_read, true) {
                        Ok(page) => {
                            page.place >> PAGE_BITS << PAGE_BITS
                                | page.status & bit::SHARED
                                | bit::RESIDENT
                        }
                        Err(status) => status,
                    }
                };
            }
            _ => return Err(super::paging::UNKNOWN),
        }
        Ok(())
    }

    /// Returns one of the registers that only the 68040 reaches with MOVEC
    /// (REQ-MAC-021).
    pub(super) fn paging_register(&mut self, number: u16) -> Option<&mut u32> {
        let paging = &mut self.paging;
        Some(match number {
            0x003 => &mut paging.control,
            0x004 => &mut paging.program_areas[0],
            0x005 => &mut paging.program_areas[1],
            0x006 => &mut paging.transparent[0],
            0x007 => &mut paging.transparent[1],
            0x805 => &mut paging.status,
            0x806 => &mut paging.user_root[1],
            0x807 => &mut paging.supervisor_root[1],
            _ => return None,
        })
    }

    /// Forgets all pages after a register has changed (REQ-MAC-021).
    ///
    /// The real chip keeps them until PFLUSH, which programs therefore execute
    /// anyway.
    pub(super) fn forget_pages(&mut self) {
        self.paging.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::extended::tests::{Memory, prepare};
    use super::super::{Bus, Cpu, Model, vector};

    /// Sets up tables where `$0000` to `$7FFF` stay where they are, `$100000`
    /// leads to 0, `$101000` is protected, and `$102000` is missing
    /// (REQ-MAINT-002).
    fn with_tables(program: &[u16]) -> (Cpu, Memory) {
        let mut code = vec![
            0x4E7B, 0x0807, // MOVEC D0,SRP
            0x4E7B, 0x1003, // MOVEC D1,TC
        ];
        code.extend(program);
        let (mut cpu, mut memory) = prepare(&code);
        cpu.model = Model::M68040;
        memory.write_long(0xA00, 0xE02);
        memory.write_long(0xE00, 0xF02);
        memory.write_long(0xE10, 0xB02);
        for page in 0..8 {
            memory.write_long(0xF00 + page * 4, page << 12 | 0x19);
        }
        memory.write_long(0xB00, 0x001);
        memory.write_long(0xB04, 0x005);
        (cpu.d[0], cpu.d[1]) = (0xA00, 0x8000);
        assert!(cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        (cpu, memory)
    }

    /// Checks translation, the marks in the tables and protection
    /// (REQ-MAC-021).
    #[test]
    fn addresses_are_translated() {
        let (mut cpu, mut memory) = with_tables(&[
            0x3410, // MOVE.W (A0),D2
            0x3083, // MOVE.W D3,(A0)
            0x3611, // MOVE.W (A1),D3
            0x3282, // MOVE.W D2,(A1)
        ]);
        memory.write_word(0x920, 0x1234);
        (cpu.a[0], cpu.a[1]) = (0x10_0920, 0x10_1920);
        cpu.d[3] = 0x5678;
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[2] & 0xFFFF, 0x1234);
        assert_eq!(memory.read_long(0xB00), 0x009);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(memory.read_word(0x920), 0x5678);
        assert_eq!(memory.read_long(0xB00), 0x019);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[3] & 0xFFFF, 0x5678);
        // Writing is not allowed there.
        assert!(!cpu.finishes_one(&mut memory));
        assert_eq!(cpu.pc, 0xC00 + vector::BUS_ERROR * 2);
    }

    /// Checks that a missing page can be supplied by the handler, and what the
    /// frame and PTEST say (REQ-MAC-021).
    #[test]
    fn missing_page_is_supplied() {
        let (mut cpu, mut memory) = with_tables(&[0x3410]);
        memory.write_word(0xC04, 0xF568); // PTESTR (A0)
        memory.write_word(0xC06, 0x4E73); // RTE
        (cpu.a[0], cpu.dfc) = (0x10_2980, 5);
        assert!(!cpu.finishes_one(&mut memory));
        let frame = cpu.a[7];
        assert_eq!(frame, 0x800 - 60);
        assert_eq!(memory.read_word(frame + 6), 0x7008);
        assert_eq!(memory.read_word(frame + 12), 0x0545);
        assert_eq!(memory.read_long(frame + 20), 0x10_2980);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.paging.status, 0);
        memory.write_long(0xB08, 0x001);
        memory.write_word(0x980, 0x4321);
        cpu.pc = 0xC04;
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.paging.status, 0x001);
        assert!(cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[2] & 0xFFFF, 0x4321);
    }

    /// Checks areas that are not translated (REQ-MAC-021).
    #[test]
    fn areas_are_left_alone() {
        let (mut cpu, mut memory) = with_tables(&[
            0x4E7B, 0x4006, // MOVEC D4,DTT0
            0x3410, // MOVE.W (A0),D2
            0x3082, // MOVE.W D2,(A0)
        ]);
        // Reading is allowed for the supervisor in the first 16 MB.
        cpu.d[4] = 0x0000_A004;
        cpu.a[0] = 0x2980;
        memory.write_word(0x980, 0x4321);
        for _ in 0..2 {
            assert!(cpu.finishes_one(&mut memory));
        }
        assert_eq!(cpu.d[2] & 0xFFFF, 0x4321);
        assert!(!cpu.finishes_one(&mut memory));
    }

    /// Checks MOVE16 with two registers, and that the instructions for the
    /// caches do nothing (REQ-MAC-021).
    #[test]
    fn lines_are_moved() {
        let (mut cpu, mut memory) = prepare(&[
            0xF620, 0x9000, // MOVE16 (A0)+,(A1)+
            0xF478, // CPUSHA DC
            0xF610, 0x0000, 0x0A00, // MOVE16 (A0),$A00
        ]);
        cpu.model = Model::M68040;
        // The lowest bits do not count for the place.
        (cpu.a[0], cpu.a[1]) = (0x904, 0x980);
        for place in (0x900..0x920).step_by(4) {
            memory.write_long(place, place * 3);
        }
        for _ in 0..3 {
            assert!(cpu.finishes_one(&mut memory));
        }
        assert_eq!((cpu.a[0], cpu.a[1]), (0x914, 0x990));
        assert_eq!(memory.read_long(0x98C), 0x90C * 3);
        assert_eq!(memory.read_long(0xA04), 0x914 * 3);
    }
}
