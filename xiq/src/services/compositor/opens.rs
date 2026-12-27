//! What windows open as, tiles or floats: on every workspace, and on those
//! that have something of their own. Only xic tells, and lets it be chosen.

use super::Setting;

/// What xic calls the one for every workspace, and what it can be.
const EVERY: &str = "new-windows";
const TILE: &str = "tile";
const FLOAT: &str = "float";
/// Those of single workspaces, `NAME@tile` or `NAME@float` each, or none.
const SINGLE: &str = "workspace-windows";
const NONE: &str = "auto";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opens {
    /// They float where a workspace has nothing of its own.
    pub float: bool,
    /// The workspaces that have, by name. `None`: they cannot, as with an xic
    /// that is older than that.
    pub own: Option<Vec<(String, bool)>>,
}

impl Opens {
    pub fn told(settings: &[Setting]) -> Option<Self> {
        let value = |name: &str| settings.iter().find(|s| s.name == name).map(|s| s.value.as_str());
        let one = |one: &str| {
            let (name, what) = one.trim().split_once('@')?;
            Some((name.to_string(), what == FLOAT))
        };
        Some(Self { float: value(EVERY)? == FLOAT, own: value(SINGLE).map(|v| v.split(';').filter_map(one).collect()) })
    }

    /// Whether they float on that workspace.
    pub fn floats(&self, workspace: &str) -> bool {
        let own = self.own.iter().flatten().find(|(name, _)| name == workspace);
        own.map_or(self.float, |(_, float)| *float)
    }

    /// The setting, and its value, that has that workspace the other way
    /// round, and no other one where that can be.
    pub fn turned(&self, workspace: &str) -> (&'static str, String) {
        let float = !self.floats(workspace);
        let what = |float| if float { FLOAT } else { TILE };
        let Some(own) = self.own.as_ref().filter(|_| !workspace.is_empty()) else { return (EVERY, what(float).into()) };
        let mut own: Vec<_> = own.iter().filter(|(name, _)| name != workspace).cloned().collect();
        // As everywhere is nothing of its own.
        if float != self.float {
            own.push((workspace.into(), float));
        }
        own.sort_by_key(|(name, _)| (name.parse::<u32>().unwrap_or(u32::MAX), name.clone()));
        let all: Vec<String> = own.iter().map(|(name, float)| format!("{name}@{}", what(*float))).collect();
        (SINGLE, if all.is_empty() { NONE.into() } else { all.join("; ") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(settings: &[(&str, &str)]) -> Option<Opens> {
        let one = |(name, value): &(&str, &str)| Setting { name: name.to_string(), value: value.to_string(), takes: String::new(), shape: String::new(), default: None, kept: false };
        Opens::told(&settings.iter().map(one).collect::<Vec<_>>())
    }

    #[test]
    fn a_workspace_is_turned_and_no_other() {
        let all = opens(&[("new-windows", "tile"), ("workspace-windows", "auto")]).unwrap();
        assert!(!all.floats("3"));
        assert_eq!(all.turned("3"), ("workspace-windows", "3@float".into()));
        let some = opens(&[("new-windows", "tile"), ("workspace-windows", "3@float; 10@float")]).unwrap();
        assert_eq!(["2", "3", "10"].map(|w| some.floats(w)), [false, true, true]);
        assert_eq!(some.turned("4").1, "3@float; 4@float; 10@float");
        assert_eq!(some.turned("3").1, "10@float", "as the others are");
        let one = opens(&[("new-windows", "float"), ("workspace-windows", "3@tile")]).unwrap();
        assert_eq!((one.floats("1"), one.floats("3")), (true, false));
        assert_eq!((one.turned("3").1, one.turned("1").1), ("auto".into(), "1@tile; 3@tile".into()));
    }

    #[test]
    fn an_xic_that_has_only_the_one_for_all_is_set_that() {
        assert_eq!(opens(&[("gaps", "8")]), None);
        let old = opens(&[("new-windows", "float")]).unwrap();
        assert_eq!((old.floats("3"), old.turned("3")), (true, ("new-windows", "tile".into())));
        // Nor where the monitor shows no workspace that has a name.
        let new = opens(&[("new-windows", "tile"), ("workspace-windows", "auto")]).unwrap();
        assert_eq!(new.turned(""), ("new-windows", "float".into()));
    }
}
