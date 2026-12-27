//! A tile carried by the pointer: lifted, shown where it lands, dropped.

use super::*;

/// Carries `window` with the pointer at `(x, y)`, its corner just above left.
fn carry(desk: &mut Desk, window: WindowId, (x, y): (i32, i32)) {
    let size = desk.rect(window).size;
    let rect = Rect::new(x - 10, y - 10, size.w, size.h);
    let at = Point { x, y };
    desk.act(Action::Carry { window, rect, at });
}

fn drop_at(desk: &mut Desk, window: WindowId, (x, y): (i32, i32)) {
    carry(desk, window, (x, y));
    let at = Point { x, y };
    desk.act(Action::Drop { window, at });
}

#[test]
fn a_carried_window_floats_under_the_pointer_and_the_strip_closes_up() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    carry(&mut desk, b, (900, 500));
    assert_eq!(desk.layout.carried(), Some(b));
    assert_eq!(desk.strip(1), [vec![a]]);
    assert_eq!(desk.rect(b).loc, Point { x: 890, y: 490 });
}

#[test]
fn a_drop_beside_a_column_makes_one_there() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.left();
    let left = desk.rect(a).loc.x;
    drop_at(&mut desk, c, (left + 20, 500));
    assert_eq!(desk.strip(1), [vec![c], vec![a], vec![b]]);
    assert_eq!((desk.focus(), desk.layout.carried()), (Some(c), None));
}

#[test]
fn a_drop_on_the_middle_of_a_column_stacks_above_or_below() {
    for (below, order) in [(false, [1, 0]), (true, [0, 1])] {
        let mut desk = Desk::new();
        let [a, b] = desk.open_n();
        desk.left();
        // Alone once `b` is lifted, so all of the monitor.
        let y = if below { 1200 } else { 200 };
        drop_at(&mut desk, b, (1280, y));
        let column = order.map(|i| [a, b][i]).to_vec();
        assert_eq!(desk.strip(1), [column], "below: {below}");
        assert_eq!(desk.focus(), Some(b));
    }
}

#[test]
fn a_drop_on_the_other_monitor_lands_there() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    drop_at(&mut desk, b, (3500, 500));
    assert_eq!(desk.strip(1), [vec![a]]);
    let other = desk.active(&id_b()).unwrap();
    assert_eq!(desk.layout.workspace_of(b), Some(other));
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn held_by_its_top_it_is_on_the_monitor_the_pointer_is_on() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let other = desk.active(&id_b()).unwrap();
    // As tall as the monitor, so its middle is below all of them.
    carry(&mut desk, b, (3500, 900));
    assert_eq!(desk.layout.workspace_of(b), Some(other));
    assert_eq!(desk.rect(b).loc, Point { x: 3490, y: 890 });
    // A float the same, its middle still over the monitor it comes from.
    desk.act(Action::PutBack(b));
    let at = Point { x: 2570, y: 500 };
    let rect = Rect::new(at.x - 1500, at.y - 10, 1600, 1000);
    desk.act(Action::DragFloating {
        window: b,
        rect,
        at,
    });
    assert_eq!(desk.layout.workspace_of(b), Some(other));
}

#[test]
fn a_dropped_column_has_the_width_it_had() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::CyclePresetWidth);
    let width = desk.width(b);
    drop_at(&mut desk, b, (20, 500));
    assert_eq!(desk.width(b), width);
}

#[test]
fn put_back_it_is_where_it_was() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    // High on the other monitor, where the window goes over to it.
    carry(&mut desk, b, (3500, 100));
    desk.act(Action::PutBack(b));
    assert_eq!(desk.strip(1), [vec![a], vec![b], vec![c]]);
    assert_eq!(desk.layout.carried(), None);
}

#[test]
fn carrying_leaves_its_place_as_a_float_alone_unless_it_is_kept() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    desk.act(Action::ToggleFloating);
    let float = desk.rect(b);
    desk.act(Action::ToggleFloating);
    carry(&mut desk, b, (100, 100));
    desk.act(Action::PutBack(b));
    desk.act(Action::ToggleFloating);
    assert_eq!(desk.rect(b), float);
    desk.act(Action::ToggleFloating);
    carry(&mut desk, b, (100, 100));
    let carried = desk.rect(b);
    desk.act(Action::KeepFloating(b));
    assert_eq!((desk.rect(b), desk.layout.carried()), (carried, None));
}

#[test]
fn the_hint_is_between_columns_or_about_half_of_a_window() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    carry(&mut desk, c, (1280, 500));
    let under = desk.rect(b);
    assert!(desk.layout.drop_hint().is_some());
    let left = desk.rect(a).loc.x;
    carry(&mut desk, c, (left + 20, 500));
    let bar = desk.layout.drop_hint().unwrap();
    assert_eq!(bar.size.w, 40);
    let middle = under.loc.x + under.size.w / 2;
    carry(&mut desk, c, (middle, 100));
    let half = desk.layout.drop_hint().unwrap();
    assert_eq!(half.loc.y, under.loc.y);
    assert!((under.size.h / 3..=under.size.h / 2).contains(&half.size.h));
    desk.act(Action::PutBack(c));
    assert_eq!(desk.layout.drop_hint(), None);
}

#[test]
fn the_edge_scrolls_only_where_there_is_more() {
    let mut desk = Desk::new();
    let windows: [WindowId; 5] = desk.open_n();
    carry(&mut desk, windows[4], (1280, 500));
    assert_eq!(desk.layout.carry_edge(), None);
    carry(&mut desk, windows[4], (2550, 500));
    assert_eq!(desk.layout.carry_edge(), None, "at the strip's end");
    carry(&mut desk, windows[4], (10, 500));
    assert_eq!(desk.layout.carry_edge(), Some(Horizontal::Left));
    let view = desk.view(1);
    desk.act(Action::ScrollCarried);
    assert!(desk.view(1) < view);
    assert_eq!(desk.layout.carried(), Some(windows[4]));
}

#[test]
fn a_carried_window_that_closes_or_goes_fullscreen_is_carried_no_more() {
    for close in [true, false] {
        let mut desk = Desk::new();
        let [_, b] = desk.open_n();
        carry(&mut desk, b, (100, 100));
        desk.act(match close {
            true => Action::CloseWindow(b),
            false => Action::SetFullscreen {
                window: b,
                on: true,
            },
        });
        assert_eq!(desk.layout.carried(), None);
    }
}

#[test]
fn the_hint_on_a_window_is_where_the_drop_puts_it() {
    for (y, stacked) in [(200, 0), (1200, 0), (200, 1), (900, 1)] {
        let mut desk = Desk::new();
        let [_, b, c] = desk.open_n();
        if stacked == 0 {
            desk.act(Action::CloseWindow(c));
        }
        desk.left();
        let x = desk.rect(b).loc.x.min(600) + 600;
        carry(&mut desk, b, (x, y));
        let hint = desk.layout.drop_hint().expect("hinted");
        desk.act(Action::Drop {
            window: b,
            at: Point { x, y },
        });
        assert_eq!(desk.rect(b), hint, "{y} {stacked}");
    }
}

#[test]
fn put_back_the_strip_does_not_scroll_to_make_room() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.left();
    let before = [a, b].map(|w| desk.rect(w));
    // `b` alone fills the monitor meanwhile.
    carry(&mut desk, a, (100, 100));
    desk.act_moving(Action::PutBack(a));
    assert_eq!([a, b].map(|w| desk.rect(w)), before);
}
