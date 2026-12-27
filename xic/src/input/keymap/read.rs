//! Reads the modifier keys out of a compiled keymap's text, as libxkbcommon
//! writes it: `<CAPS> = 66;` names a key's code, and `key <CAPS> { [ Escape ] };`
//! or `symbols[2]= [ ... ]` says what it gives in each layout. No xkb compiler:
//! what a modifier's symbol does is xkeyboard-config's to say, and in its
//! `complete` compatibility map, which every layout has, it is always the
//! same.

use crate::input::keyboard::{
    Action, CONTROL, LOCK, Levels, MOD1, MOD2, MOD3, MOD4, MOD5, MOST_GROUPS, Modifiers, SHIFT,
};

/// xkb's keycodes are evdev's plus 8.
const XKB: u32 = 8;

/// What a key that gives this symbol does to the modifiers.
fn meaning(symbol: &str) -> Action {
    match symbol {
        "Shift_L" | "Shift_R" => Action::Set(SHIFT),
        "Control_L" | "Control_R" => Action::Set(CONTROL),
        "Alt_L" | "Alt_R" | "Meta_L" | "Meta_R" => Action::Set(MOD1),
        "Super_L" | "Super_R" | "Hyper_L" | "Hyper_R" => Action::Set(MOD4),
        "ISO_Level3_Shift" => Action::Set(MOD5),
        "ISO_Level5_Shift" => Action::Set(MOD3),
        "ISO_Level3_Latch" => Action::Latch(MOD5),
        "ISO_Level5_Latch" => Action::Latch(MOD3),
        "Caps_Lock" => Action::Lock(LOCK),
        "Num_Lock" => Action::Lock(MOD2),
        "ISO_Level3_Lock" => Action::Lock(MOD5),
        "ISO_Level5_Lock" => Action::Lock(MOD3),
        _ => Action::None,
    }
}

/// A section's text, from its header to the next one's.
fn section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("\n{name} "))? + 1;
    let rest = &text[start..];
    let end = rest.find("\nxkb_").unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The names and codes of the keys, and the other names some have.
struct Codes<'a> {
    codes: Vec<(&'a str, u32)>,
    aliases: Vec<(&'a str, &'a str)>,
}

impl<'a> Codes<'a> {
    fn read(section: &'a str) -> Self {
        let mut found = Codes {
            codes: Vec::new(),
            aliases: Vec::new(),
        };
        for line in section.lines() {
            let line = line.trim().trim_end_matches(';');
            let Some((name, is)) = line.split_once('=') else {
                continue;
            };
            let (name, is) = (name.trim(), is.trim());
            if let Some(alias) = name.strip_prefix("alias ") {
                found.aliases.push((alias.trim(), is));
            } else if let (true, Ok(code)) = (name.starts_with('<'), is.parse()) {
                found.codes.push((name, code));
            }
        }
        found
    }

    /// The evdev code of the key.
    fn of(&self, name: &str) -> Option<u32> {
        let alias = self.aliases.iter().find(|a| a.0 == name);
        let name = alias.map_or(name, |a| a.1);
        let found = self.codes.iter().find(|c| c.0 == name)?;
        found.1.checked_sub(XKB)
    }
}

/// What a list of symbols, one a level, does on each. Its `[` is behind us;
/// of a level with several, as `{ a, b }`, the first counts.
fn levels(list: &str) -> Levels {
    let list = list.split(']').next().unwrap_or(list);
    let mut several = false;
    let each = list.split(|c| {
        several = c == '{' || (several && c != '}');
        c == ',' && !several
    });
    let first = |level: &str| {
        let level = level.trim_start_matches([' ', '\t', '\n', '{']);
        let end = level.find([',', '}', ' ']).unwrap_or(level.len());
        meaning(level[..end].trim_end())
    };
    each.map(first).collect()
}

/// What a key's `body` says it does in each layout it has symbols for.
fn groups(body: &str) -> Vec<Levels> {
    if let Some(list) = body.trim_start().strip_prefix('[') {
        return vec![levels(list)];
    }
    let mut found = Vec::new();
    for part in body.split("symbols[").skip(1) {
        // `1` or, from an older libxkbcommon, `Group1`.
        let Some((group, list)) = part.split_once(']') else {
            continue;
        };
        let group = group.trim_start_matches(|c: char| !c.is_ascii_digit());
        let at = group.parse().ok().and_then(|n: usize| n.checked_sub(1));
        let list = list.trim_start_matches(['=', ' ']).strip_prefix('[');
        if let (Some(at), Some(list)) = (at.filter(|&at| at < MOST_GROUPS), list) {
            found.resize_with(found.len().max(at + 1), Levels::new);
            found[at] = levels(list);
        }
    }
    found
}

/// The modifier keys of the compiled keymap `text`, of so many `layouts`;
/// `None` if it is none, or one without Shift, Control and Super in each
/// layout: with that the user could not even take it back.
pub fn modifiers(text: &str, layouts: usize) -> Option<Modifiers> {
    let whole = text.starts_with("xkb_keymap") && (1..=MOST_GROUPS).contains(&layouts);
    let codes = Codes::read(section(text, "xkb_keycodes").filter(|_| whole)?);
    let mut found = Modifiers::new(u32::try_from(layouts).ok()?);
    for key in section(text, "xkb_symbols")?.split("\tkey ").skip(1) {
        let Some((name, body)) = key.split_once('{') else {
            continue;
        };
        let body = body.split("};").next().unwrap_or(body);
        let does = groups(body);
        if does.iter().flatten().any(|&d| d != Action::None)
            && let Some(code) = codes.of(name.trim())
        {
            found.add(code, does);
        }
    }
    let usable = |group| [SHIFT, CONTROL, MOD4].map(|mask| found.sets(mask, group)) == [true; 3];
    (0..found.groups()).all(usable).then_some(found)
}
