use super::super::list::with;
use super::*;

fn setting(name: &str, value: &str, default: &str) -> Setting {
    Setting { name: name.into(), value: value.into(), takes: String::new(), shape: "text".into(), default: Some(default.into()), kept: false }
}

fn command(id: u32, name: &str, key: &str) -> Command {
    Command { id, name: name.into(), run: crate::services::commands::Run::Line(name.into()), key: Some(key.into()) }
}

/// With these changes, xic's own settings for a key as they come, a sound on
/// Num1, and Firefox on Mod+B.
fn keys(binds: &str) -> Keys {
    let told = [setting(BINDS, binds, "none"), setting("clip-key", "Mod+Shift+P", "Mod+Shift+P"), setting("record-key", "F9", "Mod+Shift+R")];
    Keys::new(&told, &[(Some(1), "Num1".into(), "Horn".into())], &[command(7, "Firefox", "Mod+B")])
}

fn does(name: &str) -> Who {
    Who::Does(name.into())
}

fn set(name: &str) -> Who {
    Who::Set(name.into())
}

fn to(who: Who, from: &str, to: &str) -> Move {
    Move { who, from: Some(from.into()).filter(|f: &String| !f.is_empty()), to: to.into() }
}

fn key_of(keys: &Keys, who: &Who) -> Option<String> {
    let placed = keys.places().into_iter().find(|(home, _)| does(&home.does) == *who).and_then(|(_, now)| now);
    placed.or_else(|| keys.holders.iter().find(|h| h.who == *who).and_then(|h| h.key.clone()))
}

#[test]
fn a_key_is_of_who_was_given_it_last() {
    let keys = keys("Mod+X=close Mod+Q=none Mod+B=shell");
    for (key, who) in [("Mod+X", Some(does("close"))), ("Mod+Q", None), ("Mod+B", Some(Who::Own(7))), ("Mod+Shift+P", Some(set("clip-key"))), ("Num1", Some(Who::Sound(Some(1)))), ("Mod+V", Some(does("float"))), ("Mod+N", None)] {
        assert_eq!(keys.of(key), who, "{key}");
    }
    assert_eq!(keys.name(&Who::Own(7)), "Firefox");
    assert_eq!(keys.name(&set("clip-key")), "Save a game's last seconds");
    // A command that xic was not told of has no key.
    assert_eq!(super::tests::keys("none").of("Mod+B"), None);
}

#[test]
fn one_that_moves_leaves_its_key_to_programs_and_comes_back() {
    let mut keys = keys("none");
    keys.go(&[to(does("close"), "Mod+Q", "Mod+X")], false);
    assert_eq!(keys.binds(), "Mod+X=close Mod+Q=none");
    assert!(keys.is_changed() && keys.added().is_empty());
    assert_eq!(key_of(&keys, &does("close")).as_deref(), Some("Mod+X"));
    keys.back("Mod+Q", Some("Mod+X"));
    assert_eq!(keys.binds(), "none");
    // Off, and on again.
    keys.off("Mod+Q");
    assert_eq!((keys.binds().as_str(), key_of(&keys, &does("close"))), ("Mod+Q=none", None));
    keys.back("Mod+Q", None);
    assert_eq!(keys.binds(), "none");
}

#[test]
fn two_change_keys_and_one_of_them_put_back_puts_both_back() {
    let mut keys = keys("none");
    let swap = [to(does("close"), "Mod+Q", "Mod+V")];
    assert_eq!(keys.taken(&swap), [("Mod+V".into(), does("float"))]);
    keys.go(&swap, true);
    assert_eq!(keys.binds(), "Mod+V=close Mod+Q=float");
    let swapped = keys.clone();
    keys.back("Mod+Q", Some("Mod+V"));
    assert_eq!(keys.binds(), "none");
    // Or by hand.
    let mut keys = swapped;
    keys.go(&[to(does("float"), "Mod+Q", "Mod+V")], true);
    assert_eq!(keys.binds(), "none");
}

