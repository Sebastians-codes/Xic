use layout::Size;

use super::*;
use crate::desktop::Options;
use crate::desktop::picker::LEFT_BUTTON;
use crate::input::bindings::key;
use crate::input::touchpad::Gesture;

const SHIFT: u32 = 0x01;
const LOGO: u32 = 0x40;

fn send(desktop: &mut Desktop, event: Event) -> (Vec<Shot>, Vec<Order>) {
    desktop.handle(event, Duration::ZERO);
    let (mut shots, mut orders) = (Vec::new(), Vec::new());
    desktop.take_shots(&mut shots);
    desktop.take_orders(&mut orders);
    (shots, orders)
}

fn key(desktop: &mut Desktop, code: u32, pressed: bool) -> (Vec<Shot>, Vec<Order>) {
    send(desktop, Event::Key { code, pressed })
}

/// A desktop of one demo window.
fn desktop() -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 1,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    desktop
}

/// With the picker open.
fn open() -> Desktop {
    let mut desktop = desktop();
    assert_eq!(key(&mut desktop, key::PRINT, true).0, [Shot::Freeze]);
    key(&mut desktop, key::PRINT, false);
    assert!(desktop.picking());
    desktop
}

fn is_input(order: &Order) -> bool {
    matches!(
        order,
        Order::Key { pressed: true, .. }
            | Order::Button { pressed: true, .. }
            | Order::Axis { .. }
            | Order::Modifiers { .. }
    )
}

#[test]
fn print_takes_the_keys_and_buttons_held_from_the_clients() {
    let mut desktop = desktop();
    let (_, orders) = key(&mut desktop, key::PRINT, true);
    for wanted in [
        Order::ReleaseHolds,
        Order::ReleaseKeys,
        Order::ReleaseButtons,
    ] {
        assert!(orders.contains(&wanted), "{wanted:?}");
    }
}

#[test]
fn no_client_hears_of_input_while_picking() {
    let mut desktop = open();
    let state = Event::ModifierState {
        depressed: 4,
        latched: 0,
        locked: 2,
        group: 1,
    };
    let events = [
        Event::Key {
            code: key::Q,
            pressed: true,
        },
        Event::Modifiers(SHIFT),
        state,
        Event::Pointer { x: 5, y: 5 },
        Event::Button {
            code: 0x112,
            pressed: true,
        },
        Event::Axis {
            horizontal: false,
            value: 1,
            v120: 1,
            finger: false,
        },
    ];
    for event in events {
        let (_, orders) = send(&mut desktop, event);
        assert!(!orders.iter().any(is_input), "{event:?}: {orders:?}");
    }
    // What went down for the picker does not come up for a client.
    assert_eq!(key(&mut desktop, key::Q, false).1, []);
    // Closed, they hear what the modifiers are by now.
    let (shots, orders) = key(&mut desktop, key::ESC, true);
    assert_eq!(shots, [Shot::Drop]);
    let modifiers = Order::Modifiers {
        depressed: 4,
        latched: 0,
        locked: 2,
        group: 1,
    };
    assert_eq!(orders, [modifiers]);
    assert!(!desktop.picking());
}

#[test]
fn binds_do_nothing_while_picking_but_those_a_locked_screen_has() {
    let mut desktop = open();
    let before = desktop.layout().focus();
    assert!(before.is_some());
    send(&mut desktop, Event::Modifiers(LOGO));
    key(&mut desktop, key::Q, true);
    assert_eq!(
        desktop.layout().focus(),
        before,
        "the window was not closed"
    );
    let mut desktop = open();
    key(&mut desktop, key::VOLUME_UP, true);
    let mut spawns = Vec::new();
    desktop.take_spawns(&mut spawns);
    assert_eq!(spawns, [crate::input::bindings::Spawn::VolumeUp]);
    assert!(desktop.picking());
}

#[test]
fn a_click_takes_the_window_and_a_drag_a_region() {
    let mut desktop = open();
    let target = desktop.targets()[0];
    let button = |pressed| Event::Button {
        code: LEFT_BUTTON,
        pressed,
    };
    let Point { x, y } = target.rect.loc;
    send(&mut desktop, Event::Pointer { x: x + 9, y: y + 9 });
    assert_eq!(desktop.marked(), Some(Marked::Window(target)));
    assert!(desktop.target(target.window).is_some());
    send(&mut desktop, button(true));
    let (shots, _) = send(&mut desktop, button(false));
    assert_eq!(shots, [Shot::Take(Taken::Window(target.window))]);

    let mut desktop = open();
    send(&mut desktop, Event::Pointer { x: 10, y: 10 });
    send(&mut desktop, button(true));
    send(&mut desktop, Event::Pointer { x: 29, y: 19 });
    let (shots, _) = send(&mut desktop, button(false));
    let region = Taken::Region {
        monitor: crate::desktop::OWN,
        rect: layout::Rect::new(10, 10, 20, 10),
    };
    assert_eq!(shots, [Shot::Take(region)]);
}

