//! The overview's rows fit into what a bar and a dock leave of the monitor.

use super::*;

/// What a bar 100 high at the top leaves of monitor A.
const UNDER: Rect = Rect::new(0, 100, 2560, 1500);
/// And with a dock 160 wide on the left as well.
const BESIDE: Rect = Rect::new(160, 100, 2400, 1500);

fn open_in(desk: &mut Desk, room: Rect) {
    desk.act(Action::Overview(true));
    assert_eq!(
        desk.layout.overview_wants_room(),
        Some(name_a().connector.as_str())
    );
    desk.layout.set_overview_room(room);
    desk.tick(Duration::from_secs(5));
}

fn drawn(desk: &Desk, n: usize) -> Rect {
    let zoom = desk.layout.zoom(ws(n)).unwrap();
    zoom.rect(monitor_a().rect)
}

fn rows(desk: &Desk) -> Vec<Rect> {
    let name = name_a();
    let all = desk.layout.overview_rows(&name);
    all.filter_map(|w| Some(desk.layout.zoom(w)?.rect(monitor_a().rect)))
        .collect()
}

#[test]
fn a_row_is_drawn_in_the_middle_of_what_the_bar_leaves() {
    let mut desk = Desk::new();
    desk.act(Action::FocusWorkspace(ws(2)));
    open_in(&mut desk, UNDER);
    assert_eq!(drawn(&desk, 2), Rect::new(440, 325, 1680, 1050));
}

#[test]
fn a_dock_at_a_side_moves_the_rows_over() {
    let mut desk = Desk::new();
    open_in(&mut desk, BESIDE);
    assert_eq!(drawn(&desk, 1), Rect::new(520, 325, 1680, 1050));
}

/// A monitor's desk with windows on the first `n` workspaces.
fn occupied(n: usize) -> Desk {
    let mut desk = Desk::new();
    for at in 1..=n {
        desk.go(at);
        desk.open();
    }
    desk.go(2);
    desk
}

#[test]
fn rows_that_all_fit_stay_within_what_is_left() {
    let mut desk = occupied(2);
    open_in(&mut desk, BESIDE);
    let rows = rows(&desk);
    assert_eq!(rows.len(), 3, "{rows:?}");
    for row in rows {
        assert!(row.loc.y >= BESIDE.loc.y, "{row:?}");
        assert!(row.bottom() <= BESIDE.bottom(), "{row:?}");
        assert!(row.loc.x >= BESIDE.loc.x, "{row:?}");
    }
}

#[test]
fn rows_too_many_to_fit_scroll_about_the_middle_of_what_is_left() {
    let mut desk = occupied(3);
    open_in(&mut desk, BESIDE);
    let rows = rows(&desk);
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(rows[1].loc.y + rows[1].size.h / 2, 850, "{rows:?}");
}

#[test]
fn the_room_holds_until_the_overview_is_gone() {
    let mut desk = Desk::new();
    open_in(&mut desk, UNDER);
    let at = drawn(&desk, 1);
    assert_eq!(desk.layout.overview_wants_room(), None);
    // A bar that shows or hides meanwhile moves nothing.
    desk.layout.set_overview_room(BESIDE);
    desk.tick(Duration::from_secs(5));
    assert_eq!(drawn(&desk, 1), at);
    desk.act(Action::Overview(false));
    assert_eq!(desk.layout.overview_wants_room(), None);
    desk.act(Action::Overview(true));
    assert_eq!(
        desk.layout.overview_wants_room(),
        Some(name_a().connector.as_str())
    );
}

#[test]
fn a_point_in_a_row_moved_over_leads_back_into_it() {
    let mut desk = Desk::new();
    desk.open();
    open_in(&mut desk, BESIDE);
    let zoom = desk.layout.zoom(ws(1)).unwrap();
    let inside = Point { x: 400, y: 600 };
    let at = zoom.rect(Rect::new(inside.x, inside.y, 4, 4)).loc;
    let (row, found) = desk.layout.overview_hit(at).expect("a row there");
    assert_eq!(row, ws(1));
    let off = (found.x - inside.x).abs().max((found.y - inside.y).abs());
    assert!(off <= 1, "{found:?}");
}
