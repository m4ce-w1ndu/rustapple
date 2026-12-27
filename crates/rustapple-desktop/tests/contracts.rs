//! Checks the boundary between shared state and platform shells.

use std::fs;
use std::path::Path;

/// Checks that the state contracts contain nothing visible and import nothing,
/// so that a shell for another platform can use them as they are
/// (REQ-UI-019).
#[test]
fn contracts_do_not_depend_on_a_shell() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/state");
    let mut checked = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        for line in text.lines().map(str::trim) {
            for word in ["import ", "component ", "export component "] {
                assert!(!line.starts_with(word), "{}: {line}", path.display());
            }
        }
        checked += 1;
    }
    assert_eq!(checked, 3);
}
