use super::*;

#[test]
fn ws_configured_set_exists_at_start() {
    let desk = Desk::new();
    let names: Vec<_> = desk.layout.workspaces().iter().map(|w| w.name()).collect();
    assert_eq!(names, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
    assert!(
        desk.layout
            .workspaces()
            .iter()
            .all(|w| w.columns().is_empty())
    );
}

#[test]
fn ws_assigned_by_identity() {
    let desk = Desk::new();
    for n in 1..=10 {
        let expected = if n <= 5 { id_a() } else { id_b() };
        assert_eq!(desk.layout.workspace_monitor(ws(n)), Some(&expected), "{n}");
    }
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
}

#[test]
fn ws_assignment_ignores_plug_order() {
    let mut desk = Desk::unplugged(config(5));
    desk.act(Action::ConnectMonitor(monitor_b()));
    desk.act(Action::ConnectMonitor(monitor_a()));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
}

#[test]
fn ws_identity_survives_connector_rename() {
    let mut desk = Desk::new();
    desk.act(Action::DisconnectMonitor(name_b()));
    let mut renamed = monitor_b();
    renamed.connector = "DP-3".into();
    desk.act(Action::ConnectMonitor(renamed));
    for n in 6..=10 {
        assert_eq!(desk.layout.workspace_monitor(ws(n)), Some(&id_b()));
    }
}

#[test]
fn ws_any_count_per_monitor() {
    let mut desk = Desk::with(config(10));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.active(&id_b()), None);
    let window = desk.open();
    // A monitor that shows nothing takes neither focus nor columns.
    desk.right();
    desk.act(Action::MoveColumn {
        to: Horizontal::Right,
        cross: true,
    });
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    assert_eq!(desk.strip(1), [[window]]);
}

#[test]
fn ws_no_spare_workspace() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::CloseWindow(window));
    assert_eq!(desk.layout.workspaces().len(), 10);
}

#[test]
fn ws_focus_by_number_crosses_monitor() {
    let mut desk = Desk::new();
    desk.go(7);
    let there = desk.open();
    desk.go(1);
    desk.go(7);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.active(&id_b()), Some(ws(7)));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.focus(), Some(there));
}

#[test]
fn ws_focus_empty_workspace_works() {
    let mut desk = Desk::new();
    desk.open();
    desk.go(3);
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
    assert_eq!(desk.focus(), None);
}

#[test]
fn ws_unplug_moves_to_primary() {
    let mut desk = Desk::new();
    desk.go(7);
    let [a, b] = desk.open_n();
    desk.act(Action::DisconnectMonitor(name_b()));
    for n in 6..=10 {
        assert_eq!(desk.layout.workspace_monitor(ws(n)), Some(&id_a()));
    }
    assert_eq!(desk.strip(7), [[a], [b]]);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    desk.go(7);
    assert_eq!(desk.focus(), Some(b));
}

#[test]
fn ws_replug_returns_home() {
    let mut desk = Desk::new();
    desk.go(7);
    let [a, b, c] = desk.open_n();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::ConnectMonitor(monitor_b()));
    for n in 6..=10 {
        assert_eq!(desk.layout.workspace_monitor(ws(n)), Some(&id_b()));
    }
    assert_eq!(desk.strip(7), [vec![a], vec![b, c]]);
    assert_eq!(desk.active(&id_b()), Some(ws(7)));
}

#[test]
fn ws_unplug_keeps_active_on_primary() {
    let mut desk = Desk::new();
    desk.go(3);
    desk.go(7);
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
}

#[test]
fn ws_survive_with_no_monitor() {
    let mut desk = Desk::new();
    desk.go(7);
    desk.act(Action::DisconnectMonitor(name_a()));
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(desk.focus(), None);
    let window = desk.open();
    desk.act(Action::ConnectMonitor(monitor_a()));
    assert_eq!(desk.active(&id_a()), Some(ws(7)));
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn ws_move_to_monitor_action() {
    let mut desk = Desk::new();
    desk.go(3);
    let window = desk.open();
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(3),
        monitor: name_b(),
    });
    assert_eq!(desk.layout.workspace_monitor(ws(3)), Some(&id_b()));
    assert_eq!(desk.strip(3), [[window]]);
    // The focused workspace takes focus along; A falls back to another.
    assert_eq!(desk.active(&id_b()), Some(ws(3)));
    assert_eq!(desk.focus(), Some(window));
    assert_eq!(desk.active(&id_a()), Some(ws(1)));
    assert_eq!(desk.width(window), 1912);
}

#[test]
fn ws_move_other_workspace_keeps_focus() {
    let mut desk = Desk::new();
    let window = desk.open();
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(3),
        monitor: name_b(),
    });
    assert_eq!(desk.focus(), Some(window));
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
}

#[test]
fn ws_move_to_missing_monitor_refused() {
    let mut desk = Desk::new();
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(3),
        monitor: name_b(),
    });
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(desk.layout.workspace_monitor(ws(3)), Some(&id_a()));
}

#[test]
fn ws_move_column_to_workspace() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    desk.act(Action::MoveColumnToWorkspace(ws(7)));
    assert_eq!(desk.strip(7), [[b]]);
    assert_eq!(desk.strip(1), [[a]]);
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    assert_eq!(desk.focus(), Some(a));
}

fn wheel(desk: &mut Desk, to: Vertical, ms: u64) {
    desk.now = std::time::Duration::from_millis(ms);
    desk.act_moving(Action::WheelWorkspace(to));
}

#[test]
fn ws_wheel_steps_on_this_monitor() {
    let mut desk = Desk::new();
    wheel(&mut desk, Vertical::Down, 1000);
    assert_eq!(desk.active(&id_a()), Some(ws(2)));
    desk.go(5);
    wheel(&mut desk, Vertical::Down, 2000);
    assert_eq!(desk.active(&id_a()), Some(ws(5)));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
    wheel(&mut desk, Vertical::Up, 3000);
    assert_eq!(desk.active(&id_a()), Some(ws(4)));
}

#[test]
fn ws_wheel_cooldown() {
    let mut desk = Desk::new();
    wheel(&mut desk, Vertical::Down, 0);
    wheel(&mut desk, Vertical::Down, 100);
    assert_eq!(desk.active(&id_a()), Some(ws(2)));
    wheel(&mut desk, Vertical::Down, 200);
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
}
