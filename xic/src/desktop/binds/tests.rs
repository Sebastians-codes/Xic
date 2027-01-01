use layout::Size;

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::input::bindings::Spawn;
use crate::server::{About, ClientId, Order, WindowRef, Wish, app_hash};
use crate::shell::XdgId;

const CTRL: u32 = 0x04;
const ALT: u32 = 0x08;
const MOD: u32 = 0x40;
const T: u32 = 20;
const X: u32 = 45;
const F5: u32 = 63;

fn desktop(binds: &str) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 2,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }), 0);
    set(&mut desktop, "binds", binds);
    desktop
}

fn set(desktop: &mut Desktop, name: &str, value: &str) {
    let change = desktop.read_setting(name, value).unwrap();
    desktop.change(change);
}

fn send(desktop: &mut Desktop, event: Event, seconds: u64) {
    desktop.handle(event, Duration::from_secs(seconds));
}

/// Presses a key at a time; whether a client got it.
fn chord_at(desktop: &mut Desktop, mask: u32, code: u32, seconds: u64) -> bool {
    desktop.take_orders(&mut Vec::new());
    send(desktop, Event::Modifiers(mask), seconds);
    for pressed in [true, false] {
        send(desktop, Event::Key { code, pressed }, seconds);
    }
    send(desktop, Event::Modifiers(0), seconds);
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    let keys = orders.iter().filter(|o| matches!(o, Order::Key { .. }));
    match keys.count() {
        0 => false,
        2 => true,
        other => panic!("{other} of a press and its release: {orders:?}"),
    }
}

fn chord(desktop: &mut Desktop, mask: u32, code: u32) -> bool {
    chord_at(desktop, mask, code, 0)
}

fn windows(desktop: &Desktop) -> usize {
    let layout = desktop.layout();
    let columns = layout.workspaces().iter().flat_map(|w| w.columns());
    columns.count()
}

fn spawns(desktop: &mut Desktop) -> Vec<Spawn> {
    let mut spawns = Vec::new();
    desktop.take_spawns(&mut spawns);
    spawns
}

fn told(outcome: Outcome) -> Option<Caught> {
    let (key, does) = (None, "");
    Some(Caught { key, does, outcome })
}

fn caught(key: &str, does: &'static str) -> Option<Caught> {
    Some(Caught {
        key: Some(Shortcut::parse(key).unwrap()),
        does,
        outcome: Outcome::Fits,
    })
}

#[test]
fn the_copies_open_once_and_go_again() {
    let mut desktop = desktop("none");
    assert!(!chord(&mut desktop, MOD, key::C));
    assert_eq!(spawns(&mut desktop), [Spawn::Copies]);
    let window = WindowRef {
        client: ClientId::made(1),
        xdg: XdgId::made(1),
    };
    let about = About {
        app: app_hash(crate::config::COPIES_APP),
        size: (400, 300),
        ..About::default()
    };
    let wish = Wish::Mapped {
        window,
        fullscreen: false,
        settle: false,
        about,
    };
    desktop.wish(wish, Duration::ZERO);
    let open = desktop.clients.window(window);
    assert!(open.is_some() && desktop.layout().focus() == open);
    // Left for another window, it is gone to and not opened again.
    chord(&mut desktop, MOD, key::H);
    assert_ne!(desktop.layout().focus(), open);
    let closes = |desktop: &mut Desktop| {
        send(desktop, Event::Modifiers(MOD), 0);
        for pressed in [true, false] {
            let code = key::C;
            send(desktop, Event::Key { code, pressed }, 0);
        }
        let mut orders = Vec::new();
        desktop.take_orders(&mut orders);
        orders.contains(&Order::Close(window))
    };
    assert!(!closes(&mut desktop));
    assert_eq!(desktop.layout().focus(), open);
    assert!(closes(&mut desktop));
    assert!(spawns(&mut desktop).is_empty());
}

#[test]
fn a_key_does_what_the_user_has_it_do_and_one_given_up_is_the_programs() {
    let mut desktop = desktop("Mod+X=close Mod+Q=none Mod+H=lock");
    assert!(!chord(&mut desktop, MOD, X));
    assert_eq!(windows(&desktop), 1);
    assert!(chord(&mut desktop, MOD, key::Q));
    assert_eq!(windows(&desktop), 1);
    assert!(!chord(&mut desktop, MOD, key::H));
    assert_eq!(spawns(&mut desktop), [Spawn::Lock]);
    // Nothing else is another.
    assert!(!chord(&mut desktop, MOD, key::W));
    assert_eq!(spawns(&mut desktop), [Spawn::Wallpaper]);
    set(&mut desktop, "binds", "none");
    assert!(chord(&mut desktop, MOD, X));
    assert!(!chord(&mut desktop, MOD, key::Q));
    assert_eq!(windows(&desktop), 0);
}

