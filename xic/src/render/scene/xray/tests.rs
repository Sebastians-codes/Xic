use std::time::Duration;

use layout::{
    Action, Config, Effect, Layout, MonitorId, MonitorInfo, MonitorName, WindowId, WorkspaceDecl,
};

use super::super::{Look, Plane, Scene, Sources, build};
use super::*;
use crate::desktop::fades::{Fades, Gone};
use crate::render::blur::Blur;
use crate::render::scene::{Backdrop, SurfaceKey};
use crate::server::{Handle, WindowRef};
use crate::shell::XdgId;

const SCREEN: Rect = Rect::new(0, 0, 1000, 600);
const FLOAT: Rect = Rect::new(300, 200, 200, 100);
/// What the test's elements are told by.
const PAPER: u32 = 1;
const APPLET: u32 = 2;
const OWN: u32 = 3;

fn id() -> MonitorId {
    MonitorId::new("make", "model", "0")
}

fn act(layout: &mut Layout, action: Action) -> Option<WindowId> {
    let mut effects = Vec::new();
    layout.apply(action, Duration::ZERO, &mut effects);
    effects.iter().find_map(|e| match e {
        Effect::Opened(window) => Some(*window),
        _ => None,
    })
}

/// A window that floats over another, which fills the monitor.
fn floated() -> (Layout, WindowId) {
    let mut layout = Layout::new(Config {
        workspaces: vec![WorkspaceDecl {
            name: "1".to_owned(),
            monitor: Some(id()),
        }],
        ..Config::default()
    });
    let info = MonitorInfo {
        id: id(),
        connector: "x".to_owned(),
        rect: SCREEN,
        work: SCREEN,
    };
    act(&mut layout, Action::ConnectMonitor(info));
    act(&mut layout, Action::OpenWindow);
    let window = act(&mut layout, Action::OpenWindow).expect("opened");
    let rect = FLOAT;
    act(&mut layout, Action::PlaceFloating { window, rect });
    (layout, window)
}

fn blurred(area: Rect) -> Element {
    let key = SurfaceKey {
        client: Handle::made(1),
        surface: Handle::made(1),
    };
    let blur = Blur::default();
    let mut element = Element::new(Content::Backdrop(Backdrop { key, area, blur }), area, 0);
    element.clip = Some(area);
    element
}

/// How the floating window is, and what is asked for.
struct Case {
    look: Look,
    own: Own,
    /// What it asked to have blurred, within itself.
    blur: Option<Rect>,
    fades: Fades,
}

impl Case {
    fn new(see_through: bool) -> Self {
        let mut look = Look {
            corner_radius: 12,
            ..Look::default()
        };
        (look.xray.windows, look.xray.panels) = (true, false);
        look.shadow.on = false;
        Case {
            look,
            own: Own {
                opacity: None,
                see_through,
            },
            blur: None,
            fades: Fades::default(),
        }
    }

    /// Windows show `OWN` where they are, a wallpaper covers the monitor and
    /// an applet lies on the bottom layer, beneath the floating window.
    fn scene(&self, layout: &Layout, float: WindowId) -> Scene {
        let mut scene = Scene::default();
        let monitor = MonitorName {
            id: id(),
            connector: "x".to_owned(),
        };
        let stage = Stage {
            layout,
            monitor: &monitor,
            origin: SCREEN.loc,
            size: SCREEN.size,
            sight: None,
            look: self.look,
            fades: &self.fades,
            now: Duration::ZERO,
            wallpaper: 0,
        };
        let sources = Sources {
            paint: |window| match window == float {
                true => Paint::Client(self.own),
                false => Paint::Client(Own::default()),
            },
            contents: |window, rect: Rect, popups, out: &mut Vec<Element>| {
                if popups || window != float {
                    return;
                }
                out.extend(self.blur.map(|r| {
                    let (x, y) = (rect.loc.x + r.loc.x, rect.loc.y + r.loc.y);
                    blurred(Rect::new(x, y, r.size.w, r.size.h))
                }));
                out.push(Element::new(Content::Fill, rect, OWN));
            },
            layers: |plane, out: &mut Vec<Element>| match plane {
                Plane::Wallpaper => out.push(Element::new(Content::Fill, SCREEN, PAPER)),
                Plane::Beneath => out.push(Element::new(Content::Fill, FLOAT, APPLET)),
                Plane::Top | Plane::Popups => out.push(blurred(Rect::new(0, 0, 90, 30))),
                _ => {}
            },
            kept: |_, rect, out: &mut Vec<Element>| {
                out.push(Element::new(Content::Fill, rect, OWN));
            },
            own: |_| self.own,
        };
        build(&mut scene, stage, sources);
        scene
    }

