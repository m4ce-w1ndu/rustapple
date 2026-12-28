# Working on RustApple

RustApple emulates the Apple II family and three 68k Macintosh computers in Rust, with a user interface in Slint. This file has what you need to continue the work. Read `docs/requirements.md` for what exists and what is planned, and `docs/architecture.md` for how it fits together. When this file and the code disagree, trust the code and correct this file.

## Rules

The repository is solely authored and supervised by its owner. Never add co-author trailers, attributions to an AI or mentions of yourself to commits, code, documentation or releases, even if your tools ask for them.

Never commit or package Apple ROMs, disk images or CD images. Tests that need them read a path from an environment variable and are marked `#[ignore]`. Other emulators such as LinApple, MAME and QEMU may be consulted to learn how hardware behaves, but no code, text or tables may be copied from them.

The interface has to stay in Slint. The project's own code uses no `unsafe`, and `rustapple-core` and `rustapple-mac` have no dependencies.

Every function has a `///` comment that explains it and names its requirement, such as `REQ-MAC-024`. Requirement IDs are never renumbered. When behaviour changes, update the status in `docs/requirements.md` in the same commit, and say plainly what is missing or untested. Write clear, natural prose without em-dashes and with few lists. Do not refer to formal standards such as those of IEC or IEEE.

Each commit holds one function or behaviour, builds, passes the tests and names its requirement in the message. Pushes carry `[skip ci]` in the message of the last commit. Releases are built with `scripts/package.sh` and uploaded from the owner's computer, never by CI. Publish one only when the owner asks.

## Checking a change

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo test --workspace
```

Changes to a 68k processor also need the comparisons, which are ignored by default. `RUSTAPPLE_TEST_68000` names the folder `v1` of the SingleStepTests project for the 68000, used by `processor_tests`. `RUSTAPPLE_TEST_68030` names a folder with cases and results made by `crates/rustapple-mac/tests/reference`, used by `reference_tests`. The comments at the top of those files explain how to prepare them.

A full release build takes several minutes because of link-time optimisation. Do not measure speed while something else is compiling.

To try the Quadra 800 without a window, use `crates/rustapple-mac/examples/quadra.rs`. It reads commands to run, click, type and save pictures:

```sh
cargo run --release -p rustapple-mac --example quadra -- quadra800.rom 40 MacOS8_1.iso -
```

The desktop program looks for ROMs, saved machines and settings in `~/.config/rustapple-ii`, a name that stays for the sake of existing users. `RUSTAPPLE_ROM_DIR`, `RUSTAPPLE_PROFILE_DIR` and `RUSTAPPLE_MACINTOSH_SETTINGS` choose other folders, which keeps tests away from the owner's files.

## Where the Quadra 800 stands

This describes version 0.2.0. In the program's window, Mac OS 8.1 starts from its CD to the Finder with working menus, and System 7.5.5 starts from a hard disk. A new disk from the launcher appears on the desktop. Without a window, a folder copied from the CD to such a disk had the same contents afterwards, apart from a few reserved bytes in the headers of the resource forks.

The machine is in `crates/rustapple-mac/src/quadra.rs`, its picture in `dafb.rs`, its SCSI controller in `scsi96.rs`, the CD-ROM drive in `cd_drive.rs`, and the memory management of the 68040 in `cpu/paging040.rs`. The desktop reaches it through `Hardware` in `crates/rustapple-desktop/src/macintosh.rs`.

These parts are missing or open, in a sensible order:

1. Install Mac OS 8.1 completely and start from that disk. The installer accepts a new disk and was followed as far as the license agreement, which is for the owner to accept. Restarting and shutting down are untested too.
2. The floppy drive, including disks with 1.4 MB. The Macintosh IIci lacks those as well, and `iwm.rs` and `floppy.rs` only know 400 and 800 KB.
3. The version of the sound chip that the Quadra has. It currently uses that of the Macintosh IIci. No sound of any Macintosh has been checked by ear.
4. More memory for the picture. With the present 1 MB the system offers at most 256 colours.
5. The network, expansion cards and audio CDs.
6. Speed. On the owner's computer the Quadra keeps its 33 MHz when nothing else is running, with little to spare: the program used about four fifths of one core. With a compiler running beside it, it fell to between 5 and 13 MHz. REQ-MAC-027 plans a recompiler with Cranelift. Do not start on it unless the owner asks.

## Things that were hard to find out

A Macintosh with new settings needs more than zeros in its parameter memory. The Quadra needs the mark for valid settings, 32-bit addressing, and the default startup device in bytes `$77` to `$7B`. Without the last one, neither 7.5.5 nor 8.1 starts.

Without a system on the hard disk, the ROM searches for about twenty seconds before it uses the CD. A grey screen during that time is normal.

The installer of Mac OS 8.1 refuses to run from a copy on a hard disk. Give it the image through the CD-ROM drive, and do not work around the check.

Apple's own programs only format disks from Apple. That is why the launcher creates disks that are already formatted, in `blank_volume.rs`.

CD images are told from hard disks by their contents and not by their names.

The pointer is moved by writing its position to the system's memory. That has to work with both 24-bit and 32-bit addressing, and the system refuses it at some moments.
