use std::time::Duration;

use layout::{
    Action, Config, Effect, Layout, MonitorId, MonitorInfo, MonitorKey, MonitorName, WindowId,
    WorkspaceDecl, WorkspaceId,
};

use super::super::{Content, Look, Plane, Scene, Sources, Stage, build};
use super::*;
use crate::config::WINDOW_BACKGROUND;
use crate::desktop::fades::Fades;
use crate::server::ClientId;
use crate::shell::XdgId;

const MONITOR: Rect = Rect::new(0, 0, 1000, 600);
const MS: Duration = Duration::from_millis(1);

fn id() -> MonitorId {
    MonitorId::new("make", "model", "0")
}

fn on(layout: &Layout) -> MonitorKey {
    layout.monitor_key(&id()).unwrap()
}

fn act(layout: &mut Layout, action: Action, now: Duration) -> Option<WindowId> {
    let mut effects = Vec::new();
    layout.apply(action, now, &mut effects);
    effects.iter().find_map(|e| match e {
        Effect::Opened(w) => Some(*w),
        _ => None,
    })
}

/// One monitor, two workspaces, windows sliding.
fn layout() -> Layout {
    let decl = |name: &str| WorkspaceDecl {
        name: name.to_owned(),
        monitor: None,
    };
    let mut layout = Layout::new(Config {
        workspaces: vec![decl("1"), decl("2")],
        animate_windows: true,
        gaps: 0,
        ..Config::default()
    });
    let info = MonitorInfo {
        id: id(),
        connector: "x".to_owned(),
        rect: MONITOR,
        work: MONITOR,
    };
    act(&mut layout, Action::ConnectMonitor(info), Duration::ZERO);
    layout
}

/// The scene at `now`, each client window showing one element of colour 1
/// over all of it, and what was kept of closed ones one of colour 2,
/// clipped to the window as the server's is.
fn scene(layout: &Layout, fades: &Fades, now: Duration) -> Scene {
    let mut scene = Scene::default();
    let look = Look::default();
    let monitor = MonitorName {
        id: id(),
        connector: "x".to_owned(),
    };
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: MONITOR.loc,
        size: MONITOR.size,
        sight: None,
        look,
        fades,
        now,
        wallpaper: 0,
    };
    let sources = Sources {
        paint: |_| Paint::Client(Own::default()),
        contents: |_, rect, popups: bool, out: &mut Vec<Element>| {
            if !popups {
                out.push(Element::new(Content::Fill, rect, 1));
            }
        },
        layers: |_: Plane, _: &mut Vec<Element>| {},
        kept: |_, rect, out: &mut Vec<Element>| {
            let mut kept = Element::new(Content::Fill, rect, 2);
            kept.clip = Some(rect);
            out.push(kept);
        },
        own: |_| Own::default(),
    };
    build(&mut scene, stage, sources);
    scene
}

fn coloured(scene: &Scene, colour: u32) -> Vec<Element> {
    scene
        .elements
        .iter()
        .filter(|e| e.colour == colour)
        .copied()
        .collect()
}

#[test]
fn an_opening_window_is_drawn_smaller_and_clear_about_its_centre() {
    let mut layout = layout();
    let window = act(&mut layout, Action::OpenWindow, Duration::ZERO).unwrap();
    let mut fades = Fades::new(200 * MS);
    fades.open(window, Duration::ZERO);
    let start = coloured(&scene(&layout, &fades, Duration::ZERO), 1);
    let [element] = start[..] else {
        panic!("{start:?}")
    };
    assert_eq!(element.opacity, 0.0);
    assert_eq!(
        element.rect,
        Rect::new(50, 30, 900, 540),
        "nine tenths, centred"
    );
    let whole = coloured(&scene(&layout, &fades, 200 * MS), 1);
    assert_eq!((whole[0].rect, whole[0].opacity), (MONITOR, 1.0));
}

#[test]
fn a_closing_window_is_drawn_from_what_was_kept_until_it_has_faded() {
    let mut layout = layout();
    let window = WindowRef {
        client: ClientId::made(1),
        xdg: XdgId::made(1),
    };
    let mut fades = Fades::new(200 * MS);
    // It was a window of the layout's, which has let go of it since.
    let id = act(&mut layout, Action::OpenWindow, Duration::ZERO).unwrap();
    act(&mut layout, Action::CloseWindow(id), Duration::ZERO);
    fades.close(
        id,
        Gone::Client(window),
        (MONITOR, false, false, on(&layout)),
        0.0,
        Duration::ZERO,
    );
    let at = |ms| coloured(&scene(&layout, &fades, ms * MS), 2);
    assert_eq!(at(0)[0].opacity, 1.0);
    let mid = at(100)[0];
    assert!(mid.opacity < 0.5 && mid.rect.size.w < 1000, "{mid:?}");
    assert_eq!(
        mid.clip.map(|c| c.size.w),
        Some(mid.rect.size.w),
        "the clip shrinks too"
    );
    assert_eq!(at(200)[0].opacity, 0.0);
}

#[test]
fn only_a_window_closed_fullscreen_takes_its_black_with_it() {
    for fullscreen in [false, true] {
        let mut layout = layout();
        let window = WindowRef {
            client: ClientId::made(1),
            xdg: XdgId::made(1),
        };
        let mut fades = Fades::new(200 * MS);
        let id = act(&mut layout, Action::OpenWindow, Duration::ZERO).unwrap();
        act(&mut layout, Action::CloseWindow(id), Duration::ZERO);
        fades.close(
            id,
            Gone::Client(window),
            (MONITOR, fullscreen, false, on(&layout)),
            0.0,
            Duration::ZERO,
        );
        let black = coloured(&scene(&layout, &fades, Duration::ZERO), WINDOW_BACKGROUND);
        assert_eq!(black.len(), usize::from(fullscreen), "{black:?}");
    }
}

#[test]
fn a_switch_draws_both_workspaces_where_they_are() {
    let mut layout = layout();
    let one = act(&mut layout, Action::OpenWindow, Duration::ZERO).unwrap();
    act(
        &mut layout,
        Action::FocusWorkspace(WorkspaceId(1)),
        Duration::ZERO,
    );
    act(&mut layout, Action::Tick, Duration::from_secs(1));
    act(&mut layout, Action::OpenWindow, Duration::from_secs(1));
    act(
        &mut layout,
        Action::FocusWorkspace(WorkspaceId(0)),
        Duration::from_secs(2),
    );
    act(&mut layout, Action::Tick, Duration::from_secs(3));
    act(
        &mut layout,
        Action::FocusWorkspace(WorkspaceId(1)),
        Duration::from_secs(3),
    );
    act(&mut layout, Action::Tick, Duration::from_secs(3) + 30 * MS);
    let fades = Fades::default();
    let drawn = coloured(&scene(&layout, &fades, Duration::ZERO), 1);
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    let [leaving, coming] = [drawn[0].rect, drawn[1].rect];
    assert_eq!(coming.loc.y - leaving.loc.y, 600);
    assert!(leaving.loc.y < 0 && coming.loc.y > 0);
    assert_eq!(layout.drawn(one).map(|r| r.loc.y), Some(leaving.loc.y));
}
