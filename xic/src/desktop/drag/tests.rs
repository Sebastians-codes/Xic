use std::time::Duration;

use layout::{Rect, Size};

use super::super::Desktop;
use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::desktop::grab::{LEFT, RIGHT};
use crate::input::bindings::key;
use crate::input::touchpad::Gesture;

const LOGO: u32 = 0x40;
const SIZE: Size = Size { w: 1000, h: 600 };

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(SIZE));
    desktop
}

fn send(desktop: &mut Desktop, event: Event) {
    desktop.handle(event, Duration::from_secs(1));
}

fn pointer(desktop: &mut Desktop, x: i32, y: i32) {
    send(desktop, Event::Pointer { x, y });
}

fn button(desktop: &mut Desktop, code: u32, pressed: bool) {
    send(desktop, Event::Button { code, pressed });
}

fn focused(desktop: &Desktop) -> (WindowId, Rect) {
    let window = desktop.layout().focus().expect("a window");
    (window, rect(desktop, window))
}

fn rect(desktop: &Desktop, window: WindowId) -> Rect {
    desktop.layout().placement(window).expect("placed").rect
}

/// `Mod` held, the pointer by the right side of the focused window, the
/// button down: what was pressed.
fn grabbed(desktop: &mut Desktop) -> (WindowId, Rect) {
    let (window, r) = focused(desktop);
    send(desktop, Event::Modifiers(LOGO));
    pointer(desktop, r.loc.x + r.size.w - 10, r.loc.y + 10);
    button(desktop, RIGHT, true);
    (window, r)
}

#[test]
fn mod_and_the_right_button_resize_the_tile_one_change_a_picture() {
    let mut desktop = desktop(1);
    let (window, before) = grabbed(&mut desktop);
    assert!(desktop.drag_cursor().is_some());
    let (x, y) = (before.loc.x + before.size.w - 10, before.loc.y + 10);
    let applied = desktop.applied();
    for dx in 1..=80 {
        pointer(&mut desktop, x - dx, y);
    }
    // The first motion past the threshold, and nothing more until a frame.
    assert_eq!(desktop.applied(), applied + 1);
    assert!(desktop.animating(), "a frame is asked for");
    send(&mut desktop, Event::Frame);
    assert_eq!(rect(&desktop, window).size.w, before.size.w - 80);
    button(&mut desktop, RIGHT, false);
    assert_eq!(desktop.drag_cursor(), None);
}

#[test]
fn a_click_without_motion_only_focuses() {
    let mut desktop = desktop(2);
    let (first, _) = focused(&desktop);
    let sizes: Vec<_> = windows(&desktop);
    grabbed(&mut desktop);
    button(&mut desktop, RIGHT, false);
    assert_eq!(windows(&desktop), sizes);
    assert_eq!(focused(&desktop).0, first);
}

fn windows(desktop: &Desktop) -> Vec<Rect> {
    let layout = desktop.layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    let all = current.columns().iter().flat_map(|c| c.windows());
    all.map(|&w| rect(desktop, w)).collect()
}

#[test]
fn the_press_and_release_are_the_drags_alone() {
    let mut desktop = desktop(1);
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    orders.clear();
    grabbed(&mut desktop);
    button(&mut desktop, LEFT, true);
    button(&mut desktop, LEFT, false);
    button(&mut desktop, RIGHT, false);
    desktop.take_orders(&mut orders);
    let buttons = orders.iter().any(|o| matches!(o, Order::Button { .. }));
    assert!(!buttons, "{orders:?}");
}

#[test]
fn accepts_mod_alone_and_rejects_other_modifiers() {
    for (mask, drags) in [(LOGO, true), (LOGO | 0x01, false), (0, false)] {
        let mut desktop = desktop(1);
        let (_, r) = focused(&desktop);
        send(&mut desktop, Event::Modifiers(mask));
        pointer(&mut desktop, r.loc.x + 10, r.loc.y + 10);
        button(&mut desktop, RIGHT, true);
        assert_eq!(desktop.drag_cursor().is_some(), drags, "{mask:#x}");
    }
}

