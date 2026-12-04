//! The monitors clients are told about: one `wl_output` global each, which
//! come and go.

/// A monitor as `wl_output` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    /// The connector, which names it.
    pub name: String,
    pub make: String,
    pub model: String,
    pub position: (i32, i32),
    pub size: (i32, i32),
    /// Millihertz.
    pub refresh: i32,
}

#[derive(Debug)]
pub struct Output {
    /// Its name in the registry, never reused.
    pub global: u32,
    pub info: OutputInfo,
}

#[derive(Debug, Default)]
pub struct Outputs {
    list: Vec<Output>,
    made: u32,
}

/// What `set` found.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Added(u32),
    Updated(u32),
}

impl Outputs {
    /// Adds or updates the monitor of that name. `after` is the last registry
    /// name the fixed globals use.
    pub fn set(&mut self, info: OutputInfo, after: u32) -> Change {
        if let Some(found) = self.list.iter_mut().find(|o| o.info.name == info.name) {
            if found.info == info {
                return Change::None;
            }
            found.info = info;
            return Change::Updated(found.global);
        }
        self.made += 1;
        let global = after + self.made;
        self.list.push(Output { global, info });
        Change::Added(global)
    }

    pub fn remove(&mut self, name: &str) -> Option<u32> {
        let at = self.list.iter().position(|o| o.info.name == name)?;
        Some(self.list.remove(at).global)
    }

    pub fn get(&self, global: u32) -> Option<&Output> {
        self.list.iter().find(|o| o.global == global)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Output> {
        self.list.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, width: i32) -> OutputInfo {
        OutputInfo {
            name: name.into(),
            make: "m".into(),
            model: "x".into(),
            position: (0, 0),
            size: (width, 100),
            refresh: 60_000,
        }
    }

    #[test]
    fn adds_updates_and_removes_with_names_never_reused() {
        let mut outputs = Outputs::default();
        assert_eq!(outputs.set(info("a", 1), 10), Change::Added(11));
        assert_eq!(outputs.set(info("a", 1), 10), Change::None);
        assert_eq!(outputs.set(info("a", 2), 10), Change::Updated(11));
        assert_eq!(outputs.remove("a"), Some(11));
        assert_eq!(outputs.remove("a"), None);
        assert_eq!(outputs.set(info("a", 2), 10), Change::Added(12));
    }
}
