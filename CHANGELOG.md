# Changelog

## 0.1.0 (27 December 2026)

This is the first release.

RustApple II emulates the Apple II, the II Plus, the IIe and the enhanced IIe with 48 KB to 1 MB of memory, text and graphics in 40 and 80 columns, sound, two floppy drives and two hard disks. A BASIC of its own is built in. With Apple's ROMs, which are not included, it runs Applesoft BASIC, DOS 3.3 and ProDOS.

Programs can write to disks and format them. Before an image file is changed, RustApple II asks. The launcher can also be set to save by itself or to protect all disks. Blank floppy disks can be created from the Media menu.

The debugger, the memory explorer and the assembly workspace show what happens inside the machine.

Some things are not there yet. Disks in the `.woz` format cannot be used, tracks in a format of their own can only be saved to `.nib` images, and joysticks and printers are not supported. The Windows program has been tested under Wine but not on Windows itself. There is no package for macOS.