#[test]
fn a_double_click_gives_the_default_width_back() {
    let mut desktop = desktop(1);
    let (window, before) = grabbed(&mut desktop);
    pointer(&mut desktop, before.loc.x + 100, before.loc.y + 10);
    button(&mut desktop, RIGHT, false);
    assert!(rect(&desktop, window).size.w < before.size.w);
    for _ in 0..2 {
        grabbed(&mut desktop);
        button(&mut desktop, RIGHT, false);
    }
    assert_eq!(rect(&desktop, window).size.w, before.size.w);
}

#[test]
fn escape_locking_fullscreen_and_closing_end_a_drag() {
    let ends: [fn(&mut Desktop, WindowId); 4] = [
        |desktop, _| {
            let pressed = true;
            send(
                desktop,
                Event::Key {
                    code: key::ESC,
                    pressed,
                },
            );
        },
        |desktop, _| desktop.set_locked(true),
        |desktop, window| desktop.apply(Action::SetFullscreen { window, on: true }),
        |desktop, window| desktop.apply(Action::CloseWindow(window)),
    ];
    for (at, end) in ends.into_iter().enumerate() {
        let mut desktop = desktop(2);
        let (window, _) = grabbed(&mut desktop);
        end(&mut desktop, window);
        assert_eq!(desktop.drag_cursor(), None, "{at}");
        let mut orders = Vec::new();
        desktop.take_orders(&mut orders);
        orders.clear();
        button(&mut desktop, RIGHT, false);
        desktop.take_orders(&mut orders);
        let buttons = orders.iter().any(|o| matches!(o, Order::Button { .. }));
        assert!(!buttons, "{at}: {orders:?}");
    }
}

/// `Mod` held, the focused tile taken by the left button and dragged to `x`.
fn carried(desktop: &mut Desktop, x: i32) -> WindowId {
    let (window, r) = focused(desktop);
    send(desktop, Event::Modifiers(LOGO));
    pointer(desktop, r.loc.x + 10, r.loc.y + 10);
    button(desktop, LEFT, true);
    pointer(desktop, x, r.loc.y + 100);
    send(desktop, Event::Frame);
    assert_eq!(desktop.layout().carried(), Some(window));
    window
}

#[test]
fn mod_and_the_left_button_carry_a_tile_to_another_place() {
    let mut desktop = desktop(2);
    let tiles = windows(&desktop);
    let window = carried(&mut desktop, tiles[0].loc.x + 20);
    assert_eq!(windows(&desktop).len(), 1);
    button(&mut desktop, LEFT, false);
    assert_eq!(desktop.layout().carried(), None);
    assert_eq!(windows(&desktop).len(), 2);
    let layout = desktop.layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    assert_eq!(current.columns()[0].windows(), [window]);
}

#[test]
fn a_tile_held_still_at_the_side_scrolls_with_nothing_else_drawing() {
    let mut desktop = desktop(5);
    // At rest, so that the strip is where its windows are.
    desktop.handle(Event::Frame, Duration::from_secs(10));
    carried(&mut desktop, 5);
    assert!(desktop.layout().carry_edge().is_some());
    let due = desktop.deadline().expect("a time to scroll at");
    let applied = desktop.applied();
    desktop.set_time(due);
    desktop.timeout();
    assert_eq!(desktop.applied(), applied + 1);
    assert!(desktop.dirty());
}

#[test]
fn a_carried_tile_goes_back_on_escape_and_stays_a_float_on_mod_v() {
    for keep in [false, true] {
        let mut desktop = desktop(2);
        let tiles = windows(&desktop);
        let window = carried(&mut desktop, tiles[0].loc.x + 2);
        let code = if keep { key::V } else { key::ESC };
        send(
            &mut desktop,
            Event::Key {
                code,
                pressed: true,
            },
        );
        assert_eq!(desktop.layout().carried(), None);
        button(&mut desktop, LEFT, false);
        assert_eq!(desktop.layout().is_floating(window), keep);
        if !keep {
            assert_eq!(windows(&desktop), tiles);
        }
    }
}

