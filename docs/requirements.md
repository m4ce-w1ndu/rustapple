# RustApple software requirements

This document says what RustApple must do. RustApple II is the part that emulates the Apple II, and the requirements that start with REQ-MAC describe the part for the Macintosh. Each requirement has a short, stable ID. Source code refers to these IDs in its doc comments, so a reader can go from a function to the reason it exists, and a search for an ID finds every piece of code that serves it.

IDs are never reused or renumbered. If a requirement is dropped, its entry stays here and is marked as withdrawn. New requirements take the next free number in their group.

Every entry ends with a status. *Implemented* means the behaviour exists and is tested or has been checked by hand. *Partial* means some of it works, and the entry says which part. *Planned* means that no working code exists yet.

## Core emulation

### REQ-CORE-001: Processor

The core shall emulate the NMOS 6502 used by the Apple II and II Plus, and the 65C02 used by the enhanced Apple IIe. The variant is chosen when the machine is created. Where the two chips differ, the code shall make the difference explicit.

Status: implemented. Both processors pass Klaus Dormann's functional tests, which have to be supplied separately. Undocumented NMOS opcodes are reported as faults. Hardware interrupts are missing, since no emulated device raises them yet.

### REQ-CORE-002: Cycle accounting

Every instruction shall report how many clock cycles it took, including the extra cycles for taken branches and page crossings. Video, sound and disk timing all derive from this count.

Status: implemented for whole instructions. Devices see an access at the start of its instruction.

### REQ-CORE-003: Reset

A reset shall load the program counter from the vector at `$FFFC`, disable maskable interrupts and leave RAM untouched, as pressing Reset does on the real machine.

Status: implemented.

### REQ-CORE-004: Memory map

The processor shall see RAM from `$0000` to `$BFFF`, input and output from `$C000` to `$CFFF`, and ROM from `$D000` to `$FFFF`. Writes to ROM shall have no effect.

Status: implemented.

### REQ-CORE-005: System ROM

The host shall supply the system ROM as bytes. The core shall accept the 12K ROMs of the Apple II and II Plus and the 16K ROMs of the Apple IIe, work out the model from the ROM's contents, and configure the machine for it. It shall reject an image of any other size with a clear error and shall never look for files itself.

Status: implemented.

### REQ-CORE-006: Banked memory

The core shall support the 16K language card and the auxiliary 64K of the Apple IIe, including the switches that select them.

Status: implemented. The IIe always has its auxiliary 64K.

### REQ-CORE-007: Soft switches

Reading or writing a soft switch address shall change the machine state as the hardware does. The display switches at `$C050` to `$C057` respond to reads as well as writes.

Status: partial. The memory and display switches of all models work. The cassette port and the annunciators are missing.

### REQ-CORE-008: Frame loop

The core shall run in steps of one NTSC video frame, which is 262 lines of 65 cycles, or 17,030 cycles. An instruction may run past the end of a frame, and the excess shall be taken from the next one so that the average speed stays exact. The core shall not read a clock or sleep. The same inputs shall always give the same result.

Status: implemented.

### REQ-CORE-009: Keyboard

A key press shall latch its ASCII code at `$C000` with bit 7 set. Any access to the `$C010` range shall clear bit 7 and leave the code in place.

Status: implemented.

### REQ-CORE-010: Joystick

The core shall accept three push buttons, read at `$C061` to `$C063`, and four paddle positions, timed through `$C070` and `$C064` to `$C067`.

Status: partial. The core supports buttons and paddles, but no frontend sets them.

### REQ-CORE-011: Speaker

Any access to the `$C030` range shall flip the speaker. The core shall turn those flips into audio samples at a rate chosen by the host, and shall limit how many samples it holds if the host stops collecting them.

Status: implemented.

### REQ-CORE-012: Fault reporting

If the processor meets an opcode the emulator does not support, the core shall stop at that instruction and return an error with the opcode and its address. It shall not panic or skip the instruction silently.

Status: implemented.

### REQ-CORE-013: ROM BASIC

With a suitable ROM and no disk, the machine shall start to a working BASIC prompt. Applesoft shall start by itself on the II Plus and IIe. On the original Apple II, whose ROM starts in the system monitor, Integer BASIC shall start with Control+B as it does on the hardware.

Status: implemented. A test runs a line of BASIC on ROMs that the user supplies. It passes for all four models.

