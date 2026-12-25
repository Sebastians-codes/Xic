//! The overview: every workspace of the monitor, small, over the dimmed
//! wallpaper.

use super::*;

/// Monitor "a" with two workspaces, a window on each, the second shown.
fn two_workspaces() -> Layout {
    let decl = |name: &str| WorkspaceDecl {
        name: name.to_owned(),
        monitor: Some(id("a")),
    };
    let mut layout = Layout::new(Config {
        workspaces: vec![decl("1"), decl("2")],
        ..Config::default()
    });
    let info = MonitorInfo {
        id: id("a"),
        connector: "a".to_owned(),
        rect: A,
        work: A,
    };
    act(&mut layout, Action::ConnectMonitor(info));
    act(&mut layout, Action::OpenWindow);
    act(&mut layout, Action::FocusWorkspace(WorkspaceId(1)));
    act(&mut layout, Action::OpenWindow);
    layout
}

/// Monitor "a" with every window painted the colour 1.
fn painted(layout: &Layout) -> Scene {
    let mut scene = Scene::default();
    let monitor = named("a");
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: A.loc,
        size: A.size,
        sight: None,
        look: Look::default(),
        fades: &Fades::default(),
        now: Duration::ZERO,
        wallpaper: 0,
    };
    let sources = Sources {
        paint: |_| Paint::Demo {
            colour: 1,
            number: 1,
        },
        contents: |_, _, _, _: &mut Vec<Element>| {},
        layers: |_, _: &mut Vec<Element>| {},
        kept: |_, _, _: &mut Vec<Element>| {},
        own: |_| Own::default(),
    };
    build(&mut scene, stage, sources);
    scene
}

fn wide(scene: &Scene) -> Vec<Rect> {
    let windows = scene.elements.iter().filter(|e| e.colour == 1);
    windows
        .filter(|e| e.content == Content::Fill)
        .map(|e| e.rect)
        .collect()
}

