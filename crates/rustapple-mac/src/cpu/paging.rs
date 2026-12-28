//! The memory management of the 68030, which gives programs addresses that
//! differ from those of the hardware (REQ-MAC-016).

use super::alu::Size;
use super::operand::{Operand, allow};
use super::{Bus, Cpu, Exception, Fault, Model, vector};

/// The answer to an instruction that does not exist.
pub(super) const UNKNOWN: Exception = Exception::Refused(vector::LINE_F);

/// Entries of the cache, which takes the place of the 22 in the real chip.
const ENTRIES: usize = 512;

/// Bits of an address inside of a page if the control register does not say
/// otherwise.
const USUAL_SHIFT: u32 = 12;

/// Bits of an entry in a table.
mod descriptor {
    pub const KIND: u32 = 0x03;
    pub const PROTECTED: u32 = 0x04;
    pub const USED: u32 = 0x08;
    pub const MODIFIED: u32 = 0x10;
    pub const SUPERVISOR: u32 = 0x100;
}

/// Bits of the status register.
mod status {
    pub const BUS_ERROR: u16 = 0x8000;
    pub const LIMIT: u16 = 0x4000;
    pub const SUPERVISOR: u16 = 0x2000;
    pub const PROTECTED: u16 = 0x0800;
    pub const INVALID: u16 = 0x0400;
    pub const MODIFIED: u16 = 0x0200;
    pub const TRANSPARENT: u16 = 0x0040;
}

/// A translation that was looked up before (REQ-MAC-016).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Entry {
    /// The number of the page, the space and a bit that says that the entry is
    /// in use, so that one comparison is enough.
    key: u32,
    /// Where the page is.
    place: u32,
    can_write: bool,
}

/// The registers and the cache (REQ-MAC-016).
#[derive(Debug, Clone)]
pub(super) struct Paging {
    pub control: u32,
    /// The roots of the tables, for everything and for the supervisor. The
    /// 68040 has only the second half of each.
    pub user_root: [u32; 2],
    pub supervisor_root: [u32; 2],
    /// Two areas that are not translated. On the 68040, they are for data.
    pub transparent: [u32; 2],
    /// Two areas for programs, which only the 68040 has.
    pub program_areas: [u32; 2],
    pub status: u32,
    /// How many bits of an address are inside of a page of the cache.
    shift: u32,
    entries: Box<[Entry; ENTRIES]>,
}

impl Default for Paging {
    /// Creates the registers as they are after a reset (REQ-MAC-016).
    fn default() -> Self {
        Self {
            control: 0,
            user_root: [0; 2],
            supervisor_root: [0; 2],
            transparent: [0; 2],
            program_areas: [0; 2],
            status: 0,
            shift: USUAL_SHIFT,
            entries: Box::new([Entry::default(); ENTRIES]),
        }
    }
}

/// What the tables say about an address (REQ-MAC-016).
#[derive(Debug, Clone, Copy, Default)]
struct Translation {
    place: u32,
    status: u16,
    /// Where the last entry was that was read.
    descriptor: u32,
}

impl Paging {
    /// Says whether addresses are translated at all (REQ-MAC-016).
    pub fn is_active(&self) -> bool {
        self.control >> 31 != 0
    }

    /// Returns how many bits of an address are inside of a page
    /// (REQ-MAC-016).
    fn page_bits(&self) -> u32 {
        self.control >> 20 & 0xF
    }

    /// Returns the place of an address if its page was looked up before and
    /// allows the access (REQ-MAC-016, REQ-MAC-021).
    #[inline]
    fn known(&self, address: u32, space: u32, is_read: bool) -> Option<u32> {
        let (slot, key) = self.slot(address, space);
        let entry = &self.entries[slot];
        let offset = address & ((1 << self.shift) - 1);
        (entry.key == key && (is_read || entry.can_write)).then_some(entry.place | offset)
    }

    /// Returns where the cache keeps the page of an address, and how it marks
    /// that page (REQ-MAC-016, REQ-MAC-021).
    #[inline]
    fn slot(&self, address: u32, space: u32) -> (usize, u32) {
        // Pages have at least 256 bytes, so eight bits are left for the rest.
        let page = address >> self.shift;
        let slot = (page ^ page >> 9 ^ space << 6) as usize % ENTRIES;
        (slot, page | space << 24 | 1 << 31)
    }

