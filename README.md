<p align="center"><img src="assets/logo.svg" alt="RustApple II logo" width="160"></p>

# RustApple II

RustApple II is an Apple II emulator written in Rust, with a user interface made in Slint. It targets Linux, Windows and macOS, and is laid out so that iOS and Android can follow.

It emulates the Apple II, the II Plus, the IIe and the enhanced IIe, with a Disk II controller and two drives, colour graphics, 80 column text and sound. It runs the BASIC in the ROM of each model and starts DOS 3.3. Disks can only be read for now. The [requirements](docs/requirements.md) list what works and what is planned, and the [architecture](docs/architecture.md) explains how the parts fit together.

## Building

You need Rust 1.95 or later. On Linux, you also need the development files for ALSA, fontconfig and xkbcommon.

```sh
cargo run --release -p rustapple-desktop
cargo test --workspace
```

A debug build works too, but uses several times as much processor time.

## Running

No Apple ROMs or disk images are included. You need the system ROM of the model you want, with 12K or 16K, and the 256 byte ROM of the Disk II controller if you use disks. To have them loaded at every start, save them as `system.rom` and `disk2.rom` in the folder `~/.config/rustapple-ii/roms`. The [ROM guide](docs/roms.md) gives the folder for other systems and explains how each model reaches BASIC.

You can also load ROMs with the ROM button, or name them on the command line together with up to two disks:

```sh
cargo run --release -p rustapple-desktop -- apple2plus.rom disk2.rom dos33.dsk
```

Click a drive in the toolbar to insert a disk, and the symbol beside its name to eject it. Disk images can be `.dsk`, `.do`, `.po` or `.nib` files. After changing the disk in drive 1, press Restart to start from it.

The buttons on the right switch the sound, the type of monitor and the scaling. The display normally fills the window at the 4:3 proportions of a monitor. Integer scaling makes every pixel exactly the same size instead.

The Apple II and II Plus have no lowercase letters. Software written for the IIe may show punctuation in their place on those models.

On Wayland, the window's icon comes from an installed desktop file. To see it, copy `assets/rustapple-ii.desktop` to `~/.local/share/applications` and `assets/logo.svg` to `~/.local/share/icons/hicolor/scalable/apps/rustapple-ii.svg`.

## License

RustApple II is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer. Unless you say otherwise, anything you contribute is offered under both.

The desktop program uses Slint under the [Slint Royalty-free License 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), which asks for the attribution below. Anyone who distributes their own build must follow that license too, or use Slint under one of its other licenses.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

Everything in this repository is original work. Other emulators may be consulted to learn how the hardware behaves, but no code, text or data may be copied from them.
