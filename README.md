<p align="center"><img src="assets/logo.svg" alt="RustApple logo" width="160"></p>

# RustApple

RustApple brings classic Apple computers back in Rust. It emulates the Apple II family and three Macintosh computers with a 68k processor, and has a user interface made in Slint. It targets Linux, Windows and macOS, and is laid out so that iOS and Android can follow.

The Apple II part, RustApple II, emulates the Apple II, the II Plus, the IIe and the enhanced IIe, with 48 KB to 1 MB of memory, floppy and hard disk controllers, colour graphics, 80 column text and sound. It comes with a BASIC of its own, so it works without any files. With Apple's ROMs it runs their BASIC, DOS 3.3 and ProDOS, and programs can write to disks. A debugger, a memory explorer and a workspace for learning 6502 assembly are built in. The [requirements](docs/requirements.md) list what works and what is planned, and the [architecture](docs/architecture.md) explains how the parts fit together.

The Macintosh part needs a ROM from your own computer. The Macintosh Plus runs System 7 and older, the Macintosh IIci runs System 6 and 7 in 256 colours, and the Quadra 800 with its CD-ROM drive runs System 7.5 up to Mac OS 8.1. This part is younger than the other: some hardware is missing, and nobody has compared it with real machines. The [ROM guide](docs/roms.md) shows how to start one and how to install a system.

## Installing

Each [release](https://github.com/m4ce-w1ndu/rustapple/releases) has packages for 64-bit Intel and AMD processors. Download the one for your system and install it from the folder it is in:

```sh
sudo apt install ./rustapple_*_amd64.deb          # Debian 12, Ubuntu 22.04 or later
sudo dnf install ./rustapple-*.x86_64.rpm         # Fedora
sudo pacman -U rustapple-*-x86_64.pkg.tar.zst     # Arch Linux
```

RustApple then appears in the application menu. The packages replace those of version 0.1.0, which were called `rustapple-ii`. For Windows and other Linux systems there are archives. Unpack one and start `rustapple-desktop`. The Linux program needs glibc 2.35 or later. On macOS you have to build the program yourself, and nobody has tried that yet.

## Building

You need Rust 1.95 or later. On Linux, you also need the development files for ALSA, fontconfig and xkbcommon.

```sh
cargo run --release -p rustapple-desktop
cargo test --workspace
```

A debug build works too, but uses several times as much processor time.

`scripts/package.sh` builds all release packages on a Linux computer. It needs podman, cargo-xwin, cargo-about, LLVM and zip.

## Running

The program opens with a launcher. Press Start to try the built-in BASIC, or choose a disk or ROM file, the model, the memory and the cards first. If you give the machine a name and save it, it appears in the list on the left. F2 brings you back to the launcher at any time.

No Apple ROMs or disk images are included. To start from a disk you need the system ROM of the model you want, with 12K or 16K. Floppy disks also need the 256 byte ROM of the Disk II controller. Save them as `system.rom` and `disk2.rom` in the folder `~/.config/rustapple-ii/roms`, and the launcher finds them by itself. The [ROM guide](docs/roms.md) gives the folder for other systems and describes the built-in BASIC.

Files on the command line skip the launcher:

```sh
cargo run --release -p rustapple-desktop -- apple2plus.rom disk2.rom dos33.dsk
```

Floppy disk images can be `.dsk`, `.do`, `.po` or `.nib` files, and hard disk images `.hdv`, `.po` or `.2mg` files in ProDOS order. Click a drive in the command bar to insert a disk, and the symbol beside its name to eject it. After changing the disk in drive 1, press Restart to start from it.

When a program writes to a disk, a save button appears beside the disk's name. RustApple asks before it takes away a disk with unsaved changes, and it never changes an image file without your permission. In the launcher you can choose to have changes saved by themselves instead, or to protect all disks. The Media menu creates blank disks, which DOS formats with `INIT HELLO`. Copy-protected tracks can only be saved to a `.nib` image.

The View menu has the monitor type, the scaling and the dark appearance. The display normally fills the window at the 4:3 proportions of a monitor. Whole-number scaling makes every pixel exactly the same size instead.

## Looking inside

Three tools share a drawer at the right edge. The debugger (F6) shows the registers, the flags and the program, and stops at breakpoints, which you set by clicking a line. F5 pauses, F11 executes one instruction, and F10 does the same but treats a subroutine as one step. The memory explorer (F7) highlights bytes as they change. The assembly workspace (F8) offers explained examples to run, step through and change. Undo brings back the machine as it was before your program.

## Good to know

The Apple II and II Plus have no lowercase letters. Software written for the IIe may show punctuation in their place on those models.

On Wayland, the window's icon comes from an installed desktop file. To see it, copy `assets/rustapple.desktop` to `~/.local/share/applications` and `assets/logo.svg` to `~/.local/share/icons/hicolor/scalable/apps/rustapple.svg`.

## License

RustApple is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer. Unless you say otherwise, anything you contribute is offered under both.

The desktop program uses Slint under the [Slint Royalty-free License 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), which asks for the attribution below. Anyone who distributes their own build must follow that license too, or use Slint under one of its other licenses.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

Everything in this repository is original work. Other emulators may be consulted to learn how the hardware behaves, but no code, text or data may be copied from them.
