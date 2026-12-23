//! Windows carried across the overview by the same drag, drawn small.

use std::time::Duration;

use layout::{Action, Point, WorkspaceId};

use super::*;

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
