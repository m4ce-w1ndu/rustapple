# RustApple II

RustApple II is an Apple II emulator written in Rust, with a user interface made in Slint. It targets Linux, Windows and macOS, and is laid out so that iOS and Android can follow.

The project is at an early stage. The window, controls and frame loop work, but the processor supports only a few instructions and the display shows a test pattern. It cannot run Apple II software yet. The [requirements](docs/requirements.md) list what works and what is planned, and the [architecture](docs/architecture.md) explains how the parts fit together.

## Building

You need Rust 1.95 or later. On Linux, Slint also needs the development files for fontconfig and xkbcommon.

```sh
cargo run -p rustapple-desktop
cargo test --workspace
```

No Apple ROMs or disk images are included.
