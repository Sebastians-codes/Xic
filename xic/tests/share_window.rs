//! What a program that shares is given (`xic_picker_v1`): the user is asked,
//! and it captures what they picked, a screen or one window alone.

mod client;
mod share;

use std::time::Duration;

use client::{Heard, Seen, TestClient, Window};
use share::*;
use wire::proto::ext_image_copy_capture_frame_v1::failure_reason;
use wire::proto::xic_picker_v1::kind::{OUTPUT, WINDOW};
use wire::proto::xic_shell_v1::label_kind;
use wire::proto::{xdg_toplevel, xic_pick_v1, xic_picker_v1};
use xic::backend::Event;

#[test]
fn a_window_picked_is_captured_alone_and_as_large_as_it_is() {
    let mut r = rig();
    let (_, first) = r.open(RED);
    r.open(BLUE);
    let focused = r.server.desktop().layout().focus();
    let share = r.share_window(1);
    assert!(!r.server.desktop().picking());
    assert_eq!(share.size, r.size_of(first));
    assert_ne!(share.size, (SIZE.w, SIZE.h));
    assert!(all(r.picture(&share), RED));
    // Whoever is in a call stays in it.
    assert_eq!(r.server.desktop().layout().focus(), focused);
}

#[test]
fn a_screen_picked_is_captured_whole_and_named() {
    let mut r = rig();
    r.open(RED);
    let pick = r.ask(OUTPUT);
    let kinds: Vec<_> = r.labels().iter().map(|l| l.0).collect();
    use label_kind::*;
    assert_eq!(kinds, [SHARE, SCREENS, SCREEN]);
    r.key(RIGHT);
    r.key(ENTER);
    let heard = r.heard(pick);
    let [Heard::Picked(OUTPUT, name, size)] = &heard[..] else {
        panic!("{heard:?}");
    };
    assert!(!name.is_empty());
    assert_eq!(*size, (SIZE.w, SIZE.h));
    let share = r.capture(pick);
    assert_eq!(share.size, (SIZE.w, SIZE.h));
    let shown = r.server.picture().1;
    let shown = shown.iter().map(|w| w & 0x00ff_ffff).collect();
    assert_eq!(r.picture(&share), Some(shown));
}

#[test]
fn the_shell_is_told_who_asks_and_only_of_what_can_be_picked() {
    let mut r = rig();
    r.open(RED);
    r.ask(WINDOW);
    let labels = r.labels();
    let kinds: Vec<_> = labels.iter().map(|l| l.0).collect();
    use label_kind::{SHARE, WINDOWS};
    assert_eq!(kinds, [SHARE, WINDOWS, label_kind::WINDOW]);
    assert_eq!(labels[0].1, "org.example.Call");
}

#[test]
fn a_shell_from_before_is_told_of_a_question_it_knows() {
    let mut r = rig();
    let mut old = TestClient::connect_trusted(&mut r.server);
    old.get_registry();
    old.roundtrip(&mut r.server);
    let (global, _) = old.global("xic_shell_v1").unwrap();
    old.bind(global, "xic_shell_v1", 10);
    old.roundtrip(&mut r.server);
    r.ask(OUTPUT);
    use label_kind::*;
    for (told, question) in [
        (labels(&mut r.server, &mut old), (QUESTION, "")),
        (r.labels(), (SHARE, "org.example.Call")),
    ] {
        assert_eq!((told[0].0, &*told[0].1), question);
        assert_eq!(told.len(), 3);
    }
}

#[test]
fn an_enter_typed_as_the_user_is_asked_shares_nothing() {
    let mut r = rig();
    r.open(RED);
    let pick = r.ask(OUTPUT | WINDOW);
    r.key(ENTER);
    assert!(r.server.desktop().picking());
    assert_eq!(r.heard(pick), []);
    r.key(ESC);
    assert_eq!(r.heard(pick), [Heard::Cancelled]);
    assert!(!r.server.desktop().picking());
}

#[test]
fn a_window_that_changes_size_has_its_new_one_told() {
    let mut r = rig();
    let (window, id) = r.open(RED);
    let mut share = r.share_window(0);
    assert!(all(r.picture(&share), RED));
    let (frame, _) = r.frame(&share);
    let toplevel = window.toplevel;
    r.app
        .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    r.app.pump(&mut r.server);
    r.app.acknowledge(window.xdg);
    r.draw(&window, BLUE);
    assert_eq!(r.told_size(share.session), Some((SIZE.w, SIZE.h)));
    let failed = Heard::Failed(failure_reason::BUFFER_CONSTRAINTS);
    assert_eq!(r.heard(frame), [failed]);
    share.size = r.size_of(id);
    assert!(all(r.picture(&share), BLUE));
}

