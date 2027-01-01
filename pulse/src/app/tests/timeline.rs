//! Going about in the day that was recorded.

use super::*;
use crate::away::{Event, What};

/// The day as `with_a_past` has it, from `WALL` - 600 to - 305, and two things that happened.
fn with_events(w: i32, h: i32) -> (Desk, Folder) {
    let (mut desk, folder) = with_a_past(w, h);
    let event = |at: f64, what| {
        let (from, to) = (WALL - at - 5.0, WALL - at + 5.0);
        Event { from, to, peak: WALL - at, what, name: Some("old".into()) }
    };
    let events = vec![event(400.0, What::Hot(92.0)), event(500.0, What::Stuck)];
    desk.app.update(&mut desk.ui, Msg::Told(Told::Away(events)));
    desk.frame();
    (desk, folder)
}

fn is_at(desk: &Desk, before: f64) -> bool {
    (desk.app.time() - (WALL - before)).abs() < 2.0
}

#[test]
fn the_record_is_gone_through_as_soon_as_it_is_there() {
    let mut desk = Desk::new(80, 24);
    desk.app.update(&mut desk.ui, Msg::Read);
    assert!(desk.errands.borrow().iter().any(|errand| matches!(errand, Errand::Read)));
}

#[test]
fn keys_go_from_one_thing_that_happened_to_the_next() {
    let (mut desk, _folder) = with_events(110, 64);
    desk.typed("[");
    assert!(is_at(&desk, 400.0), "{}", desk.app.time());
    let text = desk.text();
    assert!(text.contains("the processor ran hot, 92°, mostly from old"), "{text}");
    // the graph goes along
    let [from, to] = desk.app.sight;
    assert!((from..to).contains(&desk.app.time()), "{from} {to}");
    desk.typed("[");
    assert!(is_at(&desk, 500.0), "{}", desk.app.time());
    desk.typed("[");
    assert!(is_at(&desk, 500.0) && desk.text().contains("Nothing happened before"));
    desk.typed("]");
    assert!(is_at(&desk, 400.0), "{}", desk.app.time());
    desk.typed("]");
    assert!(is_at(&desk, 400.0) && desk.text().contains("Nothing happened since"));
}

#[test]
fn a_time_that_is_typed_is_gone_to() {
    // where the clock shows 3:46:48, and 3:38 is in the record
    let (mut desk, _folder) = with_events(110, 64);
    desk.typed("t3:389");
    assert!(desk.text().contains("go to 3:389"), "{}", desk.text());
    assert!(desk.app.then().is_none());
    desk.key(Key::Backspace);
    desk.key(Key::Enter);
    let asked = 86_400.0 + 3.0 * 3600.0 + 38.0 * 60.0;
    assert!((desk.app.time() - asked).abs() < 2.0, "{} for {asked}", desk.app.time());
    assert!(desk.text().contains("03:38:0"), "{}", desk.text());

    // what is none says so, and what is left goes nowhere
    let before = desk.app.time();
    desk.typed("t99");
    desk.key(Key::Enter);
    assert!(desk.text().contains("That is no time"), "{}", desk.text());
    desk.typed("t9");
    desk.key(Key::Escape);
    assert!(desk.app.then().is_some() && desk.app.entry.is_none());
    assert!((desk.app.time() - before).abs() < 5.0);
}

#[test]
fn the_past_stands_still_and_goes_on() {
    let (mut desk, _folder) = with_events(110, 64);
    desk.typed("[ ");
    let at = desk.app.time();
    (0..3).for_each(|_| desk.second());
    assert_eq!(desk.app.time(), at);
    assert!(desk.text().contains("stands still"));
    desk.typed(" ");
    (0..3).for_each(|_| desk.second());
    assert!(desk.app.time() > at + 2.5);
    // and with the arrows one goes to and fro
    let at = desk.app.time();
    desk.key(Key::Left);
    assert!(desk.app.time() < at, "{} {at}", desk.app.time());
}

#[test]
fn the_strip_of_the_day_goes_to_a_moment_and_says_what_was() {
    let (mut desk, _folder) = with_events(110, 64);
    let strip = desk.ui.rect(desk.app.parts.strip);
    assert!(strip.h > 0 && desk.text().contains("the day"));
    let [first, now] = desk.app.known();
    let (left, right) = (strip.x + 9, strip.right() - 2);
    assert!(now - first > 600.0, "nothing of so short a day is folded");
    let across = |at: f64| left + ((at - first) / (now - first) * f64::from(right - left)) as i32;
    // it says what happened before one goes there
    desk.mouse(MouseKind::Motion, across(WALL - 400.0), strip.y);
    desk.frame();
    assert!(desk.text().contains("the processor ran hot, 92°"), "{}", desk.text());
    desk.mouse(MouseKind::Press, across(WALL - 400.0), strip.y);
    desk.mouse(MouseKind::Release, across(WALL - 400.0), strip.y);
    assert!((desk.app.time() - (WALL - 400.0)).abs() < 8.0, "{}", desk.app.time());

    let span = |desk: &Desk| desk.app.sight[1] - desk.app.sight[0];
    let before = span(&desk);
    desk.typed("+++");
    (0..10).for_each(|_| desk.frame());
    assert!(span(&desk) < before * 0.5, "{} of {before}", span(&desk));
    desk.typed("---");
    (0..10).for_each(|_| desk.frame());
    assert!((span(&desk) / before - 1.0).abs() < 0.05);
}

#[test]
fn a_time_is_typed_where_the_times_are_and_said_there_if_it_is_none() {
    let (mut desk, _folder) = with_events(110, 64);
    let past = desk.ui.rect(desk.app.parts.past);
    let times = |desk: &Desk| desk.ui.screen().row_text(past.y + past.h - 1);
    desk.typed("t");
    assert!(times(&desk).contains("go to   a time, as 14:05"), "{}", times(&desk));
    desk.typed("9 x9");
    assert!(times(&desk).contains("go to 99"), "{}", times(&desk));
    desk.key(Key::Enter);
    assert!(times(&desk).contains("That is no time"), "{}", times(&desk));
    (0..50).for_each(|_| desk.frame());
    assert!(!times(&desk).contains("That is no time"));

    // a window without the graph has it in the head
    let (mut desk, _folder) = with_events(80, 24);
    desk.typed("t12");
    assert!(desk.text().contains("go to 12"), "{}", desk.text());
}
