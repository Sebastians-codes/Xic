//! What a share or a screenshot has of the titles, while a window hidden from
//! them is or was among those shown.

use super::*;

pub(super) const RULES: &[Rule] = &[Rule {
    app_id: Some("secret"),
    set: Set {
        hidden_from_shares: Some(true),
        ..Set::NONE
    },
    ..Rule::ANY
}];

/// A window of an app hidden from shares.
pub(super) fn secret(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let keyboard = c.keyboard(s);
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, "secret"));
    c.decorated(s, window);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    App {
        c,
        s,
        window,
        keyboard,
    }
}

/// What a share of the screen has at (200, 150).
fn shared(server: &mut EventLoop, viewer: &mut Panel) -> u32 {
    shared_at(server, viewer, (200, 150))
}

pub(super) fn shared_at(server: &mut EventLoop, viewer: &mut Panel, (x, y): (i32, i32)) -> u32 {
    let c = &mut viewer.c;
    let capture = c.capture_globals();
    c.roundtrip(server);
    let session = c.capture_session(capture, 0);
    c.heard(server, session);
    let (buffer, file) = c.picture(viewer.s.graphics, SCREEN, 0x00ab_cdef);
    let frame = c.capture_frame(session);
    c.attach_capture(frame, buffer);
    c.take(frame);
    c.heard(server, frame);
    let mut pixel = [0; 4];
    let at = (y * SCREEN.0 + x) as u64 * 4;
    file.read_exact_at(&mut pixel, at).unwrap();
    u32::from_ne_bytes(pixel) & 0x00ff_ffff
}

#[test]
fn a_share_has_the_titles_of_windows_it_may_show() {
    let (mut server, _apps, mut p, id) = choosing(6);
    over(&mut server, &mut p, Some(id));
    cards(&mut server);
    let mut viewer = panel(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_share_has_no_titles_once_a_hidden_window_is_among_the_cards() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    cards(&mut server);
    let mut viewer = panel(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the monitor has them");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    // It closes, and the shell has yet to draw the titles without its own.
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "still the old ones");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    // The next cards are without it.
    alt(&mut server, false);
    cards(&mut server);
    assert_ne!(
        shared(&mut server, &mut viewer),
        YELLOW,
        "still the old ones"
    );
    // On its way since before the shell heard of that.
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW, "drawn before");
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_share_has_no_titles_of_an_overview_with_a_hidden_window() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let _hidden = secret(&mut server);
    over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    keys(&mut server, LOGO, TAB);
    // Until it is at rest.
    server.advance(Duration::from_secs(2));
    server.input(Input::Backend(Event::Frame));
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the monitor has them");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_shell_that_never_answers_leaves_no_title_of_a_hidden_window_in_a_share() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    cards(&mut server);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    alt(&mut server, false);
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    for _ in 0..3 {
        server.advance(Duration::from_secs(60));
        cards(&mut server);
        assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the old ones");
        assert_ne!(shared(&mut server, &mut viewer), YELLOW);
        alt(&mut server, false);
    }
    // Its titles go with it.
    drop(p);
    server.advance(Duration::from_secs(1));
    viewer.c.roundtrip(&mut server);
    cards(&mut server);
    assert_ne!(pixel(&mut server, 200, 150), YELLOW);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_share_has_no_old_titles_once_the_overview_is_without_the_hidden_window() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    let rest = |server: &mut EventLoop| {
        server.advance(Duration::from_secs(2));
        server.input(Input::Backend(Event::Frame));
    };
    keys(&mut server, LOGO, TAB);
    rest(&mut server);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    rest(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "still the old ones");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    // On its way since before the shell heard of that.
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW, "drawn before");
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_shell_that_answers_late_is_asked_once_and_then_for_the_newest() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    p.c.seen.clear();
    // More often than configures are remembered.
    for _ in 0..12 {
        cards(&mut server);
        alt(&mut server, false);
    }
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    cards(&mut server);
    p.c.roundtrip(&mut server);
    let asked = |p: &Panel| {
        let asks = p.c.seen.iter();
        asks.filter(|s| matches!(s, Seen::Cover { .. })).count()
    };
    assert_eq!(asked(&p), 1);
    // The first was sent before the newest cards.
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    assert_eq!(asked(&p), 2);
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

/// Shows the titles again on `up`, unmapped, as xiq does: it has a configure
/// it read after the unmap for the one that lets it.
fn again(server: &mut EventLoop, p: &mut Panel, up: Up) {
    p.c.anchor(up.layered, ALL, (0, 0));
    p.c.zone(up.layered, -1);
    p.c.commit(up.surface);
    let buffer = p.c.painted(p.s.graphics, SCREEN, YELLOW);
    p.c.attach(up.surface, Some(buffer));
    p.c.commit(up.surface);
    p.c.roundtrip(server);
    assert_eq!(p.c.error(), None);
}

#[test]
fn a_shell_one_closing_behind_may_unmap_and_show_the_titles_again() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    for _ in 0..2 {
        cards(&mut server);
        alt(&mut server, false);
    }
    p.c.roundtrip(&mut server);
    answer(&mut p, up);
    p.c.attach(up.surface, None);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    answer(&mut p, up);
    p.c.roundtrip(&mut server);
    assert_eq!(p.c.error(), None);

    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    cards(&mut server);
    again(&mut server, &mut p, up);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn an_unmap_on_its_way_as_the_cards_close_lets_no_old_title_back() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    cards(&mut server);
    p.c.attach(up.surface, None);
    p.c.commit(up.surface);
    alt(&mut server, false);
    p.c.roundtrip(&mut server);
    let (first, _) = p.c.cover(up.layered);
    // The next cards have it too, then lose it before the shell has drawn
    // them: what it draws is still of those with it.
    cards(&mut server);
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    p.c.ack_layer(up.layered, first);
    again(&mut server, &mut p, up);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the monitor has them");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(p.c.error(), None);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}
