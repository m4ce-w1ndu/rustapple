//! The system bus, which connects the processor to memory and devices.

use crate::banking::{Bank, BankSwitches};
use crate::cpu::Bus;
use crate::disk::controller::DiskController;
use crate::disk::hard_disk::HardDisk;
use crate::display::DisplaySwitches;
use crate::input::{KeyboardLatch, Paddles};
use crate::memory::{Memory, MemorySize};
use crate::rom::SystemRom;
use crate::slots::{CardKind, SlotLayout, StartFrom};
use crate::speaker::Speaker;
use crate::timing::{CYCLES_PER_FRAME, CYCLES_PER_LINE};
use crate::video::{FRAME_HEIGHT, fetch_address};

/// Cycles from the start of a frame to the end of its last visible line.
const VISIBLE_CYCLES: u32 = FRAME_HEIGHT as u32 * CYCLES_PER_LINE;

/// Memory and every device the processor reaches by address
/// (REQ-CORE-004, REQ-CORE-007).
#[derive(Debug, Clone)]
pub struct SystemBus {
    is_iie: bool,
    /// Cycles since the video circuit started the current frame.
    frame_cycle: u32,
    /// RAM and ROM.
    pub memory: Memory,
    /// The built-in 80 column firmware has claimed `$C800` to `$CFFF`.
    firmware_expansion: bool,
    /// The memory switches of the Apple IIe.
    pub banks: BankSwitches,
    /// The display soft switches.
    pub display: DisplaySwitches,
    /// The keyboard latch.
    pub keyboard: KeyboardLatch,
    /// The three push buttons, true while held down.
    pub buttons: [bool; 3],
    /// The paddles or joystick.
    pub paddles: Paddles,
    /// The speaker.
    pub speaker: Speaker,
    /// The cards in the slots.
    slots: SlotLayout,
    /// Which cards the ROM may find while it looks for one to start.
    pub start_from: StartFrom,
    /// The Disk II controller with its drives. It exists even if no slot holds
    /// it, but nothing can reach it then.
    pub disk: DiskController,
    /// The hard disk controller, which can be out of reach in the same way.
    pub hard_disk: HardDisk,
}

impl SystemBus {
    /// Creates a bus with the given ROM, empty RAM and a speaker that uses
    /// `sample_rate` (REQ-CORE-004, REQ-CORE-005, REQ-CORE-011,
    /// REQ-CORE-015, REQ-CORE-016).
    pub fn new(rom: SystemRom, memory: MemorySize, slots: SlotLayout, sample_rate: u32) -> Self {
        Self {
            is_iie: rom.model().is_iie(),
            frame_cycle: 0,
            memory: Memory::new(rom, memory),
            firmware_expansion: false,
            banks: BankSwitches::default(),
            display: DisplaySwitches::default(),
            keyboard: KeyboardLatch::default(),
            buttons: [false; 3],
            paddles: Paddles::default(),
            speaker: Speaker::new(sample_rate),
            hard_disk: HardDisk::new(slots.slot_of(CardKind::HardDisk).unwrap_or(7)),
            slots,
            start_from: StartFrom::default(),
            disk: DiskController::default(),
        }
    }

    /// Passes the reset line on to the devices (REQ-CORE-003).
    ///
    /// The IIe returns its memory and display switches to their first state.
    /// Older models have no reset line to them, and leave this to the ROM.
    pub fn reset(&mut self) {
        self.disk.reset();
        if self.is_iie {
            self.firmware_expansion = false;
            self.banks = BankSwitches::default();
            self.display = DisplaySwitches::default();
            self.memory.reset_language_card();
        }
    }

    /// Moves time forward for the devices that depend on it (REQ-CORE-002,
    /// REQ-CORE-011, REQ-CORE-014, REQ-DISK-003).
    pub fn advance(&mut self, cycles: u32) {
        self.frame_cycle = (self.frame_cycle + cycles) % CYCLES_PER_FRAME;
        self.paddles.advance(cycles);
        self.speaker.advance(cycles);
        self.disk.advance(cycles);
    }