### REQ-CORE-014: Floating bus

Reading an address that no device answers shall return the byte that the video circuit is fetching at that moment. Some programs use this to follow the picture as it is drawn.

Status: implemented.

### REQ-CORE-015: Memory size

The size of the memory shall be chosen when a machine is created. The Apple II and II Plus shall offer 48K, and 64K with a language card. The Apple IIe shall offer 64K, 128K with an auxiliary card, and larger sizes with an expanded auxiliary card whose banks are selected at `$C073`.

Status: implemented.

### REQ-CORE-016: Expansion slots

The cards in slots 1 to 7 shall be chosen when a machine is created. Slots without a card shall behave like empty slots. A Disk II controller and a hard disk controller shall be available, and the design shall leave room for further cards.

Status: implemented for the two disk controllers. Other cards, such as sound, serial and clock cards, are not available yet.

### REQ-CORE-017: Built-in BASIC

The core shall include a system ROM written for this project, so that the machine is useful without an Apple ROM. It shall start an integer BASIC with line editing, variables, loops, subroutines, lo-res graphics and access to memory and machine code. The usual entry points for printing, reading keys and clearing the screen shall sit at the addresses that Apple's ROMs use, so that small machine code programs run on either.

Status: implemented. Numbers are whole and have 16 bits. There are no string variables or arrays, and programs cannot be saved to disk.

### REQ-CORE-018: Choosing what to start

A real machine starts from the card in the highest slot. The core shall also be able to start from a chosen slot, or to go straight to the prompt although there are cards. Once the machine has started, all cards shall be visible to programs as usual.

Status: implemented.

## Video

### REQ-VIDEO-001: Framebuffer

The core shall produce frames of 560 by 192 pixels in RGBA order with 8 bits per channel. This width holds double hi-res and 80 column text without loss, and a 280 pixel mode simply doubles each pixel.

Status: implemented.

### REQ-VIDEO-002: Test picture

The core shall be able to show a test picture with colour, sharp text and motion, so that a frontend can be checked without an Apple ROM. The diagnostic ROM provides it.

Status: withdrawn. The built-in ROM of REQ-CORE-017 has taken the place of the test picture.

### REQ-VIDEO-003: Apple II display modes

The core shall draw 40 column text, lo-res, hi-res and mixed modes from display memory, followed by 80 column text and the double resolution modes of the Apple IIe.

Status: partial. All modes work, using a character set drawn for this project. The graphic symbols of the enhanced IIe, known as MouseText, appear as inverse capitals. Double hi-res colours are exact for solid areas but not for fine detail.

### REQ-VIDEO-004: Drawing in step with the processor

Each line of the picture shall be drawn when the machine reaches it, so that a program which changes the display partway down the screen gets the picture it expects. On the Apple IIe, a program shall be able to tell from `$C019` whether the screen is being drawn.

Status: implemented for whole lines. A change takes effect at the start of the line in which it happens.

### REQ-VIDEO-005: Monitor types

The core shall be able to draw for a colour monitor and for white, green and amber monochrome monitors. A monochrome picture shall show the individual dots of the video signal without colour effects.

Status: implemented.

### REQ-VIDEO-006: Start screen

The built-in ROM shall show the RustApple II logo in hi-res graphics when the machine is switched on, and a smaller logo made of text blocks above the first BASIC prompt.

Status: implemented.

## Disk

### REQ-DISK-001: Disk images

The core shall accept 140K sector images in DOS order (`.dsk`, `.do`) and ProDOS order (`.po`), and nibble images (`.nib`). It shall check the size of an image before accepting it. The host reads the file and passes in the bytes.

Status: implemented. The size is the only thing checked, because these formats have no header.

### REQ-DISK-002: Drives

The machine shall have two drives. Each can hold one image, which can be inserted, replaced and ejected while the machine is running.

Status: implemented.

### REQ-DISK-003: Disk II controller

The core shall emulate the Disk II controller in slot 6, including the stepper motor, the drive motor and the data latch, so that software can boot from an image.

Status: implemented. Disks can be started from, read, written and formatted.

### REQ-DISK-004: Saving changes

Data written by the emulated machine shall be available to the host for saving. The host's file shall not change unless the user has allowed it.

Status: implemented. The launcher offers to ask, to save by itself, or to protect all disks. Asking is the default, and it happens before a disk with changes is taken away. Tracks in a format of their own can only be saved to a nibble image.

