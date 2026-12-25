//! What was changed on xiq's xic page, by name, in
//! `$XDG_STATE_HOME/xiq/xic.json`: xic keeps nothing itself, so xiq sends it
//! again to every xic it connects to, and after an unlock what a locked one
//! dropped.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Whether `name` is kept here. The night light's are not: it saves its own
/// (`nightlight.json`) and takes over what the page sets, and two owners would
/// undo each other. Nor is the border, which is the theme's; what an earlier
/// xiq kept of it stays in the file, unused.
pub(super) fn ours(name: &str) -> bool {
    !name.starts_with("night-") && !super::theme::BORDER.contains(&name) && name != super::theme::FADE
}

/// The saved settings, and where. With no path nothing is read or written.
#[derive(Default)]
pub struct Saved {
    path: Option<PathBuf>,
    /// As the file has it: what is not a string is kept and not sent.
    values: Map<String, Value>,
}

/// The user's file.
pub fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(base.join("xiq/xic.json"))
}

/// What the file holds. None there is nothing changed yet, not a fault.
pub(super) fn read(path: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e.to_string()),
    }
}

impl Saved {
    /// What `path` holds: nothing if it is not there, and nothing, said once,
    /// if it is not what was written.
    pub fn load(path: Option<PathBuf>) -> Self {
        let values = path.as_ref().map_or_else(Map::new, |path| {
            read(path).unwrap_or_else(|why| {
                eprintln!("xiq: no saved xic settings, its defaults hold ({}: {why})", path.display());
                Map::new()
            })
        });
        Saved { path, values }
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, &str)> {
        let ours = self.values.iter().filter(|(name, _)| ours(name));
        ours.filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
    }

    /// What `name` is to be sent as, if it was saved as something sendable.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).filter(|_| ours(name))?.as_str()
    }

    pub fn has(&self, name: &str) -> bool {
        ours(name) && self.values.contains_key(name)
    }

    pub fn insert(&mut self, name: &str, value: &str) {
        let value = Value::from(value);
        if ours(name) && self.values.get(name) != Some(&value) {
            self.values.insert(name.to_string(), value);
            self.write();
        }
    }

    pub fn remove(&mut self, name: &str) {
        if self.values.remove(name).is_some() {
            self.write();
        }
    }

    /// Whole or not at all: beside it first, then into its place.
    fn write(&self) {
        let Some(path) = &self.path else { return };
        let beside = path.with_extension("json.new");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&beside, Value::Object(self.values.clone()).to_string()))
            .and_then(|()| std::fs::rename(&beside, path));
        if let Err(why) = written {
            eprintln!("xiq: the xic settings are not saved ({}: {why})", path.display());
        }
    }
}
