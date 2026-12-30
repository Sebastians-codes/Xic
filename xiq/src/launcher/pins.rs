//! The apps pinned to the launcher, which stand on a shelf above the others:
//! their desktop ids in the order they were pinned (`launcher-pins.json`). One
//! that is not installed now stays among them, for when it is again.

use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Pins {
    ids: Vec<String>,
    path: Option<PathBuf>,
}

impl Pins {
    pub fn load() -> Self {
        let path = crate::services::state::file("launcher-pins.json");
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        Self { ids: text.map(|t| Self::read(&t)).unwrap_or_default(), path }
    }

    fn read(text: &str) -> Vec<String> {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn has(&self, id: &str) -> bool {
        self.ids.iter().any(|p| p == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.ids.iter().map(String::as_str)
    }

    /// Pins an app, after the others, or unpins it.
    pub fn toggle(&mut self, id: &str) {
        match self.ids.iter().position(|p| p == id) {
            Some(i) => drop(self.ids.remove(i)),
            None => self.ids.push(id.to_string()),
        }
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let new = path.with_extension("json.tmp");
        if std::fs::write(&new, serde_json::json!(self.ids).to_string()).is_ok() {
            let _ = std::fs::rename(new, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_apps_are_kept_in_their_order_and_a_file_that_is_none_is_no_pins() {
        let path = std::env::temp_dir().join(format!("xiq-pins-{}.json", std::process::id()));
        let mut pins = Pins { ids: Vec::new(), path: Some(path.clone()) };
        ["b", "a", "c", "a"].iter().for_each(|id| pins.toggle(id));
        let kept = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(path);
        assert_eq!((Pins::read(&kept), pins.has("a"), pins.has("c")), (vec!["b".to_string(), "c".into()], false, true));
        assert!(Pins::read("{\"x\": 1}").is_empty() && Pins::read("").is_empty());
    }
}
