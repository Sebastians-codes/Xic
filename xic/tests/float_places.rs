//! Where xic's shell protocol says floating windows lie.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::Rect;
use wire::proto::xic_shell_v1::{action, req};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const LOGO: u32 = 0x40;
const LEFT_BUTTON: u32 = 0x110;
const FLOATING: u32 = 4;

/// A window and where it was said to lie.
type Placed = (u32, (i32, i32, i32, i32));

struct Told {
    server: EventLoop,
    app: TestClient,
    shell: Shell,
    bar: TestClient,
    id: u32,
}

fn told() -> Told {
    let mut server = screen();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let shell = app.shell();
    app.pointer(shell);
    let mut bar = TestClient::connect_trusted(&mut server);
    bar.get_registry();
    bar.roundtrip(&mut server);
    let id = bar.bound("xic_shell_v1");
    Told {
        server,
        app,
        shell,
        bar,
        id,
    }
}

impl Told {
    fn open(&mut self) -> Window {
        let window = self.app.open_window(&mut self.server, self.shell);
        self.app.acknowledge(window.xdg);
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        window
    }

    fn input(&mut self, event: Event) {
        self.server.input(Input::Backend(event));
    }

    fn toggle_floating(&mut self) {
        let id = self.id;
        self.bar
            .send(|out| req::act(out, id, action::TOGGLE_FLOATING));
    }

    /// Each window told of since last asked, with whether it floats, and
    /// each place.
    fn heard(&mut self) -> (Vec<(u32, bool)>, Vec<Placed>) {
        self.bar.roundtrip(&mut self.server);
        let (mut windows, mut places) = (Vec::new(), Vec::new());
        for seen in std::mem::take(&mut self.bar.seen) {
            match seen {
                Seen::Window { number, at, .. } => windows.push((number, at.1 & FLOATING != 0)),
                Seen::Place { window, at } => places.push((window, at)),
                _ => {}
            }
        }
        (windows, places)
    }

    fn rect(&self) -> Rect {
        let layout = self.server.desktop().layout();
        let window = layout.focus().expect("focused");
        layout.placement(window).expect("placed").rect
    }
}

fn said(rect: Rect) -> (i32, i32, i32, i32) {
    (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
}

#[test]
fn a_float_is_told_with_its_place_and_a_tiled_window_without_one() {
    let mut t = told();
    t.open();
    t.open();
    let (windows, places) = t.heard();
    assert!(windows.iter().all(|w| !w.1), "{windows:?}");
    assert_eq!(places, []);

    t.toggle_floating();
    let (windows, places) = t.heard();
    assert!(windows.contains(&(2, true)), "{windows:?}");
    assert_eq!(places, [(2, said(t.rect()))]);

    // One bound later hears it too.
    let mut late = TestClient::connect_trusted(&mut t.server);
    late.get_registry();
    late.roundtrip(&mut t.server);
    late.bound("xic_shell_v1");
    late.roundtrip(&mut t.server);
    let known = |s: &Seen| matches!(s, Seen::Place { window: 2, .. });
    assert!(late.seen.iter().any(known), "{:?}", late.seen);

    // Tiled again, and afloat again where it was: told again.
    t.toggle_floating();
    let (windows, places) = t.heard();
    assert!(windows.contains(&(2, false)), "{windows:?}");
    assert_eq!(places, []);
    t.toggle_floating();
    assert_eq!(t.heard().1, [(2, said(t.rect()))]);
}

#[test]
fn a_dragged_float_is_told_at_most_once_a_picture_and_only_moved() {
    let mut t = told();
    t.open();
    t.toggle_floating();
    t.heard();
    let from = t.rect();
    let (x, y) = (from.loc.x + 2, from.loc.y + 2);
    t.input(Event::Pointer { x, y });
    t.input(Event::Modifiers(LOGO));
    let code = LEFT_BUTTON;
    t.input(Event::Button {
        code,
        pressed: true,
    });
    assert_eq!(t.heard().1, [], "nothing has moved");

    for step in 1..=20 {
        t.input(Event::Pointer { x: x + step, y });
    }
    let (_, places) = t.heard();
    assert_eq!(places.len(), 1, "{places:?}");
    t.input(Event::Frame);
    let moved = said(t.rect());
    assert_eq!(t.heard().1, [(1, moved)]);
    assert_eq!(moved.0, from.loc.x + 20);
    t.input(Event::Frame);
    assert_eq!(t.heard().1, []);
}

/// The places are logical pixels, as the shell's own surfaces are laid out.
#[test]
fn a_place_on_a_scaled_output_is_in_logical_pixels() {
    let mut t = told();
    let id = t.id;
    t.bar.send(|out| req::set(out, id, "scale", "2"));
    t.heard();
    t.open();
    t.toggle_floating();
    let places = t.heard().1;
    let rect = t.rect();
    assert_eq!(places.last(), Some(&(1, said(rect))), "{places:?}");
    // The middle of a 1280 by 800 output, not of its 2560 by 1600 pixels.
    assert_eq!(rect.loc.x * 2 + rect.size.w, 1280, "{rect:?}");
}

#[test]
fn a_shell_of_version_7_is_told_that_it_floats_and_no_place() {
    let mut t = told();
    t.open();
    t.toggle_floating();
    t.heard();
    let floats = |s: &Seen| matches!(s, Seen::Window { at, .. } if at.1 & FLOATING != 0);
    let placed = |s: &Seen| matches!(s, Seen::Place { .. });
    for version in [6, 7] {
        let mut old = TestClient::connect_trusted(&mut t.server);
        old.get_registry();
        old.roundtrip(&mut t.server);
        let (name, _) = old.global("xic_shell_v1").expect("offered");
        old.bind(name, "xic_shell_v1", version);
        old.roundtrip(&mut t.server);
        assert!(old.seen.iter().any(floats), "{:?}", old.seen);
        assert!(!old.seen.iter().any(placed), "{:?}", old.seen);
    }
}