### REQ-DISK-005: Hard disk

The core shall offer a hard disk controller with two volumes of up to 32 MB, which programs reach through the ProDOS block interface. The controller's firmware shall be written for this project, and the machine shall be able to start from the first volume.

Status: implemented. Raw images and 2IMG files in ProDOS order are accepted. ProDOS 2.4 starts from a volume, reads it and writes to it.

### REQ-DISK-006: Blank disks

The user shall be able to create a blank floppy disk image, which the emulated machine can then format. An existing disk shall never be erased by this.

Status: implemented.

## Macintosh

The goal is a machine that runs Mac OS 8.1, the last system for the 68k family. It needs a 68040, so the way there has three steps: a Macintosh Plus, a member of the Macintosh II family, and a Quadra. The entries below describe the first step.

### REQ-MAC-001: 68000 processor

The core shall emulate the Motorola 68000 with all its instructions, flags and addressing modes, and report how many clock cycles each instruction took.

Status: implemented. Registers, flags, memory and time agree with 317,500 recorded results from the SingleStepTests project, which have to be supplied separately. In about one percent of them, all address errors, details of what the processor saves differ.

### REQ-MAC-002: Exceptions and reset

Interrupts, traps, privilege violations, address errors and the trace mode shall be handled as on the 68000. A second error during an address error shall stop the processor until a reset.

Status: implemented. Bus errors are missing, since the Macintosh Plus does not raise them for the software in question.

### REQ-MAC-003: Macintosh ROM

The machine shall accept a ROM image from a Macintosh Plus that the user supplies, and refuse files with a wrong size, checksum or version with an explanation. No ROM is included.

Status: implemented. All three versions of the ROM start and show the blinking disk.

### REQ-MAC-004: Memory map

The machine shall have 1, 2 or 4 MB of memory and place it, the ROM and the devices at the addresses of the Macintosh Plus, including the arrangement after a reset.

Status: partial. The time that the picture takes from the processor is not modelled.

### REQ-MAC-005: Interface adapter

The timers, ports, shift register and interrupts of the 6522 shall work as the system software expects.

Status: implemented for the functions that the Macintosh uses.

### REQ-MAC-006: Clock and settings

The clock shall count seconds, and its 256 bytes of settings shall be readable and writable by both kinds of command.

The settings shall be kept when the program ends, separately for each model.

Status: implemented.

### REQ-MAC-007: Screen

The 512 by 342 pixels shall be drawn line by line from the main or the second picture in memory, 60.15 times per second.

Status: implemented.

### REQ-MAC-008: Keyboard

The keyboard shall answer the commands of the Macintosh and report keys going down and up.

Status: implemented. The keys of the host's layout are translated to those of a US keyboard. Control stands for Command and Alt for Option. The number pad is missing.

### REQ-MAC-009: Mouse

Movements shall reach the machine as the signals and interrupts of the original mouse, and the button as a level on its line.

The pointer shall follow the one of the host, which can enter and leave the picture at any place.

Status: implemented. The pointer is moved by telling the system its position, so software that reads the mouse by itself does not notice movements.

### REQ-MAC-010: Serial ports

The two serial ports shall exist, so that software can look for devices on them.

Status: partial. The ports behave as if nothing was connected. AppleTalk finds a network without other members.

### REQ-MAC-011: Sound

The sound shall be played from the main or the second buffer with the volume that the program sets.

Status: implemented. The tone generator that needs no buffer is missing.

### REQ-MAC-012: Floppy disks

Disk images with 400 KB and 800 KB shall be readable and writable.

Plain images and those of Disk Copy 4.2 shall be accepted. When the Macintosh ejects a disk with unsaved changes, the rule for changed disks applies, and the disk goes back into the drive if the user cancels.

Status: implemented. System 3, 6 and 7 start from floppy disks, and a disk that System 6 has formatted and written is read correctly by other software. Disks with 1.4 MB do not fit the drives of the Macintosh Plus.

### REQ-MAC-013: SCSI disks

Hard disk images shall be readable and writable through the SCSI port, and the machine shall start from them.

Status: implemented. System 7.5.5 starts from an image of a whole disk.

### REQ-MAC-014: Images of file systems

An image that holds only a file system, as other emulators use them, shall work as a hard disk. The emulator shall add the driver that such an image lacks, written for this project, without changing the layout of the file.

