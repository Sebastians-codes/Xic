use super::*;

#[test]
fn open_places_right_of_focus() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.left();
    let d = desk.open();
    assert_eq!(desk.strip(1), [[a], [d], [b], [c]]);
    assert_eq!(desk.focus(), Some(d));
}

#[test]
fn open_on_empty_workspace() {
    let mut desk = Desk::new();
    desk.go(4);
    let window = desk.open();
    assert_eq!(desk.strip(4), [[window]]);
    assert_eq!(desk.width(window), WHOLE);
}

#[test]
fn close_focus_goes_left_then_right() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.focus(), Some(a));
    desk.act(Action::CloseWindow(a));
    assert_eq!(desk.focus(), Some(c));
}

#[test]
fn close_elsewhere_keeps_focus() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.left();
    desk.act(Action::CloseWindow(a));
    assert_eq!(desk.focus(), Some(b));
    desk.act(Action::CloseWindow(c));
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn close_in_stack_focuses_a_sibling() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::CloseWindow(b));
    assert_eq!(desk.focus(), Some(a));
}

#[test]
fn close_last_window_focus_none() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::CloseWindow(window));
    assert_eq!(desk.focus(), None);
    assert!(desk.effects.contains(&Effect::Focus(None)));
    assert_eq!(desk.layout.workspace(ws(1)).unwrap().name(), "1");
}

#[test]
fn close_stale_handle_touches_nothing() {
    let mut desk = Desk::new();
    let old = desk.open();
    desk.act(Action::CloseWindow(old));
    let new = desk.open();
    assert_ne!(old, new);
    desk.act(Action::CloseWindow(old));
    assert!(desk.effects.is_empty());
    assert!(!desk.layout.contains(old));
    assert_eq!(desk.focus(), Some(new));
}
