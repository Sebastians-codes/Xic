use std::time::Duration;

use layout::{
    Action, Config, Effect, MonitorId, MonitorInfo, MonitorName, WindowId, WorkspaceDecl,
    WorkspaceId,
};

use super::*;
use crate::desktop::fades::Gone;
use crate::render::cpu::{Canvas, NoPixels, damage};

const A: Rect = Rect::new(0, 0, 1000, 600);
const B: Rect = Rect::new(1000, 200, 800, 600);

fn id(name: &str) -> MonitorId {
    MonitorId::new("make", name, "0")
}

fn named(name: &str) -> MonitorName {
    MonitorName {
        id: id(name),
        connector: name.to_owned(),
    }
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
    let monitor = named(name);
    let look = Look::default();
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: place.loc,
        size: place.size,
        look: &look,
        fades: &Fades::default(),
        now: Duration::ZERO,
    };
    let sources = Sources {
        paint: |_| Paint::Client { opaque: false },
        contents: |window, rect, popups, _: &mut Vec<Element>| asked.push((window, rect, popups)),
        layers: |_, _: &mut Vec<Element>| {},
        kept: |_, _, _: &mut Vec<Element>| {},
        opaque: |_| false,
    };
    build(&mut scene, stage, sources);
    (scene, asked)
}

