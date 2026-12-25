//! Shadows and the focus ring: where they lie, and what is repainted when
//! they change.

use super::*;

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
fn a_client_s_ring_may_have_a_colour_of_its_own_and_marks_keep_the_ring_s() {
    let mut look = Look {
        client_ring_width: 4,
        focus_ring_end: 0x11_2233,
        ..Look::default()
    };
    let window = Rect::new(10, 10, 100, 60);
    let ring = |look: &Look, around| focus_ring(look, window, around, 0.5).unwrap();
    let gradient = ring(&look, true);
    assert!(matches!(
        gradient.content,
        Content::Gradient { width: 4, .. }
    ));
    look.client_ring = Some(0xe1_e2_e3_33);
    let own = ring(&look, true);
    assert_eq!((own.content, own.colour), (Content::Border(4), 0xe1_e2e3));
    assert_eq!(own.rect, gradient.rect);
    // A fifth, and half of that while the focus is half way there.
    assert!((own.opacity - 0.1).abs() < 0.001, "{}", own.opacity);
    for mark in [ring(&look, false), decor::ring(&look, window, 0, 3)] {
        assert_eq!(mark.colour, look.focus_ring);
        assert!(matches!(mark.content, Content::Gradient { .. }));
    }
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
        sight: None,
        look: *look,
        fades,
        now,
        wallpaper: 0,
    };
    let sources = Sources {
        paint: |window: WindowId| Paint::Demo {
            colour: own(windows.iter().position(|&w| w == window).unwrap()),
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
