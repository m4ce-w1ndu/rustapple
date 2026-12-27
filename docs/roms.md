# System ROMs and BASIC

An Apple II keeps its startup code and its BASIC in ROM. Apple holds the copyright to these ROMs, so RustApple II does not include them. This document describes the files it needs, where to put them and how to reach a BASIC prompt.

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

## Loading them at startup

At startup, the program looks for two files with fixed names in the ROM folder:

```text
rustapple-ii/roms/
    system.rom    12K or 16K system ROM
    disk2.rom     256 byte Disk II boot ROM, optional
```

The folder is inside `~/.config` on Linux, `~/Library/Application Support` on macOS and `%APPDATA%` on Windows. The program does not create it. To use another folder, set the environment variable `RUSTAPPLE_ROM_DIR` to its path, which then takes the place of the whole path above.

You can also load a ROM with the ROM button or name it on the command line. A file on the command line wins over one in the folder.

## Reaching BASIC

Without a disk ROM, the Apple II Plus and both versions of the IIe go straight to Applesoft and show its `]` prompt. With a disk ROM they first try to start from drive 1. If there is no disk, the drive keeps turning, as it does on the real machine. Press Reset to stop it and get the prompt.

The original Apple II starts in its monitor, which has a `*` prompt and does not clear the screen. Press Control and B together, then Return, to start Integer BASIC with its `>` prompt.

```mermaid
flowchart TD
    start[Program starts] --> found{System ROM in the folder or on the command line?}
    found -- No --> screen[Show the start screen]
    screen --> choose[User chooses a ROM file]
    choose --> size{12K or 16K?}
    found -- Yes --> size
    size -- No --> error[Show the reason and keep the current ROM]
    size -- Yes --> model[Read the model from the ROM and build the machine]
    model --> vector[Processor starts at the address in $FFFC]
    vector --> original{Original Apple II?}
    original -- Yes --> monitor[Monitor prompt]
    monitor -- Control+B and Return --> integer[Integer BASIC prompt]
    original -- No --> disk{Disk ROM installed?}
    disk -- No --> applesoft[Applesoft prompt]
    disk -- Yes --> inserted{Disk in drive 1?}
    inserted -- Yes --> boot[Start from the disk]
    inserted -- No --> waiting[Drive keeps turning]
    waiting -- Reset --> applesoft
```

To see that it works, type `PRINT 6*7` and press Return. On a IIe, `PR#3` switches to 80 columns.

## Testing with your ROMs

One test starts every ROM you name and lets it do a sum. It is skipped by default because the ROMs cannot be part of the repository. Separate the files with colons, or with semicolons on Windows.

```sh
RUSTAPPLE_TEST_ROMS=apple2plus.rom:apple2e.rom cargo test -p rustapple-core --test rom_basic -- --ignored
```
