//! What xlip remembers (`$XDG_STATE_HOME/xiq/xlip.json`): the rules for
//! deleting, and the clips with a star.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::keep::Rules;

/// What the rules can be set to at most.
pub const MOST_DAYS: u32 = 365;
pub const MOST_GIGABYTES: u32 = 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub rules: Rules,
    /// File names.
    pub stars: BTreeSet<String>,
}

fn file() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|s| !s.is_empty()).map(PathBuf::from);
    let base = set("XDG_STATE_HOME").or_else(|| Some(set("HOME")?.join(".local/state")))?;
    Some(base.join("xiq/xlip.json"))
}

impl Store {
    /// `None` if what is there cannot be read: nothing may then be deleted,
    /// as a star may be among it.
    fn parse(text: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let number = |name: &str, most: u32| v[name].as_u64().map(|n| n as u32).filter(|n| (1..=most).contains(n));
        let stars = v["stars"].as_array()?.iter().map(|s| s.as_str().map(String::from)).collect::<Option<_>>()?;
        Some(Store { rules: Rules { days: number("days", MOST_DAYS), gigabytes: number("gigabytes", MOST_GIGABYTES) }, stars })
    }

    pub fn load() -> Self {
        let text = file().and_then(|p| std::fs::read_to_string(p).ok());
        text.and_then(|t| Self::parse(&t)).unwrap_or_default()
    }

    fn text(&self) -> String {
        serde_json::json!({ "days": self.rules.days, "gigabytes": self.rules.gigabytes, "stars": self.stars }).to_string()
    }

    pub fn save(&self) {
        let Some(path) = file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let new = path.with_extension("json.tmp");
        if std::fs::write(&new, self.text()).is_ok() {
            let _ = std::fs::rename(new, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_comes_back() {
        let mut store = Store { rules: Rules { days: Some(14), gigabytes: None }, stars: BTreeSet::new() };
        store.stars.insert("a.mp4".into());
        assert_eq!(Store::parse(&store.text()), Some(store));
    }

    #[test]
    fn rejects_a_damaged_file_whole_and_rules_of_nothing() {
        // Rules without the stars could delete a starred clip.
        for text in ["", "{\"days\":3}", "{\"days\":3,\"stars\":[1]}", "{\"days\":3,\"sta"] {
            assert_eq!(Store::parse(text), None, "{text}");
        }
        let none = Store::parse("{\"days\":0,\"gigabytes\":-1,\"stars\":[]}").unwrap();
        assert_eq!(none.rules, Rules::default());
    }
}
