//! Windows carried across the overview by the same drag, drawn small.

use std::time::Duration;

use layout::{Action, Point, WorkspaceId};

use super::*;
use crate::desktop::monitors::OWN;
use crate::render::scene::{Content, Element, Plane, Scene};
use crate::server::CardsInfo;

const LATER: Duration = Duration::from_secs(9);

/// Three columns and one on the workspace below, the overview open.
fn open() -> (Desktop, Vec<WindowId>) {
    let mut desktop = desktop(4);
    let home = desktop.layout().current_workspace();
    desktop.apply(Action::MoveColumnToWorkspace(WorkspaceId(home.0 + 1)));
    desktop.apply(Action::FocusWorkspace(home));
    let current = desktop.layout().current_workspace();
    let columns = desktop.layout().workspace(current).unwrap().columns();
    let windows = columns.iter().map(|c| c.windows()[0]).collect();
    desktop.apply(Action::Overview(true));
    settle(&mut desktop);
    (desktop, windows)
}

fn settle(desktop: &mut Desktop) {
    for _ in 0..3 {
        desktop.handle(Event::Frame, LATER);
    }
}

fn drawn(desktop: &Desktop, window: WindowId) -> Rect {
    let ws = desktop.layout().workspace_of(window).unwrap();
    let zoom = desktop.layout().zoom(ws).unwrap();
    zoom.rect(rect(desktop, window))
}

fn middle(r: Rect) -> Point {
    Point {
        x: r.loc.x + r.size.w / 2,
        y: r.loc.y + r.size.h / 2,
    }
}

/// The button down on a window, and the pointer taken to `to`.
fn drag(desktop: &mut Desktop, window: WindowId, to: Point) {
    let from = middle(drawn(desktop, window));
    pointer(desktop, from.x, from.y);
    button(desktop, LEFT, true);
    pointer(desktop, to.x, to.y);
    settle(desktop);
}

fn columns(desktop: &Desktop, ws: WorkspaceId) -> Vec<Vec<WindowId>> {
    let columns = desktop.layout().workspace(ws).unwrap().columns();
    columns.iter().map(|c| c.windows().to_vec()).collect()
}

#[test]
fn a_tile_is_carried_small_and_lands_in_another_column_place() {
    let (mut desktop, w) = open();
    let ws = desktop.layout().current_workspace();
    let size = rect(&desktop, w[0]).size;
    let last = drawn(&desktop, w[2]);
    let to = Point {
        x: last.loc.x + last.size.w - 2,
        y: middle(last).y,
    };
    drag(&mut desktop, w[0], to);
    let (window, full, small) = desktop.layout().carried_small().expect("carried");
    assert_eq!((window, full.size), (w[0], size));
    assert!(small.size.w < size.w, "{small:?}");
    assert!(desktop.layout().drop_hint().is_some());
    button(&mut desktop, LEFT, false);
    assert_eq!(columns(&desktop, ws), [[w[1]], [w[2]], [w[0]]]);
    assert!(desktop.layout().overview_open(), "the drag stays in it");
}

#[test]
fn a_tile_lands_on_the_workspace_it_is_dropped_on() {
    let (mut desktop, w) = open();
    let ws = desktop.layout().current_workspace();
    let below = WorkspaceId(ws.0 + 1);
    let other = columns(&desktop, below)[0][0];
    let there = drawn(&desktop, other);
    let to = Point {
        x: there.loc.x + 2,
        y: middle(there).y,
    };
    drag(&mut desktop, w[0], to);
    button(&mut desktop, LEFT, false);
    assert_eq!(columns(&desktop, below), [[w[0]], [other]]);
    assert_eq!(columns(&desktop, ws), [[w[1]], [w[2]]]);
}

#[test]
fn leaving_mid_drag_puts_the_window_back() {
    let (mut desktop, w) = open();
    let ws = desktop.layout().current_workspace();
    let before = columns(&desktop, ws);
    drag(&mut desktop, w[0], Point { x: 900, y: 300 });
    desktop.apply(Action::Overview(false));
    assert_eq!(columns(&desktop, ws), before);
    assert_eq!(desktop.drag_cursor(), None);
    assert_eq!(desktop.layout().carried(), None);
}

#[test]
fn a_click_on_a_window_brings_the_pointer_to_it_and_one_beside_them_does_not() {
    // The last has the focus already.
    for k in [0, 2] {
        let (mut desktop, w) = open();
        let at = middle(drawn(&desktop, w[k]));
        pointer(&mut desktop, at.x, at.y);
        button(&mut desktop, LEFT, true);
        button(&mut desktop, LEFT, false);
        assert!(!desktop.layout().overview_open());
        let to = desktop.pointer();
        settle(&mut desktop);
        assert_eq!(desktop.layout().focus(), Some(w[k]));
        assert_eq!(to, Some(middle(rect(&desktop, w[k]))));
    }
    let (mut desktop, _) = open();
    pointer(&mut desktop, 2, 2);
    button(&mut desktop, LEFT, true);
    button(&mut desktop, LEFT, false);
    assert!(!desktop.layout().overview_open());
    assert_eq!(desktop.pointer(), Some(Point { x: 2, y: 2 }));
}