    /// Remembers where the page of an address is (REQ-MAC-016, REQ-MAC-021).
    pub fn remember(&mut self, address: u32, space: u32, place: u32, can_write: bool) {
        let (slot, key) = self.slot(address, space);
        self.entries[slot] = Entry {
            key,
            place: place >> self.shift << self.shift,
            can_write,
        };
    }

    /// Changes the control register of the 68030 (REQ-MAC-016).
    fn set_control(&mut self, control: u32) {
        self.control = control;
        self.shift = if self.is_active() {
            self.page_bits().max(8)
        } else {
            USUAL_SHIFT
        };
        self.clear();
    }

    /// Forgets what was looked up (REQ-MAC-016).
    pub fn clear(&mut self) {
        self.entries.fill(Entry::default());
    }

    /// Says whether an address is in an area that is not translated
    /// (REQ-MAC-016).
    fn is_transparent(&self, address: u32, space: u32, is_read: bool) -> bool {
        self.transparent.into_iter().any(|area| {
            let mask = !(area >> 16 & 0xFF);
            let has_address = (address >> 24 ^ area >> 24) & mask & 0xFF == 0;
            let has_space = (space ^ area >> 4) & !area & 7 == 0;
            // Bit 9 says whether it is for reads, and bit 8 that it does not
            // matter.
            let has_direction = area & 0x100 != 0 || (area & 0x200 != 0) == is_read;
            area & 0x8000 != 0 && has_address && has_space && has_direction
        })
    }
}

/// Reads a long word from the tables (REQ-MAC-016).
fn read_table(bus: &mut impl Bus, address: u32) -> Option<u32> {
    let value = bus.read_long(address & !3);
    (!bus.take_fault()).then_some(value)
}

impl Cpu {
    /// Returns where an address is in the memory of the machine
    /// (REQ-MAC-016).
    #[inline]
    pub(super) fn translate(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        space: u32,
        is_read: bool,
    ) -> Result<u32, Exception> {
        match self.paging.known(address, space, is_read) {
            Some(place) => Ok(place),
            None if self.model == Model::M68040 => {
                self.translate_040(bus, address, size, space, is_read)
            }
            None => self.translate_030(bus, address, size, space, is_read),
        }
    }

    /// Finds the place of an address that is not in the cache (REQ-MAC-016).
    #[inline(never)]
    fn translate_030(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        space: u32,
        is_read: bool,
    ) -> Result<u32, Exception> {
        if space == 7 {
            return Ok(address);
        }
        if !self.paging.is_active() {
            self.paging.remember(address, space, address, true);
            return Ok(address);
        }
        if self.paging.is_transparent(address, space, is_read) {
            return Ok(address);
        }
        let found = self.look_up(bus, address, space, is_read, 7, true);
        let is_protected = found.status & status::PROTECTED != 0;
        let is_reserved = found.status & status::SUPERVISOR != 0 && space & 4 == 0;
        let is_missing = found.status & (status::INVALID | status::BUS_ERROR) != 0;
        if is_missing || is_reserved || is_protected && !is_read {
            return Err(self.fail(Fault {
                address,
                is_read,
                size,
                space,
                is_refused: true,
            }));
        }
        self.cycles += 16;
        // A page that was not changed yet has to be marked first.
        let can_write = !is_protected && found.status & status::MODIFIED != 0;
        self.paging.remember(address, space, found.place, can_write);
        Ok(found.place)
    }

    /// Returns the place of an address of the supervisor's data, without any
    /// effect on the program (REQ-MAC-016).
    pub fn place_of(&mut self, bus: &mut impl Bus, address: u32) -> Option<u32> {
        const SPACE: u32 = 5;
        if self.model == Model::M68040 {
            return self.place_of_040(bus, address, SPACE);
        }
        if !self.paging.is_active() || self.paging.is_transparent(address, SPACE, true) {
            return Some(address);
        }
        let found = self.look_up(bus, address, SPACE, true, 7, false);
        let is_missing = found.status & (status::INVALID | status::BUS_ERROR) != 0;
        (!is_missing).then_some(found.place)
    }

