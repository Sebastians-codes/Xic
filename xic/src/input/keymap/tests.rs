//! What is read of a compiled keymap: of the one xic embeds, and of that one
//! changed as `xkbcli` gives others.

use super::*;
use crate::input::keyboard::{Action, CONTROL, LOCK, MOD1, MOD2, MOD3, MOD4, MOD5, SHIFT};

const CAPSLOCK: u32 = 58;
const RIGHTALT: u32 = 100;
/// `<CAPS>` in the embedded one.
const CAPS: &str = "key <CAPS>               {\n\t\ttype= \"ONE_LEVEL\",\n\t\tsymbols[1]= [          Escape ]\n\t};";

/// The embedded keymap with this in the place of `<CAPS>`' entry.
fn with_caps(entry: &str) -> String {
    assert_eq!(KEYMAP.matches(CAPS).count(), 1);
    KEYMAP.replace(CAPS, entry)
}

/// What the key does in the first two groups.
fn does(keys: &Modifiers, code: u32) -> [Action; 2] {
    [keys.does(code, 0, 0), keys.does(code, 1, 0)]
}

#[test]
fn the_embedded_keymap_has_the_modifiers_of_a_keyboard_and_no_others() {
    let set = |mask| [Action::Set(mask); 2];
    let known = [
        (29, set(CONTROL)),
        (42, set(SHIFT)),
        (54, set(SHIFT)),
        (56, set(MOD1)),
        (69, [Action::Lock(MOD2); 2]),
        (84, set(MOD5)),
        (97, set(CONTROL)),
        // Alt in us, level three in se.
        (RIGHTALT, [Action::Set(MOD1), Action::Set(MOD5)]),
        (125, set(MOD4)),
        (126, set(MOD4)),
        // Caps Lock is Escape, and so not among them. The next is one no
        // keyboard has, `<LVL5>`.
        (195, set(MOD3)),
    ];
    let keys = embedded();
    assert_eq!(keys.groups(), 2);
    for code in 0..196 {
        let known = known.iter().find(|k| k.0 == code);
        let expected = known.map_or([Action::None; 2], |k| k.1);
        assert_eq!(does(&keys, code), expected, "{code}");
    }
}

#[test]
fn accepts_each_way_a_key_is_written() {
    for (entry, meant) in [
        // The only one of its key type, as with one layout.
        ("key <CAPS> {\t[ Caps_Lock ] };", [Action::Lock(LOCK); 2]),
        (
            "key <CAPS> {\n\t\tsymbols[1]= [ Control_L ]\n\t};",
            [Action::Set(CONTROL); 2],
        ),
        // An older libxkbcommon's.
        (
            "key <CAPS> {\n\t\tsymbols[Group1]= [ a, A ],\n\t\tsymbols[Group2]= [ Super_L, b ]\n\t};",
            [Action::None, Action::Set(MOD4)],
        ),
        // With types and actions, and several symbols to a level.
        (
            "key <CAPS> {\n\t\ttype[1]= \"X\",\n\t\tsymbols[1]= [ { ISO_Level3_Latch, a }, b ],\n\t\tactions[1]= [ NoAction() ],\n\t\tsymbols[2]= [ NoSymbol, Shift_L ]\n\t};",
            [Action::Latch(MOD5), Action::None],
        ),
    ] {
        let keys = modifiers(&with_caps(entry), 2).expect(entry);
        assert_eq!(does(&keys, CAPSLOCK), meant, "{entry}");
    }
}

#[test]
fn each_level_of_a_key_does_its_own() {
    // As Latvian's apostrophe and Japanese's Eisu key.
    let two = "key <CAPS> {\n\t\tsymbols[1]= [ ISO_Level3_Latch, quotedbl ],\n\t\tsymbols[2]= [ Eisu_toggle, Caps_Lock ]\n\t};";
    let keys = modifiers(&with_caps(two), 2).unwrap();
    assert_eq!(does(&keys, CAPSLOCK), [Action::Latch(MOD5), Action::None]);
    let shifted = [0, 1].map(|group| keys.does(CAPSLOCK, group, SHIFT));
    assert_eq!(shifted, [Action::None, Action::Lock(LOCK)]);
    // Level three, which the key does not have, changes nothing.
    assert_eq!(keys.does(CAPSLOCK, 0, MOD5), Action::Latch(MOD5));
}

#[test]
fn a_key_with_fewer_layouts_goes_round_to_its_own() {
    let keys = modifiers(KEYMAP, 4).unwrap();
    let alt = [0, 1, 2, 3].map(|group| keys.does(RIGHTALT, group, 0));
    assert_eq!(alt, [MOD1, MOD5, MOD1, MOD5].map(Action::Set));
}

#[test]
fn rejects_what_is_no_keymap() {
    let cut = &KEYMAP[..KEYMAP.find("xkb_symbols").unwrap()];
    let codeless = KEYMAP.replace("xkb_keycodes", "xkb_kaycodes");
    for text in [
        "",
        "xkb_keymap {\n};",
        "error: no such layout",
        cut,
        &codeless,
    ] {
        assert_eq!(modifiers(text, 2), None, "{} bytes", text.len());
    }
    assert_eq!(modifiers(KEYMAP, 0), None);
    assert_eq!(modifiers(KEYMAP, 5), None);
}

#[test]
fn rejects_one_that_would_leave_no_way_to_use_a_bind() {
    for lost in ["Super_", "Control_", "Shift_"] {
        assert_eq!(modifiers(&KEYMAP.replace(lost, "X_"), 2), None, "{lost}");
    }
}

#[test]
fn a_file_for_clients_is_the_text_and_a_nul() {
    assert_eq!(file("xkb"), *b"xkb\0");
}
