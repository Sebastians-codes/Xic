//! The keymap clients get agrees with the modifier keys xic acts on.

use super::*;
use crate::input::keyboard::{Action, CONTROL, MOD1, MOD2, MOD4, MOD5, MODIFIERS, SHIFT};

/// xkb's keycodes are evdev's plus 8.
const XKB: u32 = 8;
/// From here up the keymap names keys no keyboard sends (`<LVL5>`, `<ALT>`).
const VIRTUAL: u32 = 195;

/// A section's text, from its header to the next section.
fn section(name: &str) -> &'static str {
    let start = KEYMAP.find(&format!("{name} \"")).expect(name);
    let rest = &KEYMAP[start..];
    let end = rest[1..].find("\nxkb_").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

/// The keycode each key name stands for, aliases resolved.
fn keycode(name: &str) -> Option<u32> {
    let keycodes = section("xkb_keycodes");
    let line = |prefix: &str| {
        keycodes
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with(prefix))
            .map(str::to_owned)
    };
    if let Some(alias) = line(&format!("alias {name} ")) {
        let target = alias.split('=').nth(1)?.trim().trim_end_matches(';');
        return keycode(target);
    }
    let found = line(&format!("{name} "))?;
    found
        .split('=')
        .nth(1)?
        .trim()
        .trim_end_matches(';')
        .parse()
        .ok()
}

/// The keys a `modifier_map` line puts under this real modifier.
fn modifier_map(modifier: &str) -> Vec<String> {
    let symbols = section("xkb_symbols");
    let prefix = format!("modifier_map {modifier} {{");
    let found = symbols
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with(&prefix));
    let list = found.map_or("", |l| l[prefix.len()..].trim_end_matches("};").trim());
    list.split(',')
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
        .collect()
}

/// The text of a key's entry in the symbols section.
fn symbols_of(name: &str) -> &'static str {
    let symbols = section("xkb_symbols");
    let start = symbols.find(&format!("key {name} ")).expect(name);
    let rest = &symbols[start..];
    &rest[..rest.find("};").expect("an end")]
}

fn mask_name(mask: u32) -> &'static str {
    match mask {
        SHIFT => "Shift",
        CONTROL => "Control",
        MOD1 => "Mod1",
        MOD2 => "Mod2",
        MOD4 => "Mod4",
        MOD5 => "Mod5",
        _ => "none",
    }
}

#[test]
fn it_is_a_whole_keymap_of_two_layouts() {
    for name in [
        "xkb_keycodes",
        "xkb_types",
        "xkb_compatibility",
        "xkb_symbols",
    ] {
        assert!(!section(name).is_empty(), "{name}");
    }
    assert!(section("xkb_symbols").contains("pc_us_se_2"));
    assert_eq!(file_size() as usize, KEYMAP.len() + 1);
    assert_eq!(file_bytes().last(), Some(0));
}

#[test]
fn every_modifier_key_xic_knows_is_under_that_modifier_in_the_keymap() {
    for (code, action) in MODIFIERS {
        let mask = match action {
            Action::Set([first, _]) | Action::Lock(first) if first != 0 => first,
            _ => continue,
        };
        let names = modifier_map(mask_name(mask));
        let codes: Vec<_> = names.iter().filter_map(|n| keycode(n)).collect();
        assert!(codes.contains(&(code + XKB)), "{code} not in {names:?}");
    }
}

#[test]
fn every_real_key_the_keymap_makes_a_modifier_is_known_to_xic() {
    for modifier in [
        "Shift", "Lock", "Control", "Mod1", "Mod2", "Mod3", "Mod4", "Mod5",
    ] {
        for name in modifier_map(modifier) {
            let code = keycode(&name).unwrap_or_else(|| panic!("{name}"));
            if code - XKB >= VIRTUAL {
                continue;
            }
            let known = MODIFIERS.iter().any(|m| m.0 + XKB == code);
            assert!(known, "{name} ({}) under {modifier}", code - XKB);
        }
    }
}

#[test]
fn right_alt_is_alt_in_us_and_level_three_in_se() {
    let ralt = symbols_of("<RALT>");
    assert!(ralt.contains("symbols[1]= [           Alt_R ]"), "{ralt}");
    assert!(ralt.contains("symbols[2]= [ ISO_Level3_Shift ]"), "{ralt}");
    let level3 = keycode("<LVL3>").unwrap();
    assert!(
        modifier_map("Mod5")
            .iter()
            .any(|n| keycode(n) == Some(level3))
    );
}

#[test]
fn caps_lock_is_escape_and_locks_nothing() {
    assert!(symbols_of("<CAPS>").contains("Escape"));
    assert!(
        modifier_map("Lock").is_empty(),
        "{:?}",
        modifier_map("Lock")
    );
}
