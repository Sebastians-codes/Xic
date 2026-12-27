//! Windows drawn small on a surface of the shell's, as the previews beside its
//! dock: where and when it says, and out of shares.

use super::shares::{RULES, secret, shared_at};
use super::*;
use wire::proto::{Iface, wl_display, wp_alpha_modifier_surface_v1, wp_alpha_modifier_v1};

const DIGIT_2: u32 = 3;
/// A place on the surface of [`setup`], its middle and what is beside it.
const PLACE: [i32; 4] = [20, 20, 100, 60];
const MIDDLE: (i32, i32) = (70, 50);
const BESIDE: (i32, i32) = (150, 50);

/// Two windows, the first one green all over, left behind on their workspace,
/// and a yellow surface in the corner of the monitor.
fn setup() -> (EventLoop, Vec<App>, Panel, u32, Up) {
    let (mut server, mut apps, mut p, id) = choosing(16);
    let first = &mut apps[0];
    let buffer = first.c.painted(first.s.graphics, SCREEN, GREEN);
    first.c.attach(first.window.surface, Some(buffer));
    first.c.commit(first.window.surface);
    first.c.roundtrip(&mut server);
    let up = p.map(&mut server, corner(YELLOW));
    keys(&mut server, LOGO, DIGIT_2);
    server.advance(Duration::from_secs(2));
    server.input(Input::Backend(Event::Frame));
    assert_eq!(at(&mut server, MIDDLE), YELLOW);
    (server, apps, p, id, up)
}

fn corner(colour: u32) -> Ask {
    ask(layer::OVERLAY, CORNER, (200, 100), colour)
}

fn at(server: &mut EventLoop, (x, y): (i32, i32)) -> u32 {
    pixel(server, x, y)
}

fn list(p: &mut Panel, id: u32, surface: u32, windows: &[u32]) {
    p.c.send(|out| req::pictures(out, id, surface));
    for &window in windows {
        add(p, id, surface, window, PLACE);
    }
}

fn add(p: &mut Panel, id: u32, surface: u32, window: u32, [x, y, w, h]: [i32; 4]) {
    p.c.send(|out| req::picture(out, id, surface, window, x, y, w, h));
}

fn commit(server: &mut EventLoop, p: &mut Panel, up: Up) {
    p.c.commit(up.surface);
    p.c.roundtrip(server);
}

/// The first window shown on the surface.
fn shown() -> (EventLoop, Vec<App>, Panel, u32, Up) {
    let (mut server, apps, mut p, id, up) = setup();
    list(&mut p, id, up.surface, &[1]);
    commit(&mut server, &mut p, up);
    (server, apps, p, id, up)
}

#[test]
fn a_window_is_shown_in_its_place_from_the_surfaces_commit_until_another_list() {
    let (mut server, _apps, mut p, id, up) = setup();
    list(&mut p, id, up.surface, &[1]);
    p.c.roundtrip(&mut server);
    assert_eq!(at(&mut server, MIDDLE), YELLOW, "not committed yet");
    commit(&mut server, &mut p, up);
    assert_eq!(at(&mut server, MIDDLE), GREEN);
    assert_eq!(at(&mut server, BESIDE), YELLOW);
    commit(&mut server, &mut p, up);
    assert_eq!(at(&mut server, MIDDLE), GREEN, "it stands");
    list(&mut p, id, up.surface, &[]);
    commit(&mut server, &mut p, up);
    assert_eq!(at(&mut server, MIDDLE), YELLOW);
}

/// The shell goes to a window as its picture is pressed, the button still
/// down.
#[test]
fn a_press_on_a_picture_brings_the_pointer_to_the_window() {
    let (mut server, mut apps, mut p, id, _) = shown();
    let left = |pressed| {
        let code = 0x110;
        Input::Backend(Event::Button { code, pressed })
    };
    let (x, y) = MIDDLE;
    server.input(Input::Backend(Event::Pointer { x, y }));
    server.input(left(true));
    p.c.send(|out| req::go_to_window(out, id, 1));
    p.c.roundtrip(&mut server);
    let entered = |app: &mut App, server: &mut EventLoop| {
        app.c.roundtrip(server);
        let on = |s: &Seen| matches!(s, Seen::Pointed { .. });
        app.c.seen.iter().any(on)
    };
    apps[0].c.seen.clear();
    assert!(
        !entered(&mut apps[0], &mut server),
        "the shell has the button"
    );
    server.input(left(false));
    let layout = server.desktop().layout();
    let rest = layout.resting(layout.focus().unwrap()).unwrap();
    let middle = Point {
        x: rest.loc.x + rest.size.w / 2,
        y: rest.loc.y + rest.size.h / 2,
    };
    assert_eq!(server.desktop().pointer(), Some(middle));
    assert!(entered(&mut apps[0], &mut server));
    assert!(!entered(&mut apps[1], &mut server));
}

#[test]
fn a_surface_shown_again_begins_without_any() {
    let (mut server, _apps, mut p, _, up) = shown();
    p.unmap(&mut server, up);
    assert_ne!(at(&mut server, MIDDLE), GREEN);
    let a = corner(YELLOW);
    p.c.anchor(up.layered, a.anchor, a.size);
    p.c.layer(up.layered, a.layer);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    p.show(&mut server, up, YELLOW);
    assert_eq!(p.c.error(), None);
    assert_eq!(at(&mut server, MIDDLE), YELLOW);
}

