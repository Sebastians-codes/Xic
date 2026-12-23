//! `Mod` and a button on a window: the client is asked for one size at
//! a time and hears nothing of the pointer.

mod client;
#[path = "../wire/tests/counting/mod.rs"]
mod counting;

use client::{Seen, TestClient, Window, screen};
use counting::allocations;
use layout::Rect;
use wire::proto::{xdg_surface, xdg_toplevel};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const LOGO: u32 = 0x40;
const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;
/// Over the only window's 4x4 picture, by its left side: dragged right, it
/// grows narrower.
const HOLD: (i32, i32) = (5, 5);

fn input(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn move_to(server: &mut EventLoop, x: i32) {
    input(server, Event::Pointer { x, y: HOLD.1 });
}

fn button(server: &mut EventLoop, pressed: bool) {
    let code = RIGHT_BUTTON;
    input(server, Event::Button { code, pressed });
}

struct Dragging {
    server: EventLoop,
    c: TestClient,
    window: Window,
    seat: u32,
}

/// One window, held by its right side.
fn dragging() -> Dragging {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    let window = c.open_window(&mut server, s);
    c.acknowledge(window.xdg);
    c.commit(window.surface);
    move_to(&mut server, HOLD.0);
    c.roundtrip(&mut server);
    c.seen.clear();
    input(&mut server, Event::Modifiers(LOGO));
    button(&mut server, true);
    c.roundtrip(&mut server);
    Dragging {
        server,
        c,
        window,
        seat: s.seat,
    }
}

impl Dragging {
    /// Drags to `x` and lets the monitor be due a picture: the widths the
    /// client is asked for meanwhile.
    fn to(&mut self, x: i32) -> Vec<i32> {
        let before = self.widths().len();
        move_to(&mut self.server, x);
        input(&mut self.server, Event::Frame);
        input(&mut self.server, Event::Frame);
        self.c.roundtrip(&mut self.server);
        self.widths().split_off(before)
    }

    fn widths(&self) -> Vec<i32> {
        let shape = |s: &Seen| match s {
            Seen::Shape { object, size, .. } if *object == self.window.toplevel => Some(size.0),
            _ => None,
        };
        self.c.seen.iter().filter_map(shape).collect()
    }

    /// The client draws what it was last asked.
    fn answer(&mut self) -> Vec<i32> {
        self.c.acknowledge(self.window.xdg);
        let before = self.widths().len();
        self.c.commit(self.window.surface);
        self.c.roundtrip(&mut self.server);
        self.widths().split_off(before)
    }
}

#[test]
fn a_client_is_asked_for_one_size_at_a_time() {
    let mut drag = dragging();
    let first = drag.to(HOLD.0 + 100);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(drag.to(HOLD.0 + 200), [] as [i32; 0]);
    assert_eq!(drag.to(HOLD.0 + 300), [] as [i32; 0]);
    // Only the newest size follows the answer.
    assert_eq!(drag.answer(), [first[0] - 200]);
}

#[test]
fn the_end_of_a_drag_tells_the_size_without_waiting() {
    let mut drag = dragging();
    let first = drag.to(HOLD.0 + 100);
    drag.to(HOLD.0 + 200);
    drag.c.seen.clear();
    button(&mut drag.server, false);
    drag.c.roundtrip(&mut drag.server);
    assert_eq!(drag.widths(), [first[0] - 100]);
}

#[test]
fn the_client_hears_neither_the_press_nor_the_motion() {
    let mut drag = dragging();
    assert!(
        drag.c.seen.iter().any(|s| matches!(s, Seen::Unpointed(_))),
        "{:?}",
        drag.c.seen
    );
    drag.to(HOLD.0 + 100);
    let heard = |s: &Seen| matches!(s, Seen::Motion(..) | Seen::Button { .. });
    assert!(!drag.c.seen.iter().any(heard), "{:?}", drag.c.seen);
    drag.c.seen.clear();
    button(&mut drag.server, false);
    drag.c.roundtrip(&mut drag.server);
    assert!(!drag.c.seen.iter().any(heard), "{:?}", drag.c.seen);
}

#[test]
fn motion_between_two_pictures_allocates_nothing() {
    let mut drag = dragging();
    for x in 1..20 {
        if !drag.to(HOLD.0 + 10 * x).is_empty() {
            drag.answer();
        }
    }
    // The first opens the gate; the rest only wait for a picture.
    move_to(&mut drag.server, HOLD.0 + 300);
    let counted = allocations(|| {
        for x in 0..500 {
            move_to(&mut drag.server, HOLD.0 + 300 + x % 50);
        }
    });
    assert_eq!(counted, 0);
}

const V: u32 = 47;

/// The only window afloat, held again by the left button or the right.
fn floating(button_code: u32) -> Dragging {
    let mut drag = dragging();
    // Dragged, so that the next press is not a double click.
    drag.to(HOLD.0 + 10);
    button(&mut drag.server, false);
    for pressed in [true, false] {
        input(&mut drag.server, Event::Key { code: V, pressed });
    }
    drag.c.roundtrip(&mut drag.server);
    drag.answer();
    let rect = drag.rect();
    let (x, y) = (rect.loc.x + 2, rect.loc.y + 2);
    input(&mut drag.server, Event::Pointer { x, y });
    let code = button_code;
    let pressed = true;
    input(&mut drag.server, Event::Button { code, pressed });
    drag.c.roundtrip(&mut drag.server);
    drag
}

impl Dragging {
    fn rect(&mut self) -> Rect {
        let layout = self.server.desktop().layout();
        let window = layout.focus().expect("focused");
        layout.placement(window).expect("placed").rect
    }

    fn drag_by(&mut self, from: Rect, dx: i32, dy: i32) {
        let (x, y) = (from.loc.x + 2 + dx, from.loc.y + 2 + dy);
        input(&mut self.server, Event::Pointer { x, y });
        input(&mut self.server, Event::Frame);
        input(&mut self.server, Event::Frame);
        self.c.roundtrip(&mut self.server);
    }
}

#[test]
fn mod_and_the_left_button_move_a_float_and_ask_nothing_of_it() {
    let mut drag = floating(LEFT_BUTTON);
    let before = drag.rect();
    let asked = drag.widths().len();
    drag.drag_by(before, 100, 50);
    let after = drag.rect();
    assert_eq!(
        (after.loc.x, after.loc.y),
        (before.loc.x + 100, before.loc.y + 50)
    );
    assert_eq!(after.size, before.size);
    assert_eq!(drag.widths().len(), asked, "no configure");
}

#[test]
fn a_size_drawn_late_does_not_undo_the_drag() {
    let mut drag = floating(RIGHT_BUTTON);
    let before = drag.rect();
    // Held by its top left corner: it grows narrower and lower.
    drag.drag_by(before, 100, 100);
    let (w, h) = (before.size.w - 100, before.size.h - 100);
    drag.drag_by(before, 200, 200);
    // The client draws the first size only now.
    let xdg = drag.window.xdg;
    drag.c.acknowledge(xdg);
    drag.c
        .send(|out| xdg_surface::req::set_window_geometry(out, xdg, 0, 0, w, h));
    drag.c.commit(drag.window.surface);
    drag.c.roundtrip(&mut drag.server);
    let now = drag.rect();
    assert_eq!(now.size.w, before.size.w - 200);
    assert_eq!(
        (now.right(), now.bottom()),
        (before.right(), before.bottom())
    );
    let asked = drag.widths();
    assert_eq!(asked.last(), Some(&(before.size.w - 200)), "{asked:?}");
}

/// A press on the window that the client is told of, and its serial.
fn pressed_on(drag: &mut Dragging) -> u32 {
    button(&mut drag.server, false);
    input(&mut drag.server, Event::Modifiers(0));
    drag.to(HOLD.0 + 1);
    drag.c.seen.clear();
    button(&mut drag.server, true);
    drag.c.roundtrip(&mut drag.server);
    let serial = drag.c.seen.iter().find_map(|s| match s {
        Seen::Button { serial, .. } => Some(*serial),
        _ => None,
    });
    serial.expect("told of the press")
}

/// Asks, as a border would, to have the left side resized.
fn resize_by_border(drag: &mut Dragging, serial: u32) {
    let (toplevel, seat) = (drag.window.toplevel, drag.seat);
    drag.c
        .send(|out| xdg_toplevel::req::resize(out, toplevel, seat, serial, 4));
    drag.c.roundtrip(&mut drag.server);
}

#[test]
fn a_clients_border_resizes_and_the_app_loses_the_pointer() {
    let mut drag = dragging();
    let serial = pressed_on(&mut drag);
    resize_by_border(&mut drag, serial);
    assert!(drag.server.desktop().drag_cursor().is_some());
    assert_eq!(drag.to(HOLD.0 + 101).len(), 1);
    drag.c.seen.clear();
    button(&mut drag.server, false);
    drag.c.roundtrip(&mut drag.server);
    assert_eq!(drag.server.desktop().drag_cursor(), None);
    let heard = drag.c.seen.iter();
    assert!(!heard.into_iter().any(|s| matches!(s, Seen::Button { .. })));
    // No button is left held: the next press is a first one again.
    pressed_on(&mut drag);
}

#[test]
fn a_border_drag_with_another_serial_or_no_button_down_is_no_drag() {
    let mut drag = dragging();
    let serial = pressed_on(&mut drag);
    resize_by_border(&mut drag, serial.wrapping_add(1));
    assert_eq!(drag.server.desktop().drag_cursor(), None);
    button(&mut drag.server, false);
    resize_by_border(&mut drag, serial);
    assert_eq!(drag.server.desktop().drag_cursor(), None);
}

#[test]
fn a_serial_of_a_button_since_let_go_is_no_drag() {
    let mut drag = dragging();
    pressed_on(&mut drag);
    drag.c.seen.clear();
    let left = |drag: &mut Dragging, pressed| {
        let code = LEFT_BUTTON;
        input(&mut drag.server, Event::Button { code, pressed });
        drag.c.roundtrip(&mut drag.server);
    };
    // The right button is down, the left pressed and let go: its serial.
    left(&mut drag, true);
    let serial = drag.c.seen.iter().find_map(|s| match s {
        Seen::Button { serial, .. } => Some(*serial),
        _ => None,
    });
    left(&mut drag, false);
    resize_by_border(&mut drag, serial.expect("told of the press"));
    assert_eq!(drag.server.desktop().drag_cursor(), None);
}

#[test]
fn an_edge_that_is_none_is_the_clients_error() {
    let mut drag = dragging();
    let (toplevel, seat) = (drag.window.toplevel, drag.seat);
    // Top and bottom at once.
    drag.c
        .send(|out| xdg_toplevel::req::resize(out, toplevel, seat, 0, 3));
    drag.c.pump(&mut drag.server);
    let code = xdg_toplevel::error::INVALID_RESIZE_EDGE;
    assert_eq!(drag.c.error(), Some((toplevel, code)));
}

#[test]
fn an_app_taking_less_than_asked_leaves_the_far_corner_still() {
    let mut drag = floating(RIGHT_BUTTON);
    let before = drag.rect();
    // Held by its top left corner; the app takes whole cells only.
    drag.drag_by(before, 100, 100);
    let (w, h) = (before.size.w - 107, before.size.h - 109);
    let xdg = drag.window.xdg;
    for step in [100, 104] {
        drag.drag_by(before, step, step);
        drag.c.acknowledge(xdg);
        drag.c
            .send(|out| xdg_surface::req::set_window_geometry(out, xdg, 0, 0, w, h));
        drag.c.commit(drag.window.surface);
        drag.c.roundtrip(&mut drag.server);
        let at = drag.rect().loc;
        assert_eq!((at.x + w, at.y + h), (before.right(), before.bottom()));
        // Also where it answers with the size it had.
        let size = drag.rect().size;
        assert_eq!((size.w, size.h), (w, h), "step {step}");
    }
}
