//! A key that moves the focus brings no pointer into sight that was not.

use wire::proto::{wl_pointer, xdg_toplevel};
use xic::backend::Event;
use xic::event_loop::EventLoop;
use xic::input::bindings::key;
use xic::server::Motion;

use super::*;
use crate::client::{Seen, pool_file};

const ALT: u32 = 0x8;
const ALT_KEY: u32 = 56;

/// Alt as a backend gives it: with the modifiers after it.
fn alt(server: &mut EventLoop, pressed: bool) {
    send(
        server,
        Event::Key {
            code: ALT_KEY,
            pressed,
        },
    );
    let depressed = if pressed { ALT } else { 0 };
    send(server, Event::Modifiers(depressed));
    let state = Event::ModifierState {
        depressed,
        latched: 0,
        locked: 0,
        group: 0,
    };
    send(server, state);
}

/// Two clients, the pointer on the second's window, which has the focus.
fn two(server: &mut EventLoop) -> (One, One) {
    let first = large(server);
    let second = large(server);
    (first, second)
}

/// As [`pointed`], with a surface as large as the screen and the pointer in
/// the middle of its window.
fn large(server: &mut EventLoop) -> One {
    let mut one = pointed(server);
    let graphics = one.c.shell().graphics;
    let bytes = 800 * 500 * 4;
    let pool = one.c.pool(graphics, pool_file(bytes as u64), bytes);
    let buffer = one.c.buffer_in(pool, [0, 800, 500, 800 * 4], 1);
    one.c.attach(one.surface, Some(buffer));
    one.c.commit(one.surface);
    one.c.roundtrip(server);
    for _ in 0..100 {
        server.advance(ms(20));
        send(server, Event::Frame);
    }
    let layout = server.desktop().layout();
    let r = layout.resting(layout.focus().expect("a focus"));
    let r = r.expect("on the screen");
    point(server, (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2));
    one
}

fn with_super(server: &mut EventLoop, code: u32) {
    send(server, Event::Modifiers(LOGO));
    press(server, code);
    send(server, Event::Modifiers(0));
}

/// The client under the pointer has it show no cursor, as games and video
/// players do.
fn hides_its_own(server: &mut EventLoop, one: &mut One) {
    one.c.roundtrip(server);
    let (pointer, serial) = (one.pointer, one.c.pointer_serial);
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0));
    one.c.roundtrip(server);
    assert!(!shown(server), "the client's doing");
}

fn fullscreen(server: &mut EventLoop, one: &mut One) {
    let toplevel = one.toplevel;
    one.c
        .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    one.c.roundtrip(server);
}

/// Out of sight after the key, over whatever it brought the pointer to, and
/// however long it takes; back as the mouse moves.
fn stays_unseen(server: &mut EventLoop) {
    assert!(!shown(server), "at once");
    wait(server, 5000);
    assert!(!shown(server), "later");
    let at = server.desktop().pointer().expect("a pointer");
    point(server, (at.x + 1, at.y));
    assert!(shown(server), "the mouse moved");
}

#[test]
fn a_key_out_of_an_app_that_shows_no_cursor_brings_none_into_sight() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    hides_its_own(&mut server, &mut second);
    with_super(&mut server, key::H);
    stays_unseen(&mut server);
}

#[test]
fn a_key_out_of_a_locked_game_with_no_cursor_brings_none_into_sight() {
    let mut server = drawing();
    let (_first, mut game) = two(&mut server);
    let [_, lock] = game.c.constrain(true, game.surface, game.pointer, false);
    hides_its_own(&mut server, &mut game);
    assert!(game.c.seen.contains(&Seen::Hold(lock, true)));
    with_super(&mut server, key::H);
    stays_unseen(&mut server);
}

#[test]
fn a_key_out_of_a_fullscreen_game_with_no_cursor_brings_none_into_sight() {
    let mut server = drawing();
    let (_first, mut game) = two(&mut server);
    fullscreen(&mut server, &mut game);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::H);
    stays_unseen(&mut server);
}

#[test]
fn a_key_to_an_empty_workspace_brings_no_cursor_into_sight_either() {
    let mut server = drawing();
    let mut game = large(&mut server);
    fullscreen(&mut server, &mut game);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::J);
    stays_unseen(&mut server);
}

#[test]
fn a_key_onto_a_fullscreen_window_brings_no_hidden_cursor_into_sight() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    fullscreen(&mut server, &mut second);
    with_super(&mut server, key::H);
    wait(&mut server, 5000);
    assert!(!shown(&mut server), "rested");
    with_super(&mut server, key::L);
    stays_unseen(&mut server);
}

#[test]
fn a_cursor_in_sight_stays_so_through_a_key_and_its_three_seconds_go_on() {
    let mut server = drawing();
    let _both = two(&mut server);
    point(&mut server, (6, 6));
    wait(&mut server, 1000);
    with_super(&mut server, key::H);
    assert!(shown(&mut server));
    wait(&mut server, 1999);
    assert!(shown(&mut server));
    wait(&mut server, 1);
    assert!(!shown(&mut server));
}

#[test]
fn a_locked_games_mouse_counts_so_the_menu_it_opens_has_the_cursor() {
    let mut server = drawing();
    let (_first, mut game) = two(&mut server);
    let [_, lock] = game.c.constrain(true, game.surface, game.pointer, false);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::H);
    game.c.seen.retain(|e| matches!(e, Seen::Global { .. }));
    with_super(&mut server, key::L);
    game.c.roundtrip(&mut server);
    assert!(game.c.seen.contains(&Seen::Hold(lock, true)));
    let motion = Motion {
        time: 0,
        by: [256, 0],
        raw: [256, 0],
    };
    send(&mut server, Event::Relative(motion));
    let shapes = game.c.shape_device(game.pointer);
    game.c.unconstrain(true, lock);
    game.c.set_shape(shapes, game.c.pointer_serial, 1);
    game.c.roundtrip(&mut server);
    assert!(shown(&mut server), "its menu's cursor");
}

#[test]
fn a_window_picked_in_the_overview_brings_no_cursor_into_sight() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    hides_its_own(&mut server, &mut second);
    with_super(&mut server, key::TAB);
    assert!(!shown(&mut server), "looking");
    press(&mut server, key::H);
    press(&mut server, key::ENTER);
    stays_unseen(&mut server);
}

#[test]
fn alt_tab_brings_no_cursor_into_sight() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    hides_its_own(&mut server, &mut second);
    alt(&mut server, true);
    press(&mut server, key::TAB);
    wait(&mut server, 1000);
    assert!(!shown(&mut server), "looking through the cards");
    alt(&mut server, false);
    stays_unseen(&mut server);
}
