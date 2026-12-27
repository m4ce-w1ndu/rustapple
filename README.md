# RustApple II

RustApple II is an Apple II emulator written in Rust, with a user interface made in Slint. It targets Linux, Windows and macOS, and is laid out so that iOS and Android can follow.

It emulates an Apple II Plus with 64K of memory, a Disk II controller with two drives, colour graphics and sound. It starts DOS 3.3 and runs Applesoft BASIC. Disks can only be read for now, and the Apple IIe is not supported yet. The [requirements](docs/requirements.md) list what works and what is planned, and the [architecture](docs/architecture.md) explains how the parts fit together.

## Building

You need Rust 1.95 or later. On Linux, you also need the development files for ALSA, fontconfig and xkbcommon.

```sh
cargo run --release -p rustapple-desktop
cargo test --workspace
```

A debug build works too, but uses several times as much processor time.

## Running

No Apple ROMs or disk images are included. You need the 12K system ROM of an Apple II Plus and, to use disks, the 256 byte ROM of the Disk II controller. Load them with the Load ROM button, or name them on the command line together with up to two disks:

```sh
cargo run --release -p rustapple-desktop -- apple2plus.rom disk2.rom dos33.dsk
```

Disk images can be `.dsk`, `.do`, `.po` or `.nib` files. After changing the disk in drive 1, press Restart to start from it.

The Apple II Plus has no lowercase letters. Software written for later models may show punctuation in their place.

## License

RustApple II is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer. Unless you say otherwise, anything you contribute is offered under both.

The desktop program uses Slint under the [Slint Royalty-free License 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), which asks for the attribution below. Anyone who distributes their own build must follow that license too, or use Slint under one of its other licenses.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

LinApple served as a reference for how the hardware behaves. It is licensed under GPL version 2, so its code must not be copied into this project.