Status: implemented. System 6 starts from such an image, and System 6 and 7 use it next to other disks.

### REQ-MAC-015: The 68030

The processor of the later computers shall be emulated with its additional instructions, addressing modes, stack pointers and exception frames. An instruction whose access to memory fails shall be repeated when the handler returns.

Status: implemented. Random instructions give the same results as in another implementation. Times are approximate, and the caches have no effect.

### REQ-MAC-016: Memory management

The 68030 shall translate addresses with the tables that the program sets up, protect pages, mark those that were used or changed, and report missing ones, so that systems with virtual memory work.

Status: implemented.

### REQ-MAC-017: Real numbers

The coprocessor 68882 shall be emulated with its registers, its number formats and its rounding.

Status: partial. The basic operations are exact and agree with another implementation. Functions such as sine and logarithm, and decimal numbers, have 53 instead of 64 bits of precision.

### REQ-MAC-018: Macintosh IIci

The Macintosh IIci shall be emulated with its memory map, its 68030 and 68882, the controller that collects interrupts, and the built-in picture with 640 by 480 pixels and up to 256 colours.

Status: partial. System 6.0.5 starts from a floppy disk and System 7.5.5 from a hard disk, with up to 128 MB of memory and 256 colours. Expansion cards and disks with 1.4 MB are missing, and times are approximate.

### REQ-MAC-019: Desktop bus

The keyboard and the mouse of the later computers shall be connected with the bus that these use, including the change of addresses.

Status: implemented.

### REQ-MAC-020: Sound chip

The sound chip of the later computers shall play its two queues and its four waves.

Status: implemented. The start chime of the ROM and the beep of the system have the right pitch and length, but they were compared with no real machine.

### REQ-MAC-021: The 68040

The processor of the Quadra computers shall be emulated with its own memory management, its exception frames, the instruction that moves lines of sixteen bytes, and the operations for real numbers with fixed precision.

Status: partial. It agrees with another implementation wherever it shares instructions with the 68030. The Quadra 800 uses it. It calculates sines and similar functions itself, which the real chip leaves to the system, and its caches have no effect.

### REQ-MAC-022: SCSI controller of the Quadra computers

The controller 53C96 shall connect the same disks as the port of the earlier computers, with its queue, its counter and its interrupts.

Status: implemented for the commands that the ROM and the drivers on disks use.

### REQ-MAC-023: Picture chip of the Quadra computers

The built-in picture shall be drawn from the memory of its own chip, with 640 by 480 pixels and the interrupts that the system waits for.

Status: implemented for up to 256 colours. The system offers no more with the 1 MB of memory that the picture has here.

### REQ-MAC-024: Quadra 800

The Quadra 800 shall be emulated with its memory map, its 68040, its memory controller and its built-in devices.

Status: partial. System 7.5.5 starts from a hard disk and Mac OS 8.1 from its CD. A complete installation of Mac OS 8.1 has not been tested. The floppy drive, the network and expansion cards are missing, and the sound chip is that of the Macintosh IIci.

### REQ-MAC-025: CD-ROM drive

Images of data CDs shall be readable through a CD-ROM drive on the SCSI bus, and a machine shall start from them.

Status: partial. The Quadra 800 has the drive and starts Mac OS 8.1 from its CD. Audio tracks are missing.

### REQ-MAC-026: New hard disks

The user shall be able to create an empty hard disk that a Macintosh can use at once, because Apple's own programs only format disks from Apple. An existing file shall never be erased by this.

Status: implemented with a size of 250 MB.

### REQ-MAC-027: Recompiler for the 68k processors

Frequently used code of the later processors shall be translated to code of the host, so that demanding programs run faster than an interpreter allows.

Status: planned. The first step is to keep decoded instructions in blocks, which stays within safe Rust and is needed in any case. After that, Cranelift shall compile only the blocks that run often. It lives in a crate of its own, because it needs unsafe code, and the interpreter remains for systems that forbid generated code, such as iOS. Compiled code has to stop at the exact instruction when an access to memory fails, notice when a program changes its own code, and reach memory quickly through the translation of addresses. It shall pass the same comparisons as the interpreter.

## User interface

### REQ-UI-001: Slint window

The user interface shall be built with Slint. The main window shall show the emulated display with a menu, a command bar and a status bar. The layout shall stay restrained, so that the display remains the centre of attention.

