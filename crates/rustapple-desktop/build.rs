//! Compiles the Slint user interface before the crate itself.

/// Translates the main window and its components to Rust (REQ-UI-001).
///
/// The style is fixed so that the program looks the same on every desktop
/// system. It follows the light or dark setting and the accent colour of the user.
fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main_window.slint", config)
        .expect("the Slint user interface should compile");
}
