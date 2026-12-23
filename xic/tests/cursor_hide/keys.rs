//! A key that moves the focus brings no pointer into sight that was not.

use wire::proto::{wl_pointer, xdg_toplevel};
use xic::backend::Event;
use xic::desktop::Options;
use xic::event_loop::EventLoop;
use xic::input::bindings::key;
use xic::server::Motion;

use super::*;
use crate::client::{Seen, pool_file};
use crate::host::Host;

const ALT: u32 = 0x8;
const ALT_KEY: u32 = 56;
const SHIFT_HELD: u32 = 0x1;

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

/// As GTK shows no cursor, for its "none": a cursor surface with no buffer.
fn hides_as_gtk(server: &mut EventLoop, one: &mut One) {
    one.c.roundtrip(server);
    let graphics = one.c.shell().graphics;
    let surface = one.c.surface(graphics);
    one.c.attach(surface, None);
    one.c.commit(surface);
    let (pointer, serial) = (one.pointer, one.c.pointer_serial);
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(surface), 0, 0));
    one.c.roundtrip(server);
    assert!(!shown(server), "the client's doing");
}

#[test]
fn a_key_out_of_an_app_with_an_empty_cursor_surface_brings_no_cursor_into_sight() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    hides_as_gtk(&mut server, &mut second);
    with_super(&mut server, key::H);
    stays_unseen(&mut server);
}

#[test]
fn a_key_out_of_a_fullscreen_app_with_an_empty_cursor_surface_brings_none_either() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    fullscreen(&mut server, &mut second);
    hides_as_gtk(&mut server, &mut second);
    with_super(&mut server, key::H);
    stays_unseen(&mut server);
}

#[test]
fn a_pointer_told_where_it_already_is_is_no_motion_of_the_mouse() {
    // A host does so as a lock is let go, at the place the lock's hint gave.
    let mut server = drawing();
    let (_first, mut game) = two(&mut server);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::H);
    let at = server.desktop().pointer().expect("a pointer");
    point(&mut server, (at.x, at.y));
    assert!(!shown(&mut server));
    point(&mut server, (at.x + 1, at.y));
    assert!(shown(&mut server));
}

#[test]
fn a_host_is_told_of_no_cursor_where_a_program_shows_an_empty_surface() {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((640, 360), options);
    host.pump(&mut server);
    host.enter_pointer();
    let mut one = pointed(&mut server);
    let r = server.desktop().layout();
    let r = r.resting(r.focus().expect("a focus")).expect("on it");
    host.motion(r.loc.x + 3, r.loc.y + 3);
    host.pump(&mut server);
    hides_as_gtk(&mut server, &mut one);
    host.pump(&mut server);
    assert_eq!(host.sharing.cursor.map(|c| c.0), Some(None));
}

#[test]
fn a_button_let_go_after_a_key_brings_no_cursor_into_sight_but_a_press_does() {
    let mut server = drawing();
    let (_first, mut second) = two(&mut server);
    hides_its_own(&mut server, &mut second);
    button(&mut server, true);
    with_super(&mut server, key::H);
    button(&mut server, false);
    assert!(!shown(&mut server), "a release alone");
    wait(&mut server, 5000);
    assert!(!shown(&mut server), "later");
    button(&mut server, true);
    assert!(shown(&mut server), "a press");
}

#[test]
fn closing_a_window_by_key_brings_no_cursor_into_sight_over_the_next() {
    let mut server = drawing();
    let (_first, mut player) = two(&mut server);
    hides_its_own(&mut server, &mut player);
    with_super(&mut server, key::Q);
    let (toplevel, surface) = (player.toplevel, player.surface);
    player
        .c
        .send(|out| xdg_toplevel::req::destroy(out, toplevel));
    player.c.attach(surface, None);
    player.c.commit(surface);
    player.c.roundtrip(&mut server);
    for _ in 0..100 {
        server.advance(ms(20));
        send(&mut server, Event::Frame);
    }
    stays_unseen(&mut server);
}

#[test]
fn a_relative_motion_of_nothing_is_no_motion_of_the_mouse() {
    // A host sends one along as it names the place of a lock it let go.
    let mut server = drawing();
    let (_first, mut game) = two(&mut server);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::H);
    let at = server.desktop().pointer().expect("a pointer");
    point(&mut server, (at.x, at.y));
    let nothing = Motion {
        time: 0,
        by: [0, 0],
        raw: [0, 0],
    };
    send(&mut server, Event::Relative(nothing));
    assert!(!shown(&mut server));
}

