//! Viewports, fractional scale, presentation feedback and activation.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::wp_presentation_feedback::kind;
use wire::proto::{wl_surface, xdg_toplevel};
use wire::proto::{
    wp_fractional_scale_manager_v1, wp_viewport, wp_viewporter, xdg_activation_token_v1,
};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

fn viewport_on_a_surface() -> (EventLoop, TestClient, Shell, [u32; 3]) {
    let (server, mut c, s) = setup();
    let viewporter = c.bound("wp_viewporter");
    let surface = c.surface(s.graphics);
    let viewport = c.viewport(viewporter, surface);
    (server, c, s, [viewporter, surface, viewport])
}

/// A 4x4 buffer cropped to `crop`; the error, if any.
fn cropped(crop: [i32; 4]) -> Option<(u32, u32)> {
    let (mut server, mut c, s, [_, surface, viewport]) = viewport_on_a_surface();
    let buffer = c.buffer(s.graphics);
    c.attach(surface, Some(buffer));
    c.crop(viewport, crop);
    c.commit(surface);
    c.pump(&mut server);
    c.error().map(|(object, code)| {
        assert_eq!(object, viewport);
        (object, code)
    })
}

#[test]
fn a_viewport_crop_inside_the_buffer_is_accepted_and_one_outside_rejected() {
    assert_eq!(cropped([1, 1, 3, 3]), None);
    let code = cropped([2, 2, 3, 3]).expect("an error").1;
    assert_eq!(code, wp_viewport::error::OUT_OF_BUFFER);
}

#[test]
fn a_viewport_rejects_an_empty_source_or_destination() {
    let code = cropped([0, 0, 0, 4]).expect("an error").1;
    assert_eq!(code, wp_viewport::error::BAD_VALUE);
    let (mut server, mut c, _, [_, _, viewport]) = viewport_on_a_surface();
    c.send(|out| wp_viewport::req::set_destination(out, viewport, 10, 10));
    c.send(|out| wp_viewport::req::set_destination(out, viewport, -1, -1));
    c.roundtrip(&mut server);
    c.send(|out| wp_viewport::req::set_destination(out, viewport, 0, 10));
    c.pump(&mut server);
    assert_eq!(c.error(), Some((viewport, wp_viewport::error::BAD_VALUE)));
}

#[test]
fn a_surface_has_one_viewport_at_a_time_and_a_dead_surface_rejects_it() {
    let (mut server, mut c, _, [viewporter, surface, viewport]) = viewport_on_a_surface();
    c.send(|out| wp_viewport::req::destroy(out, viewport));
    c.viewport(viewporter, surface);
    c.roundtrip(&mut server);
    c.viewport(viewporter, surface);
    c.pump(&mut server);
    let code = wp_viewporter::error::VIEWPORT_EXISTS;
    assert_eq!(c.error(), Some((viewporter, code)));

    let (mut server, mut c, _, [_, surface, viewport]) = viewport_on_a_surface();
    c.send(|out| wl_surface::req::destroy(out, surface));
    c.send(|out| wp_viewport::req::set_destination(out, viewport, 4, 4));
    c.pump(&mut server);
    assert_eq!(c.error(), Some((viewport, wp_viewport::error::NO_SURFACE)));
}

#[test]
fn fractional_scale_reports_one_and_rejects_a_second_object() {
    let (mut server, mut c, s) = setup();
    let manager = c.bound("wp_fractional_scale_manager_v1");
    let surface = c.surface(s.graphics);
    c.fraction(manager, surface);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Scale(120)));
    c.fraction(manager, surface);
    c.pump(&mut server);
    let code = wp_fractional_scale_manager_v1::error::FRACTIONAL_SCALE_EXISTS;
    assert_eq!(c.error(), Some((manager, code)));
}

#[test]
fn feedback_tells_which_content_was_presented_and_which_never_was() {
    let (mut server, mut c, s) = setup();
    let presentation = c.bound("wp_presentation");
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Clock(1)));
    let window = c.open_window(&mut server, s);
    let replaced = c.feedback(presentation, window.surface);
    c.commit(window.surface);
    let shown = c.feedback(presentation, window.surface);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.pump(&mut server);
    assert!(c.seen.contains(&Seen::Discarded(replaced)));
    let presented = |c: &TestClient| {
        let of = |e: &Seen| matches!(e, Seen::Presented(feedback, ..) if *feedback == shown);
        c.seen.iter().any(of)
    };
    assert!(!presented(&c), "no frame yet");
    server.frame();
    server.frame();
    c.roundtrip(&mut server);
    assert!(presented(&c), "{:?}", c.seen);
}

/// The refresh a client bound at `version` is told of a picture shown at a
/// rate that varies.
fn varying_refresh(version: u32) -> u32 {
    let (mut server, mut c, s) = setup();
    let (name, _) = c.global("wp_presentation").expect("offered");
    let presentation = c.bind(name, "wp_presentation", version);
    let window = c.open_window(&mut server, s);
    let shown = c.feedback(presentation, window.surface);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.pump(&mut server);
    server.input(Input::Backend(Event::Composed { picture: 1 }));
    server.input(Input::Backend(Event::Presented {
        picture: 1,
        at: Duration::from_secs(5),
        refresh: 6_059_138,
        sequence: 1,
        flags: kind::VSYNC | kind::VARIABLE_RATE,
    }));
    c.roundtrip(&mut server);
    let told = c.seen.iter().find_map(|e| match e {
        Seen::Presented(feedback, _, refresh) if *feedback == shown => Some(*refresh),
        _ => None,
    });
    told.expect("presented")
}