#[test]
fn one_whose_key_is_taken_has_none_until_its_own_is_free() {
    let mut keys = keys("none");
    keys.go(&[to(does("close"), "Mod+Q", "Mod+V")], false);
    assert_eq!((keys.binds().as_str(), key_of(&keys, &does("float"))), ("Mod+V=close Mod+Q=none", None));
    keys.go(&[to(does("close"), "Mod+V", "Mod+X")], false);
    assert_eq!((keys.binds().as_str(), key_of(&keys, &does("float")).as_deref()), ("Mod+Q=none Mod+X=close", Some("Mod+V")));
    // Its own key is free already: it goes back there.
    let mut keys = super::tests::keys("Mod+X=close Mod+Q=none");
    keys.go(&[to(does("terminal"), "Mod+Enter", "Mod+X")], false);
    assert_eq!((keys.binds().as_str(), key_of(&keys, &does("close")).as_deref()), ("Mod+X=terminal Mod+Enter=none", Some("Mod+Q")));
}

/// `Super+H` and `Super+←` both do it.
#[test]
fn of_two_keys_that_do_the_same_each_moves_for_itself() {
    let mut keys = keys("none");
    keys.go(&[to(does("focus-left"), "Mod+H", "Mod+Y")], false);
    assert_eq!((keys.binds().as_str(), keys.of("Mod+Left")), ("Mod+Y=focus-left Mod+H=none", Some(does("focus-left"))));
    keys.go(&[to(does("focus-left"), "Mod+Left", "Mod+Z")], false);
    assert_eq!(keys.binds(), "Mod+Y=focus-left Mod+H=none Mod+Z=focus-left Mod+Left=none");
    assert!(keys.added().is_empty());
    keys.back("Mod+H", Some("Mod+Y"));
    assert_eq!(keys.binds(), "Mod+Z=focus-left Mod+Left=none");
}

#[test]
fn a_command_can_have_a_key_of_xics_and_leaves_it_as_it_was() {
    let mut keys = keys("Mod+B=shell");
    keys.go(&[to(Who::Own(7), "Mod+B", "Mod+Q")], false);
    assert_eq!((keys.binds().as_str(), key_of(&keys, &does("close"))), ("Mod+Q=shell", None));
    let mut gone = keys.clone();
    gone.let_go("Mod+Q");
    assert_eq!((gone.binds().as_str(), gone.of("Mod+Q")), ("none", Some(does("close"))));
    // Close got another key meanwhile: then that one stays free.
    keys.go(&[to(does("close"), "", "Mod+X")], false);
    keys.let_go("Mod+Q");
    assert_eq!(keys.binds(), "Mod+X=close Mod+Q=none");
}

#[test]
fn what_has_a_setting_for_its_key_changes_with_a_bind() {
    let mut taken = keys("none");
    taken.go(&[to(set("clip-key"), "Mod+Shift+P", "Mod+Q")], false);
    assert_eq!((taken.binds().as_str(), key_of(&taken, &set("clip-key")).as_deref()), ("Mod+Q=none", Some("Mod+Q")));
    let mut swapped = keys("none");
    swapped.go(&[to(set("clip-key"), "Mod+Shift+P", "Mod+Q")], true);
    assert_eq!(swapped.binds(), "Mod+Q=none Mod+Shift+P=close");
    assert!(swapped.is_changed());
    swapped.all_back();
    assert_eq!((swapped.binds().as_str(), key_of(&swapped, &set("clip-key")).as_deref()), ("none", Some("Mod+Shift+P")));
    // One whose key is taken goes back to its usual one, if that is free.
    let mut keys = keys("none");
    keys.go(&[to(does("close"), "Mod+Q", "F9")], false);
    assert_eq!(key_of(&keys, &set("record-key")).as_deref(), Some("Mod+Shift+R"));
}