#[test]
fn a_window_that_floats_is_taken_rather_than_the_tile_under_it() {
    let mut desktop = Desktop::new(Options {
        demo: 2,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    let floating = desktop.layout().focus().unwrap();
    send(&mut desktop, Event::Modifiers(LOGO));
    key(&mut desktop, key::V, true);
    key(&mut desktop, key::V, false);
    send(&mut desktop, Event::Modifiers(0));
    key(&mut desktop, key::PRINT, true);
    let Rect { loc, size } = desktop.layout().drawn(floating).unwrap();
    let (x, y) = (loc.x + size.w / 2, loc.y + size.h / 2);
    let at = |t: &&Target| t.rect.intersects(&Rect::new(x, y, 1, 1));
    assert_eq!(desktop.targets().iter().filter(at).count(), 2, "one over");
    send(&mut desktop, Event::Pointer { x, y });
    let Some(Marked::Window(marked)) = desktop.marked() else {
        panic!("nothing is marked");
    };
    assert_eq!(desktop.target(marked.window), Some(floating));
}

#[test]
fn shift_print_takes_the_focused_monitor_and_opens_nothing() {
    let mut desktop = desktop();
    send(&mut desktop, Event::Modifiers(SHIFT));
    let (shots, _) = key(&mut desktop, key::PRINT, true);
    let taken = Shot::Take(Taken::Monitor(crate::desktop::OWN));
    assert_eq!(shots, [taken]);
    assert!(!desktop.picking());
}

#[test]
fn nothing_is_picked_while_locked_nor_goes_on_once_it_locks() {
    let mut desktop = open();
    desktop.set_locked(true);
    assert!(!desktop.picking());
    let mut shots = Vec::new();
    desktop.take_shots(&mut shots);
    assert_eq!(shots, [Shot::Drop]);
    for mask in [0, SHIFT] {
        send(&mut desktop, Event::Modifiers(mask));
        assert_eq!(key(&mut desktop, key::PRINT, true).0, []);
    }
}

#[test]
fn other_monitors_or_a_lost_keyboard_end_the_picking() {
    let mut desktop = open();
    send(&mut desktop, Event::Resized(Size { w: 800, h: 600 }));
    desktop.set_locked(false);
    assert!(!desktop.picking());
    let mut desktop = open();
    assert_eq!(send(&mut desktop, Event::FocusLost).0, [Shot::Drop]);
}

#[test]
fn a_flash_and_the_dimming_end_by_themselves() {
    let mut desktop = desktop();
    desktop.set_animations(true);
    let frame = |desktop: &mut Desktop, ms| {
        desktop.handle(Event::Frame, Duration::from_millis(ms));
    };
    // The demo's window is done opening.
    frame(&mut desktop, 5_000);
    frame(&mut desktop, 10_000);
    assert!(!desktop.animating());
    let at = Duration::from_secs(20);
    desktop.handle(Event::Modifiers(SHIFT), at);
    let print = |pressed| Event::Key {
        code: key::PRINT,
        pressed,
    };
    desktop.handle(print(true), at);
    assert!(
        desktop
            .flash(crate::desktop::OWN)
            .is_some_and(|left| left > 0.9)
    );
    assert!(desktop.animating());
    frame(&mut desktop, 20_300);
    assert!(!desktop.animating());
    assert_eq!(desktop.flash(crate::desktop::OWN), None);
    desktop.handle(print(false), at);
    desktop.handle(Event::Modifiers(0), at);
    desktop.handle(print(true), at);
    assert!(desktop.dimmed() < 0.1);
    frame(&mut desktop, 20_300);
    assert!(!desktop.animating());
    assert!((desktop.dimmed() - 1.0).abs() < f32::EPSILON);
}

/// Its keys and buttons are the picker's from then on, so the drag would
/// never hear of its end.
#[test]
fn print_ends_a_drag() {
    let mut desktop = desktop();
    send(&mut desktop, Event::Modifiers(LOGO));
    send(&mut desktop, Event::Pointer { x: 500, y: 300 });
    let left = |pressed| Event::Button {
        code: LEFT_BUTTON,
        pressed,
    };
    send(&mut desktop, left(true));
    assert!(desktop.drag_cursor().is_some());
    send(&mut desktop, Event::Modifiers(0));
    key(&mut desktop, key::PRINT, true);
    assert!(desktop.picking() && desktop.drag_cursor().is_none());
}

const PINCH_ENDS: Gesture = Gesture::PinchEnd { cancelled: true };

/// Otherwise the client would never hear of its end.
#[test]
fn print_ends_a_gesture() {
    let mut desktop = desktop();
    send(&mut desktop, Event::Gesture(Gesture::PinchBegin));
    let (_, orders) = key(&mut desktop, key::PRINT, true);
    assert!(orders.contains(&Order::Gesture(PINCH_ENDS)), "{orders:?}");

    let mut desktop = self::desktop();
    let begin = |fingers| Gesture::SwipeBegin {
        fingers,
        toward: [1.0, 0.0],
    };
    send(&mut desktop, Event::Gesture(begin(3)));
    assert!(desktop.holds_fingers());
    key(&mut desktop, key::PRINT, true);
    assert!(desktop.picking() && !desktop.holds_fingers());
}

#[test]
fn a_gesture_moves_nothing_and_reaches_no_client_while_picking() {
    for fingers in [2, 3] {
        let mut desktop = open();
        let begin = match fingers {
            2 => Gesture::PinchBegin,
            _ => Gesture::SwipeBegin {
                fingers,
                toward: [1.0, 0.0],
            },
        };
        let (_, orders) = send(&mut desktop, Event::Gesture(begin));
        assert_eq!(orders, [], "{fingers}");
        assert!(!desktop.holds_fingers());
    }
}
