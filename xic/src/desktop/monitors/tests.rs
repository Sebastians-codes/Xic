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

/// The laptop's own, right of those.
fn panel() -> Plug {
    let mut panel = beside();
    (panel.number, panel.connector) = (2, "eDP-1".to_owned());
    (panel.id, panel.origin.x) = (id(config::PANEL), 2000);
    panel
}

fn three() -> Desktop {
    let mut desktop = two();
    assert!(desktop.plug(&panel()));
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

/// What the shell is told of where workspace `n` is.
fn told(desktop: &Desktop, n: usize) -> String {
    let mut snapshot = crate::server::Snapshot::default();
    desktop.snapshot(&mut snapshot);
    snapshot.workspaces[n - 1].output.clone()
}

#[test]
fn free_workspaces_start_with_the_first_and_are_on_no_monitor_until_opened() {
    let mut desktop = two();
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(6));
    assert_eq!(told(&desktop, 7), "HDMI-A-1");
    set(&mut desktop, "free-workspaces", "on");
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(2));
    assert_eq!([2, 7].map(|n| told(&desktop, n)), ["HDMI-A-1", ""]);
    let beside = desktop.monitors.named("HDMI-A-1").unwrap().name().clone();
    desktop.apply(Action::FocusMonitor(beside));
    desktop.apply(Action::FocusWorkspace(WorkspaceId(2)));
    assert_eq!(shows(&desktop, "HDMI-A-1"), Some(3));
    assert_eq!([2, 3].map(|n| told(&desktop, n)), ["", "HDMI-A-1"]);
}

