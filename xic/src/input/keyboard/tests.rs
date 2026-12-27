//! What libxkbcommon 1.13.2 makes of the same keys with `keymaps/us-se.xkb`
//! (masks as it serializes them), which clients get the keymap of, and what
//! 1.13.3 does with keys that lock and latch.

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

/// A keymap of two groups with one key besides both Shifts.
fn with(code: u32, does: Action) -> Modifiers {
    let mut keys = Modifiers::new(2);
    keys.add(LEFTSHIFT, vec![vec![Action::Set(SHIFT)]]);
    keys.add(RIGHTSHIFT, vec![vec![Action::Set(SHIFT)]]);
    keys.add(code, vec![vec![does]]);
    keys
}

fn using(keys: Modifiers) -> Keyboard {
    let mut keyboard = Keyboard::default();
    keyboard.use_keys(keys, 0);
    keyboard
}

fn tap(keyboard: &mut Keyboard, code: u32) -> Mods {
    keyboard.key(code, true);
    keyboard.key(code, false);
    keyboard.mods()
}

#[test]
fn a_latch_holds_for_the_next_key_and_no_longer() {
    let mut keyboard = using(with(LEVEL3, Action::Latch(MOD5)));
    keyboard.key(LEVEL3, true);
    assert_eq!(keyboard.mods().depressed, MOD5);
    keyboard.key(LEVEL3, false);
    let latched = keyboard.mods();
    assert_eq!((latched.depressed, latched.latched), (0, MOD5));
    // Another modifier does not take it.
    assert_eq!(tap(&mut keyboard, LEFTSHIFT).latched, MOD5);
    assert_eq!(keyboard.key(A, true), Some(Mods::default()));
}

#[test]
fn a_latch_held_with_another_key_is_only_held() {
    let mut keyboard = using(with(LEVEL3, Action::Latch(MOD5)));
    keyboard.key(LEVEL3, true);
    tap(&mut keyboard, A);
    assert_eq!(keyboard.mods().depressed, MOD5);
    keyboard.key(LEVEL3, false);
    assert_eq!(keyboard.mods(), Mods::default());
}

#[test]
fn a_latch_pressed_twice_locks_until_pressed_again() {
    let mut keyboard = using(with(LEVEL3, Action::Latch(MOD5)));
    tap(&mut keyboard, LEVEL3);
    let locked = tap(&mut keyboard, LEVEL3);
    assert_eq!((locked.latched, locked.locked), (0, MOD5));
    assert_eq!(tap(&mut keyboard, A).locked, MOD5);
    assert_eq!(tap(&mut keyboard, LEVEL3), Mods::default());
}

#[test]
fn a_key_held_across_a_change_of_keymap_lets_go_of_what_it_set() {
    let mut keyboard = using(with(CAPSLOCK, Action::Set(CONTROL)));
    keyboard.key(CAPSLOCK, true);
    keyboard.key(LEFTSHIFT, true);
    let after = keyboard.use_keys(with(LEVEL3, Action::Set(MOD5)), 0);
    assert_eq!(after.depressed, SHIFT | CONTROL);
    // In the new one it is no modifier at all.
    keyboard.key(CAPSLOCK, false);
    assert_eq!(keyboard.mods().depressed, SHIFT);
    keyboard.key(LEFTSHIFT, false);
    assert_eq!(keyboard.mods(), Mods::default());
}

#[test]
fn a_lock_goes_with_the_key_that_could_take_it_off() {
    let caps = || with(CAPSLOCK, Action::Lock(LOCK));
    let mut keyboard = using(caps());
    tap(&mut keyboard, CAPSLOCK);
    assert_eq!(keyboard.use_keys(caps(), 0).locked, LOCK, "still there");
    let after = keyboard.use_keys(with(CAPSLOCK, Action::Set(MOD4)), 0);
    assert_eq!(after.locked, 0);
}

#[test]
fn a_new_keymap_starts_in_the_group_it_is_given_if_it_has_it() {
    let mut keyboard = Keyboard::default();
    let keys = || with(LEVEL3, Action::Set(MOD5));
    assert_eq!(keyboard.use_keys(keys(), 1).group, 1);
    assert_eq!(keyboard.use_keys(keys(), 2).group, 0);
}

#[test]
fn the_group_goes_round_as_many_layouts_as_there_are() {
    for groups in 1..=4 {
        let mut keyboard = using(Modifiers::new(groups));
        let round = [(); 4].map(|()| keyboard.next_group().group);
        assert_eq!(round, [1, 2, 3, 4].map(|n| n % groups), "{groups}");
    }
}

#[test]
fn a_key_is_a_modifier_in_the_layouts_that_make_it_one() {
    let mut keys = with(LEVEL3, Action::Set(MOD5));
    keys.add(A, vec![vec![], vec![Action::Latch(MOD5)]]);
    let mut keyboard = using(keys);
    assert!(keyboard.is_modifier(LEVEL3) && !keyboard.is_modifier(A));
    keyboard.next_group();
    assert!(keyboard.is_modifier(A));
}

#[test]
fn a_key_does_what_it_does_on_the_level_in_use() {
    // Both Shifts together are Caps Lock, as in Neo.
    let mut keys = Modifiers::new(1);
    for code in [LEFTSHIFT, RIGHTSHIFT] {
        keys.add(code, vec![vec![Action::Set(SHIFT), Action::Lock(LOCK)]]);
    }
    let mut keyboard = using(keys);
    keyboard.key(LEFTSHIFT, true);
    assert_eq!(
        (keyboard.mods().depressed, keyboard.mods().locked),
        (SHIFT, 0)
    );
    let both = keyboard.key(RIGHTSHIFT, true).unwrap();
    assert_eq!((both.depressed, both.locked), (SHIFT | LOCK, LOCK));
    keyboard.key(RIGHTSHIFT, false);
    keyboard.key(LEFTSHIFT, false);
    assert_eq!(
        (keyboard.mods().depressed, keyboard.mods().locked),
        (0, LOCK)
    );
}

#[test]
fn the_level_is_the_one_xkbcommon_has_for_as_many() {
    for (levels, mods, at) in [
        (1, SHIFT | MOD5, 0),
        (2, MOD5, 0),
        (2, SHIFT | LOCK, 1),
        (3, SHIFT, 1),
        (3, SHIFT | MOD5, 2),
        (4, SHIFT | MOD5, 3),
        (4, MOD3, 0),
        (8, MOD3, 4),
        (8, SHIFT | MOD5 | MOD3, 7),
    ] {
        assert_eq!(level(levels, mods), at, "{levels} levels, {mods:#x}");
    }
}
