# System ROMs and BASIC

An Apple II keeps its startup code and its BASIC in ROM. RustApple II has a ROM of its own, so it works without any files. Software for the Apple II, including nearly everything on disks, expects Apple's ROM. Apple holds the copyright to that, so it is not included. This document describes the built-in ROM, the files you can add, where to put them and how to reach a BASIC prompt.

## The built-in ROM

Choose RustApple BASIC in the launcher. The machine shows the logo for about two seconds, or until you press a key, and then the prompt `II>`. This is an integer BASIC written for this project. `HELP` lists its words. A line that starts with a number is stored, and `RUN` starts the program.

The ROM can be a II Plus, a IIe or an enhanced IIe. It answers at the addresses that short machine programs use most, such as `$FDED` to print a character, but it is not a copy of Apple's ROM and does not start DOS or ProDOS.

## The files

The system ROM decides which model is emulated. The program tells the model from the size and contents, so the name of the file does not matter when you open it yourself.

| Model | File size | BASIC in ROM | Processor |
| --- | --- | --- | --- |
| Apple II | 12,288 bytes | Integer BASIC | 6502 |
| Apple II Plus | 12,288 bytes | Applesoft | 6502 |
| Apple IIe | 16,384 bytes | Applesoft | 6502 |
| Apple IIe Enhanced | 16,384 bytes | Applesoft | 65C02 |

A 12K file holds the addresses `$D000` to `$FFFF` in order. A 16K file holds `$C000` to `$FFFF`. Its first 256 bytes would lie under the soft switches and are never read. The rest of its first 4K is the firmware for 80 columns and the self test. If your dump consists of several chips, join them in the order of their addresses first.

Disks need one more file, the 256 byte boot ROM of the Disk II controller for 16 sector disks. It is recognised by its size. BASIC works without it.

## The ROM folder

You can choose both files in the launcher and save them with a profile. If you do not choose any, the launcher looks for two files with fixed names in the ROM folder:

```text
rustapple-ii/roms/
    system.rom    12K or 16K system ROM
    disk2.rom     256 byte Disk II boot ROM, optional
    macplus.rom   128K ROM of a Macintosh Plus
    maciici.rom   512K ROM of a Macintosh IIci
    quadra800.rom 1M ROM of a Quadra 800
```

The folder is inside `~/.config` on Linux, `~/Library/Application Support` on macOS and `%APPDATA%` on Windows. The program does not create it. To use another folder, set the environment variable `RUSTAPPLE_ROM_DIR` to its path, which then takes the place of the whole path above.

You can also name ROMs on the command line, which skips the launcher, or load another one from the Media menu while the machine runs.

## Starting a Macintosh

Choose the computer in the launcher and then the files for its drives. The Macintosh Plus and the Macintosh IIci start from floppy disks with 400 or 800 KB and from hard disks. The Quadra 800 starts from a hard disk or a CD. Its floppy drive does not work yet.

To install Mac OS 8.1, choose the Quadra 800 and the image of the CD, press New beside Hard disk 1 to create an empty disk, and start. Without a system on the hard disk, the ROM looks for one there for about twenty seconds before it uses the CD. The new disk appears on the desktop, and the installer accepts it. A complete installation has not been tested yet.

## Reaching BASIC

Choose your own ROM in the launcher to go straight to its prompt. The Apple II Plus and both versions of the IIe show the `]` of Applesoft, even if there are cards in the slots. If you start from a disk instead and the drive is empty, it keeps turning, as it does on the real machine. Press Reset to stop it and get the prompt.

The original Apple II starts in its monitor, which has a `*` prompt and does not clear the screen. Press Control and B together, then Return, to start Integer BASIC with its `>` prompt.

```mermaid
flowchart TD
    launcher[Launcher] --> choice{Start from}
    choice -- RustApple BASIC --> builtin[Build the machine with the built-in ROM]
    builtin --> logo[Logo]
    logo --> own[RustApple BASIC prompt]
    choice -- Your own ROM --> rom{12K or 16K file?}
    choice -- Floppy or hard disk --> rom
    rom -- No --> error[Say what is wrong and stay in the launcher]
    rom -- Yes --> model[Read the model from the ROM and build the machine]
    model --> disk{Start from a disk?}
    disk -- Yes --> boot[The ROM starts the chosen card]
    disk -- No --> original{Original Apple II?}
    original -- No --> applesoft[Applesoft prompt]
    original -- Yes --> monitor[Monitor prompt]
    monitor -- Control+B and Return --> integer[Integer BASIC prompt]
    boot -- Reset --> applesoft
```

To see that it works, type `PRINT 6*7` and press Return. On a IIe, `PR#3` switches to 80 columns.

## Testing with your ROMs

One test starts every ROM you name and lets it do a sum. It is skipped by default because the ROMs cannot be part of the repository. Separate the files with colons, or with semicolons on Windows.

```sh
RUSTAPPLE_TEST_ROMS=apple2plus.rom:apple2e.rom cargo test -p rustapple-core --test rom_basic -- --ignored
```
