use super::*;
use crate::desktop::Options;

const SUPER: u32 = key::LEFT_META;

fn desktop(on: bool) -> Desktop {
    let mut desktop = Desktop::new(Options::default());
    let value = if on { "on" } else { "off" };
    let change = desktop.read_setting("super-launcher", value).unwrap();
    desktop.change(change);
    desktop
}

fn send(desktop: &mut Desktop, event: Event, ms: u64) {
    desktop.handle(event, Duration::from_millis(1000 + ms));
}

fn key_event(code: u32, pressed: bool) -> Event {
    Event::Key { code, pressed }
}

fn launched(desktop: &mut Desktop) -> bool {
    let mut spawns = Vec::new();
    desktop.take_spawns(&mut spawns);
    spawns == [Spawn::Launcher]
}

/// Super down, what happens then, and Super up `ms` later.
fn with(desktop: &mut Desktop, between: &[Event], ms: u64) -> bool {
    send(desktop, key_event(SUPER, true), 0);
    send(desktop, Event::Modifiers(0x40), 0);
    for &event in between {
        send(desktop, event, 0);
    }
    launched(desktop);
    send(desktop, key_event(SUPER, false), ms);
    send(desktop, Event::Modifiers(0), ms);
    launched(desktop)
}

#[test]
fn accepts_super_alone_unless_it_was_turned_off() {
    assert!(with(&mut Desktop::new(Options::default()), &[], 100));
    assert!(with(&mut desktop(true), &[], 100));
    assert!(!with(&mut desktop(false), &[], 100));
    // The hand rests on the mouse meanwhile.
    let moved = Event::Pointer { x: 5, y: 5 };
    assert!(with(&mut desktop(true), &[moved], 100));
    let mut twice = desktop(true);
    assert!(with(&mut twice, &[], 100) && with(&mut twice, &[], 100));
}

#[test]
fn rejects_super_with_anything_done_meanwhile() {
    let bind = [key_event(key::L, true), key_event(key::L, false)];
    let shift = [key_event(42, true), key_event(42, false)];
    let click = [Event::Button {
        code: 0x110,
        pressed: true,
    }];
    let wheel = [Event::Wheel { down: true }];
    for between in [&bind[..], &shift, &click, &wheel, &[Event::FocusLost]] {
        assert!(!with(&mut desktop(true), between, 100), "{between:?}");
    }
}

#[test]
fn rejects_one_held_long_and_one_among_other_keys() {
    assert!(with(&mut desktop(true), &[], 500));
    assert!(!with(&mut desktop(true), &[], 501));
    // Ctrl was down first.
    let mut desktop = desktop(true);
    send(&mut desktop, Event::Modifiers(0x04), 0);
    assert!(!with(&mut desktop, &[], 100));
    // Another key alone is none.
    send(&mut desktop, key_event(key::LEFT_ALT, true), 0);
    send(&mut desktop, key_event(key::LEFT_ALT, false), 10);
    assert!(!launched(&mut desktop));
}

#[test]
fn a_locked_screen_opens_none() {
    let mut desktop = desktop(true);
    desktop.set_locked(true);
    assert!(!with(&mut desktop, &[], 100));
}

/// Nested, where the host keeps Super for itself.
#[test]
fn alt_is_tapped_where_it_stands_in_for_super() {
    for alt_is_mod in [false, true] {
        let mut tap = Tap {
            on: true,
            down: None,
        };
        let held = Held {
            alt: true,
            ..Held::default()
        };
        let down = key_event(key::LEFT_ALT, true);
        assert!(!tap.heard(down, Held::default(), alt_is_mod, Duration::ZERO));
        let up = key_event(key::LEFT_ALT, false);
        assert_eq!(tap.heard(up, held, alt_is_mod, Duration::ZERO), alt_is_mod);
    }
}
