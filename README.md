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

## License

RustApple II is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer. Unless you say otherwise, anything you contribute is offered under both.

The desktop program uses Slint under the [Slint Royalty-free License 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), which asks for the attribution below. Anyone who distributes their own build must follow that license too, or use Slint under one of its other licenses.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

LinApple served as a reference for how the hardware behaves. It is licensed under GPL version 2, so its code must not be copied into this project.
