//! `shortcuts.txt` and `actions.txt`, which the shell shows the user, against
//! what the keys do and what they can be given.

use std::collections::HashMap;

use super::*;
use crate::input::shortcut::NAMES;

const LIST: &str = include_str!("../../../shortcuts.txt");
const ACTIONS: &str = include_str!("../../../actions.txt");
/// The heading of keys that do the same whatever is held.
const ALWAYS: &str = "Not shown, whatever is held";
/// The heading of what only its own keys do.
const STAYS: &str = "Not on another key";
/// What stands for ten names, or ten keys.
const TEN: &str = "1–10";
/// Keys that the list says as they are printed.
const ODD: [(&str, u32); 12] = [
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
const NO_KEYS: [&str; 6] = [
    "Super",
    "Super+Wheel",
    "Super+Left drag",
    "Super+Right drag",
    "Super+Right double click",
    "Left drag",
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

/// The lines of a list, split, each with the heading it is under.
fn lines(list: &'static str) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut under = "";
    let mut all = Vec::new();
    for line in list.lines().filter(|l| !l.is_empty()) {
        match line.strip_prefix("# ") {
            Some(heading) => under = heading,
            None => all.push((under, line.split(" | ").collect())),
        }
    }
    all
}

/// `names` one by one: `workspace-1–10` is ten of them.
fn each(names: &str) -> Vec<String> {
    let one = |name: &str| match name.strip_suffix(TEN) {
        Some(start) => (1..=10).map(|n| format!("{start}{n}")).collect(),
        None => vec![name.to_owned()],
    };
    names.split(' ').flat_map(one).collect()
}

/// What each key does by the list, which says it to the shell; and with
/// `None` for what is held, whatever is.
fn listed() -> HashMap<(u32, Option<[bool; 4]>), String> {
    let mut all = HashMap::new();
    for (under, line) in lines(LIST) {
        let [_, keys, names] = line[..] else { continue };
        if names.starts_with("with ") {
            continue;
        }
        let (keys, names) = (presses(keys), each(names));
        assert_eq!(keys.len(), names.len(), "{line:?}");
        for ((code, held), name) in keys.into_iter().zip(names) {
            let held = (under != ALWAYS).then_some(bits(held));
            assert_eq!(all.insert((code, held), name), None, "{line:?}");
        }
    }
    all
}

fn bits(held: Held) -> [bool; 4] {
    [held.shift, held.ctrl, held.alt, held.logo]
}

/// The shell reckons with the list to say what a key is taken by, so it has
/// every one of them and no other.
#[test]
fn accepts_the_list_as_what_every_key_does() {
    let listed = listed();
    for code in 0..=255 {
        for mask in 0..16u32 {
            let held = Held {
                shift: mask & 1 != 0,
                ctrl: mask & 2 != 0,
                alt: mask & 4 != 0,
                logo: mask & 8 != 0,
            };
            if fixed(code, held).is_some() {
                continue;
            }
            let does = press(code, held, false);
            let does = does.as_ref().map(named::name);
            let says = listed.get(&(code, Some(bits(held))));
            let says = says.or_else(|| listed.get(&(code, None)));
            assert_eq!(does, says.map(String::as_str), "{code} with {held:?}");
        }
    }
}

/// What has no name in the list is no bind that could be changed.
#[test]
fn accepts_keys_without_a_name_only_where_they_stay() {
    for (_, line) in lines(LIST).iter().filter(|(_, l)| l.len() == 2) {
        let keys = line[1];
        if keys.starts_with('{') || NO_KEYS.contains(&keys) {
            continue;
        }
        for (code, held) in presses(keys) {
            let stays = fixed(code, held).is_some() || hardware(code).is_some();
            assert!(stays, "{keys}");
        }
    }
}

#[test]
fn accepts_the_actions_as_all_that_a_key_can_do() {
    let (mut given, mut stays) = (Vec::new(), Vec::new());
    for (under, line) in lines(ACTIONS) {
        let [names, words] = line[..] else {
            panic!("{line:?}")
        };
        let ten = |text: &str| text.ends_with(TEN);
        assert_eq!(ten(names), ten(words), "{line:?}");
        let to = if under == STAYS {
            &mut stays
        } else {
            &mut given
        };
        to.extend(each(names));
    }
    given.sort();
    let mut names: Vec<_> = named::names().collect();
    names.sort_unstable();
    assert_eq!(given, names);
    // And what the list says of a key has words.
    for name in listed().into_values() {
        assert!(given.contains(&name) || stays.contains(&name), "{name}");
    }
}

#[test]
fn accepts_the_settings_that_the_list_names() {
    let desktop = crate::desktop::Desktop::new(Default::default());
    let settings = desktop.settings();
    let there = |name: &str| settings.lines().any(|l| l.split(' ').next() == Some(name));
    for (_, line) in lines(LIST) {
        let key = line[1].strip_prefix('{').and_then(|k| k.strip_suffix('}'));
        let with = line.get(2).and_then(|w| w.strip_prefix("with "));
        for name in key.into_iter().chain(with) {
            assert!(there(name), "{name}");
        }
    }
}