/// The program is gone without a word to the compositor: it quit or crashed.
fn exits(server: &mut EventLoop, one: One) {
    drop(one);
    let mut other = TestClient::connect(server);
    other.roundtrip(server);
    for _ in 0..100 {
        server.advance(ms(20));
        send(server, Event::Frame);
    }
    assert_eq!(server.server().clients().count(), 1, "it's gone");
    assert!(
        server.desktop().layout().focus().is_none(),
        "and its window"
    );
}

fn moved(server: &mut EventLoop) {
    let at = server.desktop().pointer().expect("a pointer");
    point(server, (at.x + 1, at.y));
}

/// The only window's program, showing no cursor in either way, is gone.
#[test]
fn a_program_with_no_cursor_that_crashes_leaves_the_mouse_one() {
    for hides in [hides_its_own, hides_as_gtk] {
        let mut server = drawing();
        let mut game = large(&mut server);
        hides(&mut server, &mut game);
        exits(&mut server, game);
        moved(&mut server);
        assert!(shown(&mut server), "the mouse moved");
    }
}

#[test]
fn closing_the_only_window_by_key_as_its_program_exits_shows_it_at_the_mouse() {
    let mut server = drawing();
    let mut game = large(&mut server);
    fullscreen(&mut server, &mut game);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::Q);
    exits(&mut server, game);
    stays_unseen(&mut server);
}

#[test]
fn closing_the_only_window_by_key_shows_it_at_the_mouse_though_the_program_lives() {
    let mut server = drawing();
    let mut game = large(&mut server);
    hides_its_own(&mut server, &mut game);
    with_super(&mut server, key::Q);
    let (toplevel, surface) = (game.toplevel, game.surface);
    game.c.send(|out| xdg_toplevel::req::destroy(out, toplevel));
    game.c.attach(surface, None);
    game.c.commit(surface);
    game.c.roundtrip(&mut server);
    for _ in 0..100 {
        server.advance(ms(20));
        send(&mut server, Event::Frame);
    }
    stays_unseen(&mut server);
}

#[test]
fn a_window_with_no_cursor_sent_away_by_key_leaves_the_mouse_one() {
    // To the scratchpad, and to another workspace.
    for to in [key::S, key::DIGIT_1 + 2] {
        let mut server = drawing();
        let mut game = large(&mut server);
        hides_its_own(&mut server, &mut game);
        send(&mut server, Event::Modifiers(LOGO | SHIFT_HELD));
        press(&mut server, to);
        send(&mut server, Event::Modifiers(0));
        for _ in 0..100 {
            server.advance(ms(20));
            send(&mut server, Event::Frame);
        }
        // Where the view went with it, it is left for the workspace it was on.
        if server.desktop().layout().focus().is_some() {
            with_super(&mut server, key::DIGIT_1);
            for _ in 0..100 {
                server.advance(ms(20));
                send(&mut server, Event::Frame);
            }
        }
        assert!(server.desktop().layout().focus().is_none(), "{to}: away");
        stays_unseen(&mut server);
    }
}

#[test]
fn a_host_is_told_of_its_own_cursor_again_when_a_program_with_a_shape_crashes() {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((640, 360), options);
    host.pump(&mut server);
    host.enter_pointer();
    let mut one = pointed(&mut server);
    let r = server.desktop().layout();
    let r = r.resting(r.focus().expect("a focus")).expect("on it");
    host.motion(r.loc.x + 3, r.loc.y + 3);
    host.pump(&mut server);
    one.c.roundtrip(&mut server);
    let shapes = one.c.shape_device(one.pointer);
    one.c.set_shape(shapes, one.c.pointer_serial, 9);
    one.c.roundtrip(&mut server);
    host.pump(&mut server);
    assert_eq!(host.seen.cursor_shape, Some(9));
    drop(one);
    let mut other = TestClient::connect(&mut server);
    other.roundtrip(&mut server);
    host.motion(r.loc.x + 4, r.loc.y + 3);
    host.pump(&mut server);
    assert_eq!(host.seen.cursor_shape, Some(1));
}
