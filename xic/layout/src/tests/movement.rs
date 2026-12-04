use super::*;

fn move_column(desk: &mut Desk, to: Horizontal, cross: bool) {
    desk.act(Action::MoveColumn { to, cross });
}

#[test]
fn move_column_left_right() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    move_column(&mut desk, Horizontal::Left, true);
    assert_eq!(desk.strip(1), [[a], [c], [b]]);
    assert_eq!(desk.focus(), Some(c));
    move_column(&mut desk, Horizontal::Right, true);
    assert_eq!(desk.strip(1), [[a], [b], [c]]);
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn move_column_crosses_monitor_at_end() {
    let mut desk = Desk::new();
    desk.go(6);
    let there = desk.open();
    desk.go(1);
    let [a, b] = desk.open_n();
    move_column(&mut desk, Horizontal::Right, true);
    assert_eq!(desk.strip(1), [[a]]);
    assert_eq!(desk.strip(6), [[b], [there]]);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(b));
    move_column(&mut desk, Horizontal::Left, true);
    assert_eq!(desk.strip(1), [[a], [b]]);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn move_column_no_cross_with_period() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    move_column(&mut desk, Horizontal::Right, false);
    assert_eq!(desk.strip(1), [[a], [b]]);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    assert!(desk.effects.is_empty());
}

#[test]
fn move_window_in_column() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::MoveWindow(Vertical::Up));
    assert_eq!(desk.strip(1), [[b, a]]);
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::MoveWindow(Vertical::Up));
    assert_eq!(desk.strip(1), [[b, a]]);
    desk.act(Action::MoveWindow(Vertical::Down));
    assert_eq!(desk.strip(1), [[a, b]]);
}

#[test]
fn consume_into_left() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.strip(1), [vec![a], vec![b, c]]);
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn consume_into_right() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.left();
    desk.act(Action::ConsumeOrExpel(Horizontal::Right));
    assert_eq!(desk.strip(1), [[b, a]]);
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn consume_at_strip_end_does_nothing() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Right));
    assert_eq!(desk.strip(1), [[a], [b]]);
}

#[test]
fn expel_from_column() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::ConsumeOrExpel(Horizontal::Right));
    assert_eq!(desk.strip(1), [[a], [b]]);
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.strip(1), [[b], [a]]);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn consume_last_window_removes_column() {
    let mut desk = Desk::new();
    desk.open_n::<2>();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    assert_eq!(desk.strip(1).len(), 1);
}
