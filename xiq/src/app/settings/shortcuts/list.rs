//! What xic's keys do as it comes, and all that a key of it can do, by the
//! names that its setting `binds` has for them. Both lists are xic's
//! (`xic/shortcuts.txt`, `xic/actions.txt`), whose tests hold them against its
//! keys: what a key is taken by is reckoned from them.

use std::sync::OnceLock;

const LIST: &str = include_str!("../../../../../xic/shortcuts.txt");
const ACTIONS: &str = include_str!("../../../../../xic/actions.txt");
/// The headings of keys that no row shows, and of those among them that do the
/// same whatever is held.
const HIDDEN: &str = "Not shown";
const ALWAYS: &str = "Not shown, whatever is held";
/// The heading of what only its own keys do.
const STAYS: &str = "Not on another key";
/// What stands for the ten digits' keys, and for ten names.
const DIGITS: &str = "1\u{2013}0";
const TEN: &str = "1\u{2013}10";

/// Keys as the list and the page have them, and as xic does.
const PRINTED: [(&str, &str); 18] = [
    ("-", "Minus"), ("=", "Equal"), (",", "Comma"), (".", "Period"), ("/", "Slash"), (";", "Semicolon"), ("'", "Quote"), ("`", "Grave"),
    ("[", "LeftBracket"), ("]", "RightBracket"), ("\\", "Backslash"), ("<", "Less"),
    ("\u{2191}", "Up"), ("\u{2193}", "Down"), ("\u{2190}", "Left"), ("\u{2192}", "Right"),
    ("Page Up", "PageUp"), ("Page Down", "PageDown"),
];

/// A key and what it does as xic comes.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub key: String,
    pub does: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// These keys, for good.
    Stays(String),
    /// Each of these, which the user can change.
    Does(Vec<Home>),
    /// The one that this setting of xic's says.
    Set(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub does: String,
    pub of: Of,
    /// The setting that switches off what it is for.
    pub with: Option<String>,
}

pub struct Group {
    pub name: String,
    pub shown: bool,
    always: bool,
    pub rows: Vec<Row>,
}

pub struct Action {
    pub name: String,
    pub words: String,
    /// The user can have any key do it.
    pub given: bool,
}

pub struct List {
    pub groups: Vec<Group>,
    pub actions: Vec<Action>,
}

/// What is held with a key, in xic's order, and the key.
pub fn parted(key: &str) -> (&str, &str) {
    key.rsplit_once('+').unwrap_or(("", key))
}

/// A key with these held.
pub fn with(held: &str, key: &str) -> String {
    if held.is_empty() { key.into() } else { format!("{held}+{key}") }
}

/// What is said of a key, cap by cap.
pub fn caps(key: &str) -> Vec<String> {
    key.split('+').map(printed).collect()
}

fn printed(part: &str) -> String {
    if part == "Mod" {
        return "Super".into();
    }
    if let Some((short, _)) = PRINTED.iter().find(|(_, long)| *long == part) {
        return short.to_string();
    }
    // `VolumeUp` is two words, `F10` and `Num5` are as they are on the key.
    let mut said = String::new();
    for c in part.chars() {
        match c.is_uppercase() && !said.is_empty() {
            true => said.extend([' ', c.to_ascii_lowercase()]),
            false => said.push(c),
        }
    }
    said
}

/// A key in a line of words.
pub fn said(key: &str) -> String {
    caps(key).join("+")
}

/// The digits of [`DIGITS`], in their order on the keyboard.
pub fn digits() -> impl Iterator<Item = String> {
    (1..=10).map(|n| (n % 10).to_string())
}

/// Each key of `Super+Shift+H/L`, as xic writes it.
fn keys(text: &str) -> Vec<String> {
    let (held, last) = parted(text);
    let held: Vec<&str> = held.split('+').collect();
    let order = [("Super", "Mod"), ("Ctrl", "Ctrl"), ("Alt", "Alt"), ("Shift", "Shift")];
    let held: Vec<&str> = order.iter().filter(|(word, _)| held.contains(word)).map(|(_, name)| *name).collect();
    let name = |key: &str| PRINTED.iter().find(|(short, _)| *short == key).map_or(key, |(_, long)| long).to_string();
    let each: Vec<String> = if last == DIGITS { digits().collect() } else { last.split('/').map(name).collect() };
    each.iter().map(|key| with(&held.join("+"), key)).collect()
}

/// Each of them, `workspace-1–10` being ten.
fn each(text: &str) -> Vec<String> {
    match text.strip_suffix(TEN) {
        Some(start) => (1..=10).map(|n| format!("{start}{n}")).collect(),
        None => vec![text.into()],
    }
}

fn row(line: &str) -> Option<Row> {
    let mut parts = line.split(" | ");
    let (does, text) = (parts.next()?, parts.next()?);
    let (mut with, mut names) = (None, None);
    for part in parts {
        match part.strip_prefix("with ") {
            Some(name) => with = Some(name.to_string()),
            None => names = Some(part.split(' ').flat_map(each)),
        }
    }
    let of = match (text.strip_prefix('{').and_then(|t| t.strip_suffix('}')), names) {
        (Some(name), _) => Of::Set(name.into()),
        (None, Some(names)) => Of::Does(keys(text).into_iter().zip(names).map(|(key, does)| Home { key, does }).collect()),
        (None, None) => Of::Stays(text.into()),
    };
    Some(Row { does: does.into(), of, with })
}