#[test]
fn workspaces_are_the_monitors_again_once_they_are_not_free() {
    let mut desktop = two();
    set(&mut desktop, "workspaces", "HDMI-A-1@2,3");
    set(&mut desktop, "free-workspaces", "on");
    // Asked for meanwhile, it holds afterwards.
    set(&mut desktop, "workspaces", "HDMI-A-1@4");
    assert_eq!(told(&desktop, 4), "");
    set(&mut desktop, "free-workspaces", "off");
    let on: Vec<_> = (1..=10).map(|n| told(&desktop, n)).collect();
    let beside = |n: &usize| on[n - 1] == "HDMI-A-1";
    let there: Vec<usize> = (1..=10).filter(beside).collect();
    assert_eq!(there, [4, 6, 7, 8, 9, 10]);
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

/// Two displays of a card, the first as number 0.
fn displays() -> Desktop {
    let mut desktop = Desktop::new(Options::default());
    let mut first = beside();
    (first.number, first.origin.x) = (OWN, 0);
    assert!(desktop.plug(&first));
    assert!(desktop.plug(&panel()));
    desktop
}

#[test]
fn accepts_number_0_standing_empty_while_another_display_stays() {
    let mut desktop = displays();
    send(&mut desktop, 2, Event::Pointer { x: 5, y: 5 });
    desktop.unplug(OWN);
    let numbers: Vec<u32> = desktop.monitors().map(Monitor::number).collect();
    assert_eq!(numbers, [2]);
    assert_eq!(focused(&desktop), "eDP-1");
    assert!(desktop.pointer().is_some(), "not moved off its monitor");
    // The next to come takes the number.
    let mut back = beside();
    back.number = OWN;
    assert!(desktop.plug(&back));
    assert_eq!(desktop.monitors().count(), 2);
}

#[test]
fn accepts_the_last_display_staying_as_number_0_when_it_goes() {
    let mut desktop = displays();
    desktop.unplug(OWN);
    desktop.unplug(2);
    let left: Vec<_> = desktop
        .monitors()
        .map(|m| (m.number(), m.connector()))
        .collect();
    assert_eq!(left, [(OWN, "eDP-1")]);
    // It comes back as number 0, as the first there is.
    let mut back = panel();
    back.number = OWN;
    assert!(desktop.plug(&back));
    assert_eq!(desktop.monitors().count(), 1);
}

/// Sets what `xic set` would.
fn set(desktop: &mut Desktop, key: &str, value: &str) {
    let change = desktop.read_setting(key, value).expect("it takes that");
    desktop.change(change);
}

fn lies(desktop: &Desktop, number: u32) -> (i32, i32) {
    let origin = desktop.monitor(number).map(Monitor::origin);
    origin.map_or((-1, -1), |p| (p.x, p.y))
}

fn host(desktop: &Desktop, workspace: usize) -> &str {
    let host = desktop.layout().host_info(WorkspaceId(workspace - 1));
    host.map_or("none", |m| m.connector.as_str())
}

#[test]
fn accepts_places_the_user_chose_at_once_and_when_one_comes_back() {
    let mut desktop = two();
    let id = beside().id.to_string();
    // Under the panel, and half as large again; the pointer goes along.
    send(&mut desktop, 1, Event::Pointer { x: 90, y: 30 });
    let value = format!("nested@0,0; {id}@100,600*1.5");
    set(&mut desktop, "screens", &value);
    assert_eq!(
        (lies(&desktop, OWN), lies(&desktop, 1)),
        ((0, 0), (100, 600))
    );
    assert_eq!(desktop.monitor(1).map(Monitor::scale), Some(180));
    assert_eq!(desktop.pointer(), Some(Point { x: 190, y: 630 }));
    // On another port it is still that one.
    desktop.unplug(1);
    let mut plug = beside();
    (plug.number, plug.connector) = (2, "DP-3".to_owned());
    assert!(desktop.plug(&plug));
    assert_eq!(lies(&desktop, 2), (100, 600));
    set(&mut desktop, "screens", "auto");
    assert_eq!(lies(&desktop, 2), (1000, 0));
    assert_eq!(desktop.monitor(2).map(Monitor::scale), Some(120));
}

#[test]
fn rejects_a_monitor_nobody_placed_over_one_that_was() {
    let mut desktop = two();
    set(&mut desktop, "screens", "nested@500,0");
    assert_eq!(
        (lies(&desktop, OWN), lies(&desktop, 1)),
        ((500, 0), (1500, 0))
    );
}

#[test]
fn a_monitor_scaled_after_it_was_placed_leaves_no_gap() {
    let mut desktop = two();
    set(&mut desktop, "screens", "nested@0,0*1.25; HDMI-A-1@800,0");
    assert_eq!(lies(&desktop, 1), (800, 0));
    set(&mut desktop, "scale", "nested 1");
    assert_eq!(lies(&desktop, 1), (1000, 0));
    // Placed again, it has the scale it is placed at.
    set(&mut desktop, "screens", "nested@0,0*2; HDMI-A-1@500,0");
    assert_eq!(desktop.monitor(OWN).map(Monitor::scale), Some(240));
    assert_eq!(lies(&desktop, 1), (500, 0));
}

#[test]
fn a_session_starts_on_the_primary_monitor_which_takes_in_what_has_none() {
    let mut desktop = two();
    let mut stranger = panel();
    (stranger.id, stranger.connector) = (MonitorId::new("a", "b", "c"), "DP-9".to_owned());
    assert!(desktop.plug(&stranger));
    // None is the panel: the first monitor stands in for it.
    assert_eq!(
        (host(&desktop, 1), host(&desktop, 6)),
        ("nested", "HDMI-A-1")
    );
    send(&mut desktop, OWN, Event::Pointer { x: 5, y: 5 });
    set(&mut desktop, "primary", "DP-9");
    assert_eq!((host(&desktop, 1), focused(&desktop)), ("DP-9", "DP-9"));
    assert_eq!(desktop.pointer(), Some(Point { x: 2300, y: 150 }));
    // Gone, the first is it again, until it is back.
    desktop.unplug(2);
    assert_eq!(host(&desktop, 1), "nested");
    assert!(desktop.plug(&stranger));
    assert_eq!(host(&desktop, 1), "DP-9");
    set(&mut desktop, "primary", "auto");
    assert_eq!(host(&desktop, 1), "nested");
}

#[test]
fn rejects_the_primary_for_workspaces_a_monitor_with_none_of_its_own_has() {
    let mut desktop = two();
    set(&mut desktop, "primary", "HDMI-A-1");
    assert_eq!(focused(&desktop), "HDMI-A-1", "a session starts there");
    assert_eq!(host(&desktop, 1), "nested", "which would be left with none");
}

#[test]
fn rejects_taking_the_focus_for_the_primary_once_a_window_was_opened() {
    let mut desktop = three();
    send(&mut desktop, 2, Event::Pointer { x: 5, y: 5 });
    desktop.apply(Action::OpenWindow);
    set(&mut desktop, "primary", "HDMI-A-1");
    assert_eq!(focused(&desktop), "eDP-1");
    assert_eq!(desktop.pointer(), Some(Point { x: 2005, y: 5 }));
}

#[test]
fn accepts_workspaces_on_the_monitor_they_were_given_to() {
    let mut desktop = three();
    assert_eq!(
        (host(&desktop, 1), host(&desktop, 6)),
        ("eDP-1", "HDMI-A-1")
    );
    set(&mut desktop, "workspaces", "HDMI-A-1@1,6; nested@7");
    assert_eq!(
        (host(&desktop, 1), host(&desktop, 7)),
        ("HDMI-A-1", "nested")
    );
    assert_eq!(
        (host(&desktop, 2), host(&desktop, 6)),
        ("eDP-1", "HDMI-A-1")
    );
    // What a key moves stays there, though monitors come and go.
    let to = desktop.monitor(OWN).map(|m| m.name().clone());
    desktop.apply(Action::MoveWorkspaceToMonitor {
        workspace: WorkspaceId(0),
        monitor: to.expect("there"),
    });
    desktop.unplug(2);
    assert!(desktop.plug(&panel()));
    assert_eq!(host(&desktop, 1), "nested");
    set(&mut desktop, "workspaces", "auto");
    assert_eq!(
        (host(&desktop, 1), host(&desktop, 7)),
        ("eDP-1", "HDMI-A-1")
    );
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
    assert_eq!(desktop.free_place(2), Point { x: 1600, y: 0 });
}

fn ring(desktop: &Desktop, number: u32) -> [u32; 2] {
    let look = desktop.look_on(desktop.monitor(number).expect("plugged in"));
    [look.focus_ring, look.focus_ring_end]
}

#[test]
fn a_ring_has_its_monitor_s_colours_from_the_first_moment_it_is_there() {
    let mut desktop = two();
    set(&mut desktop, "animations", "on");
    set(&mut desktop, "colour-fade-ms", "1000");
    let given = "nested@ff0000,ff8800; HDMI-A-1@0000ff,00ffff";
    set(&mut desktop, "ring-colours", given);
    assert!(desktop.fades.active(), "both turn to theirs");
    let at = |s| Duration::from_secs(s);
    desktop.handle(Event::Frame, at(2));
    let own = [[0xff_0000, 0xff_8800], [0x00_00ff, 0x00_ffff]];
    assert_eq!([ring(&desktop, OWN), ring(&desktop, 1)], own);
    // Over to the other one and back.
    for (number, connector) in [(1, "HDMI-A-1"), (OWN, "nested")] {
        let event = desktop.in_logical(number, Event::Pointer { x: 10, y: 10 });
        desktop.handle_on(number, event, at(2));
        assert_eq!(focused(&desktop), connector);
        assert_eq!([ring(&desktop, OWN), ring(&desktop, 1)], own);
    }
    // Sent again with one of them new, that one alone turns.
    let other = "nested@ff0000,ff8800; HDMI-A-1@00ff00,00ff00";
    set(&mut desktop, "ring-colours", other);
    desktop.handle(Event::Frame, at(2) + Duration::from_millis(500));
    assert_eq!(ring(&desktop, OWN), own[0]);
    assert_eq!(ring(&desktop, 1), [0x00_8080, 0x00_ff80]);
    set(&mut desktop, "ring-colours", "auto");
    let all = [ring(&desktop, OWN), ring(&desktop, 1)];
    assert_eq!(all, [[config::FOCUS_RING, config::FOCUS_RING_END]; 2]);
}
