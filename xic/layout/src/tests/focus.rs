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

#[test]
fn focus_up_down_crosses_monitor_at_edge() {
    let mut desk = Desk::new();
    let [a, _] = stacked(&mut desk);
    desk.act(Action::FocusWindow(Vertical::Up));
    desk.act(Action::FocusWindow(Vertical::Up));
    assert_eq!(desk.focus(), Some(a), "nothing above");
    // With B above A instead of beside it, the edge leads there.
    let mut above = monitor_b();
    above.rect = Rect::new(0, -1080, 1920, 1080);
    above.work = above.rect;
    desk.act(Action::ConnectMonitor(above));
    desk.act(Action::FocusWindow(Vertical::Up));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    desk.act(Action::FocusWindow(Vertical::Down));
    assert_eq!(desk.focus(), Some(a));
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
