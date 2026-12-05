use std::time::Duration;

use layout::Size;

use crate::backend::Event;
use crate::config::X11_SETTLE;
use crate::desktop::{Desktop, Options};
use crate::server::{ClientId, Order, WindowRef, Wish};
use crate::shell::XdgId;

fn client(n: u32) -> WindowRef {
    WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    }
}

/// A desktop with X11 windows 1 and 2 waiting since the same moment.
fn two_waiting() -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 0,
        alt_is_mod: false,
    });
    desktop.handle(Event::Resized(Size { w: 1000, h: 600 }), Duration::ZERO);
    for n in [1, 2] {
        let wish = Wish::Mapped {
            window: client(n),
            fullscreen: false,
            settle: true,
        };
        desktop.wish(wish, Duration::ZERO);
    }
    desktop
}

/// Where the keyboard is once both have been taken in.
fn focused_after_the_wait(mut desktop: Desktop) -> Option<WindowRef> {
    desktop.set_time(X11_SETTLE);
    desktop.timeout();
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    let focus = orders.into_iter().rev().find_map(|o| match o {
        Order::Focus(to) => Some(to),
        _ => None,
    });
    focus.expect("a focus")
}

#[test]
fn the_last_taken_in_has_the_keyboard() {
    assert_eq!(focused_after_the_wait(two_waiting()), Some(client(2)));
}

#[test]
fn one_asked_to_be_activated_while_waiting_has_it_once_in() {
    let mut desktop = two_waiting();
    desktop.wish(Wish::Activate(client(1)), Duration::ZERO);
    assert_eq!(focused_after_the_wait(desktop), Some(client(1)));
}