#[test]
fn a_float_carried_to_another_workspace_stays_one() {
    let (mut desktop, w) = open();
    let ws = desktop.layout().current_workspace();
    let below = WorkspaceId(ws.0 + 1);
    desktop.apply(Action::Overview(false));
    desktop.apply(Action::Activate(w[0]));
    desktop.apply(Action::ToggleFloating);
    settle(&mut desktop);
    let size = rect(&desktop, w[0]).size;
    desktop.apply(Action::Overview(true));
    settle(&mut desktop);
    let other = columns(&desktop, below)[0][0];
    let there = drawn(&desktop, other);
    drag(&mut desktop, w[0], middle(there));
    button(&mut desktop, LEFT, false);
    assert_eq!(desktop.layout().workspace_of(w[0]), Some(below));
    assert!(desktop.layout().is_floating(w[0]));
    assert_eq!(rect(&desktop, w[0]).size, size);
}

#[test]
fn locking_with_a_button_held_leaves_nothing_held() {
    let (mut desktop, w) = open();
    let from = middle(drawn(&desktop, w[0]));
    pointer(&mut desktop, from.x, from.y);
    button(&mut desktop, LEFT, true);
    desktop.set_locked(true);
    desktop.set_locked(false);
    button(&mut desktop, LEFT, false);
    assert_eq!(desktop.drag_cursor(), None);
    assert!(!desktop.overview_button(LEFT, false));
    // The next press and release are the clients' again.
    assert!(!desktop.drag_button(LEFT, true));
    assert!(!desktop.drag_button(LEFT, false));
}

/// The picture with a top layer marked 8 and the shell's titles 9, both over
/// everything they are asked over.
fn painted(desktop: &mut Desktop) -> Scene {
    let mut scene = Scene::default();
    let marked = |colour| Element::new(Content::Fill, Rect::new(0, 0, SIZE.w, SIZE.h), colour);
    desktop.compose_with(
        OWN,
        &mut scene,
        |_, _, _, _| {},
        |plane, out| match plane {
            Plane::Top => out.push(marked(8)),
            Plane::Titles => out.push(marked(9)),
            _ => {}
        },
        |_| crate::render::scene::Own::default(),
        |_, _, _| {},
    );
    scene
}

fn titles_at(scene: &Scene) -> usize {
    let found = scene.elements.iter().position(|e| e.colour == 9);
    found.unwrap_or_else(|| panic!("no titles: {}", scene.dump()))
}

#[test]
fn titles_lie_under_the_top_layer() {
    let (mut desktop, _) = open();
    let scene = painted(&mut desktop);
    let top = scene.elements.iter().position(|e| e.colour == 8);
    assert!(Some(titles_at(&scene)) < top, "{}", scene.dump());
}

#[test]
fn a_carried_window_is_drawn_over_the_titles() {
    let (mut desktop, w) = open();
    let there = drawn(&desktop, w[1]);
    drag(&mut desktop, w[0], middle(there));
    let scene = painted(&mut desktop);
    let number = |e: &Element| matches!(e.content, Content::Number(_));
    let carried = scene.elements.iter().rposition(number);
    assert!(Some(titles_at(&scene)) < carried, "{}", scene.dump());
}

fn titled(desktop: &Desktop) -> Vec<u32> {
    let mut cards = CardsInfo::default();
    desktop.write_overview_titles(&mut cards);
    cards.titles.into_iter().map(|t| t.0).collect()
}

#[test]
fn a_carried_window_takes_no_title_from_the_tile_its_full_place_is_on() {
    let (mut desktop, w) = open();
    let there = drawn(&desktop, w[1]);
    drag(&mut desktop, w[2], middle(there));
    let full = desktop.layout().carried_small().expect("carried").1;
    assert!(full.intersects(&rect(&desktop, w[0])), "{full:?}");
    let number = desktop.number_of(w[0]);
    assert!(titled(&desktop).contains(&number), "{:?}", titled(&desktop));
}

#[test]
fn a_float_under_another_has_no_title() {
    let (mut desktop, w) = open();
    desktop.apply(Action::Overview(false));
    // The third has the focus; it is floated first, and so lies beneath.
    for window in [w[2], w[1]] {
        desktop.apply(Action::PointerFocus(window));
        desktop.apply(Action::ToggleFloating);
    }
    desktop.apply(Action::Overview(true));
    // Past what `settle` has been to already.
    for _ in 0..3 {
        desktop.handle(Event::Frame, 2 * LATER);
    }
    let (lower, upper) = (rect(&desktop, w[2]), rect(&desktop, w[1]));
    assert!(lower.intersects(&upper), "{lower:?} {upper:?}");
    let ws = desktop.layout().current_workspace();
    let floats = desktop.layout().workspace(ws).unwrap().floating();
    assert_eq!(floats, [w[2], w[1]]);
    let titled = titled(&desktop);
    assert!(!titled.contains(&desktop.number_of(w[2])), "{titled:?}");
    assert!(titled.contains(&desktop.number_of(w[1])), "{titled:?}");
}
