//! A commit has the screen drawn again only if it can change what is seen: a
//! game that draws without waiting goes on doing so out of sight, thousands of
//! times a second.

mod client;
mod menus;
mod panel;

use client::{Shell, TestClient, Window, screen};
use menus::{On, popup};
use xic::event_loop::EventLoop;

struct Drawing {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    window: Window,
    buffer: u32,
}

impl Drawing {
    fn new() -> Self {
        let mut server = screen();
        let mut c = TestClient::connect(&mut server);
        c.get_registry();
        c.roundtrip(&mut server);
        let s = c.shell();
        c.roundtrip(&mut server);
        let window = c.open_window(&mut server, s);
        let buffer = c.buffer(s.graphics);
        let mut drawing = Drawing {
            server,
            c,
            s,
            window,
            buffer,
        };
        drawing.commits(Some(buffer));
        drawing
    }

    /// Whether a commit of `buffer` changed what there is to show.
    fn commits(&mut self, buffer: Option<u32>) -> bool {
        self.settle();
        self.c.attach(self.window.surface, buffer);
        self.c.commit(self.window.surface);
        self.c.roundtrip(&mut self.server);
        self.server.take_changed()
    }

    /// Makes the picture there is to make, and forgets what led to it.
    fn settle(&mut self) {
        self.server.picture();
        self.server.take_changed();
    }

    fn set_shown(&mut self, shown: bool) {
        let surface = self.window.surface;
        self.server.set_shown(self.c.id, surface, shown);
    }
}

#[test]
fn accepts_a_commit_of_a_window_in_sight_as_a_change() {
    let mut d = Drawing::new();
    assert!(d.commits(Some(d.buffer)));
}

#[test]
fn rejects_a_commit_of_a_window_out_of_sight_as_a_change() {
    let mut d = Drawing::new();
    d.set_shown(false);
    assert!(!d.commits(Some(d.buffer)));
    d.set_shown(true);
    assert!(d.commits(Some(d.buffer)));
}

#[test]
fn accepts_a_commit_that_takes_a_window_from_sight_as_a_change() {
    let mut d = Drawing::new();
    assert!(d.commits(None));
}

#[test]
fn accepts_the_commit_that_brings_a_popup_into_sight_as_a_change() {
    let mut d = Drawing::new();
    let menu = popup(&mut d.c, d.s, On::Xdg(d.window.xdg));
    d.c.commit(menu.surface);
    d.c.roundtrip(&mut d.server);
    d.c.acknowledge(menu.xdg);
    d.c.attach(menu.surface, Some(d.buffer));
    d.settle();
    d.c.commit(menu.surface);
    d.c.roundtrip(&mut d.server);
    assert!(d.server.take_changed());
}
