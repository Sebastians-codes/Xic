//! Where xiq remembers things: `$XDG_STATE_HOME/xiq`, else
//! `~/.local/state/xiq`.

use std::path::PathBuf;

/// The state directory of all programs. None in tests: whatever they press
/// and save, the settings of whoever runs them are neither read nor written.
pub fn home() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let set = |name| std::env::var_os(name).filter(|s| !s.is_empty()).map(PathBuf::from);
    set("XDG_STATE_HOME").or_else(|| Some(set("HOME")?.join(".local/state")))
}

/// xiq's file of that name.
pub fn file(name: &str) -> Option<PathBuf> {
    Some(home()?.join("xiq").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_the_settings_of_whoever_runs_the_tests() {
        assert_eq!((home(), file("dock.json")), (None, None));
    }

    /// Every path to them goes through here.
    #[test]
    fn nothing_else_looks_for_the_state_directory() {
        fn sources(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                match path.is_dir() {
                    true => sources(&path, found),
                    false => found.push(path),
                }
            }
        }
        let mut all = Vec::new();
        sources(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        let looks = |p: &PathBuf| std::fs::read_to_string(p).unwrap().contains("(\"XDG_STATE_HOME\")");
        let found: Vec<_> = all.into_iter().filter(looks).collect();
        assert!(found.len() == 1 && found[0].ends_with("services/state.rs"), "{found:?}");
    }
}
