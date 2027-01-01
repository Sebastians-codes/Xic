//! The monitors clients are told about: one `wl_output` global each, which
//! come and go.

use super::registry::OUTPUT_NAMES;

/// A monitor as `wl_output` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    /// The connector, which names it.
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub position: (i32, i32),
    /// In logical pixels.
    pub size: (i32, i32),
    /// Its mode: its own pixels.
    pub window: (i32, i32),
    /// Of those to logical ones, in 120ths.
    pub scale: u32,
    /// Millihertz.
    pub refresh: i32,
    /// Its backend's number for it.
    pub number: u32,
}

impl OutputInfo {
    /// Which one it is, on any connector: its make, model and serial.
    pub fn identity(&self) -> String {
        layout::MonitorId::new(&self.make, &self.model, &self.serial).to_string()
    }

    /// Where it lies among all, in logical pixels.
    pub fn bounds(&self) -> layout::Rect {
        let ((x, y), (w, h)) = (self.position, self.size);
        layout::Rect::new(x, y, w, h)
    }
}

#[derive(Debug)]
pub struct Output {
    /// Its name in the registry, never reused.
    pub global: u32,
    pub info: OutputInfo,
    /// Its display is to be off, until the user does something.
    pub dark: bool,
}

#[derive(Debug, Default)]
pub struct Outputs {
    list: Vec<Output>,
    made: u32,
    /// Counts the changes, for those who arrange monitors.
    serial: u32,
    /// A display was switched off or on, or one is gone, and nobody told yet.
    pub switched: bool,
}

/// What `set` found.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Added(u32),
    Updated(u32),
}

impl Outputs {
    /// Adds or updates the monitor of that name.
    pub fn set(&mut self, info: OutputInfo) -> Change {
        if let Some(found) = self.list.iter_mut().find(|o| o.info.name == info.name) {
            if found.info == info {
                return Change::None;
            }
            found.info = info;
            self.serial = self.serial.wrapping_add(1);
            return Change::Updated(found.global);
        }
        let global = OUTPUT_NAMES + self.made;
        self.made += 1;
        self.serial = self.serial.wrapping_add(1);
        self.list.push(Output {
            global,
            info,
            dark: false,
        });
        Change::Added(global)
    }

    pub fn remove(&mut self, name: &str) -> Option<u32> {
        let at = self.list.iter().position(|o| o.info.name == name)?;
        self.serial = self.serial.wrapping_add(1);
        self.switched = true;
        Some(self.list.remove(at).global)
    }

    /// Whether that registry name was ever a monitor's, there still or gone:
    /// a client may bind one it was told of before it hears it has gone.
    pub fn announced(&self, global: u32) -> bool {
        global
            .checked_sub(OUTPUT_NAMES)
            .is_some_and(|nth| nth < self.made)
    }

    pub fn get(&self, global: u32) -> Option<&Output> {
        self.list.iter().find(|o| o.global == global)
    }

    pub fn named(&self, name: &str) -> Option<&Output> {
        self.list.iter().find(|o| o.info.name == name)
    }

    /// Has the display of the output of that registry name dark, or lit.
    pub fn switch(&mut self, global: u32, dark: bool) {
        if let Some(found) = self.list.iter_mut().find(|o| o.global == global) {
            self.switched |= std::mem::replace(&mut found.dark, dark) != dark;
        }
    }

    /// Lights every display.
    pub fn light(&mut self) {
        for output in &mut self.list {
            self.switched |= std::mem::take(&mut output.dark);
        }
    }

    pub fn serial(&self) -> u32 {
        self.serial
    }

    /// What surfaces are to draw at, in 120ths: the monitor's.
    pub fn scale(&self) -> u32 {
        self.list.first().map_or(120, |o| o.info.scale)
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
            serial: "1".into(),
            position: (0, 0),
            size: (width, 100),
            window: (width, 100),
            scale: 120,
            refresh: 60_000,
            number: 0,
        }
    }

    #[test]
    fn adds_updates_and_removes_with_names_never_reused() {
        let mut outputs = Outputs::default();
        let first = OUTPUT_NAMES;
        assert_eq!(outputs.set(info("a", 1)), Change::Added(first));
        assert_eq!(outputs.set(info("a", 1)), Change::None);
        assert_eq!(outputs.set(info("a", 2)), Change::Updated(first));
        let before = outputs.serial();
        assert_eq!(outputs.remove("a"), Some(first));
        assert_ne!(outputs.serial(), before, "a removal is a change");
        assert_eq!(outputs.remove("a"), None);
        assert_eq!(outputs.set(info("a", 2)), Change::Added(first + 1));
    }

    #[test]
    fn a_name_given_counts_as_announced_after_its_monitor_has_gone() {
        let mut outputs = Outputs::default();
        outputs.set(info("a", 1));
        outputs.remove("a");
        assert!(outputs.announced(OUTPUT_NAMES));
    }

    #[test]
    fn a_name_never_given_was_not_announced() {
        let mut outputs = Outputs::default();
        outputs.set(info("a", 1));
        assert!(!outputs.announced(OUTPUT_NAMES + 1));
        assert!(!outputs.announced(OUTPUT_NAMES - 1));
    }
}