#[test]
fn each_monitor_shows_its_own_windows_in_its_own_coordinates() {
    let (layout, windows) = two_monitors();
    let placed = windows.map(|w| layout.placement(w).expect("placed").rect);
    for (at, name, place) in [(0, "a", A), (1, "b", B)] {
        let global = placed[at];
        let own = Rect::new(
            global.loc.x - place.loc.x,
            global.loc.y - place.loc.y,
            global.size.w,
            global.size.h,
        );
        let (scene, asked) = scene(&layout, name, place);
        // Its window's contents, then the popups of every monitor's, all
        // asked for where they are among the monitors.
        let wanted = [
            (windows[at], global, false),
            (windows[0], placed[0], true),
            (windows[1], placed[1], true),
        ];
        assert_eq!(asked, wanted, "{name}");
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

#[test]
fn what_is_asked_for_among_the_monitors_is_brought_to_the_one_drawn() {
    let (layout, windows) = two_monitors();
    let monitor = named("b");
    let look = Look::default();
    let stage = Stage {
        layout: &layout,
        monitor: &monitor,
        origin: B.loc,
        size: B.size,
        look: &look,
        fades: &Fades::default(),
        now: Duration::ZERO,
    };
    let mut scene = Scene::default();
    let global = layout.placement(windows[1]).expect("placed").rect;
    let sources = Sources {
        paint: |_| Paint::Client { opaque: false },
        contents: |_, rect, popups: bool, out: &mut Vec<Element>| {
            if !popups {
                out.push(Element::new(Content::Fill, rect, 7));
            }
        },
        layers: |plane, out: &mut Vec<Element>| {
            if plane == Plane::Overlay {
                out.push(Element::new(Content::Fill, B, 8));
            }
        },
        kept: |_, _, _: &mut Vec<Element>| {},
        opaque: |_| false,
    };
    build(&mut scene, stage, sources);
    let at = |colour| {
        let found = scene.elements.iter().find(|e| e.colour == colour);
        found.expect("drawn").rect
    };
    assert_eq!(at(7).loc, local(global, B.loc).loc);
    assert_eq!(at(8), Rect::new(0, 0, B.size.w, B.size.h));
}

/// What the one monitor's scene is with this look, a client's window saying
/// it shows one element, and one layer element on each plane asked for.
fn looked(layout: &Layout, look: &Look) -> Scene {
    let mut scene = Scene::default();
    let monitor = named("a");
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: A.loc,
        size: A.size,
        look,
        fades: &Fades::default(),
        now: Duration::ZERO,
    };
    let marked = |colour| Element::new(Content::Fill, Rect::new(1, 1, 2, 2), colour);
    let sources = Sources {
        paint: |_| Paint::Client { opaque: false },
        contents: |_, _, popups, out: &mut Vec<Element>| {
            out.push(marked(if popups { 3 } else { 1 }));
        },
        layers: |plane, out: &mut Vec<Element>| {
            // Popups and what is dragged are no layer surfaces.
            let other = matches!(plane, Plane::Popups | Plane::Drag);
            out.push(marked(if other { 4 } else { 2 }));
        },
        kept: |_, _, _: &mut Vec<Element>| {},
        opaque: |_| false,
    };
    build(&mut scene, stage, sources);
    scene
}

fn effects_of(scene: &Scene, colour: u32) -> Vec<(i32, f32)> {
    let those = scene.elements.iter().filter(|e| e.colour == colour);
    those.map(|e| (e.corner_radius, e.opacity)).collect()
}

#[test]
fn windows_and_layers_get_their_corners_and_popups_stay_as_they_are() {
    let (layout, _) = two_monitors();
    let look = Look {
        corner_radius: 10,
        layer_corner_radius: 6,
        inactive_opacity: 0.5,
        ..Look::default()
    };
    // The focus is on the other monitor's window.
    let scene = looked(&layout, &look);
    assert_eq!(effects_of(&scene, 1), [(10, 0.5)]);
    assert_eq!(effects_of(&scene, 2), [(6, 1.0); 3]);
    // The popups of both monitors' windows.
    assert_eq!(effects_of(&scene, 3), [(0, 1.0); 2]);
    assert_eq!(effects_of(&scene, 4), [(0, 1.0); 2]);
}

#[test]
fn only_a_fullscreen_window_has_black_behind_it() {
    let (mut layout, [first, _]) = two_monitors();
    let black = |scene: &Scene| {
        let fills = scene.elements.iter();
        fills
            .filter(|e| e.colour == config::WINDOW_BACKGROUND)
            .count()
    };
    // Whatever the opacity: a client's own alpha lets the wallpaper through.
    assert_eq!(black(&looked(&layout, &Look::default())), 0);
    let mut effects = Vec::new();
    for action in [Action::Activate(first), Action::ToggleFullscreen] {
        layout.apply(action, Duration::from_secs(9), &mut effects);
    }
    assert_eq!(black(&looked(&layout, &Look::default())), 1);
}

#[test]
fn a_fullscreen_window_is_square_and_opaque() {
    let (mut layout, [first, _]) = two_monitors();
    let mut effects = Vec::new();
    for action in [Action::Activate(first), Action::ToggleFullscreen] {
        layout.apply(action, Duration::from_secs(9), &mut effects);
    }
    let look = Look {
        corner_radius: 10,
        active_opacity: 0.5,
        ..Look::default()
    };
    assert_eq!(effects_of(&looked(&layout, &look), 1), [(0, 1.0)]);
}

/// [`two_monitors`] with the focus on "a" and its window.
fn on_a() -> (Layout, WindowId) {
    let (mut layout, [window, _]) = two_monitors();
    act(&mut layout, Action::FocusWorkspace(WorkspaceId(0)));
    (layout, window)
}

/// Whether the scene of monitor "a" says a client covers it.
fn covered(layout: &Layout) -> bool {
    scene(layout, "a", A).0.fullscreen
}

/// Does `action` and lets whatever it moves come to rest.
fn act(layout: &mut Layout, action: Action) {
    let mut effects = Vec::new();
    layout.apply(action, Duration::from_secs(9), &mut effects);
    layout.apply(Action::Tick, Duration::from_secs(90), &mut effects);
}

#[test]
fn accepts_a_scene_as_fullscreen_while_a_client_s_fullscreen_window_covers_the_monitor() {
    let (mut layout, window) = on_a();
    assert!(!covered(&layout), "a window as wide as the monitor is none");
    let on = Action::SetFullscreen { window, on: true };
    layout.apply(on, Duration::from_secs(9), &mut Vec::new());
    assert!(!covered(&layout), "not while the view still moves there");
    act(&mut layout, Action::Tick);
    assert!(covered(&layout));
    assert!(
        !scene(&layout, "b", B).0.fullscreen,
        "not the one beside it"
    );
    act(&mut layout, Action::SetFullscreen { window, on: false });
    assert!(!covered(&layout));
}

#[test]
fn rejects_a_scene_as_fullscreen_once_another_window_is_shown_beside_it() {
    let (mut layout, window) = on_a();
    act(&mut layout, Action::SetFullscreen { window, on: true });
    act(&mut layout, Action::OpenWindow);
    assert!(!covered(&layout));
}

/// What a client's windows on monitor "a" hide of its layers at `now`.
fn hidden(layout: &Layout, fades: &Fades, now: Duration) -> Cover {
    let monitor = named("a");
    let look = Look::default();
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: A.loc,
        size: A.size,
        look: &look,
        fades,
        now,
    };
    cover(stage, |_| Paint::Client { opaque: false })
}

#[test]
fn accepts_every_layer_beneath_as_hidden_only_by_a_fullscreen_window_at_rest() {
    let (mut layout, window) = on_a();
    let fades = Fades::default();
    let now = Duration::from_secs(90);
    assert_eq!(hidden(&layout, &fades, now), Cover::Nothing);
    let on = Action::SetFullscreen { window, on: true };
    layout.apply(on, Duration::from_secs(9), &mut Vec::new());
    // On its way there, the layers beneath show around it.
    assert_eq!(hidden(&layout, &fades, now), Cover::Top);
    act(&mut layout, Action::Tick);
    assert_eq!(hidden(&layout, &fades, now), Cover::All);
}