    /// Follows the tables to an address (REQ-MAC-016).
    ///
    /// `levels` says how many of them to read at most. If `marks` is set, the
    /// tables remember that the page was used.
    fn look_up(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        space: u32,
        is_read: bool,
        levels: u16,
        marks: bool,
    ) -> Translation {
        let control = self.paging.control;
        let uses_supervisor = control >> 25 & 1 != 0 && space & 4 != 0;
        let root = if uses_supervisor {
            self.paging.supervisor_root
        } else {
            self.paging.user_root
        };
        let mut result = Translation::default();
        // The address is cut into an unused part, up to four numbers and the
        // place in the page. An additional first table can sort by space.
        let mut rest = address << (control >> 16 & 0xF);
        let mut left = 32 - (control >> 16 & 0xF);
        let mut fields = [0; 5];
        let mut count = 0;
        if control >> 24 & 1 != 0 {
            fields[count] = 3;
            count += 1;
        }
        for shift in [12, 8, 4, 0] {
            let field = control >> shift & 0xF;
            if field == 0 {
                break;
            }
            fields[count] = field;
            count += 1;
        }
        let mut table = root[1] & !0xF;
        let mut kind = root[0] & descriptor::KIND;
        let mut limit = Some(root[0]);
        let mut index_of_level = 0;
        // The root can already describe one large page.
        if kind == 1 {
            result.place = table.wrapping_add(address);
            result.status |= status::MODIFIED;
            return result;
        }
        while kind > 1 {
            if index_of_level == count || result.status & 7 == levels {
                break;
            }
            let is_space_level = control >> 24 & 1 != 0 && index_of_level == 0;
            let bits = fields[index_of_level];
            index_of_level += 1;
            let index = if is_space_level {
                space
            } else {
                let index = rest >> (32 - bits);
                rest = rest.checked_shl(bits).unwrap_or(0);
                left -= bits;
                index
            };
            if let Some(limit) = limit.filter(|_| !is_space_level) {
                let bound = limit >> 16 & 0x7FFF;
                let is_lower = limit >> 31 != 0;
                if if is_lower {
                    index < bound
                } else {
                    index > bound
                } {
                    result.status |= status::LIMIT | status::INVALID;
                    return result;
                }
            }
            let is_long = kind == 3;
            let place = table.wrapping_add(index * if is_long { 8 } else { 4 });
            let is_last = index_of_level == count;
            let Some(entry) = self.read_entry(bus, place, is_long, is_last, &mut result) else {
                return result;
            };
            result.status += 1;
            let Entries {
                place,
                first,
                second,
                is_long,
            } = entry;
            kind = first & descriptor::KIND;
            if kind == 0 {
                result.status |= status::INVALID;
                return result;
            }
            if first & descriptor::PROTECTED != 0 {
                result.status |= status::PROTECTED;
            }
            if is_long && first & descriptor::SUPERVISOR != 0 {
                result.status |= status::SUPERVISOR;
            }
            let is_page = kind == 1;
            let mut marked = first | descriptor::USED;
            if is_page {
                let can_write = result.status & status::PROTECTED == 0;
                if !is_read && can_write {
                    marked |= descriptor::MODIFIED;
                }
                if marked & descriptor::MODIFIED != 0 {
                    result.status |= status::MODIFIED;
                }
                let inside = u64::from(address) & ((1 << left) - 1);
                result.place = (second & !0xFF).wrapping_add(inside as u32);
            }
            if marks && marked != first {
                bus.write_long(place, marked);
            }
            table = second & !0xF;
            limit = is_long.then_some(first);
        }
        result
    }

    /// Reads an entry of a table. In the last table, it can lead to another one
    /// (REQ-MAC-016).
    fn read_entry(
        &mut self,
        bus: &mut impl Bus,
        place: u32,
        is_long: bool,
        is_last: bool,
        result: &mut Translation,
    ) -> Option<Entries> {
        result.descriptor = place;
        let mut read = |place: u32, is_long: bool| {
            let first = read_table(bus, place);
            let second = if is_long {
                read_table(bus, place.wrapping_add(4))
            } else {
                first
            };
            let entry = first.zip(second);
            if entry.is_none() {
                result.status |= status::BUS_ERROR | status::INVALID;
            }
            entry
        };
        let (first, second) = read(place, is_long)?;
        let kind = first & descriptor::KIND;
        if is_last && kind > 1 {
            let (place, is_long) = (second & !3, kind == 3);
            let (first, second) = read(place, is_long)?;
            return Some(Entries {
                place,
                first,
                second,
                is_long,
            });
        }
        Some(Entries {
            place,
            first,
            second,
            is_long,
        })
    }

