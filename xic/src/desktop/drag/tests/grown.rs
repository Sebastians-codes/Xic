//! A float whose client makes it another size while it is dragged.

use super::*;
use crate::server::{About, ClientId, WindowRef, Wish};
use crate::shell::XdgId;

const DIALOG: (i32, i32) = (300, 200);

fn client() -> WindowRef {
    WindowRef {
        client: ClientId::made(1),
        xdg: XdgId::made(1),
    }
}

/// A dialog held by `code`, `aside` of its middle, and where the pointer is.
fn held(code: u32, aside: i32) -> (Desktop, WindowId, Rect, (i32, i32)) {
    let mut desktop = desktop(0);
    let about = About {
        size: DIALOG,
        dialog: true,
        ..Default::default()
    };
    let wish = Wish::Mapped {
        window: client(),
        fullscreen: false,
        settle: false,
        about,
    };
    desktop.wish(wish, Duration::from_secs(1));
    let (window, r) = focused(&desktop);
    assert_eq!((r.size.w, r.size.h), DIALOG);
    let at = (r.loc.x + r.size.w / 2 + aside, r.loc.y + r.size.h / 2);
    send(&mut desktop, Event::Modifiers(LOGO));
    pointer(&mut desktop, at.0, at.1);
    button(&mut desktop, code, true);
    (desktop, window, r, at)
}

fn grow(desktop: &mut Desktop, size: (i32, i32)) {
    let window = client();
    let answer = false;
    let wish = Wish::Resized {
        window,
        size,
        answer,
    };
    desktop.wish(wish, Duration::from_secs(1));
}

fn drag(desktop: &mut Desktop, x: i32, y: i32) {
    pointer(desktop, x, y);
    send(desktop, Event::Frame);
}

#[test]
fn a_float_that_grows_while_it_is_moved_keeps_its_growth() {
    let (mut desktop, window, r, (x, y)) = held(LEFT, 0);
    drag(&mut desktop, x + 20, y);
    grow(&mut desktop, (420, 400));
    drag(&mut desktop, x + 40, y + 10);
    let grown = Rect::new(r.loc.x + 40, r.loc.y + 10, 420, 400);
    assert_eq!(rect(&desktop, window), grown);
    button(&mut desktop, LEFT, false);
    assert_eq!(rect(&desktop, window), grown);
}

#[test]
fn a_float_that_grows_as_it_is_let_go_keeps_its_growth() {
    let (mut desktop, window, r, (x, y)) = held(LEFT, 0);
    drag(&mut desktop, x + 20, y);
    // Held back until a picture, then made by the release.
    pointer(&mut desktop, x + 30, y);
    pointer(&mut desktop, x + 40, y);
    grow(&mut desktop, (420, 400));
    button(&mut desktop, LEFT, false);
    let grown = Rect::new(r.loc.x + 40, r.loc.y, 420, 400);
    assert_eq!(rect(&desktop, window), grown);
}

#[test]
fn a_float_that_grows_while_it_is_sized_keeps_the_side_not_dragged() {
    for (aside, by) in [(140, 1), (-140, -1)] {
        let (mut desktop, window, r, (x, y)) = held(RIGHT, aside);
        drag(&mut desktop, x + 20 * by, y);
        grow(&mut desktop, (320, 400));
        drag(&mut desktop, x + 40 * by, y);
        let left = if by < 0 { r.loc.x - 40 } else { r.loc.x };
        let grown = Rect::new(left, r.loc.y, 340, 400);
        assert_eq!(rect(&desktop, window), grown);
        button(&mut desktop, RIGHT, false);
        assert_eq!(rect(&desktop, window), grown);
    }
}

#[test]
fn the_side_dragged_stays_the_pointers_when_the_client_takes_another_size() {
    // As a terminal does, which takes whole cells.
    let (mut desktop, window, _, (x, y)) = held(RIGHT, 140);
    for dx in 4..60 {
        drag(&mut desktop, x + dx, y);
        grow(&mut desktop, ((300 + dx) / 10 * 10, 200));
    }
    drag(&mut desktop, x + 63, y);
    assert_eq!(rect(&desktop, window).size.w, 363);
}

#[test]
fn a_float_that_grew_before_the_first_motion_is_dragged_from_where_it_is() {
    for (code, aside) in [(LEFT, 0), (RIGHT, 140)] {
        let (mut desktop, window, r, (x, y)) = held(code, aside);
        grow(&mut desktop, (300, 400));
        let grown = rect(&desktop, window);
        assert_ne!(grown.loc, r.loc, "centred anew");
        drag(&mut desktop, x + 20, y);
        let mut wanted = grown;
        match code {
            LEFT => wanted.loc.x += 20,
            _ => wanted.size.w += 20,
        }
        assert_eq!(rect(&desktop, window), wanted);
    }
}