Status: implemented.

### REQ-UI-002: Sharp scaling

The display shall be scaled with nearest-neighbour filtering. By default it shall fill the space available at the 4:3 proportions of a real monitor. The user shall be able to choose whole-number scaling instead, where every pixel of the framebuffer has exactly the same size.

Status: implemented.

### REQ-UI-003: Run, pause and reset

The user shall be able to run, pause and reset the machine from the main window.

Status: implemented.

### REQ-UI-004: Loading a disk

The user shall be able to pick a disk image with the system's file dialog and insert it into a drive.

Status: implemented.

### REQ-UI-005: Status and errors

The window shall say whether the machine is running, which model it is, how much memory it has, how fast it runs, how many frames it shows each second and which disks are inserted. It shall show any fault in words that the user can act on.

Status: implemented.

### REQ-UI-006: Host keyboard

Host key presses shall be translated to the codes that the keyboard of the emulated model produces. The Apple II and II Plus have capital letters and two arrow keys. The Apple IIe adds lowercase letters, the remaining symbols, two more arrows, Tab and Delete.

Status: implemented.

### REQ-UI-007: Speed

The frontend shall run the machine at its original speed whatever the host's refresh rate. After a long stall it shall drop the missed time instead of rushing to catch up.

Status: implemented.

### REQ-UI-008: Sound

The frontend shall play the speaker samples on the host's default audio device. The user shall be able to switch the sound off.

Status: implemented.

### REQ-UI-009: Restart

The user shall be able to switch the machine off and on again from the main window. This clears its memory and keeps the disks in the drives.

Status: implemented.

### REQ-UI-010: Loading a ROM

The user shall be able to load a system ROM and a Disk II ROM from files. The program shall also accept ROM and disk image files as command line arguments, so that a file can be opened with it directly, and the launcher shall find ROMs in a documented folder.

Status: implemented. The [ROM guide](roms.md) describes the folder.

### REQ-UI-011: Choosing the monitor

The user shall be able to switch between the monitor types of the core. The picture shall change at once, even while the machine is paused.

Status: implemented.

### REQ-UI-012: Logo and program information

The program shall have an original logo, used as the window icon and inside the window. An information panel shall show the logo, the version and the licenses, including the attribution that Slint's license asks for.

Status: implemented. On Wayland the icon appears once the desktop file is installed.

### REQ-UI-013: Launcher

The program shall open with a launcher. There the user chooses what to start from, which is the built-in BASIC, a floppy disk, a hard disk or a ROM file, and sets up the machine: its ROM, memory size, cards and disks. The launcher shall say in plain words why a selection cannot be started. The user shall be able to return to it from the emulator.

Status: implemented.

### REQ-UI-014: Profiles

The user shall be able to save the launcher's settings under a name, load them again and delete them. Profiles are kept as readable text files among the user's settings.

Status: implemented. They are TOML files in `rustapple-ii/profiles`, next to the ROM folder.

### REQ-UI-015: Menu and command bar

The emulator view shall have a menu bar that gives access to every action, with keyboard shortcuts, and a command bar for the most frequent ones.

Status: implemented. The shortcuts are function keys, because the emulated keyboard needs the letters with Control.

### REQ-UI-016: Debugger panel

A panel that can be shown or hidden shall offer the functions of REQ-DEBUG-004: run, pause, stepping, breakpoints and a view of the registers and flags.

Status: implemented. The panel is one of three in a side drawer, and the registers and flags stay visible in all of them.

### REQ-UI-017: Memory explorer

A panel shall show memory as hexadecimal numbers and text, with a field to jump to an address, a list of the well-known regions, and a highlight on bytes that have just changed.

Status: implemented.

### REQ-UI-018: Assembly workspace

A panel shall help the user to learn 6502 assembly. It shall show the program around the program counter, offer short explained examples, and assemble the user's own code into the running machine. The user shall be able to go back to the state before the experiment.

Status: implemented. An experiment is undone as a whole, back to the state before the first program was loaded.

### REQ-UI-019: Platform design languages

Each platform shall have the look its users expect: Fluent on desktop systems, Material 3 Expressive on Android and Liquid Glass on iOS. The meaning of the interface, which is its state and its actions, shall be defined once and shared by all of them.