    /// Starts a new video frame (REQ-CORE-008, REQ-CORE-014).
    ///
    /// The machine calls this after a reset, so that both agree on when a frame
    /// begins.
    pub fn start_frame(&mut self) {
        self.frame_cycle = 0;
    }

    /// Returns the byte that the video circuit is fetching (REQ-CORE-014).
    ///
    /// The processor sees it when nothing else drives the bus, because the two
    /// take turns using memory and the last value lingers.
    fn floating_bus(&self) -> u8 {
        let address = fetch_address(self.frame_cycle, self.visible_display(), self.is_iie);
        self.memory.read_display(Bank::Main, address)
    }

    /// Returns the display switches as the video circuit sees them
    /// (REQ-CORE-006, REQ-VIDEO-003).
    ///
    /// While the page two switch chooses between memory banks, the screen
    /// stays on page one.
    pub fn visible_display(&self) -> DisplaySwitches {
        DisplaySwitches {
            page2: self.display.page2 && !self.banks.store_80,
            ..self.display
        }
    }

    /// Performs the side effects that reads and writes of an address share
    /// (REQ-CORE-007).
    ///
    /// Most soft switches on the II Plus decode only the address and ignore
    /// the direction of the transfer. The language card is the exception.
    fn touch(&mut self, address: u16, is_write: bool) {
        match address {
            // The IIe reports its switches here, and only the first address or a
            // write clears the strobe.
            0xC011..=0xC01F if self.is_iie && !is_write => {}
            0xC010..=0xC01F => self.keyboard.clear_strobe(),
            0xC030..=0xC03F => self.speaker.toggle(),
            0xC050..=0xC057 => self.display.access(address),
            0xC05E | 0xC05F if self.is_iie => self.display.access_iie(address),
            0xC070..=0xC07F => self.paddles.trigger(),
            0xC080..=0xC08F => self.memory.access_language_card(address, is_write),
            _ => {}
        }
    }

    /// Reports the state of an Apple IIe switch in bit 7 (REQ-CORE-007,
    /// REQ-VIDEO-004).
    ///
    /// The other bits hold the last key code, which shares the same chip.
    fn read_status(&self, address: u16) -> u8 {
        let on = match address & 0x0F {
            0x1 => self.memory.card_bank2(),
            0x2 => self.memory.card_reads_ram(),
            0x3 => self.banks.aux_read,
            0x4 => self.banks.aux_write,
            0x5 => self.banks.internal_rom,
            0x6 => self.banks.aux_zero_page,
            0x7 => self.banks.slot3_rom,
            0x8 => self.banks.store_80,
            // This one is off while the beam returns to the top.
            0x9 => self.frame_cycle < VISIBLE_CYCLES,
            0xA => self.display.text,
            0xB => self.display.mixed,
            0xC => self.display.page2,
            0xD => self.display.hires,
            0xE => self.display.alternate_characters,
            0xF => self.display.columns_80,
            _ => false,
        };
        u8::from(on) << 7 | self.keyboard.read() & 0x7F
    }

    /// Reads the ROM of the card in a slot, if it has one (REQ-CORE-016,
    /// REQ-CORE-018, REQ-DISK-003, REQ-DISK-005).
    fn card_rom(&self, slot: usize, offset: u8) -> Option<u8> {
        if self.start_from != StartFrom::FirstCard {
            return None;
        }
        match self.slots.card(slot) {
            CardKind::DiskII if self.disk.has_boot_rom() => Some(self.disk.read_boot_rom(offset)),
            CardKind::HardDisk => self.hard_disk.read_rom(offset),
            _ => None,
        }
    }