#[test]
fn ten_change_as_one_also_onto_keys_of_their_own() {
    let mut keys = keys("none");
    let all = |held: &str, from: &str| -> Vec<Move> { (1..=10).map(|n| to(does(&format!("workspace-{n}")), &with(from, &(n % 10).to_string()), &with(held, &(n % 10).to_string()))).collect() };
    let swap = all("Mod+Shift", "Mod");
    assert_eq!(keys.taken(&swap).len(), 10);
    keys.go(&swap, true);
    assert_eq!((keys.of("Mod+Shift+3"), keys.of("Mod+0")), (Some(does("workspace-3")), Some(does("move-to-workspace-10"))));
    keys.go(&all("Mod", "Mod+Shift"), true);
    assert_eq!(keys.binds(), "none");
    // Each one further: nine of the keys are their own.
    let next: Vec<Move> = (1..=9).map(|n| to(does(&format!("workspace-{n}")), &format!("Mod+{n}"), &format!("Mod+{}", (n + 1) % 10))).collect();
    assert_eq!(keys.taken(&next), [("Mod+0".into(), does("workspace-10"))]);
    keys.go(&next, false);
    assert_eq!((keys.of("Mod+1"), keys.of("Mod+2"), keys.of("Mod+0")), (None, Some(does("workspace-1")), Some(does("workspace-9"))));
}

#[test]
fn all_put_back_keeps_what_the_user_added() {
    let mut keys = keys("Mod+X=close Mod+Q=none Mod+Y=close VolumeUp=next-song Ctrl+Alt+T=terminal Mod+B=shell Mod+E=none");
    assert_eq!(keys.added().len(), 3, "{:?}", keys.added());
    keys.all_back();
    assert_eq!(keys.binds(), "Mod+Y=close Ctrl+Alt+T=terminal Mod+B=shell Mod+E=none");
    assert!(!keys.is_changed());
}

/// Whatever is done one after the other: what xic is told means the same when
/// it is read again, nothing is on two keys at once that should be on one, and
/// putting all back leaves only what was added.
#[test]
fn what_xic_is_told_is_what_is_shown() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let homes: Vec<String> = list().homes().map(|h| h.key.clone()).collect();
    let more = ["Mod+X", "Mod+Y", "F9", "F6", "Num1", "Num2", "Mod+B", "Ctrl+Alt+T", "Mod+Shift+P", "Mod+Shift+R"];
    let all: Vec<&str> = homes.iter().map(String::as_str).chain(more).collect();
    let mut keys = keys("Mod+B=shell");
    for round in 0..4000 {
        let to_key = all[next(all.len())];
        let places = keys.places();
        let (home, now) = places[next(places.len())].clone();
        let holder = keys.holders[next(keys.holders.len())].clone();
        match next(8) {
            0..=2 if Keys::moves(&does(&home.does)) => keys.go(&[Move { who: does(&home.does), from: now, to: to_key.into() }], next(2) == 0),
            3 | 4 => keys.go(&[Move { who: holder.who, from: holder.key, to: to_key.into() }], next(2) == 0),
            5 => keys.back(&home.key, now.as_deref()),
            6 => keys.off(to_key),
            _ => keys.let_go(to_key),
        }
        let value = |who: &Who| keys.holders.iter().find(|h| h.who == *who).and_then(|h| h.key.clone());
        let told = [setting(BINDS, &keys.binds(), "none"), setting("clip-key", value(&set("clip-key")).as_deref().unwrap_or("none"), "Mod+Shift+P"), setting("record-key", value(&set("record-key")).as_deref().unwrap_or("none"), "Mod+Shift+R")];
        let sounds: Vec<Sound> = value(&Who::Sound(Some(1))).map(|key| (Some(1), key, "Horn".into())).into_iter().collect();
        let mut firefox = command(7, "Firefox", "");
        firefox.key = value(&Who::Own(7));
        let again = Keys::new(&told, &sounds, &[firefox]);
        for key in &all {
            assert_eq!(keys.of(key), again.of(key), "round {round}: {key} with {}", keys.binds());
        }
        let mut held: Vec<&String> = keys.holders.iter().filter_map(|h| h.key.as_ref()).collect();
        let count = held.len();
        held.sort();
        held.dedup();
        assert_eq!(held.len(), count, "round {round}: a key of two");
        // What has a setting for its key is only let have one that does nothing.
        for holder in keys.holders.iter().filter(|h| !matches!(h.who, Who::Own(_))) {
            let Some(key) = &holder.key else { continue };
            assert!(list().usual(key).is_none() || keys.changed.contains(&(key.clone(), None)), "round {round}: {key}");
        }
        let mut back = keys.clone();
        back.all_back();
        assert!(!back.is_changed(), "round {round}: {} from {}", back.binds(), keys.binds());
    }
}
