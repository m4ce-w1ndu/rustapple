RustApple
=========

An emulator for the Apple II, with a debugger, a memory explorer and a workspace
for learning 6502 assembly, and for the Macintosh Plus, the Macintosh IIci and
the Quadra 800.

Start rustapple-desktop and press Start to try the built-in BASIC. Nothing has
to be installed first.

Apple's ROMs and disk images are not included. To start software from a disk,
get the system ROM of the model you want and the ROM of the Disk II controller,
and choose them in the launcher. If you save them as system.rom and disk2.rom
in this folder, the launcher finds them by itself:

    Linux      ~/.config/rustapple-ii/roms
    Windows    %APPDATA%\rustapple-ii\roms

For a Macintosh you need the ROM of the model you want. In the same folder, its
name is macplus.rom, maciici.rom or quadra800.rom.

When a program writes to a disk, RustApple asks before it changes the image
file. The launcher has a setting for this.

Linux
-----

The program needs glibc 2.35 or later, which came with Ubuntu 22.04. The folder
"share" holds an entry for the application menu and an icon. To use them, copy
the folder's contents to ~/.local/share and put rustapple-desktop in a folder
that is listed in your PATH, such as ~/.local/bin.

Windows
-------

The program needs 64-bit Windows 10 or later. It is not signed, so Windows may
ask whether you want to run it.

Licenses
--------

RustApple is available under the MIT license or the Apache License 2.0,
whichever you prefer. The user interface is made with Slint (https://slint.dev),
whose license is in LICENSE-SLINT.md. THIRD-PARTY-LICENSES.html lists everything
else the program contains.
