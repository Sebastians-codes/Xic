//! Windows opened, or later put, as a rule says.

use super::*;
use crate::{Change, Dest, Opening, Rect, Size};

fn how(float: bool) -> Opening {
    Opening {
        float,
        size: Size { w: 300, h: 200 },
        place: None,
        parent: None,
        on: None,
        focus: true,
    }
}

/// The window the last action opened.
fn open(desk: &mut Desk, how: Opening) -> WindowId {
    let opened = desk.act(Action::Open(how)).iter().find_map(|e| match *e {
        Effect::Opened(window) => Some(window),
        _ => None,
    });
    opened.unwrap()
}

#[test]
fn opening_places_a_float_in_the_room_it_leaves() {
    let mut desk = Desk::new();
    let work = desk.layout.focused_info().unwrap().work;
    let mut to = how(true);
    to.place = Some((100, 0));
    let window = open(&mut desk, to);
    let r = desk.rect(window);
    assert_eq!((r.size.w, r.size.h), (300, 200));
    assert_eq!((r.right(), r.loc.y), (work.right(), work.loc.y));
}

#[test]
fn opening_elsewhere_leaves_the_user_where_they_are() {
    let mut desk = Desk::new();
    let [a] = desk.open_n();
    let mut to = how(false);
    to.on = Some(Dest::Workspace(ws(2)));
    let window = open(&mut desk, to);
    assert_eq!(desk.layout.workspace_of(window), Some(ws(2)));
    assert_eq!(desk.focus(), Some(a));
    desk.go(2);
    assert_eq!(desk.focus(), Some(window));
}

#[test]
fn opening_on_a_monitor_takes_what_it_shows() {
    let mut desk = Desk::new();
    let shown = desk.layout.shown_on(&name_b()).unwrap();
    let mut to = how(false);
    to.on = Some(Dest::Monitor(name_b().id));
    let window = open(&mut desk, to);
    assert_eq!(desk.layout.workspace_of(window), Some(shown));
}

#[test]
fn opening_without_focus_leaves_it_where_it_was() {
    let mut desk = Desk::new();
    let [a] = desk.open_n();
    for float in [false, true] {
        let mut to = how(float);
        to.focus = false;
        open(&mut desk, to);
        assert_eq!(desk.focus(), Some(a), "float {float}");
    }
}

#[test]
fn changing_floats_moves_and_places_an_open_window() {
    let mut desk = Desk::new();
    let [a, b] = desk.open_n();
    let to = Change {
        float: Some(true),
        size: Some(Size { w: 300, h: 200 }),
        place: Some((0, 0)),
        on: Some(Dest::Workspace(ws(3))),
    };
    desk.act(Action::Change { window: b, to });
    assert_eq!(desk.layout.workspace_of(b), Some(ws(3)));
    assert_eq!(desk.focus(), Some(a));
    desk.go(3);
    let work = desk.layout.focused_info().unwrap().work;
    let r = desk.rect(b);
    assert_eq!((r.loc, r.size.w, r.size.h), (work.loc, 300, 200));
}

#[test]
fn a_float_opened_without_a_place_keeps_to_the_middle() {
    let mut desk = Desk::new();
    let work = desk.layout.focused_info().unwrap().work;
    let size = Size { w: 500, h: 400 };
    let window = open(&mut desk, how(true));
    desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    let at = desk.rect(window).loc;
    let middle = (
        work.loc.x + (work.size.w - size.w) / 2,
        work.loc.y + (work.size.h - size.h) / 2,
    );
    assert_eq!((at.x, at.y), middle);
}

#[test]
fn a_float_opened_at_a_place_stays_there() {
    let mut desk = Desk::new();
    let work = desk.layout.focused_info().unwrap().work;
    let mut to = how(true);
    to.place = Some((0, 0));
    let window = open(&mut desk, to);
    let size = Size { w: 500, h: 400 };
    desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    assert_eq!(desk.rect(window).loc, work.loc);
}

#[test]
fn a_float_given_only_a_size_later_keeps_to_the_middle() {
    let mut desk = Desk::new();
    let work = desk.layout.focused_info().unwrap().work;
    let window = open(&mut desk, how(true));
    let size = Size { w: 500, h: 400 };
    let to = Change {
        size: Some(size),
        ..Change::default()
    };
    desk.act(Action::Change { window, to });
    let size = Size { w: 600, h: 300 };
    desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    let at = desk.rect(window).loc;
    let middle = (
        work.loc.x + (work.size.w - size.w) / 2,
        work.loc.y + (work.size.h - size.h) / 2,
    );
    assert_eq!((at.x, at.y), middle);
}

#[test]
fn a_window_floated_later_and_told_no_more_keeps_to_the_middle() {
    let mut desk = Desk::new();
    let work = desk.layout.focused_info().unwrap().work;
    let [window] = desk.open_n();
    let to = Change {
        float: Some(true),
        ..Change::default()
    };
    desk.act(Action::Change { window, to });
    let size = Size { w: 500, h: 400 };
    desk.act(Action::ClientResized {
        window,
        size,
        answer: false,
    });
    // As one that answers what it was asked, after a picture of its own.
    let size = Size { w: 460, h: 380 };
    desk.act(Action::ClientResized {
        window,
        size,
        answer: true,
    });
    let at = desk.rect(window).loc;
    let middle = (
        work.loc.x + (work.size.w - size.w) / 2,
        work.loc.y + (work.size.h - size.h) / 2,
    );
    assert_eq!((at.x, at.y), middle);
}

#[test]
fn a_rule_that_says_float_again_leaves_a_float_where_the_user_had_it() {
    let mut desk = Desk::new();
    let [window] = desk.open_n();
    desk.act(Action::SetFloating { window, on: true });
    let rect = Rect::new(40, 50, 300, 200);
    desk.act(Action::PlaceFloating { window, rect });
    desk.act(Action::SetFloating { window, on: false });
    let to = Change {
        float: Some(true),
        ..Change::default()
    };
    desk.act(Action::Change { window, to });
    assert_eq!(desk.rect(window), rect);
}

/// How far apart floats that would lie in one place open.
const OFF: i32 = 32;

#[test]
fn floats_of_no_window_open_off_each_other_and_a_dialog_does_not() {
    let mut desk = Desk::new();
    let size = Size { w: 800, h: 600 };
    let open = |desk: &mut Desk, parent, size| {
        let effects = desk.act(Action::OpenFloating { parent, size });
        let opened = effects.iter().find_map(|e| match e {
            Effect::Opened(w) => Some(*w),
            _ => None,
        });
        let window = opened.unwrap();
        (window, desk.rect(window))
    };
    let (first, middle) = open(&mut desk, None, size);
    for n in 1..4 {
        let (_, next) = open(&mut desk, None, size);
        assert_eq!(next.size, size);
        assert_eq!(next.loc.x, middle.loc.x + n * OFF);
        assert_eq!(next.loc.y, middle.loc.y + n * OFF);
    }
    // One of another size lies elsewhere already.
    let small = Size { w: 400, h: 300 };
    let (_, other) = open(&mut desk, None, small);
    assert_eq!(other.loc.x, (2560 - 400) / 2);
    let (_, dialog) = open(&mut desk, Some(first), size);
    assert_eq!(dialog, middle);
}

#[test]
fn many_floats_as_large_as_the_screen_all_open_on_it() {
    let mut desk = Desk::new();
    let size = monitor_a().work.size;
    for _ in 0..5 {
        desk.act(Action::OpenFloating { parent: None, size });
        assert_eq!(desk.rect(desk.focus().unwrap()), monitor_a().work);
    }
}