#[test]
fn a_window_being_dragged_larger_has_its_size_told_once_let_go() {
    let mut r = rig();
    let (_, id) = r.open(RED);
    let share = r.share_window(0);
    let at = r.server.desktop().layout().placement(id).unwrap().rect;
    let edge = (at.right() - 20, at.loc.y + at.size.h / 2);
    r.send(Event::Pointer {
        x: edge.0,
        y: edge.1,
    });
    r.send(Event::Modifiers(LOGO));
    r.button(RIGHT_BUTTON, true);
    for step in 1..=5 {
        let (x, y) = (edge.0 - 40 * step, edge.1);
        r.send(Event::Pointer { x, y });
        r.server.advance(Duration::from_millis(20));
        r.server.frame();
        r.turn();
        assert_eq!(r.told_size(share.session), None, "step {step}");
    }
    assert_ne!(r.size_of(id), share.size, "it is being dragged");
    r.button(RIGHT_BUTTON, false);
    r.send(Event::Modifiers(0));
    r.server.frame();
    r.turn();
    assert_eq!(r.told_size(share.session), Some(r.size_of(id)));
}

#[test]
fn a_window_that_closes_ends_its_captures_and_later_ones_of_it() {
    let mut r = rig();
    let (window, _) = r.open(RED);
    let pick = r.pick_window(0);
    r.heard(pick);
    let share = r.capture(pick);
    let (frame, _) = r.frame(&share);
    r.heard(frame);
    let (frame, _) = r.frame(&share);
    r.app.attach(window.surface, None);
    r.app.commit(window.surface);
    r.app.roundtrip(&mut r.server);
    r.turn();
    assert_eq!(r.heard(share.session), [Heard::Stopped]);
    assert_eq!(r.heard(frame), [Heard::Failed(failure_reason::STOPPED)]);
    let session = r.portal.c.capture_picked(r.portal.manager, pick);
    assert_eq!(r.heard(session), [Heard::Stopped]);
}

/// How often a window that draws as often as it is told to does so in a
/// second, and how many pictures it is given.
fn a_second_of(r: &mut Rig, window: &Window, share: &Share) -> (usize, usize) {
    let (mut drawn, mut pictures) = (0, 0);
    let mut asked = r.app.frame(window.surface);
    r.draw(window, RED);
    let (mut frame, _) = r.frame(share);
    for step in 0..200 {
        r.server.advance(Duration::from_millis(5));
        r.turn();
        r.app.roundtrip(&mut r.server);
        if r.app.seen.contains(&Seen::Done(asked)) {
            r.app.seen.clear();
            drawn += 1;
            asked = r.app.frame(window.surface);
            r.draw(
                window,
                if step % 2 == 0 {
                    RED + drawn as u32
                } else {
                    BLUE + drawn as u32
                },
            );
        }
        if r.heard(frame).contains(&Heard::Ready) {
            pictures += 1;
            r.portal.c.end_frame(frame);
            frame = r.frame(share).0;
        }
    }
    (drawn, pictures)
}

#[test]
fn a_shared_window_out_of_sight_draws_and_is_seen_thirty_times_a_second() {
    let mut r = rig();
    let (window, _) = r.open(RED);
    let share = r.share_window(0);
    r.chord(TWO);
    r.server.advance(Duration::from_secs(1));
    r.server.frame();
    r.turn();
    let before = r.server.server().shared.frames;
    let shown = r.server.picture().1;
    let (drawn, pictures) = a_second_of(&mut r, &window, &share);
    assert!((28..=31).contains(&drawn), "{drawn}");
    assert!((27..=31).contains(&pictures), "{pictures}");
    // No monitor was drawn again for it.
    assert_eq!(r.server.picture().1, shown);
    assert!(r.server.server().shared.frames - before <= 32);
    // The share over, it rests like any other.
    let session = share.session;
    r.portal
        .c
        .send(|out| wire::proto::ext_image_copy_capture_session_v1::req::destroy(out, session));
    r.portal.c.roundtrip(&mut r.server);
    r.turn();
    r.app.frame(window.surface);
    r.draw(&window, RED);
    assert_eq!(r.server.server().pin_deadline(), None);
}