#[test]
fn rejects_the_layers_beneath_as_hidden_while_the_fullscreen_window_fades_in() {
    let (mut layout, window) = on_a();
    act(&mut layout, Action::SetFullscreen { window, on: true });
    let mut fades = Fades::default();
    let now = Duration::from_secs(90);
    fades.open(window, now);
    assert_eq!(hidden(&layout, &fades, now), Cover::Top);
}

fn shadowed() -> Look {
    let mut look = Look::default();
    look.shadow.on = true;
    look
}

fn is_shadow(element: &Element) -> bool {
    matches!(element.content, Content::Shadow { .. })
}

#[test]
fn shadows_lie_under_every_window_and_are_stronger_under_the_focused_one() {
    let (mut layout, _) = on_a();
    act(&mut layout, Action::OpenWindow);
    let look = shadowed();
    let scene = looked(&layout, &look);
    let places: Vec<_> = (0..scene.elements.len())
        .filter(|&i| is_shadow(&scene.elements[i]))
        .collect();
    let first_content = scene.elements.iter().position(|e| e.colour == 1);
    assert_eq!(places.len(), 2, "{:?}", scene.elements);
    assert!(places.iter().all(|&i| Some(i) < first_content));
    let strengths: Vec<_> = places.iter().map(|&i| scene.elements[i].opacity).collect();
    assert_eq!(strengths, [look.shadow.inactive, look.shadow.strength]);
    // What it can draw on reaches past the window by its blur and offset.
    let cast = scene.elements[places[0]];
    let (blur, offset) = (look.shadow.radius, look.shadow.offset);
    assert_eq!(cast.bounds().loc.y, cast.rect.loc.y + offset - blur);
    assert_eq!(cast.bounds().size.w, cast.rect.size.w + 2 * blur);
}

#[test]
fn a_fullscreen_window_has_neither_shadow_nor_ring() {
    let (mut layout, window) = on_a();
    let decor = |layout: &Layout| {
        let scene = looked(layout, &shadowed());
        let found = scene.elements.iter();
        found
            .filter(|e| is_shadow(e) || matches!(e.content, Content::Border(_)))
            .count()
    };
    assert_eq!(decor(&layout), 2);
    act(&mut layout, Action::SetFullscreen { window, on: true });
    assert_eq!(decor(&layout), 0);
}

#[test]
fn shadows_off_leave_the_picture_as_it_was() {
    let (layout, _) = on_a();
    let mut look = shadowed();
    look.shadow.on = false;
    let off = looked(&layout, &look);
    assert_eq!(off.elements, looked(&layout, &Look::default()).elements);
    assert!(!off.elements.iter().any(is_shadow));
}

/// The colour [`painted`] gives the window at `at` of those it is told.
fn own(at: usize) -> u32 {
    0x10_0000 + at as u32
}

/// Monitor "a" with every window of `windows` painted a colour of its own.
fn painted(
    layout: &Layout,
    windows: &[WindowId],
    (look, fades, now): (&Look, &Fades, Duration),
) -> Scene {
    let mut scene = Scene::default();
    let monitor = named("a");
    let stage = Stage {
        layout,
        monitor: &monitor,
        origin: A.loc,
        size: A.size,
        look,
        fades,
        now,
    };
    let sources = Sources {
        paint: |window: WindowId| Paint::Demo {
            colour: own(windows.iter().position(|&w| w == window).unwrap()),
            number: 1,
        },
        contents: |_, _, _, _: &mut Vec<Element>| {},
        layers: |_, _: &mut Vec<Element>| {},
        kept: |_, _, _: &mut Vec<Element>| {},
        opaque: |_| false,
    };
    build(&mut scene, stage, sources);
    scene
}

/// Opens a window and floats it at `rect` among the monitors.
fn float_at(layout: &mut Layout, rect: Rect) -> WindowId {
    act(layout, Action::OpenWindow);
    let window = layout.focus().unwrap();
    act(layout, Action::PlaceFloating { window, rect });
    window
}

/// Where the content of the window at `at` lies.
fn content_of(scene: &Scene, at: usize) -> usize {
    let found = scene.elements.iter().position(|e| e.colour == own(at));
    found.unwrap()
}

/// A tile, and two floats over it and over each other, the second on top.
fn floated() -> (Layout, [WindowId; 3]) {
    let (mut layout, tile) = on_a();
    let at = |x, y| Rect::new(A.loc.x + x, A.loc.y + y, 120, 90);
    let under = float_at(&mut layout, at(40, 30));
    let top = float_at(&mut layout, at(100, 70));
    (layout, [tile, under, top])
}

