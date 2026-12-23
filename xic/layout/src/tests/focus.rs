use std::time::Duration;

use super::*;

#[test]
fn focus_left_right_in_strip() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    assert_eq!(desk.focus(), Some(c));
    desk.left();
    assert_eq!(desk.focus(), Some(b));
    desk.left();
    assert_eq!(desk.focus(), Some(a));
    desk.right();
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn focus_crosses_monitor_at_end() {
    let mut desk = Desk::new();
    desk.go(6);
    let there = desk.open();
    desk.go(1);
    let here = desk.open();
    desk.right();
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(there));
    desk.left();
    assert_eq!(desk.focus(), Some(here));
}

#[test]
fn focus_crosses_from_empty_workspace() {
    let mut desk = Desk::new();
    desk.right();
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
}

#[test]
fn focus_no_cross_mid_strip() {
    let mut desk = Desk::new();
    let [_, b, c] = desk.open_n();
    desk.left();
    desk.left();
    desk.right();
    assert_eq!(desk.focus(), Some(b));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    desk.right();
    assert_eq!(desk.focus(), Some(c));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
}

/// `a` and `b` stacked in one column, `b` focused.
fn stacked(desk: &mut Desk) -> [WindowId; 2] {
    let windows = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    windows
}

#[test]
fn focus_up_down_in_column() {
    let mut desk = Desk::new();
    let [a, b] = stacked(&mut desk);
    desk.act(Action::FocusWindow(Vertical::Up));
    assert_eq!(desk.focus(), Some(a));
    desk.act(Action::FocusWindow(Vertical::Down));
    assert_eq!(desk.focus(), Some(b));
}

/// Monitor B where `rect` says instead of beside A.
fn place_b(desk: &mut Desk, rect: Rect) {
    let mut there = monitor_b();
    there.rect = rect;
    there.work = rect;
    desk.act(Action::ConnectMonitor(there));
}

fn at(desk: &Desk) -> (WorkspaceId, Option<WindowId>) {
    (desk.layout.current_workspace(), desk.focus())
}

fn down(desk: &mut Desk) {
    desk.act(Action::FocusWindow(Vertical::Down));
}

fn up(desk: &mut Desk) {
    desk.act(Action::FocusWindow(Vertical::Up));
}

#[test]
fn down_and_up_go_through_a_column_and_on_to_the_workspace_beside() {
    let mut desk = Desk::new();
    desk.go(2);
    let [c, d] = desk.open_n();
    desk.left();
    desk.go(1);
    let [a, b] = stacked(&mut desk);
    up(&mut desk);
    down(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(b)));
    down(&mut desk);
    assert_eq!(at(&desk), (ws(2), Some(c)), "the one that had it there");
    down(&mut desk);
    assert_eq!(at(&desk), (ws(3), None), "one window goes straight on");
    down(&mut desk);
    assert_eq!(at(&desk), (ws(4), None), "so does an empty workspace");
    up(&mut desk);
    up(&mut desk);
    assert_eq!(at(&desk), (ws(2), Some(c)));
    up(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(b)));
    up(&mut desk);
    up(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(a)), "nothing before the first");
    assert_ne!(c, d);
}

#[test]
fn a_monitor_above_or_below_lies_past_the_first_and_last_workspace() {
    let mut desk = Desk::new();
    place_b(&mut desk, Rect::new(0, -1080, 1920, 1080));
    let a = desk.open();
    up(&mut desk);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    let first = desk.layout.current_workspace();
    down(&mut desk);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_ne!(desk.layout.current_workspace(), first);
    for _ in 0..10 {
        if desk.layout.focused_monitor() == Some(&id_a()) {
            break;
        }
        down(&mut desk);
    }
    assert_eq!(at(&desk), (ws(1), Some(a)));
}

#[test]
fn a_float_steps_through_the_floats_and_then_on_to_the_next_workspace() {
    let mut desk = Desk::new();
    let [_, b, c] = desk.open_n();
    for (window, y) in [(b, 100), (c, 700)] {
        desk.act(Action::SetFloating { window, on: true });
        let rect = Rect::new(300, y, 600, 400);
        desk.act(Action::PlaceFloating { window, rect });
    }
    desk.act(Action::Activate(b));
    down(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(c)));
    down(&mut desk);
    assert_eq!(at(&desk), (ws(2), None));
    up(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(c)));
}

