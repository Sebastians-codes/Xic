//! Replugging, and monitors that share an identity.

use super::*;

/// A shows 3, B is unplugged, 7 (now a guest on A) is focused with a window.
fn guest_on_a() -> (Desk, WindowId) {
    let mut desk = Desk::new();
    desk.go(3);
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.go(7);
    let window = desk.open();
    (desk, window)
}

#[test]
fn replug_takes_the_focused_workspace_and_focus_home() {
    let (mut desk, window) = guest_on_a();
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
    assert_eq!(desk.active(&id_b()), Some(ws(7)));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn replug_leaves_focus_when_the_focused_workspace_stays() {
    let (mut desk, _) = guest_on_a();
    desk.go(2);
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(desk.active(&id_a()), Some(ws(2)));
    assert_eq!(desk.active(&id_b()), Some(ws(6)));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
}

#[test]
fn replug_of_both_returns_focus_home() {
    let mut desk = Desk::new();
    desk.go(3);
    desk.go(7);
    let window = desk.open();
    desk.act(Action::DisconnectMonitor(name_a()));
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::ConnectMonitor(monitor_a()));
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(desk.active(&id_a()), Some(ws(3)));
    assert_eq!(desk.active(&id_b()), Some(ws(7)));
    assert_eq!(desk.focus(), Some(window));
}

/// B's twin: same make, model and serial, left of A.
fn twin() -> MonitorInfo {
    monitor(id_b(), "DP-1", Rect::new(-1920, 0, 1920, 1080))
}

fn monitors(desk: &Desk) -> usize {
    let dump = desk.layout.dump();
    dump.lines().filter(|l| l.starts_with("monitor")).count()
}

fn connector_of(desk: &Desk, n: usize) -> String {
    let dump = desk.layout.dump();
    let line = dump.lines().find(|l| {
        let mut words = l.split(' ');
        words.next().is_some_and(|w| w.starts_with("workspace"))
            && words.next() == Some(&n.to_string())
    });
    line.unwrap().split(' ').nth(3).unwrap().to_string()
}

#[test]
fn twins_stay_two_monitors() {
    let mut desk = Desk::new();
    desk.act(Action::ConnectMonitor(twin()));
    assert_eq!(monitors(&desk), 3);
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(7),
        monitor: twin().name(),
    });
    assert_eq!(connector_of(&desk, 7), "DP-1");
    assert_eq!(connector_of(&desk, 6), "HDMI-A-1");
    desk.act(Action::DisconnectMonitor(twin().name()));
    assert_eq!(connector_of(&desk, 7), "HDMI-A-1");
    desk.act(Action::ConnectMonitor(twin()));
    assert_eq!(connector_of(&desk, 7), "DP-1");
}

#[test]
fn twin_on_a_lower_connector_takes_nothing() {
    let mut desk = Desk::new();
    desk.go(7);
    let window = desk.open();
    desk.act(Action::ConnectMonitor(twin()));
    for n in 6..=10 {
        assert_eq!(connector_of(&desk, n), "HDMI-A-1", "{n}");
    }
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn twin_hosts_while_the_first_is_away_and_gives_back() {
    let mut desk = Desk::new();
    desk.act(Action::ConnectMonitor(twin()));
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(connector_of(&desk, 7), "DP-1");
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(connector_of(&desk, 7), "HDMI-A-1");
}

#[test]
fn twins_first_plugged_gets_the_workspaces() {
    let mut desk = Desk::unplugged(config(5));
    desk.act(Action::ConnectMonitor(twin()));
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(connector_of(&desk, 6), "DP-1");
}

#[test]
fn twins_need_the_right_connector() {
    let mut desk = Desk::new();
    desk.act(Action::ConnectMonitor(twin()));
    let mut unknown = name_b();
    unknown.connector = "DP-9".into();
    desk.act(Action::DisconnectMonitor(unknown));
    assert_eq!(monitors(&desk), 3);
}

#[test]
fn lone_monitor_ignores_the_connector() {
    let mut desk = Desk::new();
    let mut stale = name_b();
    stale.connector = "DP-9".into();
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(2),
        monitor: stale.clone(),
    });
    assert_eq!(desk.layout.workspace_monitor(ws(2)), Some(&id_b()));
    desk.act(Action::DisconnectMonitor(stale));
    assert_eq!(desk.layout.workspace_monitor(ws(2)), Some(&id_a()));
}

#[test]
fn same_identity_and_connector_is_an_update() {
    let mut desk = Desk::new();
    let key = desk.layout.monitor_key(&id_b());
    let mut resized = monitor_b();
    resized.rect.size.w = 1280;
    resized.work.size.w = 1280;
    desk.act(Action::ConnectMonitor(resized));
    assert_eq!(desk.layout.monitor_key(&id_b()), key);
    assert_eq!(monitors(&desk), 2);
}

#[test]
fn work_area_narrower_than_the_gaps_is_survived() {
    let mut desk = Desk::new();
    let mut sliver = monitor_a();
    sliver.work.size.w = 1;
    desk.act(Action::ConnectMonitor(sliver));
    desk.open_n::<2>();
    desk.left();
}

