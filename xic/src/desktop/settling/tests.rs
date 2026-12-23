use std::time::Duration;

use layout::Size;

use crate::backend::Event;
use crate::config::X11_SETTLE;
use crate::desktop::{Desktop, Options};
use crate::server::{ClientId, Order, WindowRef, Wish};
use crate::shell::XdgId;

const LATER: Duration = Duration::from_millis(40);

fn client(n: u32) -> WindowRef {
    WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    }
}

/// A desktop, and where its keyboard was last sent.
struct Seat {
    desktop: Desktop,
    keyboard: Option<WindowRef>,
    /// Every place it was sent, in turn.
    sent: Vec<Option<WindowRef>>,
}

impl Seat {
    fn wish(&mut self, wish: Wish, at: Duration) {
        self.desktop.wish(wish, at);
        self.heard();
    }

    fn map(&mut self, n: u32, settle: bool, at: Duration) {
        let wish = Wish::Mapped {
            window: client(n),
            fullscreen: false,
            settle,
            about: Default::default(),
        };
        self.wish(wish, at);
    }

    fn wait_until(&mut self, now: Duration) {
        self.desktop.set_time(now);
        self.desktop.timeout();
        self.heard();
    }

    fn heard(&mut self) {
        let mut orders = Vec::new();
        self.desktop.take_orders(&mut orders);
        for order in orders {
            if let Order::Focus(to) = order {
                self.keyboard = to;
                self.sent.push(to);
            }
        }
    }
}

/// A native window 1.
fn seat() -> Seat {
    let mut desktop = Desktop::new(Options {
        demo: 0,
        alt_is_mod: false,
    });
    desktop.handle(Event::Resized(Size { w: 1000, h: 600 }), Duration::ZERO);
    let mut seat = Seat {
        desktop,
        keyboard: None,
        sent: Vec::new(),
    };
    seat.map(1, false, Duration::ZERO);
    seat
}

const END: Duration = Duration::from_secs(1);

#[test]
fn a_waiting_window_has_the_keyboard_at_once_and_keeps_it_when_taken_in() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    assert_eq!(seat.keyboard, Some(client(2)));
    seat.wait_until(X11_SETTLE);
    assert_eq!(seat.keyboard, Some(client(2)));
}

#[test]
fn one_gone_while_waiting_gives_the_keyboard_back() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.wish(Wish::Unmapped(client(2)), LATER);
    assert_eq!(seat.keyboard, Some(client(1)));
}

#[test]
fn one_activated_after_a_later_one_mapped_has_the_keyboard_once_both_are_in() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.map(3, true, LATER);
    seat.wish(Wish::Activate(client(2)), LATER);
    assert_eq!(seat.keyboard, Some(client(2)));
    for now in [X11_SETTLE, END] {
        seat.wait_until(now);
        assert_eq!(seat.keyboard, Some(client(2)));
    }
}

#[test]
fn one_mapped_after_another_was_activated_has_the_keyboard() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.wish(Wish::Activate(client(2)), LATER);
    seat.map(3, true, LATER);
    for now in [X11_SETTLE, END] {
        seat.wait_until(now);
        assert_eq!(seat.keyboard, Some(client(3)));
    }
}

#[test]
fn the_newest_keeps_the_keyboard_when_another_window_closes() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.wish(Wish::Unmapped(client(1)), LATER);
    assert_eq!(seat.keyboard, Some(client(2)));
    seat.wait_until(END);
    assert_eq!(seat.keyboard, Some(client(2)));
}

#[test]
fn a_window_the_focus_was_turned_to_meanwhile_keeps_it() {
    // Asked to be activated, though the layout has it focused already.
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.wish(Wish::Activate(client(1)), LATER);
    assert_eq!(seat.keyboard, Some(client(1)));
    seat.wait_until(END);
    assert_eq!(seat.keyboard, Some(client(1)));
    // A native window that opens meanwhile.
    seat.map(3, true, END);
    seat.map(4, false, END + LATER);
    assert_eq!(seat.keyboard, Some(client(4)));
    seat.wait_until(END + END);
    assert_eq!(seat.keyboard, Some(client(4)));
}

/// A satellite told of a leave and an enter sets X's focus by each, and what
/// it ends at is then a race.
#[test]
fn taking_windows_in_sends_the_keyboard_nowhere_it_is_not_to_stay() {
    let mut seat = seat();
    seat.map(2, true, Duration::ZERO);
    seat.map(3, true, LATER);
    seat.wish(Wish::Activate(client(2)), LATER);
    for now in [X11_SETTLE, END] {
        seat.sent.clear();
        seat.wait_until(now);
        assert_eq!(seat.sent, [Some(client(2))]);
    }
}