#[test]
fn a_still_shared_window_out_of_sight_arms_no_timer() {
    let mut r = rig();
    r.open(RED);
    let share = r.share_window(0);
    r.chord(TWO);
    r.server.advance(Duration::from_secs(1));
    r.server.frame();
    r.turn();
    assert!(all(r.picture(&share), RED));
    r.frame(&share);
    r.portal.c.roundtrip(&mut r.server);
    r.server.advance(Duration::from_secs(1));
    r.turn();
    assert_eq!(r.server.server().pin_deadline(), None);
}

#[test]
fn nothing_of_a_window_is_seen_under_the_lock_and_it_goes_on_after() {
    let mut r = rig();
    r.open(RED);
    let share = r.share_window(0);
    assert!(r.picture(&share).is_some());
    r.server.cover();
    r.turn();
    assert_eq!(r.picture(&share), None);
    // Nor is anybody asked there.
    let pick = r.ask(WINDOW);
    assert_eq!(r.heard(pick), [Heard::Cancelled]);
    assert!(!r.server.desktop().picking());
}

#[test]
fn the_lock_answers_whoever_asked_with_nothing() {
    let mut r = rig();
    r.open(RED);
    let pick = r.ask(WINDOW);
    assert!(r.server.desktop().picking());
    r.server.cover();
    r.turn();
    assert_eq!(r.heard(pick), [Heard::Cancelled]);
}

#[test]
fn a_question_taken_back_and_one_of_a_program_that_left_are_asked_no_more() {
    let mut r = rig();
    let pick = r.ask(OUTPUT);
    r.portal.c.send(|out| xic_pick_v1::req::destroy(out, pick));
    r.portal.c.roundtrip(&mut r.server);
    r.turn();
    assert!(!r.server.desktop().picking());
    let mut other = portal(&mut r.server);
    other.c.pick(other.picker, OUTPUT, "");
    other.c.roundtrip(&mut r.server);
    assert!(r.server.desktop().picking());
    drop(other);
    r.turn();
    r.turn();
    assert!(!r.server.desktop().picking());
}

#[test]
fn two_programs_are_asked_for_one_after_the_other() {
    let mut r = rig();
    let first = r.ask(OUTPUT);
    let mut other = portal(&mut r.server);
    let second = other.c.pick(other.picker, OUTPUT, "");
    assert_eq!(other.c.heard(&mut r.server, second), []);
    r.key(ESC);
    assert_eq!(r.heard(first), [Heard::Cancelled]);
    assert!(r.server.desktop().picking());
    r.key(RIGHT);
    r.key(ENTER);
    let heard = other.c.heard(&mut r.server, second);
    assert!(
        matches!(heard[..], [Heard::Picked(OUTPUT, ..)]),
        "{heard:?}"
    );
    assert!(!r.server.desktop().picking());
}

/// The protocol error a request brings about, if any.
fn error(ask: impl FnOnce(&mut Rig)) -> Option<u32> {
    let mut r = rig();
    ask(&mut r);
    r.portal.c.pump(&mut r.server);
    r.portal.c.error().map(|e| e.1)
}

#[test]
fn accepts_a_source_of_what_was_picked() {
    let told = error(|r| {
        let pick = r.ask(OUTPUT);
        r.key(RIGHT);
        r.key(ENTER);
        r.portal.c.capture_picked(r.portal.manager, pick);
    });
    assert_eq!(told, None);
}

#[test]
fn rejects_a_source_before_anything_was_and_kinds_there_are_not() {
    let early = error(|r| {
        let pick = r.ask(OUTPUT);
        r.portal.c.capture_picked(r.portal.manager, pick);
    });
    assert_eq!(early, Some(xic_pick_v1::error::NOT_PICKED));
    for kinds in [0, 4, 7] {
        let told = error(|r| {
            r.portal.c.pick(r.portal.picker, kinds, "");
        });
        assert_eq!(told, Some(xic_picker_v1::error::INVALID_KINDS), "{kinds}");
    }
}

#[test]
fn a_shared_window_shows_nothing_of_a_fullscreen_one_over_it() {
    let mut r = rig();
    r.open(RED);
    r.open(BLUE);
    let share = r.share_window(1);
    r.chord(F);
    r.server.advance(Duration::from_secs(1));
    r.turn();
    assert!(all(r.picture(&share), RED));
}
