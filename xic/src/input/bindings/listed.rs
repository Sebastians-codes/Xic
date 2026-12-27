//! `shortcuts.txt`, which the shell shows the user, against what the keys do.

use super::*;
use crate::input::shortcut::NAMES;

const LIST: &str = include_str!("../../../shortcuts.txt");
/// Keys that no bind of the user's can have, or that the list says as they are
/// printed.
const ODD: [(&str, u32); 14] = [
    ("Esc", key::ESC),
    ("Print", key::PRINT),
    ("-", key::MINUS),
    ("=", key::EQUAL),
    (",", key::COMMA),
    (".", key::DOT),
    ("`", key::GRAVE),
    ("↑", key::UP),
    ("↓", key::DOWN),
    ("←", key::LEFT),
    ("→", key::RIGHT),
    ("1–0", 0),
    ("F1–F12", 0),
    ("Media keys", 0),
];
/// What is done with the mouse, and by Super alone.
const NO_KEYS: [&str; 5] = [
    "Super",
    "Super+Wheel",
    "Super+Left drag",
    "Super+Right drag",
    "Super+Right double click",
];

fn codes(name: &str) -> Vec<u32> {
    match name {
        "1–0" => (key::DIGIT_1..=key::DIGIT_0).collect(),
        "F1–F12" => (key::F1..=key::F10).chain([key::F11, key::F12]).collect(),
        "Media keys" => (0..=255).filter(|c| hardware(*c).is_some()).collect(),
        _ => {
            let all = ODD.iter().chain(&NAMES);
            let named = all.filter(|n| n.0.eq_ignore_ascii_case(name));
            let codes: Vec<u32> = named.map(|n| n.1).collect();
            assert_eq!(codes.len(), 1, "{name}");
            codes
        }
    }
}

/// Every key press that a line of the list says.
fn presses(keys: &str) -> Vec<(u32, Held)> {
    let mut held = Held::default();
    let mut parts: Vec<&str> = keys.split('+').collect();
    let last = parts.pop().unwrap();
    for part in parts {
        *match part {
            "Super" => &mut held.logo,
            "Shift" => &mut held.shift,
            "Ctrl" => &mut held.ctrl,
            "Alt" => &mut held.alt,
            _ => panic!("{keys}"),
        } = true;
    }
    let codes = last.split('/').flat_map(codes);
    codes.map(|code| (code, held)).collect()
}

fn keys() -> impl Iterator<Item = &'static str> {
    let lines = LIST
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(|line| line.split(" | ").nth(1).expect(line))
}

#[test]
fn accepts_every_shortcut_of_the_list_and_lists_every_command() {
    let of_keys = keys().filter(|k| !k.starts_with('{') && !NO_KEYS.contains(k));
    let mut listed = Vec::new();
    for keys in of_keys.filter(|k| *k != "Left drag") {
        for (code, held) in presses(keys) {
            let command = press(code, held, false);
            listed.push(command.unwrap_or_else(|| panic!("{keys} does nothing")));
        }
    }
    for code in 0..=255 {
        for mask in 0..16u32 {
            let held = Held {
                shift: mask & 1 != 0,
                ctrl: mask & 2 != 0,
                alt: mask & 4 != 0,
                logo: mask & 8 != 0,
            };
            let Some(command) = press(code, held, false) else {
                continue;
            };
            // (Shift turns any step around.)
            let back = matches!(command, Command::Switch(Switch::Step { back: true, .. }));
            let known = back || listed.contains(&command);
            assert!(known, "{command:?} by {code} with {held:?} is not listed");
        }
    }
}

#[test]
fn accepts_the_settings_that_the_list_names() {
    let desktop = crate::desktop::Desktop::new(Default::default());
    let settings = desktop.settings();
    let there = |name: &str| settings.lines().any(|l| l.split(' ').next() == Some(name));
    for line in LIST.lines() {
        let mut parts = line.split(" | ").skip(1);
        let key = parts
            .next()
            .and_then(|k| k.strip_prefix('{')?.strip_suffix('}'));
        for name in key.into_iter().chain(parts) {
            assert!(there(name), "{name}");
        }
    }
}