    /// The instructions for the memory management (REQ-MAC-016).
    pub(super) fn group_paging(&mut self, bus: &mut impl Bus) -> Result<(), Exception> {
        if self.opcode & 0x01C0 != 0 {
            return Err(UNKNOWN);
        }
        self.need_supervisor()?;
        let command = self.fetch(bus)?;
        match command >> 13 {
            0 => {
                let index = match command >> 10 & 7 {
                    2 => 0,
                    3 => 1,
                    _ => return Err(UNKNOWN),
                };
                let address = self.paging_address(bus)?;
                if command & 0x0200 != 0 {
                    let value = self.paging.transparent[index];
                    self.write(bus, address, Size::Long, value)?;
                } else {
                    let value = self.read(bus, address, Size::Long)?;
                    self.paging.transparent[index] = value;
                    self.forget(command);
                }
                Ok(())
            }
            1 => self.flush_or_load(bus, command),
            2 => self.move_paging(bus, command),
            3 => {
                let address = self.paging_address(bus)?;
                if command & 0x0200 != 0 {
                    let value = self.paging.status;
                    self.write(bus, address, Size::Word, value)
                } else {
                    self.paging.status = self.read(bus, address, Size::Word)?;
                    Ok(())
                }
            }
            4 => self.test_address(bus, command),
            _ => Err(UNKNOWN),
        }
    }

    /// Empties the cache after a register has changed, unless the instruction
    /// says otherwise (REQ-MAC-016).
    fn forget(&mut self, command: u16) {
        if command & 0x0100 == 0 {
            self.paging.clear();
        }
    }

    /// Returns the address of the operand (REQ-MAC-016).
    fn paging_address(&mut self, bus: &mut impl Bus) -> Result<u32, Exception> {
        self.check_mode(self.field(), allow::CONTROL_ALTERABLE)
            .map_err(|_| UNKNOWN)?;
        self.address(bus, self.field())
    }

    /// PMOVE for the control register and the roots (REQ-MAC-016).
    fn move_paging(&mut self, bus: &mut impl Bus, command: u16) -> Result<(), Exception> {
        let address = self.paging_address(bus)?;
        let is_store = command & 0x0200 != 0;
        let part = command >> 10 & 7;
        if part == 0 {
            if is_store {
                return self.write(bus, address, Size::Long, self.paging.control);
            }
            let control = self.read(bus, address, Size::Long)?;
            self.paging.set_control(control);
            let used = [0, 4, 8, 12, 16, 20]
                .into_iter()
                .map(|shift| control >> shift & 0xF)
                .sum::<u32>();
            // All parts of an address together must have 32 bits.
            if control >> 31 != 0 && used != 32 {
                self.paging.set_control(control & !(1 << 31));
                return Err(Exception::Raised(vector::CONFIGURATION));
            }
            return Ok(());
        }
        let second = address.wrapping_add(4);
        if is_store {
            let root = match part {
                2 => self.paging.supervisor_root,
                3 => self.paging.user_root,
                _ => return Err(UNKNOWN),
            };
            self.write(bus, address, Size::Long, root[0])?;
            return self.write(bus, second, Size::Long, root[1]);
        }
        let root = [
            self.read(bus, address, Size::Long)?,
            self.read(bus, second, Size::Long)?,
        ];
        match part {
            2 => self.paging.supervisor_root = root,
            3 => self.paging.user_root = root,
            _ => return Err(UNKNOWN),
        }
        self.forget(command);
        if root[0] & descriptor::KIND == 0 {
            return Err(Exception::Raised(vector::CONFIGURATION));
        }
        Ok(())
    }

    /// Returns the space that an instruction names (REQ-MAC-016).
    fn named_space(&self, command: u16) -> u32 {
        match command & 0x1F {
            0 => self.sfc,
            1 => self.dfc,
            field if field & 0x10 != 0 => u32::from(field & 7),
            field => self.d[usize::from(field & 7)] & 7,
        }
    }

    /// PFLUSH and PLOAD (REQ-MAC-016).
    fn flush_or_load(&mut self, bus: &mut impl Bus, command: u16) -> Result<(), Exception> {
        match command >> 10 & 7 {
            0 => {
                let address = self.paging_address(bus)?;
                let space = self.named_space(command);
                self.look_up(bus, address, space, command & 0x0200 != 0, 7, true);
                self.paging.clear();
            }
            1 | 4 => self.paging.clear(),
            6 => {
                self.paging_address(bus)?;
                // Forgetting more than asked for only costs time.
                self.paging.clear();
            }
            _ => return Err(UNKNOWN),
        }
        Ok(())
    }

