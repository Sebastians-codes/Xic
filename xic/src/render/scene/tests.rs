use std::time::Duration;

use layout::{Action, Config, Effect, MonitorInfo, WindowId, WorkspaceDecl, WorkspaceId};

use super::*;

const A: Rect = Rect::new(0, 0, 1000, 600);
const B: Rect = Rect::new(1000, 200, 800, 600);

fn id(name: &str) -> MonitorId {
    MonitorId::new("make", name, "0")
}

/// Two monitors, B to the right of A and lower, each with a workspace that
/// has one window.
fn two_monitors() -> (Layout, [WindowId; 2]) {
    let decl = |name: &str| WorkspaceDecl {
        name: name.to_owned(),
        monitor: Some(id(name)),
    };
    let mut layout = Layout::new(Config {
        workspaces: vec![decl("a"), decl("b")],
        ..Config::default()
    });
    let mut effects = Vec::new();
    let mut act = |layout: &mut Layout, action| {
        effects.clear();
        layout.apply(action, Duration::from_secs(1), &mut effects);
        effects.iter().find_map(|e| match e {
            Effect::Opened(window) => Some(*window),
            _ => None,
        })
    };
    for (name, rect) in [("a", A), ("b", B)] {
        let info = MonitorInfo {
            id: id(name),
            connector: name.to_owned(),
            rect,
            work: rect,
        };
        act(&mut layout, Action::ConnectMonitor(info));
    }
    let windows = [0, 1].map(|workspace| {
        act(&mut layout, Action::FocusWorkspace(WorkspaceId(workspace)));
        act(&mut layout, Action::OpenWindow).expect("opened")
    });
    (layout, windows)
}

/// The scene of the monitor at `place`, and where its windows' contents and
/// popups were asked for.
fn scene(layout: &Layout, name: &str, place: Rect) -> (Scene, Vec<(WindowId, Rect, bool)>) {
    let mut scene = Scene::default();
    let mut asked = Vec::new();
    let monitor = id(name);
    let look = Look::default();
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: place.loc,
        size: place.size,
        look: &look,
    };
    build(
        &mut scene,
        stage,
        |_| Paint::Client,
        |window, rect, popups, _| asked.push((window, rect, popups)),
        |_, _| {},
    );
    (scene, asked)
}

#[test]
fn each_monitor_shows_its_own_windows_in_its_own_coordinates() {
    let (layout, windows) = two_monitors();
    for (window, name, place) in [(windows[0], "a", A), (windows[1], "b", B)] {
        let global = layout.placement(window).expect("placed").rect;
        let own = Rect::new(
            global.loc.x - place.loc.x,
            global.loc.y - place.loc.y,
            global.size.w,
            global.size.h,
        );
        let (scene, asked) = scene(&layout, name, place);
        assert_eq!(asked, [(window, own, false), (window, own, true)], "{name}");
        // The background covers the monitor from its corner.
        let whole = Rect::new(0, 0, place.size.w, place.size.h);
        assert_eq!(scene.elements[0].rect, whole);
        // The ring of the focused window lies around it there too.
        let ring = scene
            .elements
            .iter()
            .find(|e| matches!(e.content, Content::Border(_)));
        if let Some(ring) = ring {
            assert!(intersection(ring.rect, own).size == own.size, "{ring:?}");
        }
    }
}
