use super::*;

#[test]
fn pin_makes_full() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::TogglePinFull);
    assert_eq!((desk.width(a), desk.width(b)), (HALF, WHOLE));
}

#[test]
fn pin_stays_full_when_others_open() {
    let mut desk = Desk::new();
    let a = desk.open();
    desk.act(Action::TogglePinFull);
    let [b, c] = desk.open_n();
    assert_eq!(desk.width(a), WHOLE);
    assert_eq!((desk.width(b), desk.width(c)), (HALF, HALF));
}

#[test]
fn unpin_returns_to_half() {
    let mut desk = Desk::new();
    desk.open();
    let b = desk.open();
    desk.act(Action::CyclePresetWidth);
    desk.act(Action::TogglePinFull);
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.width(b), HALF);
}

/// Four columns with the third pinned and focused, one more to its right so
/// the view can't fall back on its own.
fn pinned_third(desk: &mut Desk) -> [WindowId; 4] {
    let windows = desk.open_n();
    desk.left();
    desk.act(Action::TogglePinFull);
    windows
}

#[test]
fn unpin_shows_left_neighbour() {
    let mut desk = Desk::new();
    let [_, b, c, _] = pinned_third(&mut desk);
    assert!(desk.rect(b).right() <= 0, "pinned column fills the view");
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.rect(b).loc.x, 4);
    assert_eq!(desk.rect(c).right(), 2556);
}

#[test]
fn unpin_keeps_focus() {
    let mut desk = Desk::new();
    let [_, _, c, _] = pinned_third(&mut desk);
    desk.act(Action::TogglePinFull);
    assert_eq!(desk.focus(), Some(c));
    assert!(!desk.effects.iter().any(|e| matches!(e, Effect::Focus(_))));
}

#[test]
fn pin_survives_move_to_workspace() {
    let mut desk = Desk::new();
    desk.go(2);
    desk.open();
    desk.go(1);
    let moved = desk.open();
    desk.act(Action::TogglePinFull);
    desk.act(Action::MoveColumnToWorkspace(ws(2)));
    assert_eq!(desk.width(moved), WHOLE);
    assert!(desk.layout.workspace(ws(2)).unwrap().columns()[1].pinned());
}
