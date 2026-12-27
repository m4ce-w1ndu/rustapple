//! Compiles the Slint user interface and the Windows resources before the crate
//! itself.

use std::env;

/// Translates the main window and its components to Rust (REQ-UI-001).
///
/// The style is fixed so that the program looks the same on every desktop
/// system. It follows the light or dark setting and the accent colour of the user.
fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main_window.slint", config)
        .expect("the Slint user interface should compile");
    embed_windows_resources();
}

/// Gives the Windows program its icon and version (REQ-PLAT-005).
///
/// On other systems this does nothing. A missing resource compiler is only
/// worth a warning, since the program works without the icon.
fn embed_windows_resources() {
    let part = |name| env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap_or_default();
    let numbers = [part("MAJOR"), part("MINOR"), part("PATCH"), "0".into()].join(",");
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let macros = [
        format!("VERSION_NUMBERS={numbers}"),
        format!("VERSION_TEXT=\"{version}\""),
    ];
    println!("cargo::rerun-if-changed=../../assets/logo.ico");
    if let Err(problem) =
        embed_resource::compile("../../assets/windows.rc", macros).manifest_optional()
    {
        println!("cargo::warning=The program has no icon: {problem}");
    }
}
