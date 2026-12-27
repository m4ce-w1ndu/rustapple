//! Finds a font for programs and memory.

/// Returns the name of an installed font in which all characters are equally
/// wide (REQ-UI-016).
#[cfg(any(windows, target_os = "macos"))]
pub fn code_font() -> String {
    if cfg!(windows) { "Consolas" } else { "Menlo" }.to_owned()
}

/// Returns the name of an installed font in which all characters are equally
/// wide (REQ-UI-016).
///
/// Every Linux system has different fonts, so Fontconfig is asked for the
/// user's choice for "monospace". Its command is far quicker than reading all
/// font files. Without an answer a very common font is tried, and if that is
/// missing too, Slint uses the font of the rest of the window.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn code_font() -> String {
    std::process::Command::new("fc-match")
        .args(["--format", "%{family[0]}", "monospace"])
        .output()
        .ok()
        .filter(|answer| answer.status.success())
        .and_then(|answer| String::from_utf8(answer.stdout).ok())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "DejaVu Sans Mono".to_owned())
}