    fn of_float(&self) -> Scene {
        let (layout, window) = floated();
        self.scene(&layout, window)
    }
}

/// The wallpaper where it is drawn once more, and where that is among all.
fn again(scene: &Scene) -> Vec<(usize, Element)> {
    let papers = scene.elements.iter().copied().enumerate();
    papers
        .filter(|(at, e)| e.colour == PAPER && *at >= scene.wallpaper)
        .collect()
}

fn frosted(scene: &Scene) -> Vec<Element> {
    let all = scene.elements.iter().copied();
    all.filter(|e| matches!(e.content, Content::Frosted(_)))
        .collect()
}

#[test]
fn the_wallpaper_is_what_lies_on_the_background_layer_and_the_background() {
    let scene = Case::new(false).of_float();
    let marks: Vec<_> = scene.elements[..scene.wallpaper].iter().collect();
    assert_eq!(marks.last().map(|e| e.colour), Some(PAPER), "{marks:?}");
    assert_eq!(scene.elements[scene.wallpaper].colour, APPLET);
}

#[test]
fn accepts_a_window_seen_through_and_draws_the_wallpaper_right_beneath_it() {
    let scene = Case::new(true).of_float();
    let [(at, paper)] = again(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    // The wallpaper stays where it is; the window is only the hole.
    assert_eq!((paper.rect, paper.clip), (SCREEN, Some(FLOAT)));
    assert_eq!((paper.corner_radius, paper.opacity), (12, 1.0));
    let next = scene.elements[at + 1];
    assert_eq!((next.colour, next.rect), (OWN, FLOAT));
}

#[test]
fn accepts_a_solid_window_that_is_made_faint_with_the_wallpaper_blurred_beneath_it() {
    let mut case = Case::new(false);
    case.own.opacity = Some(0.6);
    let scene = case.of_float();
    let [piece] = frosted(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    // Blurred as strongly as anywhere, and rounded with the window.
    assert_eq!((piece.rect, piece.opacity), (FLOAT, 1.0));
    assert_eq!(piece.corner_radius, 12);
    let at = scene.elements.iter().position(|e| *e == piece);
    let next = scene.elements[at.expect("found") + 1];
    assert_eq!((next.colour, next.opacity), (OWN, 0.6));
    assert_eq!(again(&scene), [], "none of it sharp");
}

#[test]
fn a_faint_window_has_the_sharp_wallpaper_beneath_it_with_blur_off() {
    let mut case = Case::new(false);
    case.own.opacity = Some(0.6);
    case.look.blur.on = false;
    let scene = case.of_float();
    let [(at, paper)] = again(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    assert_eq!((paper.opacity, scene.elements[at + 1].opacity), (1.0, 0.6));
    assert_eq!(frosted(&scene), []);
}

#[test]
fn rejects_solid_fullscreen_and_carried_windows_and_any_with_it_off() {
    assert_eq!(again(&Case::new(false).of_float()), [], "solid");
    let mut off = Case::new(true);
    off.look.xray.windows = false;
    assert_eq!(again(&off.of_float()), [], "off");
    let case = Case::new(true);
    let (mut layout, window) = floated();
    act(&mut layout, Action::SetFullscreen { window, on: true });
    assert_eq!(again(&case.scene(&layout, window)), [], "fullscreen");
    let one = |carried| {
        let mut elements = vec![Element::new(Content::Fill, SCREEN, PAPER)];
        let monitor = MonitorName {
            id: id(),
            connector: "x".to_owned(),
        };
        let stage = Stage {
            layout: &layout,
            monitor: &monitor,
            origin: SCREEN.loc,
            size: SCREEN.size,
            sight: None,
            look: case.look,
            fades: &case.fades,
            now: Duration::ZERO,
            wallpaper: 1,
        };
        let one = One {
            rect: FLOAT,
            painted: Paint::Client(case.own),
            corner_radius: 0,
            opacity: 0.8,
            fullscreen: false,
            come: (1.0, 1.0),
            carried,
        };
        super::window(&mut elements, stage, &one, |_| {});
        elements.len() - 1
    };
    assert_eq!((one(false), one(true)), (1, 0), "carried");
}

#[test]
fn what_a_window_has_blurred_is_cut_from_the_wallpaper_s_picture() {
    let mut case = Case::new(true);
    case.own.opacity = Some(0.6);
    case.blur = Some(Rect::new(0, 0, FLOAT.size.w, FLOAT.size.h));
    let scene = case.of_float();
    let [piece] = frosted(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    let Content::Frosted(of) = piece.content else {
        unreachable!();
    };
    assert_eq!((piece.rect, piece.opacity), (FLOAT, 1.0));
    assert_eq!((of.monitor, of.drawn), (SCREEN, SCREEN));
    assert_eq!(of.blur, case.look.blur);
    // It is all behind the window there is to see.
    assert_eq!(again(&scene), []);
    // Made faint, one that asked for less has the rest blurred too.
    case.blur = Some(Rect::new(0, 0, FLOAT.size.w, 20));
    let scene = case.of_float();
    assert_eq!((frosted(&scene).len(), again(&scene).len()), (2, 0));
    // One that lets through by itself alone has the wallpaper around that.
    case.own.opacity = None;
    let scene = case.of_float();
    assert_eq!((frosted(&scene).len(), again(&scene).len()), (1, 1));
    let sharp = again(&scene)[0].0;
    let pieces = scene.elements.iter();
    let piece = pieces.clone().position(|e| *e == frosted(&scene)[0]);
    assert!(piece > Some(sharp), "{}", scene.dump());
}

#[test]
fn panels_are_seen_through_to_it_unless_that_is_off_and_popups_never() {
    let mut case = Case::new(false);
    let blurs = |scene: &Scene| {
        let all = scene.elements.iter();
        all.filter(|e| matches!(e.content, Content::Backdrop(_)))
            .count()
    };
    let scene = case.of_float();
    assert_eq!((frosted(&scene).len(), blurs(&scene)), (0, 2));
    case.look.xray = Look::default().xray;
    assert!(case.look.xray.windows, "as shipped");
    let scene = case.of_float();
    assert_eq!((frosted(&scene).len(), blurs(&scene)), (1, 1));
}

#[test]
fn a_window_opening_or_closing_grows_over_a_wallpaper_that_stays() {
    let (mut layout, window) = floated();
    let mut case = Case::new(true);
    case.fades = Fades::new(Duration::from_millis(200));
    case.fades.open(window, Duration::ZERO);
    let small = |scene: &Scene| {
        let [(at, paper)] = again(scene)[..] else {
            panic!("{}", scene.dump());
        };
        let own = scene.elements[at + 1];
        assert_eq!(paper.rect, SCREEN);
        assert_eq!((paper.clip, paper.opacity), (Some(own.rect), own.opacity));
        own.rect
    };
    let opening = small(&case.scene(&layout, window));
    assert!(opening.size.w < FLOAT.size.w, "{opening:?}");
    let on = layout.placement(window).expect("placed").monitor;
    act(&mut layout, Action::CloseWindow(window));
    let closed = WindowRef {
        client: Handle::made(1),
        xdg: XdgId::made(1),
    };
    case.fades = Fades::new(Duration::from_millis(200));
    let place = (FLOAT, false, true, on);
    let gone = Gone::Client(closed);
    case.fades.close(window, gone, place, 1.0, Duration::ZERO);
    assert_eq!(small(&case.scene(&layout, window)), FLOAT);
}

#[test]
fn in_the_overview_it_is_drawn_small_with_the_window() {
    let (mut layout, window) = floated();
    act(&mut layout, Action::OverviewAt(1.0));
    let mut case = Case::new(true);
    let scene = case.scene(&layout, window);
    let [(at, paper)] = again(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    assert!(paper.rect.size.w < SCREEN.size.w, "{paper:?}");
    assert_eq!(paper.clip, Some(scene.elements[at + 1].rect));
    // And so is the picture that blurred pieces are cut from.
    case.blur = Some(Rect::new(0, 0, FLOAT.size.w, FLOAT.size.h));
    let scene = case.scene(&layout, window);
    let [piece] = frosted(&scene)[..] else {
        panic!("{}", scene.dump());
    };
    let Content::Frosted(of) = piece.content else {
        unreachable!();
    };
    assert_eq!((of.monitor, of.drawn), (SCREEN, paper.rect));
    assert_eq!(again(&scene), []);
}
