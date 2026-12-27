//! Windows' titlebars: the shell hears how much room there is on each for a
//! title, and what it draws of them on a surface of its own is on them.

use wire::proto::xic_shell_v1::titlebar_part as part;
use wire::proto::zwlr_layer_surface_v1::anchor;

use super::shares::{RULES, secret, shared_at};
use super::*;

/// Two windows with titlebars, and a shell of the newest protocol.
fn barred() -> (EventLoop, Vec<App>, Panel, u32) {
    let (mut server, apps, mut p, id) = choosing(15);
    p.c.send(|out| req::set(out, id, "titlebars", "on"));
    p.c.roundtrip(&mut server);
    (server, apps, p, id)
}

/// The view has scrolled to where it goes.
fn settle(server: &mut EventLoop) {
    for _ in 0..3 {
        server.advance(Duration::from_secs(1));
        server.input(Input::Due);
        server.input(Input::Backend(Event::Frame));
    }
}

type Room = (u32, (i32, i32));

fn rooms(server: &mut EventLoop, c: &mut TestClient) -> Vec<Room> {
    c.roundtrip(server);
    let of = |seen| match seen {
        Seen::Titlebar(window, room) => Some((window, room)),
        _ => None,
    };
    c.seen.drain(..).filter_map(of).collect()
}

/// A yellow surface with the shell's pieces, 200 by 64, yet to be named.
fn sheet(server: &mut EventLoop, p: &mut Panel) -> Up {
    let corner = anchor::TOP | anchor::LEFT;
    p.map(server, ask(layer::OVERLAY, corner, (200, 64), YELLOW))
}

const TITLE: [i32; 4] = [0, 0, 60, 32];
const CLOSE: [i32; 4] = [0, 32, 32, 32];

fn piece(p: &mut Panel, id: u32, up: Up, (what, window): (u32, u32), at: [i32; 4]) {
    let [x, y, w, h] = at;
    p.c.send(|out| req::titlebar_piece(out, id, up.surface, what, window, x, y, w, h));
}

/// Names it, with the title of `window` and the mark that closes on it.
fn name(p: &mut Panel, id: u32, up: Up, window: u32) {
    p.c.send(|out| req::titlebar_surface(out, id, up.surface));
    piece(p, id, up, (part::TITLE, window), TITLE);
    piece(p, id, up, (part::CLOSE, 0), CLOSE);
}

#[test]
fn the_shell_hears_how_much_room_a_title_has() {
    let (mut server, _apps, mut p, id) = barred();
    let told = rooms(&mut server, &mut p.c);
    let wide = window_at(&server).size.w;
    assert_eq!(told.iter().map(|t| t.0).collect::<Vec<_>>(), [1, 2]);
    for (_, (w, h)) in told {
        assert!(w > 0 && w < wide, "{w} of {wide}");
        assert_eq!(h, config::TITLEBAR);
    }
    p.c.send(|out| req::set(out, id, "titlebars", "off"));
    let none = [(1, (0, 0)), (2, (0, 0))];
    assert_eq!(rooms(&mut server, &mut p.c), none);
}

#[test]
fn an_older_shell_hears_nothing_of_titlebars() {
    let (mut server, _apps, mut p, id) = choosing(14);
    p.c.send(|out| req::set(out, id, "titlebars", "on"));
    assert_eq!(rooms(&mut server, &mut p.c), []);
}

#[test]
fn a_bar_has_the_shells_pieces_once_they_are_committed() {
    let (mut server, _apps, mut p, id) = barred();
    let up = sheet(&mut server, &mut p);
    assert_eq!(pixel(&mut server, 1, 1), YELLOW, "a surface like any");
    name(&mut p, id, up, 2);
    p.c.roundtrip(&mut server);
    let at = window_at(&server);
    let (x, y) = (at.loc.x, at.loc.y + 16);
    let ground = config::TITLEBAR_COLOUR;
    assert_ne!(pixel(&mut server, 1, 1), YELLOW, "no longer shown itself");
    assert_eq!(pixel(&mut server, x + 30, y), ground);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, x + 30, y), YELLOW);
    assert_eq!(pixel(&mut server, x + 61, y), ground, "beside the piece");
    // The one that closes is the last, a little from the end.
    let end = at.right() - 6;
    assert_eq!(pixel(&mut server, end - 16, y), YELLOW);
    assert_eq!(pixel(&mut server, end - 48, y), ground, "no such piece");
    assert_eq!(pixel(&mut server, end + 2, y), ground);
    // A list without the title.
    p.c.send(|out| req::titlebar_surface(out, id, up.surface));
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, x + 30, y), ground);
}

#[test]
fn a_window_without_the_focus_has_a_fainter_title() {
    let (mut server, _apps, mut p, id) = barred();
    let up = sheet(&mut server, &mut p);
    let at = window_at(&server);
    name(&mut p, id, up, 2);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    let (x, y) = (at.loc.x + 30, at.loc.y + 16);
    assert_eq!(pixel(&mut server, x, y), YELLOW);
    server.input(Input::Backend(Event::PointerLeft));
    p.c.send(|out| req::focus_window(out, id, 1));
    p.c.roundtrip(&mut server);
    let faint = pixel(&mut server, x, y);
    assert!(
        faint != YELLOW && faint != config::TITLEBAR_COLOUR,
        "{faint:06x}"
    );
}