pub fn list() -> &'static List {
    static ALL: OnceLock<List> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut groups: Vec<Group> = Vec::new();
        for line in LIST.lines() {
            match line.strip_prefix("# ") {
                Some(name) => groups.push(Group { name: name.into(), shown: !name.starts_with(HIDDEN), always: name == ALWAYS, rows: Vec::new() }),
                None => groups.iter_mut().last().into_iter().for_each(|g| g.rows.extend(row(line))),
            }
        }
        let (mut actions, mut given) = (Vec::new(), true);
        for line in ACTIONS.lines() {
            match (line.strip_prefix("# "), line.split_once(" | ")) {
                (Some(name), _) => given = name != STAYS,
                (_, Some((names, words))) => actions.extend(each(names).into_iter().zip(each(words)).map(|(name, words)| Action { name, words, given })),
                _ => {}
            }
        }
        List { groups, actions }
    })
}

impl List {
    /// Every key that does something as xic comes.
    pub fn homes(&self) -> impl Iterator<Item = &Home> {
        self.of(false).chain(self.of(true))
    }

    fn of(&self, always: bool) -> impl Iterator<Item = &Home> {
        let rows = self.groups.iter().filter(move |g| g.always == always).flat_map(|g| &g.rows);
        rows.filter_map(|r| if let Of::Does(homes) = &r.of { Some(homes) } else { None }).flatten()
    }

    /// Those of them that a row shows.
    pub fn shown(&self) -> impl Iterator<Item = &Home> {
        let rows = self.groups.iter().filter(|g| g.shown).flat_map(|g| &g.rows);
        rows.filter_map(|r| if let Of::Does(homes) = &r.of { Some(homes) } else { None }).flatten()
    }

    /// What the key is for that this setting says.
    pub fn set(&self, name: &str) -> &str {
        let rows = self.groups.iter().flat_map(|g| &g.rows);
        rows.filter(|r| matches!(&r.of, Of::Set(set) if set == name)).map(|r| r.does.as_str()).next().unwrap_or_default()
    }

    /// What a key does as xic comes.
    pub fn usual(&self, key: &str) -> Option<&str> {
        let alone = parted(key).1;
        let own = self.of(false).find(|h| h.key == key);
        own.or_else(|| self.of(true).find(|h| h.key == alone)).map(|h| h.does.as_str())
    }

    pub fn action(&self, name: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.name == name)
    }

    /// What that is in words; one of a newer xic has only its name.
    pub fn words<'a>(&'a self, name: &'a str) -> &'a str {
        self.action(name).map_or(name, |a| &a.words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_the_list_does_what_it_says() {
        let list = list();
        for (key, does) in [
            ("Mod+H", "focus-left"), ("Mod+L", "focus-right"), ("Mod+Shift+Period", "move-column-right"), ("Mod+Ctrl+L", "lock"), ("Mod+Minus", "narrower"),
            ("Mod+1", "workspace-1"), ("Mod+0", "workspace-10"), ("Mod+Shift+0", "move-to-workspace-10"), ("Alt+Grave", "switch-window-of-app"),
            ("Mod+Up", "focus-up"), ("Mod+Shift+Left", "move-left"), ("VolumeUp", "volume-up"), ("Mod+Shift+VolumeUp", "volume-up"),
        ] {
            assert_eq!(list.usual(key), Some(does), "{key}");
        }
        assert_eq!([list.usual("Mod+Shift+P"), list.usual("Ctrl+H"), list.usual("Mod+B")], [None; 3]);
        let homes = list.homes().count();
        assert!(homes > 60 && list.homes().all(|h| list.action(&h.does).is_some()), "{homes}");
    }

    #[test]
    fn actions_have_words_and_two_of_them_their_own_keys_only() {
        let list = list();
        assert_eq!([list.words("close"), list.words("workspace-10"), list.words("dance")], ["Close the window", "Go to workspace 10", "dance"]);
        let stays: Vec<&str> = list.actions.iter().filter(|a| !a.given).map(|a| a.name.as_str()).collect();
        assert_eq!(stays, ["switch-window", "switch-window-of-app"]);
    }

    #[test]
    fn a_key_is_said_as_it_is_printed() {
        for (key, says) in [("Mod+Shift+Period", "Super+Shift+."), ("Ctrl+Alt+Left", "Ctrl+Alt+\u{2190}"), ("VolumeUp", "Volume up"), ("Num5", "Num5"), ("F12", "F12"), ("Mod+PageUp", "Super+Page Up"), ("NumPlus", "Num plus")] {
            assert_eq!(said(key), says);
        }
        assert_eq!(caps("Mod+Slash"), ["Super", "/"]);
    }
}