/// It is over its own surface alone.
#[test]
fn what_lies_over_the_surface_lies_over_its_pictures() {
    let (mut server, _apps, mut p, _, _) = shown();
    p.map(&mut server, corner(BLUE));
    assert_eq!(at(&mut server, MIDDLE), BLUE);
}

#[test]
fn a_picture_is_as_faint_as_its_surface() {
    let (mut server, _apps, mut p, _, up) = shown();
    p.c.get_registry();
    p.c.roundtrip(&mut server);
    let from = p.c.bound("wp_alpha_modifier_v1");
    let faint = p.c.new_object(Iface::WpAlphaModifierSurfaceV1);
    p.c.send(|out| wp_alpha_modifier_v1::req::get_surface(out, from, faint, up.surface));
    p.c.send(|out| wp_alpha_modifier_surface_v1::req::set_multiplier(out, faint, 1 << 31));
    commit(&mut server, &mut p, up);
    let green = at(&mut server, MIDDLE) >> 8 & 0xff;
    assert!((0x80..0xf0).contains(&green), "{green:x}");
}

#[test]
fn nothing_is_shown_of_no_window_or_without_a_size() {
    let (mut server, _apps, mut p, id, up) = setup();
    list(&mut p, id, up.surface, &[9]);
    for size in [[20, 20, 0, 60], [20, 20, 100, -1]] {
        add(&mut p, id, up.surface, 1, size);
    }
    commit(&mut server, &mut p, up);
    assert_eq!(p.c.error(), None);
    assert_eq!(at(&mut server, MIDDLE), YELLOW);
}

#[test]
fn rejects_a_list_for_what_is_no_layer_surface() {
    for begins in [true, false] {
        let (mut server, _apps, mut p, id) = choosing(15);
        let surface = p.c.surface(p.s.graphics);
        match begins {
            true => list(&mut p, id, surface, &[]),
            false => add(&mut p, id, surface, 1, PLACE),
        }
        p.c.pump(&mut server);
        assert_eq!(p.c.error(), Some((id, error::NOT_A_LAYER)));
    }
}

#[test]
fn accepts_as_many_as_fit_a_monitor_and_rejects_one_more() {
    let (mut server, _apps, mut p, id, up) = setup();
    list(&mut p, id, up.surface, &[1; 64]);
    commit(&mut server, &mut p, up);
    assert_eq!(p.c.error(), None);
    list(&mut p, id, up.surface, &[1; 65]);
    p.c.pump(&mut server);
    let code = wl_display::error::IMPLEMENTATION;
    assert_eq!(p.c.error(), Some((id, code)));
}

/// Whether the first window is told to draw at a refresh.
fn draws(server: &mut EventLoop, app: &mut App) -> bool {
    app.c.seen.clear();
    let callback = app.c.frame(app.window.surface);
    app.c.commit(app.window.surface);
    app.c.roundtrip(server);
    server.input(Input::Backend(Event::Frame));
    app.c.roundtrip(server);
    app.c.seen.contains(&Seen::Done(callback))
}

#[test]
fn the_window_draws_out_of_sight_while_it_is_shown_and_no_longer() {
    let (mut server, mut apps, mut p, id, up) = setup();
    assert!(!draws(&mut server, &mut apps[0]));
    list(&mut p, id, up.surface, &[1]);
    commit(&mut server, &mut p, up);
    assert_eq!(at(&mut server, MIDDLE), GREEN);
    assert!(draws(&mut server, &mut apps[0]));
    list(&mut p, id, up.surface, &[]);
    commit(&mut server, &mut p, up);
    server.input(Input::Backend(Event::Frame));
    assert!(!draws(&mut server, &mut apps[0]));
}

#[test]
fn a_share_has_the_pictures_of_windows_it_may_show() {
    let (mut server, _apps, _p, _, _) = shown();
    let mut viewer = panel(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, MIDDLE), GREEN);
    assert_eq!(shared_at(&mut server, &mut viewer, BESIDE), YELLOW);
}

#[test]
fn a_share_has_no_surface_with_a_hidden_window_until_it_is_drawn_without() {
    let (mut server, _apps, mut p, id, up) = setup();
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    list(&mut p, id, up.surface, &[1, 3]);
    commit(&mut server, &mut p, up);
    let mut viewer = panel(&mut server);
    assert_eq!(at(&mut server, BESIDE), YELLOW, "the monitor has it");
    let left_out = |server: &mut EventLoop, viewer: &mut Panel| {
        let both = [BESIDE, MIDDLE].map(|p| shared_at(server, viewer, p));
        !both.contains(&YELLOW) && !both.contains(&GREEN)
    };
    assert!(left_out(&mut server, &mut viewer));
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    // On its way since before the shell heard of that.
    list(&mut p, id, up.surface, &[1]);
    commit(&mut server, &mut p, up);
    assert!(left_out(&mut server, &mut viewer), "drawn before");
    answer(&mut p, up);
    commit(&mut server, &mut p, up);
    assert_eq!(shared_at(&mut server, &mut viewer, BESIDE), YELLOW);
}