    /// Accesses one of the 16 addresses that belong to a slot, from `$C090` for
    /// slot 1 to `$C0F0` for slot 7 (REQ-CORE-007, REQ-CORE-016).
    ///
    /// `value` is what the processor writes, or nothing for a read. Returns the
    /// byte that the card puts on the bus, if any.
    fn access_card(&mut self, address: u16, value: Option<u8>) -> Option<u8> {
        let slot = usize::from(address >> 4 & 0x07);
        match self.slots.card(slot) {
            CardKind::Empty => None,
            CardKind::HardDisk => self.hard_disk.access(address, value),
            CardKind::DiskII => {
                let result = self.disk.access(address, value);
                // Only the even addresses return data, and writes return none.
                (address & 1 == 0 && value.is_none()).then_some(result)
            }
        }
    }

    /// Returns the cards in the slots (REQ-CORE-016, REQ-UI-005).
    pub fn slots(&self) -> &SlotLayout {
        &self.slots
    }

    /// Reads the range that the ROMs of the cards share (REQ-CORE-004,
    /// REQ-CORE-006, REQ-DISK-003).
    ///
    /// Each slot has one page, from `$C100` for slot 1 to `$C700` for slot 7.
    /// The 2K from `$C800` belong to whichever card was used last, and an
    /// access to `$CFFF` frees them. The IIe can put its own firmware over all
    /// of this, or only over the page of slot 3, where it acts like an 80
    /// column card.
    fn read_card_rom(&mut self, address: u16) -> u8 {
        if self.is_iie {
            let slot3_firmware = !self.banks.slot3_rom && (0xC300..=0xC3FF).contains(&address);
            if slot3_firmware {
                self.firmware_expansion = true;
            }
            let expansion_firmware = self.firmware_expansion && address >= 0xC800;
            if address == 0xCFFF {
                self.firmware_expansion = false;
            }
            if self.banks.internal_rom || slot3_firmware || expansion_firmware {
                return self.memory.rom().read_firmware(address);
            }
        }
        match address {
            0xC100..=0xC7FF => {
                let slot = usize::from(address >> 8 & 0x07);
                if self.start_from == StartFrom::Slot(slot) {
                    // The ROM has arrived at the right card. From now on all
                    // of them are visible, since the system on the disk may
                    // look for them too.
                    self.start_from = StartFrom::FirstCard;
                }
                self.card_rom(slot, address as u8)
                    .unwrap_or_else(|| self.floating_bus())
            }
            _ => self.floating_bus(),
        }
    }

    /// Reads what the processor would see at an address, without any side
    /// effect (REQ-DEBUG-005).
    ///
    /// A real read can clear the keyboard strobe, click the speaker or move a
    /// disk head. Switches that only report their state are shown as they are.
    /// The rest of the input and output range has no lasting contents and reads
    /// as zero.
    pub fn peek(&self, address: u16) -> u8 {
        match address {
            0xC000..=0xC00F => self.keyboard.read(),
            0xC011..=0xC01F if self.is_iie => self.read_status(address),
            0xC010..=0xC0FF => 0,
            0xC100..=0xCFFF => {
                let slot3_firmware = !self.banks.slot3_rom && address >> 8 == 0xC3;
                let expansion_firmware = self.firmware_expansion && address >= 0xC800;
                if self.is_iie && (self.banks.internal_rom || slot3_firmware || expansion_firmware)
                {
                    self.memory.rom().read_firmware(address)
                } else if address < 0xC800 {
                    self.card_rom(usize::from(address >> 8 & 0x07), address as u8)
                        .unwrap_or(0)
                } else {
                    0
                }
            }
            _ => {
                let bank = self.banks.read_bank(address, self.display);
                self.memory.read(bank, address)
            }
        }
    }

