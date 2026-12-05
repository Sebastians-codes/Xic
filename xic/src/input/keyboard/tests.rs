//! What libxkbcommon 1.13.2 makes of the same keys with `keymaps/us-se.xkb`
//! (masks as it serializes them), which clients get the keymap of.

use super::*;

const LEFTSHIFT: u32 = 42;
const RIGHTSHIFT: u32 = 54;
const LEFTCTRL: u32 = 29;
const RIGHTCTRL: u32 = 97;
const LEFTALT: u32 = 56;
const RIGHTALT: u32 = 100;
const LEFTMETA: u32 = 125;
const RIGHTMETA: u32 = 126;
const CAPSLOCK: u32 = 58;
const NUMLOCK: u32 = 69;
const LEVEL3: u32 = 84;
const KEY_102ND: u32 = 86;
const A: u32 = 30;

fn in_group(group: u32) -> Keyboard {
    let mut keyboard = Keyboard::default();
    for _ in 0..group {
        keyboard.next_group();
    }
    keyboard
}

#[test]
fn each_modifier_key_sets_what_xkbcommon_says_while_held() {
    // Code, then the depressed mask in the first group and in the second.
    let table = [
        (LEFTSHIFT, [SHIFT, SHIFT]),
        (RIGHTSHIFT, [SHIFT, SHIFT]),
        (LEFTCTRL, [CONTROL, CONTROL]),
        (RIGHTCTRL, [CONTROL, CONTROL]),
        (LEFTALT, [MOD1, MOD1]),
        // Alt in us, AltGr (level three) in se.
        (RIGHTALT, [MOD1, MOD5]),
        (LEFTMETA, [MOD4, MOD4]),
        (RIGHTMETA, [MOD4, MOD4]),
        (LEVEL3, [MOD5, MOD5]),
        // caps:escape: Caps Lock is Escape, and locks nothing.
        (CAPSLOCK, [0, 0]),
        (KEY_102ND, [0, 0]),
        (A, [0, 0]),
    ];
    for (code, masks) in table {
        for group in 0..2 {
            let mut keyboard = in_group(group);
            keyboard.key(code, true);
            let held = keyboard.mods();
            assert_eq!(
                held.depressed, masks[group as usize],
                "{code} in group {group}"
            );
            assert_eq!((held.locked, held.group), (0, group), "{code}");
            keyboard.key(code, false);
            assert_eq!(
                keyboard.mods(),
                Mods {
                    group,
                    ..Mods::default()
                },
                "{code} let go"
            );
        }
    }
}

#[test]
fn num_lock_holds_while_down_and_locks_until_pressed_again() {
    let mut keyboard = Keyboard::default();
    keyboard.key(NUMLOCK, true);
    assert_eq!(
        (keyboard.mods().depressed, keyboard.mods().locked),
        (MOD2, MOD2)
    );
    keyboard.key(NUMLOCK, false);
    assert_eq!(
        (keyboard.mods().depressed, keyboard.mods().locked),
        (0, MOD2)
    );
    keyboard.key(NUMLOCK, true);
    keyboard.key(NUMLOCK, false);
    assert_eq!(keyboard.mods().locked, 0);
}

#[test]
fn only_changes_are_reported() {
    let mut keyboard = Keyboard::default();
    assert_eq!(keyboard.key(A, true), None);
    assert_eq!(keyboard.key(A, false), None);
    let shift = Mods {
        depressed: SHIFT,
        ..Mods::default()
    };
    assert_eq!(keyboard.key(LEFTSHIFT, true), Some(shift));
    // The other shift changes nothing while one is held, nor its release.
    assert_eq!(keyboard.key(RIGHTSHIFT, true), None);
    assert_eq!(keyboard.key(RIGHTSHIFT, false), None);
    assert_eq!(keyboard.key(LEFTSHIFT, false), Some(Mods::default()));
}

#[test]
fn a_release_of_a_key_never_pressed_changes_nothing() {
    let mut keyboard = Keyboard::default();
    assert_eq!(keyboard.key(LEFTCTRL, false), None);
    assert_eq!(keyboard.key(NUMLOCK, false), None);
    assert_eq!(keyboard.mods(), Mods::default());
}

#[test]
fn modifiers_combine() {
    let mut keyboard = Keyboard::default();
    for code in [LEFTMETA, LEFTSHIFT, LEFTCTRL] {
        keyboard.key(code, true);
    }
    assert_eq!(keyboard.mods().depressed, MOD4 | SHIFT | CONTROL);
}

#[test]
fn the_group_goes_round_the_two_layouts() {
    let mut keyboard = Keyboard::default();
    assert_eq!(keyboard.next_group().group, 1);
    assert_eq!(keyboard.next_group().group, 0);
}

#[test]
fn alt_gr_let_go_after_a_layout_change_clears_what_it_set() {
    let mut keyboard = in_group(1);
    keyboard.key(RIGHTALT, true);
    keyboard.next_group();
    keyboard.key(RIGHTALT, false);
    assert_eq!(keyboard.mods().depressed, 0);
}

#[test]
fn letting_go_of_everything_keeps_locks_and_the_group() {
    let mut keyboard = in_group(1);
    for code in [NUMLOCK, LEFTSHIFT, LEFTCTRL] {
        keyboard.key(code, true);
    }
    keyboard.key(NUMLOCK, false);
    let left = keyboard.release_all();
    assert_eq!(
        left,
        Mods {
            locked: MOD2,
            group: 1,
            ..Mods::default()
        }
    );
    // What was held then is not let go a second time.
    assert_eq!(keyboard.key(LEFTSHIFT, false), None);
}

#[test]
fn the_mask_for_binds_is_what_is_held_or_latched() {
    let mut keyboard = Keyboard::default();
    keyboard.key(NUMLOCK, true);
    keyboard.key(NUMLOCK, false);
    keyboard.key(LEFTMETA, true);
    assert_eq!(keyboard.mods().effective(), MOD4);
}
