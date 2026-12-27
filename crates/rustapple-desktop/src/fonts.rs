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
/// Every Linux system has different fonts, so the user's own choice for
/// "monospace" is looked up. Without any such font the name is empty, and Slint
/// uses the font of the rest of the window.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn code_font() -> String {
    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    let query = fontdb::Query {
        families: &[fontdb::Family::Monospace],
        ..fontdb::Query::default()
    };
    let chosen = fonts.query(&query).and_then(|id| fonts.face(id));
    chosen
        .or_else(|| fonts.faces().find(|face| face.monospaced))
        .and_then(|face| face.families.first())
        .map_or_else(String::new, |(name, _)| name.clone())
}