#[test]
fn a_change_goes_before_a_key_with_a_setting_and_that_before_one_given_up() {
    let mut desktop = desktop("Mod+Q=none Num1=close");
    set(&mut desktop, "shell-keys", "Mod+Q F5");
    chord(&mut desktop, MOD, key::Q);
    assert_eq!(windows(&desktop), 2);
    let q = Shortcut::parse("Mod+Q").unwrap();
    assert_eq!(desktop.take_shell_keys(), [q]);
    set(&mut desktop, "binds", "F5=close Ctrl+Alt+T=shell");
    chord(&mut desktop, 0, F5);
    chord(&mut desktop, CTRL | ALT, T);
    assert_eq!(windows(&desktop), 1);
    let t = Shortcut::parse("Ctrl+Alt+T").unwrap();
    assert_eq!(desktop.take_shell_keys(), [t]);
}

#[test]
fn behind_the_lock_a_changed_key_does_only_what_any_does_there() {
    let mut desktop = desktop("F5=mute Mod+X=close VolumeUp=none");
    desktop.set_locked(true);
    assert!(!chord(&mut desktop, 0, F5));
    assert_eq!(spawns(&mut desktop), [Spawn::Mute]);
    assert!(chord(&mut desktop, MOD, X));
    assert!(chord(&mut desktop, 0, key::VOLUME_UP));
    assert_eq!((windows(&desktop), spawns(&mut desktop).len()), (2, 0));
}

#[test]
fn the_key_waited_for_is_told_with_what_it_does_and_does_nothing() {
    let mut desktop = desktop("Mod+X=close");
    for (mask, code, key, does) in [
        (MOD, key::Q, "Mod+Q", "close"),
        (MOD, X, "Mod+X", "close"),
        (0, F5, "F5", ""),
        (MOD, key::ESC, "Mod+Esc", "power-menu"),
        (0, key::VOLUME_UP, "VolumeUp", "volume-up"),
        (ALT, key::TAB, "Alt+Tab", "switch-window"),
        (MOD | 1, key::R, "Mod+Shift+R", "record-key"),
    ] {
        desktop.wait_for_key(true);
        assert!(!chord(&mut desktop, mask, code), "{key}");
        assert_eq!(desktop.take_caught(), caught(key, does));
    }
    assert_eq!((windows(&desktop), spawns(&mut desktop).len()), (2, 0));
    // One key, and then they do what they do.
    chord(&mut desktop, MOD, key::Q);
    assert_eq!((windows(&desktop), desktop.take_caught()), (1, None));
}

#[test]
fn what_no_shortcut_can_be_is_said_and_the_ways_out_stay() {
    let mut desktop = desktop("none");
    desktop.wait_for_key(true);
    chord(&mut desktop, 0, X);
    let typed = desktop.take_caught().unwrap();
    assert_eq!(
        (typed.key.unwrap().code, typed.outcome),
        (X, Outcome::Types)
    );
    desktop.wait_for_key(true);
    chord(&mut desktop, MOD, 240);
    assert_eq!(desktop.take_caught(), told(Outcome::Nameless));
    desktop.wait_for_key(true);
    chord(&mut desktop, CTRL | ALT, key::BACKSPACE);
    assert!(desktop.wants_to_quit());
    assert_eq!(desktop.take_caught(), None);
}

#[test]
fn waiting_ends_with_esc_the_time_the_lock_or_the_shell_s_word() {
    let mut desktop = desktop("none");
    let given_up = told(Outcome::GivenUp);
    desktop.wait_for_key(false);
    assert_eq!(desktop.take_caught(), None, "none was waited for");

    desktop.wait_for_key(true);
    assert!(!chord(&mut desktop, 0, key::ESC));
    assert_eq!(desktop.take_caught(), given_up);

    desktop.wait_for_key(true);
    desktop.wait_for_key(false);
    assert_eq!(desktop.take_caught(), given_up);

    desktop.wait_for_key(true);
    let until = desktop.keys.due().unwrap();
    assert_eq!(desktop.deadline(), Some(until));
    desktop.set_time(until);
    desktop.timeout();
    assert_eq!(desktop.take_caught(), given_up);
    assert_eq!(desktop.keys.due(), None);
    assert!(chord_at(&mut desktop, 0, X, 11));
}

#[test]
fn no_key_is_told_behind_the_lock() {
    let mut desktop = desktop("none");
    desktop.wait_for_key(true);
    desktop.set_locked(true);
    assert_eq!(desktop.take_caught(), told(Outcome::GivenUp));
    assert!(chord(&mut desktop, 0, X), "the locker's");
    assert_eq!(desktop.take_caught(), None);
    // Nor when it is asked for there.
    desktop.wait_for_key(true);
    assert_eq!(desktop.take_caught(), told(Outcome::GivenUp));
    assert!(chord(&mut desktop, 0, X));
    assert_eq!(desktop.take_caught(), None);
}

#[test]
fn super_let_go_of_alone_opens_nothing_while_a_key_is_waited_for() {
    let mut desktop = desktop("none");
    let tap = |desktop: &mut Desktop| {
        for (pressed, mask) in [(true, MOD), (false, 0)] {
            let code = key::LEFT_META;
            send(desktop, Event::Key { code, pressed }, 0);
            send(desktop, Event::Modifiers(mask), 0);
        }
        spawns(desktop)
    };
    desktop.wait_for_key(true);
    assert_eq!(tap(&mut desktop), []);
    assert!(desktop.keys.waiting(), "a modifier is no key");
    desktop.wait_for_key(false);
    assert_eq!(tap(&mut desktop), [Spawn::Launcher]);
}
