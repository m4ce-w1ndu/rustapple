//! How the 68030 reaches memory (REQ-MAC-015).

use super::alu::Size;
use super::{Bus, Cpu, Exception, Fault, flag};

/// Bytes that no page of the memory management is smaller than.
const SMALLEST_PAGE: u32 = 256;

/// Says whether a value lies in two pages or could do so (REQ-MAC-015).
fn is_split(address: u32, size: Size) -> bool {
    address % SMALLEST_PAGE + size.bytes() > SMALLEST_PAGE
}

/// Reads a value from the bus. Odd addresses are read byte by byte
/// (REQ-MAC-015).
fn read_physical(bus: &mut impl Bus, address: u32, size: Size) -> u32 {
    match size {
        Size::Byte => u32::from(bus.read_byte(address)),
        Size::Word if address.is_multiple_of(2) => u32::from(bus.read_word(address)),
        Size::Long if address.is_multiple_of(2) => bus.read_long(address),
        _ => (0..size.bytes()).fold(0, |value, index| {
            value << 8 | u32::from(bus.read_byte(address.wrapping_add(index)))
        }),
    }
}

/// Writes a value to the bus. Odd addresses are written byte by byte
/// (REQ-MAC-015).
fn write_physical(bus: &mut impl Bus, address: u32, size: Size, value: u32) {
    match size {
        Size::Byte => bus.write_byte(address, value as u8),
        Size::Word if address.is_multiple_of(2) => bus.write_word(address, value as u16),
        Size::Long if address.is_multiple_of(2) => bus.write_long(address, value),
        _ => {
            for index in 0..size.bytes() {
                let byte = value >> ((size.bytes() - 1 - index) * 8);
                bus.write_byte(address.wrapping_add(index), byte as u8);
            }
        }
    }
}

impl Cpu {
    /// Returns the kind of memory for data in the current state (REQ-MAC-015).
    pub(super) fn data_space(&self) -> u32 {
        if self.has(flag::S) { 5 } else { 1 }
    }

    /// Notes which access has failed (REQ-MAC-015).
    #[cold]
    pub(super) fn fail(&mut self, fault: Fault) -> Exception {
        self.fault = fault;
        Exception::Bus
    }

    /// Reads the next word of the program (REQ-MAC-015).
    ///
    /// Its address is even, so the word is always within one page.
    #[inline]
    pub(super) fn fetch_extended(&mut self, bus: &mut impl Bus) -> Result<u16, Exception> {
        let space = self.data_space() + 1;
        self.cycles += 4;
        let place = self.translate(bus, self.pc, Size::Word, space, true)?;
        let word = bus.read_word(place);
        if bus.take_fault() {
            return Err(self.fail(Fault {
                address: self.pc,
                is_read: true,
                size: Size::Word,
                space,
                is_refused: false,
            }));
        }
        self.pc = self.pc.wrapping_add(2);
        Ok(word)
    }

    /// Reads a value from a kind of memory (REQ-MAC-015).
    pub(super) fn read_space(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        space: u32,
    ) -> Result<u32, Exception> {
        self.cycles += 4;
        let value = if is_split(address, size) {
            let mut value = 0;
            for index in 0..size.bytes() {
                let place = self.translate(bus, address.wrapping_add(index), size, space, true)?;
                value = value << 8 | u32::from(bus.read_byte(place));
            }
            value
        } else {
            let place = self.translate(bus, address, size, space, true)?;
            read_physical(bus, place, size)
        };
        if bus.take_fault() {
            return Err(self.fail(Fault {
                address,
                is_read: true,
                size,
                space,
                is_refused: false,
            }));
        }
        Ok(value)
    }

    /// Writes a value to a kind of memory (REQ-MAC-015).
    pub(super) fn write_space(
        &mut self,
        bus: &mut impl Bus,
        address: u32,
        size: Size,
        value: u32,
        space: u32,
    ) -> Result<(), Exception> {
        self.cycles += 4;
        if is_split(address, size) {
            // Nothing may be written if the second page is missing.
            let mut places = [0; 4];
            for (index, place) in (0..size.bytes()).zip(&mut places) {
                *place = self.translate(bus, address.wrapping_add(index), size, space, false)?;
            }
            for (index, place) in (0..size.bytes()).zip(places) {
                let byte = value >> ((size.bytes() - 1 - index) * 8);
                bus.write_byte(place, byte as u8);
            }
        } else {
            let place = self.translate(bus, address, size, space, false)?;
            write_physical(bus, place, size, value);
        }
        if bus.take_fault() {
            return Err(self.fail(Fault {
                address,
                is_read: false,
                size,
                space,
                is_refused: false,
            }));
        }
        Ok(())
    }
}