fn move_down(desk: &mut Desk) {
    desk.act(Action::MoveWindow(Vertical::Down));
}

fn move_up(desk: &mut Desk) {
    desk.act(Action::MoveWindow(Vertical::Up));
}

#[test]
fn moving_past_the_columns_end_takes_only_that_window_on() {
    let mut desk = Desk::new();
    desk.go(2);
    let [c, d] = desk.open_n();
    desk.left();
    desk.go(1);
    let [a, b] = stacked(&mut desk);
    move_down(&mut desk);
    assert_eq!(desk.strip(1), [[a]]);
    assert_eq!(
        desk.strip(2),
        [[c], [b], [d]],
        "beside the one with the focus"
    );
    assert_eq!(at(&desk), (ws(2), Some(b)));
    move_up(&mut desk);
    assert_eq!(desk.strip(1), [[a], [b]]);
    assert_eq!(at(&desk), (ws(1), Some(b)));
}

#[test]
fn the_opposite_key_brings_it_back_while_the_workspaces_still_slide() {
    let mut desk = Desk::new();
    desk.act(Action::Tune(Tune::AnimateWindows(true)));
    let a = desk.open();
    desk.act_moving(Action::MoveWindow(Vertical::Down));
    desk.tick(Duration::from_millis(20));
    desk.act_moving(Action::MoveWindow(Vertical::Up));
    assert_eq!(at(&desk), (ws(1), Some(a)));
    desk.act_moving(Action::FocusWindow(Vertical::Down));
    desk.act_moving(Action::FocusWindow(Vertical::Up));
    assert_eq!(at(&desk), (ws(1), Some(a)));
}

#[test]
fn a_window_moves_on_to_empty_workspaces_and_to_the_monitor_past_the_last() {
    let mut desk = Desk::new();
    place_b(&mut desk, Rect::new(0, -1080, 1920, 1080));
    let a = desk.open();
    move_down(&mut desk);
    assert_eq!(at(&desk), (ws(2), Some(a)));
    move_up(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(a)));
    move_up(&mut desk);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn a_window_stays_where_nothing_lies_beyond() {
    let mut desk = Desk::new();
    let a = desk.open();
    move_up(&mut desk);
    assert_eq!(at(&desk), (ws(1), Some(a)));
}

#[test]
fn a_fullscreen_window_moves_on_fullscreen() {
    let mut desk = Desk::new();
    let a = desk.open();
    desk.act(Action::ToggleFullscreen);
    move_down(&mut desk);
    assert_eq!(at(&desk), (ws(2), Some(a)));
    let column = &desk.layout.workspace(ws(2)).unwrap().columns()[0];
    assert!(column.fullscreen());
}

#[test]
fn a_float_is_nudged_to_the_edge_and_then_goes_on_at_the_same_place() {
    let mut desk = Desk::new();
    let a = desk.open();
    desk.act(Action::SetFloating {
        window: a,
        on: true,
    });
    for _ in 0..40 {
        move_down(&mut desk);
        if desk.layout.current_workspace() != ws(1) {
            break;
        }
    }
    assert_eq!(at(&desk), (ws(2), Some(a)));
    let there = desk.rect(a);
    move_up(&mut desk);
    assert_eq!(desk.layout.current_workspace(), ws(2), "nudged up first");
    assert!(desk.rect(a).loc.y < there.loc.y);
}

#[test]
fn activate_brings_a_window_into_view_wherever_it_is() {
    let mut desk = Desk::new();
    desk.go(7);
    let far = desk.open();
    desk.open_n::<3>();
    desk.go(1);
    let here = desk.open();
    desk.act(Action::Activate(far));
    assert_eq!(desk.focus(), Some(far));
    assert_eq!(desk.active(&id_b()), Some(ws(7)));
    assert_eq!(desk.rect(far).loc.x, 2560 + 4);
    desk.act(Action::CloseWindow(here));
    desk.act(Action::Activate(here));
    assert_eq!(desk.focus(), Some(far), "gone windows can't be activated");
}