    /// Changes RAM from outside and says whether the address holds the value
    /// now (REQ-DEBUG-005, REQ-UI-018).
    ///
    /// The input and output range is left alone, so that a tool cannot start a
    /// device by accident. ROM does not change either.
    pub fn poke(&mut self, address: u16, value: u8) -> bool {
        if (0xC000..=0xCFFF).contains(&address) {
            return false;
        }
        let bank = self.banks.write_bank(address, self.display);
        self.memory.write(bank, address, value);
        self.peek(address) == value
    }
}

impl Bus for SystemBus {
    /// Reads memory or a device register (REQ-CORE-004, REQ-CORE-007).
    ///
    /// Addresses that no device answers return the floating bus
    /// (REQ-CORE-014).
    fn read(&mut self, address: u16) -> u8 {
        self.touch(address, false);
        match address {
            0xC000..=0xC00F => {
                // A program that waits for keys has finished looking for cards.
                self.start_from = StartFrom::FirstCard;
                self.keyboard.read()
            }
            0xC011..=0xC01F if self.is_iie => self.read_status(address),
            // A pressed button sets bit 7. Address bit 3 is not decoded, so
            // the buttons appear a second time at $C069 to $C06B.
            0xC061..=0xC063 | 0xC069..=0xC06B => {
                let button = usize::from(address & 0x07) - 1;
                u8::from(self.buttons[button]) << 7 | self.floating_bus() & 0x7F
            }
            0xC064..=0xC067 | 0xC06C..=0xC06F => {
                let running = self.paddles.is_running(usize::from(address & 0x03));
                u8::from(running) << 7 | self.floating_bus() & 0x7F
            }
            0xC090..=0xC0FF => self
                .access_card(address, None)
                .unwrap_or_else(|| self.floating_bus()),
            0xC100..=0xCFFF => self.read_card_rom(address),
            _ if address & 0xFF00 == 0xC000 => self.floating_bus(),
            _ => {
                let bank = self.banks.read_bank(address, self.display);
                self.memory.read(bank, address)
            }
        }
    }

