//! Workspaces that belong to no monitor until something is on them.

use super::*;

fn free() -> Desk {
    Desk::with(Config {
        free_workspaces: true,
        ..config(5)
    })
}

fn on(desk: &Desk, n: usize) -> Option<&MonitorId> {
    desk.layout.workspace_monitor(ws(n))
}

fn turn(desk: &mut Desk, on: bool) {
    desk.act(Action::Tune(Tune::FreeWorkspaces(on)));
}

fn to_b(desk: &mut Desk) {
    desk.act(Action::FocusMonitor(name_b()));
}

fn monitor_c() -> MonitorInfo {
    let id = MonitorId::new("Dell", "U2720Q", "C");
    monitor(id, "DP-1", Rect::new(4480, 0, 1920, 1080))
}

#[test]
fn free_monitors_show_the_first_workspaces_nobody_has() {
    let mut desk = free();
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.active(&id_b()), Some(ws(2)));
    desk.act(Action::ConnectMonitor(monitor_c()));
    assert_eq!(desk.active(&monitor_c().id), Some(ws(3)));
}

#[test]
fn accepts_an_empty_workspace_on_the_monitor_with_the_focus() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(4);
    assert_eq!(desk.active(&id_b()), Some(ws(4)));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    // Left empty it is nobody's again, and opens on the other one.
    desk.go(5);
    desk.go(1);
    desk.go(4);
    assert_eq!(desk.active(&id_a()), Some(ws(4)));
    assert_eq!(desk.active(&id_b()), Some(ws(5)));
}

#[test]
fn rejects_moving_a_workspace_that_is_open_elsewhere() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(4);
    let window = desk.open();
    desk.go(5);
    desk.go(1);
    // With a window, out of sight: the focus goes to it.
    desk.go(4);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(window));
    // Empty, but shown.
    desk.go(5);
    desk.go(1);
    desk.go(5);
    assert_eq!(desk.active(&id_b()), Some(ws(5)));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
}

#[test]
fn free_a_column_opens_the_workspace_it_is_moved_to_here() {
    let mut desk = free();
    to_b(&mut desk);
    let window = desk.open();
    desk.act(Action::MoveColumnToWorkspace(ws(7)));
    assert_eq!(desk.strip(7), [[window]]);
    assert_eq!(on(&desk, 7), Some(&id_b()));
    desk.go(1);
    assert_eq!(on(&desk, 7), Some(&id_b()));
}

#[test]
fn free_the_wheel_goes_past_what_is_open_on_the_other_monitor() {
    let mut desk = free();
    desk.act(Action::WheelWorkspace(Vertical::Down));
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
    assert_eq!(desk.active(&id_b()), Some(ws(2)));
}

#[test]
fn free_a_minimized_window_keeps_its_workspace_on_its_monitor() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(4);
    let window = desk.open();
    desk.act(Action::Minimize(window));
    desk.go(5);
    desk.go(1);
    assert!(!desk.layout.is_free(ws(4)));
    assert_eq!(on(&desk, 4), Some(&id_b()));
}

#[test]
fn free_what_an_unplugged_monitor_had_comes_back_to_it() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(4);
    let window = desk.open();
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(on(&desk, 4), Some(&id_a()));
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(desk.active(&id_b()), Some(ws(4)));
    assert_eq!(desk.strip(4), [[window]]);
}

#[test]
fn free_a_monitor_keeps_showing_one_with_windows_when_another_leaves_it() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(4);
    desk.open();
    desk.go(5);
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(5),
        monitor: name_a(),
    });
    assert_eq!(desk.active(&id_a()), Some(ws(5)));
    assert_eq!(desk.active(&id_b()), Some(ws(4)));
}

#[test]
fn free_alike_monitors_are_told_apart() {
    let mut desk = free();
    let twin = monitor(id_b(), "DP-1", Rect::new(4480, 0, 1920, 1080));
    desk.act(Action::ConnectMonitor(twin.clone()));
    desk.act(Action::FocusMonitor(twin.name()));
    desk.go(6);
    assert_eq!(desk.layout.shown_on(&twin.name()), Some(ws(6)));
    assert_eq!(desk.layout.shown_on(&name_b()), Some(ws(2)));
}

#[test]
fn turned_on_what_is_shown_or_has_windows_stays() {
    let mut desk = Desk::new();
    desk.go(9);
    let window = desk.open();
    desk.go(8);
    desk.go(1);
    turn(&mut desk, true);
    assert_eq!(desk.active(&id_b()), Some(ws(8)));
    assert_eq!(on(&desk, 9), Some(&id_b()));
    assert_eq!(desk.strip(9), [[window]]);
    // The rest open here now.
    desk.go(10);
    assert_eq!(desk.active(&id_a()), Some(ws(10)));
}

#[test]
fn a_fresh_start_shows_the_first_ones_and_nothing_slides() {
    let mut desk = Desk::new();
    desk.act(Action::Tune(Tune::AnimateWindows(true)));
    turn(&mut desk, true);
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
    desk.act_moving(Action::StartFree);
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.active(&id_b()), Some(ws(2)));
    assert!(!desk.layout.animating());
}

#[test]
fn rejects_a_fresh_start_where_a_window_is_and_while_workspaces_belong_to_monitors() {
    let mut desk = Desk::new();
    desk.act(Action::StartFree);
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
    desk.go(6);
    desk.open();
    desk.go(1);
    turn(&mut desk, true);
    desk.act(Action::StartFree);
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
}

#[test]
fn turned_off_each_goes_home_and_the_one_in_use_stays_in_sight() {
    let mut desk = free();
    to_b(&mut desk);
    desk.go(3);
    let window = desk.open();
    turn(&mut desk, false);
    for n in 1..=10 {
        let home = if n <= 5 { id_a() } else { id_b() };
        assert_eq!(on(&desk, n), Some(&home), "{n}");
    }
    assert_eq!(desk.focus(), Some(window));
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
}

#[test]
fn rejects_calling_any_workspace_free_while_they_belong_to_monitors() {
    let desk = Desk::new();
    assert!((1..=10).all(|n| !desk.layout.is_free(ws(n))));
}