    /// PTEST: explains how an address is translated (REQ-MAC-016).
    fn test_address(&mut self, bus: &mut impl Bus, command: u16) -> Result<(), Exception> {
        let address = self.paging_address(bus)?;
        let space = self.named_space(command);
        let is_read = command & 0x0200 != 0;
        let levels = command >> 10 & 7;
        if levels == 0 && self.paging.is_transparent(address, space, is_read) {
            self.paging.status = u32::from(status::TRANSPARENT);
            return Ok(());
        }
        let limit = if levels == 0 { 7 } else { levels };
        let found = self.look_up(bus, address, space, true, limit, false);
        self.paging.status = u32::from(found.status);
        if levels == 0 {
            // The cache does not know the number of levels.
            self.paging.status &= !7;
        }
        if command & 0x0100 != 0 {
            let register = Operand::Address(usize::from(command >> 5 & 7));
            self.store(bus, register, Size::Long, found.descriptor)?;
        }
        Ok(())
    }
}

/// An entry of a table with the place where its first half is
/// (REQ-MAC-016).
struct Entries {
    place: u32,
    first: u32,
    /// The half with the address. For a short entry, it is the only one.
    second: u32,
    is_long: bool,
}

#[cfg(test)]
mod tests {
    use super::super::extended::tests::{Memory, prepare};
    use super::super::{Bus, Cpu, vector};

    /// Sets up tables with pages of 256 bytes: `$0000` to `$0FFF` stay where
    /// they are, `$1100` leads to `$0900`, `$1200` is protected, and `$1300` is
    /// missing (REQ-MAINT-002).
    fn with_tables(program: &[u16]) -> (Cpu, Memory) {
        let mut code = vec![
            0xF010, 0x4C00, // PMOVE (A0),CRP
            0xF011, 0x4000, // PMOVE (A1),TC
        ];
        code.extend(program);
        let (mut cpu, mut memory) = prepare(&code);
        // One table with 32 short entries, so 19 bits of the address are not
        // used, 5 are the number and 8 are in the page.
        memory.write_long(0xF00, 0x7FFF_0002);
        memory.write_long(0xF04, 0xE00);
        memory.write_long(0xF10, 0x8080_0000 | 12 << 16 | 7 << 12 | 5 << 8);
        // A first table with one used entry leads to the second one.
        memory.write_long(0xE00, 0xD00 | 2);
        for page in 0..16 {
            memory.write_long(0xD00 + page * 4, page << 8 | 1);
        }
        memory.write_long(0xD00 + 0x11 * 4, 0x901);
        memory.write_long(0xD00 + 0x12 * 4, 0x905);
        (cpu.a[0], cpu.a[1]) = (0xF00, 0xF10);
        assert!(cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        (cpu, memory)
    }

    /// Checks translation, the marks in the tables and protection
    /// (REQ-MAC-016).
    #[test]
    fn addresses_are_translated() {
        let (mut cpu, mut memory) = with_tables(&[
            0x3010, // MOVE.W (A0),D0
            0x3081, // MOVE.W D1,(A0)
            0x3212, // MOVE.W (A2),D1
            0x3480, // MOVE.W D0,(A2)
        ]);
        memory.write_word(0x920, 0x1234);
        (cpu.a[0], cpu.a[2]) = (0x1120, 0x1220);
        cpu.d[1] = 0x5678;
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[0] & 0xFFFF, 0x1234);
        assert_eq!(memory.read_long(0xD44), 0x909);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(memory.read_word(0x920), 0x5678);
        assert_eq!(memory.read_long(0xD44), 0x919);
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[1] & 0xFFFF, 0x5678);
        // Writing is not allowed there.
        assert!(!cpu.finishes_one(&mut memory));
        assert_eq!(cpu.pc, 0xC00 + vector::BUS_ERROR * 2);
        assert_eq!(memory.read_word(0x920), 0x5678);
    }

    /// Checks that a missing page can be supplied by the handler, and what PTEST
    /// says about it (REQ-MAC-016).
    #[test]
    fn missing_page_is_supplied() {
        let (mut cpu, mut memory) = with_tables(&[0x3010]);
        memory.write_long(0xC04, 0xF010_9E15); // PTESTR #5,(A0),#7
        memory.write_word(0xC08, 0x4E73);
        cpu.a[0] = 0x1380;
        assert!(!cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.paging.status, 0x0402);
        memory.write_long(0xD00 + 0x13 * 4, 0x901);
        memory.write_word(0x980, 0x4321);
        assert!(cpu.finishes_one(&mut memory));
        assert!(cpu.finishes_one(&mut memory));
        assert_eq!(cpu.d[0] & 0xFFFF, 0x4321);
    }
}