    /// Writes memory or triggers a device register (REQ-CORE-004,
    /// REQ-CORE-007).
    fn write(&mut self, address: u16, value: u8) {
        self.touch(address, true);
        match address {
            0xC000..=0xC00B if self.is_iie => self.banks.access(address),
            0xC00C..=0xC00F if self.is_iie => self.display.access_iie(address),
            0xC073 if self.is_iie => self.memory.select_aux_bank(value),
            0xC090..=0xC0FF => {
                self.access_card(address, Some(value));
            }
            _ => {
                let bank = self.banks.write_bank(address, self.display);
                self.memory.write(bank, address, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::MAIN_ROM_SIZE;

    /// Returns the bus of a II Plus with an empty ROM (REQ-MAINT-002).
    fn bus() -> SystemBus {
        let rom = SystemRom::from_image(&[0; MAIN_ROM_SIZE]).unwrap();
        SystemBus::new(rom, MemorySize::K64, SlotLayout::default(), 44_100)
    }

    /// Checks that display switches react to reads and writes alike
    /// (REQ-CORE-007).
    #[test]
    fn reads_and_writes_both_move_switches() {
        let mut bus = bus();
        bus.read(0xC050);
        bus.write(0xC057, 0);
        assert!(!bus.display.text);
        assert!(bus.display.hires);
    }

    /// Checks the keyboard protocol that programs use (REQ-CORE-009).
    #[test]
    fn program_reads_and_acknowledges_a_key() {
        let mut bus = bus();
        bus.keyboard.press(b'Z');
        assert_eq!(bus.read(0xC000), b'Z' | 0x80);
        bus.read(0xC010);
        assert_eq!(bus.read(0xC000), b'Z');
    }

    /// Checks that each button appears at its address and at its mirror
    /// (REQ-CORE-010).
    #[test]
    fn buttons_set_bit_seven() {
        let mut bus = bus();
        bus.buttons = [false, true, false];
        for (address, expected) in [(0xC061, 0), (0xC062, 0x80), (0xC063, 0), (0xC06A, 0x80)] {
            assert_eq!(bus.read(address), expected);
        }
    }

    /// Checks that the controller card answers in slot 6 (REQ-DISK-003).
    #[test]
    fn disk_controller_is_in_slot_six() {
        let mut bus = bus();
        bus.disk.load_boot_rom(&[0x5A; 256]).unwrap();
        assert_eq!(bus.read(0xC600), 0x5A);
        bus.read(0xC0E9);
        assert!(bus.disk.is_spinning());
    }

    /// Returns the bus of an Apple IIe whose firmware is filled with `$F1`
    /// (REQ-MAINT-002).
    fn iie_bus() -> SystemBus {
        let mut image = vec![0xF1; 0x4000];
        image[0x1000..].fill(0);
        SystemBus::new(
            SystemRom::from_image(&image).unwrap(),
            MemorySize::K576,
            SlotLayout::default(),
            44_100,
        )
    }

    /// Checks that a byte written to auxiliary memory is separate from main
    /// memory, and that a II Plus ignores the switches (REQ-CORE-006).
    #[test]
    fn auxiliary_memory_is_separate() {
        for (mut bus, main_value) in [(iie_bus(), 1), (bus(), 2)] {
            bus.write(0x1000, 1);
            bus.write(0xC005, 0);
            bus.write(0x1000, 2);
            assert_eq!(bus.read(0x1000), main_value);
            bus.write(0xC003, 0);
            assert_eq!(bus.read(0x1000), 2);
        }
    }

    /// Checks when the IIe firmware covers the ROMs of the cards
    /// (REQ-CORE-004, REQ-CORE-006).
    #[test]
    fn firmware_replaces_card_roms() {
        let mut bus = iie_bus();
        bus.disk.load_boot_rom(&[0x5A; 256]).unwrap();
        assert_eq!(bus.read(0xC600), 0x5A);
        assert_ne!(bus.read(0xC800), 0xF1);

        // Using slot 3 brings in the shared area until `$CFFF` is touched.
        assert_eq!(bus.read(0xC300), 0xF1);
        assert_eq!(bus.read(0xC800), 0xF1);
        bus.read(0xCFFF);
        assert_ne!(bus.read(0xC800), 0xF1);

        bus.write(0xC007, 0);
        assert_eq!(bus.read(0xC600), 0xF1);
        assert_eq!(bus.read(0xC800), 0xF1);
    }

    /// Checks that each switch is reported at its own address and that a reset
    /// clears them (REQ-CORE-003, REQ-CORE-007).
    #[test]
    fn iie_reports_its_switches() {
        let mut bus = iie_bus();
        for (switch, status) in [
            (0xC003, 0xC013),
            (0xC005, 0xC014),
            (0xC007, 0xC015),
            (0xC009, 0xC016),
            (0xC00B, 0xC017),
            (0xC001, 0xC018),
            (0xC00D, 0xC01F),
        ] {
            assert_eq!(bus.read(status) & 0x80, 0);
            bus.write(switch, 0);
            assert_eq!(bus.read(status) & 0x80, 0x80);
        }
        bus.reset();
        assert_eq!(bus.banks, BankSwitches::default());
        assert_eq!(bus.read(0xC01F) & 0x80, 0);
    }

    /// Checks that an empty address returns the byte being shown
    /// (REQ-CORE-014).
    #[test]
    fn empty_addresses_return_the_picture() {
        let mut bus = bus();
        bus.write(0x0400, 0xAB);
        // The first visible byte comes after 25 cycles.
        bus.advance(25);
        assert_eq!(bus.read(0xC020), 0xAB);
        bus.advance(1);
        assert_eq!(bus.read(0xC020), 0x00);
    }

    /// Checks that the IIe can tell when the picture is finished
    /// (REQ-VIDEO-004).
    #[test]
    fn iie_reports_the_vertical_blank() {
        let mut bus = iie_bus();
        bus.advance(192 * 65 - 1);
        assert_eq!(bus.read(0xC019) & 0x80, 0x80);
        bus.advance(1);
        assert_eq!(bus.read(0xC019) & 0x80, 0);
    }

    /// Checks that a paddle's timer runs in proportion to its position
    /// (REQ-CORE-010).
    #[test]
    fn paddle_timers_follow_their_position() {
        let mut bus = bus();
        bus.paddles.positions = [0, 100, 0, 0];
        bus.read(0xC070);
        assert_eq!(bus.read(0xC064) & 0x80, 0);
        assert_eq!(bus.read(0xC065) & 0x80, 0x80);
        bus.advance(1_099);
        assert_eq!(bus.read(0xC065) & 0x80, 0x80);
        bus.advance(1);
        assert_eq!(bus.read(0xC065) & 0x80, 0);
    }

    /// Checks that the banks of an expanded card are separate, and that a
    /// number without a bank changes nothing (REQ-CORE-015).
    #[test]
    fn expanded_memory_has_banks() {
        let mut bus = iie_bus();
        bus.write(0xC005, 0);
        bus.write(0xC003, 0);
        for bank in 0..8 {
            bus.write(0xC073, bank);
            bus.write(0x2000, bank + 1);
        }
        bus.write(0xC073, 8);
        assert_eq!(bus.read(0x2000), 8);
        bus.write(0xC073, 2);
        assert_eq!(bus.read(0x2000), 3);
        // The screen keeps showing the first bank.
        assert_eq!(bus.memory.read_display(Bank::Aux, 0x2000), 1);
    }

    /// Checks that the disk controller answers in the slot it was put in and
    /// nowhere else (REQ-CORE-016).
    #[test]
    fn cards_answer_in_their_slot() {
        let mut slots = SlotLayout::default();
        slots.place(5, CardKind::DiskII);
        let rom = SystemRom::from_image(&[0; MAIN_ROM_SIZE]).unwrap();
        let mut bus = SystemBus::new(rom, MemorySize::K48, slots, 44_100);
        bus.disk.load_boot_rom(&[0x5A; 256]).unwrap();
        assert_eq!(bus.read(0xC500), 0x5A);
        assert_ne!(bus.read(0xC600), 0x5A);
        bus.read(0xC0E9);
        assert!(!bus.disk.is_spinning());
        bus.read(0xC0D9);
        assert!(bus.disk.is_spinning());
    }

    /// Checks that peeking disturbs nothing and that poking changes only RAM
    /// (REQ-DEBUG-005).
    #[test]
    fn tools_do_not_disturb_the_machine() {
        let mut bus = bus();
        bus.keyboard.press(b'A');
        for address in 0..=0xFFFF {
            bus.peek(address);
        }
        assert_eq!(bus.read(0xC000), b'A' | 0x80);
        assert!(bus.display.text && !bus.disk.is_spinning());

        assert!(bus.poke(0x0300, 0xEA));
        assert_eq!(bus.peek(0x0300), 0xEA);
        assert!(!bus.poke(0xC050, 1));
        assert!(!bus.poke(0xF000, 1));
        assert!(bus.display.text);
    }

    /// Checks that only the chosen card can be found until it has been, and
    /// that reading the keyboard ends the search (REQ-CORE-018).
    #[test]
    fn chosen_slot_starts_first() {
        let mut bus = bus();
        bus.disk.load_boot_rom(&[0x5A; 256]).unwrap();
        bus.start_from = StartFrom::Prompt;
        assert_ne!(bus.read(0xC600), 0x5A);
        bus.read(0xC000);
        assert_eq!(bus.read(0xC600), 0x5A);

        bus.start_from = StartFrom::Slot(5);
        assert_ne!(bus.read(0xC600), 0x5A);
        bus.read(0xC500);
        assert_eq!(bus.read(0xC600), 0x5A);
    }
}