/// The focused window held by the left button at `to`, `Mod` up again.
fn pulled(desktop: &mut Desktop, to: (i32, i32)) -> WindowId {
    let (window, r) = focused(desktop);
    send(desktop, Event::Modifiers(LOGO));
    pointer(desktop, r.loc.x + 100, r.loc.y + 100);
    button(desktop, LEFT, true);
    pointer(desktop, to.0, to.1);
    send(desktop, Event::Frame);
    window
}

#[test]
fn a_window_let_go_of_at_an_edge_takes_that_part_of_the_screen() {
    let edges = [
        ((500, 0), Rect::new(4, 4, 992, 592)),
        ((0, 300), Rect::new(4, 4, 494, 592)),
        ((999, 300), Rect::new(502, 4, 494, 592)),
    ];
    for (to, part) in edges {
        for float in [false, true] {
            let mut desktop = desktop(2);
            if float {
                desktop.apply(Action::ToggleFloating);
            }
            let (_, before) = focused(&desktop);
            let window = pulled(&mut desktop, to);
            assert_eq!(desktop.layout().drop_hint(), Some(part));
            button(&mut desktop, LEFT, false);
            let rests = desktop.layout().resting(window);
            assert_eq!(rests, Some(part), "{to:?} {float}");
            assert_eq!(desktop.layout().is_floating(window), float);
            assert_eq!(desktop.layout().drop_hint(), None);
            // Pulled off again a float has its own size.
            pulled(&mut desktop, (500, 300));
            button(&mut desktop, LEFT, false);
            assert!(!float || rect(&desktop, window).size == before.size);
        }
    }
}

#[test]
fn escape_at_an_edge_puts_nothing_there() {
    for float in [false, true] {
        let mut desktop = desktop(2);
        if float {
            desktop.apply(Action::ToggleFloating);
        }
        let (_, before) = focused(&desktop);
        let window = pulled(&mut desktop, (500, 0));
        let (code, pressed) = (key::ESC, true);
        send(&mut desktop, Event::Key { code, pressed });
        assert_eq!(desktop.layout().drop_hint(), None);
        button(&mut desktop, LEFT, false);
        assert_eq!(rect(&desktop, window).size, before.size);
    }
}

fn gesture(desktop: &mut Desktop, gesture: Gesture) {
    send(desktop, Event::Gesture(gesture));
}

fn swipe(desktop: &mut Desktop, fingers: u32, toward: [f64; 2]) {
    gesture(desktop, Gesture::SwipeBegin { fingers, toward });
    gesture(desktop, Gesture::SwipeUpdate(toward));
}

fn lift(desktop: &mut Desktop) {
    let (velocity, cancelled) = ([0.0; 2], false);
    gesture(
        desktop,
        Gesture::SwipeEnd {
            velocity,
            cancelled,
        },
    );
}

#[test]
fn fingers_do_nothing_while_the_pointer_drags_a_window() {
    for toward in [[-200.0, 0.0], [0.0, -200.0]] {
        let mut desktop = desktop(2);
        desktop.handle(Event::Frame, Duration::from_secs(10));
        let tiles = windows(&desktop);
        let window = carried(&mut desktop, tiles[0].loc.x + 2);
        let shown = desktop.layout().current_workspace();
        let applied = desktop.applied();
        swipe(&mut desktop, 3, toward);
        assert!(!desktop.holds_fingers());
        send(&mut desktop, Event::Frame);
        lift(&mut desktop);
        assert_eq!(desktop.applied(), applied, "{toward:?}");
        assert_eq!(desktop.layout().carried(), Some(window));
        button(&mut desktop, LEFT, false);
        assert_eq!(desktop.drag_cursor(), None);
        assert_eq!(desktop.layout().current_workspace(), shown);
        assert_eq!(windows(&desktop).len(), 2);
        // The next swipe, with nothing dragged, is followed again.
        swipe(&mut desktop, 3, toward);
        assert!(desktop.holds_fingers());
    }
}