#[test]
fn the_pointer_on_a_bar_is_on_no_client() {
    let (mut server, mut apps, _p, _) = barred();
    let at = window_at(&server);
    apps[1].c.roundtrip(&mut server);
    apps[1].c.seen.clear();
    let on = |e: &Seen| matches!(e, Seen::Pointed { .. });
    point(&mut server, at.loc.x + 1, at.loc.y + 31);
    apps[1].c.roundtrip(&mut server);
    assert!(!apps[1].c.seen.iter().any(on), "{:?}", apps[1].c.seen);
    point(&mut server, at.loc.x + 1, at.loc.y + 32);
    apps[1].c.roundtrip(&mut server);
    assert!(apps[1].c.seen.iter().any(on), "{:?}", apps[1].c.seen);
}

#[test]
fn a_share_leaves_out_the_title_of_a_hidden_window() {
    let (mut server, _apps, mut p, id) = choosing(15);
    p.c.send(|out| req::set(out, id, "titlebars", "on"));
    p.c.roundtrip(&mut server);
    server.use_rules(RULES);
    let _hidden = secret(&mut server);
    let up = sheet(&mut server, &mut p);
    for (window, shares) in [(3, false), (2, true)] {
        if shares {
            p.c.send(|out| req::focus_window(out, id, 2));
        }
        name(&mut p, id, up, window);
        p.c.commit(up.surface);
        p.c.roundtrip(&mut server);
        settle(&mut server);
        let at = window_at(&server).loc;
        let at = (at.x + 30, at.y + 16);
        assert_eq!(pixel(&mut server, at.0, at.1), YELLOW, "{window}");
        let mut viewer = panel(&mut server);
        let seen = shared_at(&mut server, &mut viewer, at);
        assert_eq!(seen == YELLOW, shares, "{window}: {seen:06x}");
    }
}

#[test]
fn a_piece_that_cannot_be_is_an_error() {
    type Said = (u32, [i32; 4]);
    let wrong: [(bool, Said); 4] = [
        (false, (part::TITLE, TITLE)),
        (true, (9, TITLE)),
        (true, (part::TITLE, [-1, 0, 60, 32])),
        (true, (part::CLOSE, [0, 0, 60, 0])),
    ];
    for (named, (what, at)) in wrong {
        let (mut server, _apps, mut p, id) = barred();
        let up = sheet(&mut server, &mut p);
        if named {
            p.c.send(|out| req::titlebar_surface(out, id, up.surface));
        }
        piece(&mut p, id, up, (what, 1), at);
        p.c.pump(&mut server);
        let error = Some((id, error::INVALID_PIECE));
        assert_eq!(p.c.error(), error, "{named} {what} {at:?}");
    }
}

#[test]
fn a_surface_that_is_no_layer_cannot_hold_the_pieces() {
    let (mut server, _apps, mut p, id) = barred();
    let surface = p.c.surface(p.s.graphics);
    p.c.send(|out| req::titlebar_surface(out, id, surface));
    p.c.pump(&mut server);
    assert_eq!(p.c.error(), Some((id, error::NOT_A_LAYER)));
}

#[test]
fn a_surface_with_the_pieces_hears_of_frames() {
    let (mut server, _apps, mut p, id) = barred();
    let up = sheet(&mut server, &mut p);
    name(&mut p, id, up, 2);
    let callback = p.c.frame(up.surface);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    server.input(Input::Backend(Event::Frame));
    p.c.roundtrip(&mut server);
    assert!(p.c.seen.contains(&Seen::Done(callback)), "{:?}", p.c.seen);
}

#[test]
fn a_bar_lies_inside_its_windows_border_and_round_corners() {
    let (mut server, _apps, mut p, id) = barred();
    for (name, value) in [
        ("corner-radius", "20"),
        ("client-ring-width", "2"),
        ("focus-ring", "00ff00"),
        ("focus-ring-opacity", "1"),
    ] {
        p.c.send(|out| req::set(out, id, name, value));
    }
    p.c.roundtrip(&mut server);
    settle(&mut server);
    let at = window_at(&server);
    let (left, top, middle) = (at.loc.x, at.loc.y, at.loc.x + 60);
    let ground = config::TITLEBAR_COLOUR;
    // The border is over the bar, with nothing between them, and beside it.
    assert_eq!(pixel(&mut server, middle, top - 1), GREEN);
    assert_eq!(pixel(&mut server, middle, top), ground);
    assert_eq!(pixel(&mut server, left - 1, top + 28), GREEN);
    assert_eq!(pixel(&mut server, left, top + 28), ground);
    // The corner is the border's: the bar does not reach out of it.
    assert_ne!(pixel(&mut server, left, top), ground);
    assert_ne!(pixel(&mut server, at.right() - 1, top), ground);
    // Where the bar ends there is no corner, and no border.
    let below = pixel(&mut server, left + 40, top + 32);
    assert!(below != ground && below != GREEN, "{below:06x}");
}