#[test]
fn accepts_focus_for_a_monitor_by_name_with_what_it_shows() {
    let mut desk = Desk::new();
    desk.act(Action::FocusMonitor(name_b()));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_b()));
    assert_eq!(
        Some(desk.layout.current_workspace()),
        desk.layout.shown_on(&name_b())
    );
}

#[test]
fn rejects_focus_for_a_monitor_that_is_not_there_or_shows_nothing() {
    let mut desk = Desk::new();
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::FocusMonitor(name_b()));
    assert_eq!(desk.layout.focused_monitor(), Some(&id_a()));
}

#[test]
fn accepts_another_primary_which_takes_the_guests_in() {
    let mut desk = Desk::new();
    let mut third = monitor_b();
    (third.id, third.connector) = (MonitorId::new("c", "c", "c"), "DP-4".into());
    desk.act(Action::ConnectMonitor(third.clone()));
    let guests = |desk: &mut Desk, id: MonitorId, on: &str| {
        desk.act(Action::Tune(Tune::Primary(id, Some(on.into()))));
        connector_of(desk, 1)
    };
    let connector = monitor_a().connector;
    assert_eq!(guests(&mut desk, third.id.clone(), "DP-4"), connector);
    desk.act(Action::DisconnectMonitor(name_a()));
    assert_eq!(connector_of(&desk, 1), "DP-4");
    // Of two alike, the one on that connector.
    desk.act(Action::DisconnectMonitor(third.name()));
    desk.act(Action::ConnectMonitor(twin()));
    assert_eq!(guests(&mut desk, id_b(), "DP-1"), "DP-1");
    assert_eq!(guests(&mut desk, id_b(), "HDMI-A-1"), "HDMI-A-1");
}

#[test]
fn rejects_a_primary_that_is_not_there_for_the_first_that_is() {
    let mut desk = Desk::new();
    let gone = MonitorId::new("c", "c", "c");
    desk.act(Action::Tune(Tune::Primary(gone, None)));
    desk.act(Action::DisconnectMonitor(name_a()));
    assert_eq!(connector_of(&desk, 1), "HDMI-A-1");
}

/// One the config does not name, on this connector.
fn stranger(connector: &str, x: i32) -> MonitorInfo {
    let id = MonitorId::new("s", "s", connector);
    monitor(id, connector, Rect::new(x, 0, 1920, 1080))
}

#[test]
fn accepts_a_stranger_in_the_place_of_a_missing_monitor() {
    let mut desk = Desk::new();
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(connector_of(&desk, 6), monitor_a().connector);
    desk.act(Action::ConnectMonitor(stranger("DP-7", 5000)));
    for n in 1..=10 {
        let on = if n <= 5 {
            monitor_a().connector
        } else {
            "DP-7".into()
        };
        assert_eq!(connector_of(&desk, n), on, "{n}");
    }
    assert_eq!(desk.active(&stranger("DP-7", 0).id), Some(ws(6)));
    // The one they belong to has them again once it is back.
    desk.act(Action::ConnectMonitor(monitor_b()));
    assert_eq!(connector_of(&desk, 6), "HDMI-A-1");
    desk.act(Action::DisconnectMonitor(name_b()));
    assert_eq!(connector_of(&desk, 6), "DP-7");
}

#[test]
fn strangers_alone_share_the_workspaces_the_primary_first() {
    let mut desk = Desk::unplugged(config(5));
    desk.act(Action::ConnectMonitor(stranger("DP-7", 0)));
    assert_eq!(connector_of(&desk, 6), "DP-7", "alone it has them all");
    desk.act(Action::ConnectMonitor(stranger("DP-8", 1920)));
    let on = |desk: &Desk| (connector_of(desk, 1), connector_of(desk, 6));
    assert_eq!(on(&desk), ("DP-7".into(), "DP-8".into()));
    let second = stranger("DP-8", 0).id;
    desk.act(Action::Tune(Tune::Primary(second.clone(), None)));
    assert_eq!(on(&desk), ("DP-8".into(), "DP-7".into()));
    assert!(desk.active(&second).is_some_and(|ws| ws.0 < 5));
}

#[test]
fn rejects_a_stranger_while_no_monitor_is_missing() {
    let mut desk = Desk::new();
    desk.act(Action::ConnectMonitor(stranger("DP-7", 5000)));
    for n in 1..=10 {
        assert_ne!(connector_of(&desk, n), "DP-7", "{n}");
    }
}

#[test]
fn a_workspace_moved_to_a_stranger_takes_none_of_the_others_away() {
    let mut desk = Desk::new();
    desk.act(Action::DisconnectMonitor(name_b()));
    desk.act(Action::ConnectMonitor(stranger("DP-7", 5000)));
    desk.act(Action::MoveWorkspaceToMonitor {
        workspace: ws(2),
        monitor: stranger("DP-7", 5000).name(),
    });
    for n in [2, 6, 10] {
        assert_eq!(connector_of(&desk, n), "DP-7", "{n}");
    }
    assert_eq!(connector_of(&desk, 1), monitor_a().connector);
}
