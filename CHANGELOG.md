# Changelog

## 0.2.0 (28 December 2026)

RustApple now emulates Macintosh computers too. Choose one in the launcher, together with a ROM from your own computer.

The Macintosh Plus has 1 to 4 MB of memory and runs System 7 and older. The Macintosh IIci has a 68030, a coprocessor, up to 128 MB of memory and 256 colours, and runs System 6.0.4 to 7.5.5. The Quadra 800 has a 68040, up to 136 MB of memory and a CD-ROM drive, and runs System 7.5 up to Mac OS 8.1. All three can use hard disk images, with or without a driver of their own, and keep their settings.

The Macintosh Plus and the Macintosh IIci read and write floppy disks with 400 and 800 KB. The launcher can create an empty, formatted hard disk with 250 MB for any Macintosh.

The Macintosh part is new, and some things are missing. The floppy drive of the Quadra 800, floppy disks with 1.4 MB, networks, audio CDs and expansion cards do not work. Mac OS 8.1 has been started from its CD, and its installer opens, but nobody has gone through a whole installation yet. The sound has not been compared with that of real machines. The Quadra 800 needs a fast computer, because its processor is interpreted. The debugger and the other tools only know the Apple II.

The packages are now called `rustapple` and replace `rustapple-ii`. Your machines, settings and ROMs stay where they are.

## 0.1.0 (27 December 2026)

This is the first release.

RustApple II emulates the Apple II, the II Plus, the IIe and the enhanced IIe with 48 KB to 1 MB of memory, text and graphics in 40 and 80 columns, sound, two floppy drives and two hard disks. A BASIC of its own is built in. With Apple's ROMs, which are not included, it runs Applesoft BASIC, DOS 3.3 and ProDOS.

Programs can write to disks and format them. Before an image file is changed, RustApple II asks. The launcher can also be set to save by itself or to protect all disks. Blank floppy disks can be created from the Media menu.

The debugger, the memory explorer and the assembly workspace show what happens inside the machine.

Some things are not there yet. Disks in the `.woz` format cannot be used, tracks in a format of their own can only be saved to `.nib` images, and joysticks and printers are not supported. The Windows program has been tested under Wine but not on Windows itself. There is no package for macOS.