Status: partial. The Fluent shell exists. The contract that all shells share is in `ui/state`, and a test keeps it free of anything visible. The shells for Android and iOS are planned, as the [architecture](architecture.md) describes.

### REQ-UI-020: Choice of computer

The launcher shall offer the Apple II, the Macintosh Plus, the Macintosh IIci and the Quadra 800 and show only the settings of the chosen one. Pausing, resetting, restarting, sound and saved machines shall work for all of them. Tools that only know the Apple II shall be switched off while a Macintosh is used.

Status: implemented.

## Debugging

### REQ-DEBUG-001: Instruction set

The core shall describe every instruction of the 6502 and 65C02 as data: its name, addressing mode, length and a short explanation. Tools use this description, and tests check it against the processor.

Status: implemented.

### REQ-DEBUG-002: Disassembler

The core shall turn bytes in memory into assembly text without disturbing the machine.

Status: implemented.

### REQ-DEBUG-003: Assembler

The core shall translate assembly source with labels, expressions and data directives into bytes, and report errors with their line. The built-in ROM is assembled from source with it.

Status: implemented.

### REQ-DEBUG-004: Stepping and breakpoints

The core shall execute single instructions, step over subroutine calls and stop at breakpoints. Stepping shall not change the timing of the machine.

Status: implemented. Stepping can also run to the end of a subroutine.

### REQ-DEBUG-005: Memory inspection

The core shall let a tool read any address as the processor would see it, without the side effects that a real access has, and say which region the address belongs to.

Status: implemented.

## Platforms

### REQ-PLAT-001: Independent core

The core crate shall not depend on a user interface toolkit, an operating system API, the file system, the network or a clock.

Status: implemented.

### REQ-PLAT-002: Desktop systems

The desktop frontend shall build and run on Linux, Windows and macOS from the same source.

Status: partial. The program has been run on Linux. The Windows build passes all tests and runs under Wine, but has not been tried on Windows itself. macOS has not been tried.

### REQ-PLAT-003: Mobile systems

It shall be possible to add iOS and Android frontends without changing the core, and to share Slint components with the desktop frontend.

Status: partial. The core passes the compiler's checks for iOS and Android. No mobile frontend exists.

### REQ-PLAT-004: Host interface

Input, video and audio shall cross the boundary between core and frontend through small traits defined by the core, so that each frontend can supply its own implementation.

Status: implemented.

### REQ-PLAT-005: Packages

A release shall offer packages for Linux and Windows that run without a compiler and without anything that has to be installed first on a usual desktop. They shall contain the licenses of all parts, and no ROMs or disk images. The version and the icon shall be visible to the system.

Status: implemented for x86-64 processors. The Linux package needs glibc 2.35 or later, which came with Ubuntu 22.04.

### REQ-PLAT-006: Packages for Linux distributions

A release shall offer packages that the package managers of Debian, Fedora and Arch Linux can install. They shall name the libraries the program needs and add it to the application menu.

Status: implemented for x86-64 processors. The packages are not signed and not part of any distribution's own collection.

## Maintainability

### REQ-MAINT-001: Traceability

Every function shall have a doc comment that explains it and names the requirements it serves.

Status: implemented. The compiler checks that public items are documented. Requirement IDs are checked in review.

### REQ-MAINT-002: Tests

Core behaviour shall be covered by unit tests that need no window, sound device, ROM or disk image.

Status: implemented.

### REQ-MAINT-003: Safe Rust

The project's own code shall not use `unsafe`. The build shall enforce this.

Status: implemented. The one exception is the code that Slint generates.

### REQ-MAINT-004: No copyrighted software

The repository shall not contain Apple ROMs or commercial disk images. Anything the tests need shall be written for this project.

Status: implemented.

### REQ-MAINT-005: Original work

All code, text, artwork and tables in the repository shall be written for this project. Other emulators may be consulted to learn how the hardware behaves, but nothing shall be copied from them. Everything the program shows on its own account, including the built-in ROM, shall carry RustApple II's own words and logo. What a user's ROM or disk prints is outside the project's control.

Status: implemented. The repository and its history were compared with the reference emulator, and no shared text was found.

### REQ-MAINT-006: Continuous integration

Every change that reaches the main branch shall be built and tested on Linux, Windows and macOS, unless its author asks to skip that. Releases shall be built on a developer's computer.

Status: partial. The workflow is in place but has not run yet.