#[test]
fn every_workspace_is_drawn_small_over_the_dimmed_wallpaper() {
    let mut layout = two_workspaces();
    assert_eq!(wide(&painted(&layout)).len(), 1);
    act(&mut layout, Action::Overview(true));
    let scene = painted(&layout);
    let [above, shown] = wide(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    assert!(above.bottom() <= shown.loc.y, "{above:?} {shown:?}");
    assert!(shown.size.w <= A.size.w / 2, "{shown:?}");
    let dim = scene
        .elements
        .iter()
        .find(|e| e.opacity < 1.0 && e.colour == 0);
    let dim = dim.unwrap_or_else(|| panic!("{}", scene.dump()));
    assert_eq!(dim.rect, Rect::new(0, 0, A.size.w, A.size.h));
}

#[test]
fn a_fullscreen_window_is_drawn_small_and_covers_nothing() {
    let (mut layout, window) = on_a();
    act(&mut layout, Action::SetFullscreen { window, on: true });
    act(&mut layout, Action::Overview(true));
    let scene = painted(&layout);
    assert!(!covers_top(&layout, &named("a")));
    assert!(wide(&scene)[0].size.w < A.size.w, "{}", scene.dump());
    act(&mut layout, Action::Overview(false));
    act(&mut layout, Action::Tick);
    assert!(covers_top(&layout, &named("a")));
}

#[test]
fn a_strip_s_windows_off_the_monitor_are_drawn_once_small_enough_to_show() {
    let mut layout = two_workspaces();
    act(&mut layout, Action::OpenWindow);
    act(&mut layout, Action::OpenWindow);
    let closed = wide(&painted(&layout)).len();
    act(&mut layout, Action::Overview(true));
    // The other workspace's one, and all three of the shown strip.
    let open = wide(&painted(&layout));
    assert!(closed < 3 && open.len() == 4, "{closed} {open:?}");
}

#[test]
fn what_the_pointer_carries_is_drawn_once_small_and_above_all() {
    let mut layout = two_workspaces();
    act(&mut layout, Action::Overview(true));
    let [_, shown] = wide(&painted(&layout))[..] else {
        panic!("two windows");
    };
    // The lower row's window, up over the upper one.
    let window = layout.focus().unwrap();
    let rect = Rect::new(shown.loc.x, 0, shown.size.w, shown.size.h);
    let at = layout::Point {
        x: rect.loc.x,
        y: rect.loc.y,
    };
    act(&mut layout, Action::Carry { window, rect, at });
    let drawn = wide(&painted(&layout));
    let [_, last] = drawn[..] else {
        panic!("{drawn:?}");
    };
    // Lifted: a little larger, about the same middle.
    let middle = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
    assert!(
        last.size.w > rect.size.w && last.size.h > rect.size.h,
        "{last:?}"
    );
    assert_eq!(middle(last), middle(rect), "{last:?} {rect:?}");
}

#[test]
fn every_workspace_lies_on_a_panel_and_the_current_one_is_ringed() {
    let mut layout = two_workspaces();
    act(&mut layout, Action::Overview(true));
    let scene = painted(&layout);
    let (colour, opacity) = config::OVERVIEW_BACKDROP;
    let soft =
        |e: &&Element| e.colour == colour && e.opacity == opacity && e.content == Content::Fill;
    let panels: Vec<_> = scene.elements.iter().filter(soft).collect();
    assert_eq!(panels.len(), 2, "{}", scene.dump());
    let ring = |e: &&Element| {
        e.corner_radius == config::OVERVIEW_BACKDROP_RADIUS && e.content != Content::Fill
    };
    // Each panel has a line to be seen by, the current one's in the ring's.
    let rings: Vec<_> = scene.elements.iter().filter(ring).collect();
    let [above, current] = rings[..] else {
        panic!("{}", scene.dump());
    };
    assert_eq!((above.rect, current.rect), (panels[0].rect, panels[1].rect));
    // By its width too: the ring's colour may be as dull as the others'.
    let width = |e: &Element| match e.content {
        Content::Border(width) | Content::Gradient { width, .. } => width,
        _ => 0,
    };
    assert!(above.opacity < current.opacity);
    assert!(width(current) >= 2 * width(above), "{}", scene.dump());
}

/// What lies beneath the windows: the wallpaper, marked 5, and an applet, 6.
fn beneath(layout: &Layout) -> Scene {
    let mut scene = Scene::default();
    let monitor = named("a");
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: A.loc,
        size: A.size,
        sight: None,
        look: Look::default(),
        fades: &Fades::default(),
        now: Duration::ZERO,
        wallpaper: 0,
    };
    let sources = Sources {
        paint: |_| Paint::Demo {
            colour: 1,
            number: 1,
        },
        contents: |_, _, _, _: &mut Vec<Element>| {},
        layers: |plane, out: &mut Vec<Element>| {
            if plane == Plane::Beneath {
                out.push(Element::new(Content::Fill, A, 5));
                let applet = Rect::new(A.loc.x + 10, A.loc.y + 10, 40, 30);
                out.push(Element::new(Content::Fill, applet, 6));
            }
        },
        kept: |_, _, _: &mut Vec<Element>| {},
        own: |_| Own::default(),
    };
    build(&mut scene, stage, sources);
    scene
}

#[test]
fn applets_fade_out_as_the_overview_opens_and_the_wallpaper_does_not() {
    let mut layout = two_workspaces();
    let opacity = |layout: &Layout, colour| {
        let scene = beneath(layout);
        let found = scene.elements.iter().find(|e| e.colour == colour);
        found.map(|e| e.opacity)
    };
    assert_eq!(opacity(&layout, 6), Some(1.0));
    act(&mut layout, Action::OverviewAt(0.5));
    assert_eq!(opacity(&layout, 6), Some(0.5));
    assert_eq!(opacity(&layout, 5), Some(1.0));
    act(&mut layout, Action::Overview(true));
    assert_eq!(opacity(&layout, 6), None);
    assert_eq!(opacity(&layout, 5), Some(1.0));
}
