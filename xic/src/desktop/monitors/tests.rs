use std::time::Duration;

use layout::{Action, MonitorId, WorkspaceId};

use super::*;
use crate::config;
use crate::desktop::{Desktop, Options};

fn id(home: config::Home) -> MonitorId {
    MonitorId::new(home.0, home.1, home.2)
}

/// The beside monitor, right of the panel and half as tall.
fn beside() -> Plug {
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: id(config::ASUS),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 1000, y: 0 },
        scale: scale::ONE,
        refresh: 60_000,
    }
}

/// A panel as the backend's own monitor, and one beside it.
fn two() -> Desktop {
    let mut desktop = Desktop::new(Options::default());
    send(&mut desktop, OWN, Event::Resized(Size { w: 1000, h: 600 }));
    assert!(desktop.plug(&beside()));
    desktop
}

fn send(desktop: &mut Desktop, number: u32, event: Event) {
    let event = desktop.in_logical(number, event);
    desktop.handle_on(number, event, Duration::ZERO);
}

fn focused(desktop: &Desktop) -> &str {
    desktop.focused_monitor().map_or("none", Monitor::connector)
}

fn shows(desktop: &Desktop, connector: &str) -> Option<usize> {
    let monitor = desktop.monitors().find(|m| m.connector() == connector)?;
    desktop.layout().shown_on(monitor.name()).map(|ws| ws.0 + 1)
}

#[test]
fn accepts_a_monitor_beside_the_first_which_takes_its_workspaces() {
    let mut desktop = Desktop::new(Options::default());
    send(&mut desktop, OWN, Event::Resized(Size { w: 1000, h: 600 }));
    let mut panel = beside();
    (panel.id, panel.number) = (id(config::PANEL), 1);
    assert!(desktop.plug(&panel));
    // Unknown monitors host everything until the declared ones come.
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(1));
    assert_eq!(desktop.monitors().count(), 2);
}

#[test]
fn rejects_a_monitor_on_the_own_number_without_pixels_or_on_a_taken_connector() {
    let mut desktop = two();
    let version = desktop.monitors_version();
    let bad: [fn(&mut Plug); 4] = [
        |p| p.number = OWN,
        |p| p.window.h = 0,
        |p| p.connector.clear(),
        |p| (p.number, p.connector) = (2, "HDMI-A-1".into()),
    ];
    for spoil in bad {
        let mut plug = beside();
        spoil(&mut plug);
        assert!(!desktop.plug(&plug), "{plug:?}");
    }
    assert_eq!(desktop.monitors_version(), version);
    assert_eq!(desktop.monitors().count(), 2);
}

#[test]
fn each_monitor_shows_its_declared_workspaces_and_focus_follows_the_pointer() {
    let mut desktop = two();
    assert_eq!(shows(&desktop, "nested"), Some(1));
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(6));
    assert_eq!(focused(&desktop), "nested");
    // Onto the empty monitor: it has the focus, and new windows open there.
    send(&mut desktop, 1, Event::Pointer { x: 10, y: 10 });
    assert_eq!(desktop.pointer(), Some(Point { x: 1010, y: 10 }));
    assert_eq!(focused(&desktop), "HDMI-A-1");
    desktop.apply(Action::OpenWindow);
    assert_eq!(desktop.layout().current_workspace(), WorkspaceId(5));
    send(&mut desktop, OWN, Event::Pointer { x: 10, y: 10 });
    assert_eq!(focused(&desktop), "nested");
}

#[test]
fn leaving_a_monitor_the_pointer_already_left_changes_nothing() {
    let mut desktop = two();
    send(&mut desktop, 1, Event::Pointer { x: 5, y: 5 });
    send(&mut desktop, OWN, Event::PointerLeft);
    assert!(desktop.pointer().is_some());
    assert_eq!(desktop.pointer_on_window(), None, "not on the own monitor");
    send(&mut desktop, 1, Event::PointerLeft);
    assert_eq!(desktop.pointer(), None);
}

#[test]
fn an_unplugged_monitors_workspaces_move_over_and_come_back() {
    let mut desktop = two();
    send(&mut desktop, 1, Event::Pointer { x: 5, y: 5 });
    desktop.apply(Action::OpenWindow);
    desktop.unplug(1);
    assert_eq!(desktop.monitors().count(), 1);
    assert_eq!(desktop.pointer(), None);
    assert_eq!(focused(&desktop), "nested");
    let host = desktop.layout().host_info(WorkspaceId(5));
    assert_eq!(host.map(|m| m.connector.as_str()), Some("nested"));
    assert!(desktop.plug(&beside()));
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(6));
    // The own monitor is never unplugged.
    desktop.unplug(OWN);
    assert_eq!(desktop.monitors().count(), 2);
}

#[test]
fn each_monitor_has_its_scale_place_and_rate() {
    let mut desktop = two();
    let mut plug = beside();
    plug.scale = 240;
    assert!(desktop.plug(&plug));
    let size = |d: &Desktop| d.monitor(1).map(Monitor::size);
    assert_eq!(size(&desktop), Some(Size { w: 300, h: 150 }));
    send(&mut desktop, 1, Event::Pointer { x: 100, y: 60 });
    assert_eq!(desktop.pointer(), Some(Point { x: 1050, y: 30 }));
    send(
        &mut desktop,
        1,
        Event::Presented {
            picture: 1,
            at: Duration::ZERO,
            refresh: 6_944_444,
            sequence: 1,
            flags: 0,
        },
    );
    let rate = |d: &Desktop, n| d.monitor(n).map(|m| m.output().refresh);
    assert_eq!(rate(&desktop, 1), Some(144_000));
    assert_eq!(rate(&desktop, OWN), Some(60_000));
}

#[test]
fn a_work_area_belongs_to_the_monitor_it_is_given_for() {
    let mut desktop = two();
    let tiles = |d: &Desktop, name: &str| {
        let dump = d.layout().dump();
        let line = dump.lines().find(|l| l.contains(name)).map(str::to_owned);
        line.unwrap_or_default()
    };
    desktop.set_work_area("HDMI-A-1", Rect::new(1000, 30, 600, 270));
    assert!(tiles(&desktop, "HDMI-A-1").contains("work 600x270+1000+30"));
    assert!(tiles(&desktop, "monitor* nested").contains("work 1000x600+0+0"));
    desktop.set_work_area("DP-9", Rect::new(0, 0, 1, 1));
    assert!(tiles(&desktop, "monitor* nested").contains("work 1000x600+0+0"));
}

#[test]
fn a_scaled_monitor_leaves_no_gap_and_a_new_one_goes_right_of_the_places() {
    let mut desktop = two();
    desktop.set_scale_of(OWN, 150);
    let other = desktop.monitor(1).expect("there");
    assert_eq!(other.origin(), Point { x: 800, y: 0 });
    // As if both were as they were placed: scaling back overlaps nothing.
    assert_eq!(desktop.free_right(2), 1600);
}
