use std::time::Duration;

use layout::{Action, Size};

use super::*;
use crate::backend::Event;
use crate::desktop::Options;

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    desktop
}

fn send(desktop: &mut Desktop, event: Event) {
    desktop.handle(event, Duration::from_secs(1));
}

fn rect(desktop: &Desktop, window: WindowId) -> Rect {
    desktop.layout().placement(window).expect("placed").rect
}

fn left(desktop: &mut Desktop, pressed: bool) {
    let code = LEFT;
    send(desktop, Event::Button { code, pressed });
}

/// From one point to another with the left button down.
fn drag(desktop: &mut Desktop, from: Point, (dx, dy): (i32, i32)) {
    let Point { x, y } = from;
    send(desktop, Event::Pointer { x, y });
    left(desktop, true);
    let (x, y) = (x + dx, y + dy);
    send(desktop, Event::Pointer { x, y });
    send(desktop, Event::Frame);
    left(desktop, false);
}

/// A float in the middle.
fn float(desktop: &mut Desktop) -> (WindowId, Rect) {
    let window = desktop.layout().focus().unwrap();
    let rect = Rect::new(300, 200, 400, 200);
    desktop.apply(Action::PlaceFloating { window, rect });
    (window, rect)
}

#[test]
fn a_point_beside_a_window_is_by_its_sides_and_corners() {
    let rect = Rect::new(100, 100, 200, 200);
    let of = |x, y| beside(rect, Point { x, y });
    assert_eq!(of(99, 200), Some((1, LEFT_SIDE)));
    assert_eq!(of(300, 200), Some((1, RIGHT_SIDE)));
    assert_eq!(of(200, 92), Some((8, TOP)));
    assert_eq!(of(200, 300), Some((1, BOTTOM)));
    assert_eq!(of(95, 110), Some((5, TOP | LEFT_SIDE)));
    assert_eq!(of(290, 303), Some((4, BOTTOM | RIGHT_SIDE)));
    for (x, y) in [(100, 100), (200, 200), (299, 299), (91, 200), (308, 200)] {
        assert_eq!(of(x, y), None, "{x} {y}");
    }
    // A small one has sides between its corners too.
    let small = Rect::new(0, 0, 20, 20);
    assert_eq!(beside(small, Point { x: 10, y: 21 }), Some((2, BOTTOM)));
}

#[test]
fn a_floats_border_resizes_it_and_the_pointer_says_so() {
    let each = [
        ((296, 300), (-50, 0), Rect::new(250, 200, 450, 200), 25),
        ((703, 300), (50, 20), Rect::new(300, 200, 450, 200), 18),
        ((500, 196), (0, -30), Rect::new(300, 170, 400, 230), 19),
        ((702, 402), (50, 30), Rect::new(300, 200, 450, 230), 23),
    ];
    for ((x, y), by, wanted, shape) in each {
        let mut desktop = desktop(1);
        let (window, _) = float(&mut desktop);
        let at = Point { x, y };
        assert_eq!(desktop.border_cursor(at), Some(shape));
        assert!(desktop.takes(at));
        drag(&mut desktop, at, by);
        assert_eq!(rect(&desktop, window), wanted, "{at:?}");
        assert_eq!(desktop.drag_cursor(), None);
    }
}

#[test]
fn what_a_client_draws_and_what_is_far_from_any_is_no_border() {
    let mut desktop = desktop(1);
    let (window, had) = float(&mut desktop);
    for (x, y) in [(300, 300), (699, 399), (500, 300), (280, 300)] {
        let at = Point { x, y };
        assert_eq!(
            (desktop.border_cursor(at), desktop.on_border(at)),
            (None, false)
        );
        drag(&mut desktop, at, (30, 30));
        assert_eq!(rect(&desktop, window), had, "{at:?}");
    }
}

#[test]
fn between_two_tiles_the_nearer_one_is_resized() {
    let mut desktop = desktop(2);
    let gap = Action::Tune(layout::Tune::Gaps(8));
    desktop.apply(gap);
    let tiles = desktop.layout().workspaces()[0].columns();
    let [first, second] = [0, 1].map(|at| tiles[at].windows()[0]);
    let (one, two) = (rect(&desktop, first), rect(&desktop, second));
    let y = 300;
    let by = |x| desktop.border_at(Point { x, y }).map(|b| (b.0, b.1));
    assert_eq!(by(one.right() + 1), Some((first, RIGHT_SIDE)));
    assert_eq!(by(two.loc.x - 2), Some((second, LEFT_SIDE)));
    // One of its own in its column has no edge that could be moved.
    let above = Point {
        x: one.loc.x + 100,
        y: one.loc.y - 2,
    };
    assert!(!desktop.on_border(above));
    let x = one.right() + 1;
    drag(&mut desktop, Point { x, y }, (-60, 0));
    assert_eq!(rect(&desktop, first).size.w, one.size.w - 60);
}

#[test]
fn a_float_over_another_window_has_its_border_there() {
    let mut desktop = desktop(2);
    let (upper, _) = float(&mut desktop);
    let at = Point { x: 296, y: 300 };
    assert!(desktop.window_at(at).is_some_and(|w| w != upper));
    assert_eq!(desktop.border_at(at).map(|b| b.0), Some(upper));
}

#[test]
fn none_has_a_border_where_it_cannot_be_resized() {
    let at = Point { x: 296, y: 300 };
    let shape = |desktop: &Desktop| desktop.border_cursor(at);
    let mut fixed = desktop(1);
    let (window, r) = float(&mut fixed);
    assert!(shape(&fixed).is_some());
    let (min, max) = (r.size, r.size);
    fixed.apply(Action::SetLimits { window, min, max });
    assert_eq!(shape(&fixed), None);
    let mut locked = desktop(1);
    float(&mut locked);
    locked.set_locked(true);
    assert_eq!(shape(&locked), None);
    let mut popup = desktop(1);
    float(&mut popup);
    popup.set_on_popup(true);
    assert_eq!(shape(&popup), None);
    let mut covered = desktop(1);
    float(&mut covered);
    covered.apply(Action::ToggleFullscreen);
    assert_eq!(shape(&covered), None);
}