#[test]
fn a_rate_that_varies_is_told_by_its_fastest_and_not_at_all_before_version_2() {
    assert_eq!(varying_refresh(2), 6_059_138);
    assert_eq!(varying_refresh(1), 0);
}

/// Two windows of one client, the second focused.
struct Two {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    activation: u32,
    first: Window,
    second: Window,
}

fn two() -> Two {
    let (mut server, mut c, s) = setup();
    server.use_system_randomness().unwrap();
    c.keyboard(s);
    let activation = c.bound("xdg_activation_v1");
    let first = c.open_window(&mut server, s);
    let second = c.open_window(&mut server, s);
    c.roundtrip(&mut server);
    Two {
        server,
        c,
        s,
        activation,
        first,
        second,
    }
}

fn active(t: &Two, window: Window) -> bool {
    t.c.has_state(window, xdg_toplevel::state::ACTIVATED)
}

#[test]
fn a_token_asked_with_input_brings_a_window_to_the_front_once() {
    let mut t = two();
    assert!(active(&t, t.second));
    t.c.ask_token(t.activation, t.s.seat, t.c.serial);
    t.c.roundtrip(&mut t.server);
    let token = t.c.token();
    t.c.activate(t.activation, &token, t.first.surface);
    t.c.roundtrip(&mut t.server);
    assert!(active(&t, t.first) && !active(&t, t.second));
    // Spent.
    t.c.activate(t.activation, &token, t.second.surface);
    t.c.roundtrip(&mut t.server);
    assert!(active(&t, t.first));
}

#[test]
fn a_made_up_token_or_one_asked_without_input_activates_nothing() {
    let mut t = two();
    t.c.activate(t.activation, "xic-made-up", t.first.surface);
    t.c.ask_token(t.activation, t.s.seat, 0xdead_beef);
    t.c.roundtrip(&mut t.server);
    let refused = t.c.token();
    t.c.activate(t.activation, &refused, t.first.surface);
    t.c.roundtrip(&mut t.server);
    assert!(active(&t, t.second) && !active(&t, t.first));
}

#[test]
fn a_token_request_is_committed_once() {
    let mut t = two();
    t.c.keyboard(t.s);
    let request = t.c.ask_token(t.activation, t.s.seat, t.c.serial);
    t.c.send(|out| xdg_activation_token_v1::req::commit(out, request));
    t.c.pump(&mut t.server);
    let code = xdg_activation_token_v1::error::ALREADY_USED;
    assert_eq!(t.c.error(), Some((request, code)));
}

/// What a client holding one token can compute: undoes the splitmix64
/// finalizer to get a shared seed back, and derives the following token.
mod attack {
    const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
    const FIRST: u64 = 0xBF58_476D_1CE4_E5B9;
    const SECOND: u64 = 0x94D0_49BB_1331_11EB;

    fn mix(mut z: u64) -> u64 {
        z = z.wrapping_add(GAMMA);
        z = (z ^ (z >> 30)).wrapping_mul(FIRST);
        z = (z ^ (z >> 27)).wrapping_mul(SECOND);
        z ^ (z >> 31)
    }

    fn inverse(a: u64) -> u64 {
        (0..6).fold(a, |x, _| {
            x.wrapping_mul(2_u64.wrapping_sub(a.wrapping_mul(x)))
        })
    }

    fn unmix(mut z: u64) -> u64 {
        z ^= (z >> 31) ^ (z >> 62);
        z = z.wrapping_mul(inverse(SECOND));
        z ^= (z >> 27) ^ (z >> 54);
        z = z.wrapping_mul(inverse(FIRST));
        z ^= (z >> 30) ^ (z >> 60);
        z.wrapping_sub(GAMMA)
    }

    fn token(seed: u64, n: u64) -> String {
        let high = mix(seed ^ n);
        format!("xic-{high:016x}{:016x}", mix(high ^ seed.rotate_left(29)))
    }

    pub fn next_after(seen: &str) -> Option<String> {
        let high = u64::from_str_radix(seen.get(4..20)?, 16).ok()?;
        let n = (1..1000).find(|&n| token(unmix(high) ^ n, n) == seen)?;
        Some(token(unmix(high) ^ n, n + 1))
    }
}

#[test]
fn a_client_cannot_work_out_the_next_token_from_one_it_was_given() {
    let mut t = two();
    t.c.ask_token(t.activation, t.s.seat, 0xdead_beef);
    t.c.roundtrip(&mut t.server);
    let given = t.c.token();
    // The next goes to whoever the user is typing in.
    t.c.seen.clear();
    t.c.ask_token(t.activation, t.s.seat, t.c.serial);
    t.c.roundtrip(&mut t.server);
    assert_ne!(attack::next_after(&given), Some(t.c.token()));
}