#[test]
fn a_drag_ends_the_swipe_under_way() {
    for toward in [[-4.0, 0.0], [0.0, -4.0]] {
        let mut desktop = desktop(3);
        desktop.handle(Event::Frame, Duration::from_secs(10));
        let shown = desktop.layout().current_workspace();
        swipe(&mut desktop, 3, toward);
        assert!(desktop.holds_fingers());
        // The picture shows the fingers' way.
        send(&mut desktop, Event::Frame);
        let (window, before) = grabbed(&mut desktop);
        assert!(!desktop.holds_fingers(), "{toward:?}");
        assert!(desktop.drag_cursor().is_some());
        // The fingers go on, unheard.
        let applied = desktop.applied();
        gesture(&mut desktop, Gesture::SwipeUpdate(toward));
        lift(&mut desktop);
        assert_eq!(desktop.applied(), applied);
        let at = before.loc.x + before.size.w - 10;
        pointer(&mut desktop, at - 80, before.loc.y + 10);
        send(&mut desktop, Event::Frame);
        assert_eq!(rect(&desktop, window).size.w, before.size.w - 80);
        button(&mut desktop, RIGHT, false);
        assert_eq!(desktop.drag_cursor(), None);
        assert_eq!(desktop.layout().current_workspace(), shown);
        assert_eq!(windows(&desktop).len(), 3);
    }
}

#[test]
fn a_clients_gesture_is_cancelled_by_a_drag_and_none_begins_during_one() {
    let mut desktop = desktop(1);
    let mut orders = Vec::new();
    swipe(&mut desktop, 4, [20.0, 0.0]);
    desktop.take_orders(&mut orders);
    orders.clear();
    grabbed(&mut desktop);
    desktop.take_orders(&mut orders);
    let cancelled = |o: &Order| {
        matches!(
            o,
            Order::Gesture(Gesture::SwipeEnd {
                cancelled: true,
                ..
            })
        )
    };
    assert!(orders.iter().any(cancelled), "{orders:?}");
    orders.clear();
    lift(&mut desktop);
    swipe(&mut desktop, 4, [20.0, 0.0]);
    gesture(&mut desktop, Gesture::PinchBegin);
    desktop.take_orders(&mut orders);
    let begun = |o: &Order| {
        matches!(
            o,
            Order::Gesture(Gesture::SwipeBegin { .. } | Gesture::PinchBegin)
        )
    };
    assert!(!orders.iter().any(begun), "{orders:?}");
}
mod grown;
mod overview;

#[test]
fn mod_v_while_a_float_moves_ends_the_drag_and_docks_it() {
    let mut desktop = desktop(1);
    send(&mut desktop, Event::Modifiers(LOGO));
    let v = |desktop: &mut Desktop| {
        for pressed in [true, false] {
            let code = key::V;
            send(desktop, Event::Key { code, pressed });
        }
    };
    v(&mut desktop);
    let (window, float) = focused(&desktop);
    pointer(&mut desktop, float.loc.x + 10, float.loc.y + 10);
    button(&mut desktop, LEFT, true);
    pointer(&mut desktop, float.loc.x + 40, float.loc.y + 30);
    send(&mut desktop, Event::Frame);
    v(&mut desktop);
    assert_eq!(desktop.drag_cursor(), None);
    pointer(&mut desktop, float.loc.x + 90, float.loc.y + 60);
    send(&mut desktop, Event::Frame);
    button(&mut desktop, LEFT, false);
    assert!(!desktop.layout().is_floating(window));
    v(&mut desktop);
    assert_eq!(rect(&desktop, window).size, float.size);
}
