//! The scratchpad: windows sent out of the way and brought back floating.

use super::*;

fn hidden(desk: &Desk, window: WindowId) -> bool {
    desk.layout.placement(window).is_none() && desk.layout.contains(window)
}

fn visibility(effects: &[Effect], window: WindowId) -> Vec<bool> {
    let of = |e: &Effect| match *e {
        Effect::Visibility { window: w, visible } if w == window => Some(visible),
        _ => None,
    };
    effects.iter().filter_map(of).collect()
}

fn send(desk: &mut Desk) {
    desk.act(Action::SendToScratchpad);
}

fn toggle(desk: &mut Desk) {
    desk.act(Action::ToggleScratchpad);
}

#[test]
fn scratchpad_takes_the_window_and_brings_it_centred() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let effects = desk.act(Action::SendToScratchpad).to_vec();
    assert_eq!(visibility(&effects, b), [false]);
    assert!(hidden(&desk, b));
    assert_eq!((desk.focus(), desk.width(a)), (Some(a), WHOLE));
    desk.go(2);
    let effects = desk.act(Action::ToggleScratchpad).to_vec();
    assert_eq!(visibility(&effects, b), [true]);
    let placed = desk.layout.placement(b).unwrap();
    assert!(placed.floating && placed.on_screen);
    let work = desk.layout.focused_info().unwrap().work;
    let off = |at: i32, len: i32, start: i32, room: i32| (at - start) - (room - len) / 2;
    let r = placed.rect;
    assert_eq!(off(r.loc.x, r.size.w, work.loc.x, work.size.w), 0);
    assert_eq!(off(r.loc.y, r.size.h, work.loc.y, work.size.h), 0);
    assert_eq!(desk.focus(), Some(b));
    // Again sends it off.
    toggle(&mut desk);
    assert!(hidden(&desk, b));
}

#[test]
fn scratchpad_windows_take_turns() {
    let mut desk = Desk::new();
    let [_, b, c] = desk.open_n();
    send(&mut desk);
    send(&mut desk);
    for expected in [c, b, c] {
        toggle(&mut desk);
        assert_eq!(desk.focus(), Some(expected));
        toggle(&mut desk);
        assert!(hidden(&desk, b) && hidden(&desk, c));
    }
}

#[test]
fn scratchpad_window_in_sight_is_focused_before_it_is_sent() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    send(&mut desk);
    toggle(&mut desk);
    desk.act(Action::ToggleFloatingFocus);
    assert_eq!(desk.focus(), Some(a));
    toggle(&mut desk);
    assert_eq!(desk.focus(), Some(b));
    // Shown on another workspace, it is brought to this one.
    desk.go(2);
    toggle(&mut desk);
    assert_eq!(desk.focus(), Some(b));
    assert_eq!(desk.layout.workspace_of(b), Some(ws(2)));
}

#[test]
fn scratchpad_is_left_by_docking_and_by_closing() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    send(&mut desk);
    toggle(&mut desk);
    desk.act(Action::ToggleFloating);
    assert!(!desk.layout.placement(b).unwrap().floating);
    toggle(&mut desk);
    assert_eq!(desk.focus(), Some(b), "no longer of the scratchpad");
    send(&mut desk);
    desk.act(Action::CloseWindow(b));
    assert!(!desk.layout.contains(b));
    toggle(&mut desk);
}

#[test]
fn scratchpad_window_activated_is_shown() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    send(&mut desk);
    desk.act(Action::Activate(b));
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn scratchpad_outlives_monitors() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    send(&mut desk);
    desk.act(Action::DisconnectMonitor(name_a()));
    desk.act(Action::DisconnectMonitor(name_b()));
    toggle(&mut desk);
    assert!(hidden(&desk, b));
    desk.act(Action::ConnectMonitor(monitor_a()));
    toggle(&mut desk);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn scratchpad_taking_a_tile_leaves_the_focus_in_the_strip() {
    let mut desk = Desk::new();
    let [a, b, c] = desk.open_n();
    desk.act(Action::SetFloating {
        window: a,
        on: true,
    });
    desk.act(Action::Activate(c));
    send(&mut desk);
    assert_eq!(desk.focus(), Some(b));
    assert!(hidden(&desk, c));
}

#[test]
fn scratchpad_takes_a_window_that_is_being_dragged() {
    let mut desk = Desk::new();
    let [_, b] = desk.open_n();
    let rect = desk.rect(b);
    desk.act(Action::Carry {
        window: b,
        rect,
        at: rect.loc,
    });
    send(&mut desk);
    assert!(hidden(&desk, b));
    assert_eq!(desk.layout.carried(), None);
    // What the drag still says of it is nothing.
    desk.act(Action::Carry {
        window: b,
        rect,
        at: rect.loc,
    });
    desk.act(Action::Drop {
        window: b,
        at: rect.loc,
    });
    assert!(hidden(&desk, b));
}