#[test]
fn a_float_s_shadow_and_ring_lie_between_it_and_what_is_beneath() {
    let (layout, windows) = floated();
    let look = shadowed();
    let at_rest = (&look, &Fades::default(), Duration::ZERO);
    let scene = painted(&layout, &windows, at_rest);
    let [tile, under, top] = [0, 1, 2].map(|at| content_of(&scene, at));
    let shadows: Vec<_> = (0..scene.elements.len())
        .filter(|&i| is_shadow(&scene.elements[i]))
        .collect();
    let [of_tile, of_under, of_top] = shadows[..] else {
        panic!("{:?}", scene.elements);
    };
    assert!(of_tile < tile && tile < of_under, "{:?}", scene.elements);
    assert!(of_under < under && under < of_top && of_top < top);
    let strength = |at: usize| scene.elements[at].opacity;
    let float = config::SHADOW_FLOAT;
    assert_eq!(strength(of_tile), look.shadow.inactive);
    assert_eq!(strength(of_under), look.shadow.inactive * float);
    assert_eq!(strength(of_top), (look.shadow.strength * float).min(1.0));
    // The focused float's ring is over it, and no other ring is drawn.
    let ringed = |e: &Element| {
        let content = e.content;
        matches!(content, Content::Border(_) | Content::Gradient { .. })
    };
    let rings: Vec<_> = (0..scene.elements.len())
        .filter(|&i| ringed(&scene.elements[i]))
        .collect();
    assert!(matches!(rings[..], [at] if at > top), "{rings:?}");
}

/// Draws `new` over the picture of `old` where they differ: it must come out
/// as `new` drawn whole.
fn repaints(old: &Scene, new: &Scene) {
    let whole = Rect::new(0, 0, new.size.w, new.size.h);
    let draw = |pixels: &mut Vec<u32>, scene: &Scene, areas: &[Rect]| {
        let size = scene.size;
        Canvas { pixels, size }.draw(scene, areas, &mut NoPixels);
    };
    let mut pixels = vec![0; (new.size.w * new.size.h) as usize];
    let mut fresh = pixels.clone();
    draw(&mut fresh, new, &[whole]);
    draw(&mut pixels, old, &[whole]);
    let mut areas = Vec::new();
    damage(Some(old), new, &mut areas);
    assert!(!areas.is_empty());
    draw(&mut pixels, new, &areas);
    let differs = pixels.iter().zip(&fresh).position(|(a, b)| a != b);
    let width = new.size.w as usize;
    let at = differs.map(|i| (i % width, i / width));
    assert_eq!(at, None, "damage {areas:?}");
}

#[test]
fn what_floats_change_is_repainted_with_their_shadows() {
    let (mut layout, windows) = floated();
    let [_, under, top] = windows;
    let look = shadowed();
    let mut fades = Fades::default();
    let mut now = Duration::from_secs(90);
    let mut before = painted(&layout, &windows, (&look, &fades, now));
    let mut next = |layout: &Layout, fades: &Fades, now| {
        let after = painted(layout, &windows, (&look, fades, now));
        repaints(&before, &after);
        before = after;
    };
    let rect = Rect::new(A.loc.x + 130, A.loc.y + 55, 120, 90);
    act(&mut layout, Action::PlaceFloating { window: top, rect });
    next(&layout, &fades, now);
    act(&mut layout, Action::Raise(under));
    next(&layout, &fades, now);
    fades.refocus(Some(top), Some(under), now);
    act(&mut layout, Action::Activate(under));
    now += fades.focus / 3;
    next(&layout, &fades, now);
    now += fades.focus;
    next(&layout, &fades, now);
    act(&mut layout, Action::CloseWindow(under));
    next(&layout, &fades, now);
}

#[test]
fn a_closing_float_s_shadow_lies_over_what_it_closes_above() {
    let (mut layout, windows) = floated();
    let look = shadowed();
    let mut fades = Fades::new(Duration::from_millis(200));
    let rect = layout.drawn(windows[2]).unwrap();
    let on = layout.monitor_key(&id("a")).unwrap();
    act(&mut layout, Action::CloseWindow(windows[2]));
    let gone = Gone::Demo {
        colour: own(3),
        number: 1,
    };
    let now = Duration::from_secs(90);
    fades.close(windows[2], gone, (rect, false, true, on), 1.0, now);
    let scene = painted(&layout, &windows, (&look, &fades, now));
    let [under, closing] = [1, 3].map(|at| content_of(&scene, at));
    let cast = scene.elements[closing - 1];
    assert!(
        under < closing - 1 && is_shadow(&cast),
        "{:?}",
        scene.elements
    );
    assert_eq!(cast.opacity, look.shadow.strength * config::SHADOW_FLOAT);
}
