//! The pinned preview (SPEC.md): `Mod+P` keeps a small picture of a window
//! in a corner, on every workspace. What its client is told and hears.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::Rect;
use wire::proto::{xdg_surface, xdg_toplevel};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const SHIFT: u32 = 0x01;
const LOGO: u32 = 0x40;
const LEFT_BUTTON: u32 = 0x110;
const P: u32 = 25;
const S: u32 = 31;
const F: u32 = 33;
const DIGIT_1: u32 = 2;
const DIGIT_2: u32 = 3;

fn input(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn chord(server: &mut EventLoop, code: u32) {
    chord_with(server, LOGO, code);
}

fn chord_with(server: &mut EventLoop, held: u32, code: u32) {
    input(server, Event::Modifiers(held));
    for pressed in [true, false] {
        input(server, Event::Key { code, pressed });
    }
    input(server, Event::Modifiers(0));
}

fn button(server: &mut EventLoop, pressed: bool) {
    let code = LEFT_BUTTON;
    input(server, Event::Button { code, pressed });
}

fn point(server: &mut EventLoop, x: i32, y: i32) {
    input(server, Event::Pointer { x, y });
}

struct Open {
    server: EventLoop,
    c: TestClient,
    shell: Shell,
    window: Window,
}

/// One window, on the first workspace and focused.
fn open() -> Open {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    c.keyboard(s);
    let window = c.open_window(&mut server, s);
    c.acknowledge(window.xdg);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    Open {
        server,
        c,
        shell: s,
        window,
    }
}

/// That window pinned and left behind on its workspace.
fn pinned() -> Open {
    let mut o = open();
    chord(&mut o.server, P);
    chord(&mut o.server, DIGIT_2);
    o.settle();
    o
}

impl Open {
    fn settle(&mut self) {
        self.server.advance(Duration::from_secs(2));
        input(&mut self.server, Event::Frame);
        self.c.roundtrip(&mut self.server);
    }

    /// Has the window ask for a frame.
    fn ask(&mut self) -> u32 {
        self.c.seen.clear();
        let callback = self.c.frame(self.window.surface);
        self.c.commit(self.window.surface);
        self.c.roundtrip(&mut self.server);
        callback
    }

    fn told(&mut self, callback: u32) -> bool {
        self.c.roundtrip(&mut self.server);
        self.c.seen.contains(&Seen::Done(callback))
    }

    fn wait(&mut self, millis: u64) {
        self.server.advance(Duration::from_millis(millis));
    }

    /// Whether it is told to draw at all, given a refresh and a second.
    fn draws(&mut self) -> bool {
        let callback = self.ask();
        self.server.frame();
        self.wait(1000);
        self.told(callback)
    }

    fn preview(&self) -> Rect {
        self.server.desktop().pin_rect().expect("a preview").1
    }
}

#[test]
fn a_pinned_window_out_of_sight_draws_ten_times_a_second() {
    let mut o = pinned();
    let first = o.ask();
    assert!(o.told(first), "nothing was told for long: at once");
    let second = o.ask();
    o.server.frame();
    assert!(!o.told(second), "a refresh is not its beat");
    o.wait(50);
    assert!(!o.told(second), "half the pace is too soon");
    o.wait(50);
    assert!(o.told(second));
}

#[test]
fn a_still_pinned_window_arms_no_timer() {
    let mut o = pinned();
    o.draws();
    assert_eq!(o.server.server().pin_deadline(), None);
    let first = o.ask();
    assert!(o.told(first));
    o.ask();
    assert!(o.server.server().pin_deadline().is_some());
}

#[test]
fn pinned_again_on_it_the_window_is_let_go() {
    let mut o = pinned();
    chord(&mut o.server, DIGIT_1);
    chord(&mut o.server, P);
    chord(&mut o.server, DIGIT_2);
    o.settle();
    assert_eq!(o.server.desktop().pin_rect(), None);
    assert!(!o.draws());
}

#[test]
fn a_window_not_pinned_stays_still_out_of_sight() {
    let mut o = open();
    chord(&mut o.server, DIGIT_2);
    o.settle();
    assert!(!o.draws());
}

#[test]
fn the_preview_hides_while_the_window_is_in_sight() {
    let mut o = open();
    chord(&mut o.server, P);
    assert_eq!(o.server.desktop().pin_rect(), None);
    chord(&mut o.server, DIGIT_2);
    assert!(o.server.desktop().pin_rect().is_some());
    chord(&mut o.server, DIGIT_1);
    assert_eq!(o.server.desktop().pin_rect(), None);
}

#[test]
fn nothing_of_it_over_a_fullscreen_window() {
    let mut o = pinned();
    let game = o.c.open_window(&mut o.server, o.shell);
    o.c.acknowledge(game.xdg);
    o.c.commit(game.surface);
    chord_with(&mut o.server, LOGO | SHIFT, F);
    o.settle();
    assert_eq!(o.server.desktop().pin_rect(), None);
    assert!(!o.draws());
}

#[test]
fn a_click_on_the_preview_goes_to_its_window_and_no_client_hears_it() {
    let mut o = pinned();
    let below = o.c.open_window(&mut o.server, o.shell);
    o.c.acknowledge(below.xdg);
    o.c.commit(below.surface);
    o.settle();
    let at = o.preview();
    o.c.seen.clear();
    point(&mut o.server, at.loc.x + 10, at.loc.y + 10);
    button(&mut o.server, true);
    o.c.roundtrip(&mut o.server);
    let heard = |e: &Seen| matches!(e, Seen::Button { .. });
    assert!(!o.c.seen.iter().any(heard), "{:?}", o.c.seen);
    button(&mut o.server, false);
    o.c.roundtrip(&mut o.server);
    assert!(!o.c.seen.iter().any(heard), "{:?}", o.c.seen);
    assert_eq!(
        o.server.desktop().pin_rect(),
        None,
        "the window is in sight"
    );
}

#[test]
fn a_drag_takes_the_preview_to_another_corner_and_it_stays() {
    let mut o = pinned();
    let from = o.preview();
    assert!(from.loc.x > 1280 && from.loc.y > 800, "{from:?}");
    point(&mut o.server, from.loc.x + 10, from.loc.y + 10);
    button(&mut o.server, true);
    point(&mut o.server, 100, 100);
    button(&mut o.server, false);
    let to = o.preview();
    assert!(to.loc.x < 1280 && to.loc.y < 800, "{to:?}");
    assert_eq!(to.size, from.size);
}

/// On no workspace, it shows on every one, drawing and not told otherwise;
/// a click brings it.
#[test]
fn a_pinned_window_sent_to_the_scratchpad_keeps_its_preview() {
    let mut o = open();
    chord(&mut o.server, P);
    chord_with(&mut o.server, LOGO | SHIFT, S);
    o.settle();
    let at = o.preview();
    let first = o.ask();
    assert!(o.told(first));
    chord(&mut o.server, DIGIT_2);
    o.settle();
    assert_eq!(o.preview(), at);
    let second = o.ask();
    o.wait(100);
    assert!(o.told(second));
    point(&mut o.server, at.loc.x + 10, at.loc.y + 10);
    button(&mut o.server, true);
    button(&mut o.server, false);
    o.settle();
    assert_eq!(o.server.desktop().pin_rect(), None, "brought into sight");
    assert!(o.server.desktop().layout().focus().is_some());
}

#[test]
fn a_window_closed_takes_its_preview_with_it() {
    let mut o = pinned();
    let Window { xdg, toplevel, .. } = o.window;
    o.c.send(|out| xdg_toplevel::req::destroy(out, toplevel));
    o.c.send(|out| xdg_surface::req::destroy(out, xdg));
    o.c.roundtrip(&mut o.server);
    assert_eq!(o.server.desktop().pin_rect(), None);
    assert_eq!(o.server.server().pin_deadline(), None);
}

impl Open {
    /// Has the window show one colour, asking to be told nothing.
    fn show(&mut self, buffer: u32) {
        self.c.attach(self.window.surface, Some(buffer));
        self.c.commit(self.window.surface);
        self.c.roundtrip(&mut self.server);
    }

    fn painted(&mut self, colour: u32) -> u32 {
        self.c.painted(self.shell.graphics, (200, 200), colour)
    }
}

/// One that commits without waiting to be told, as a game in mailbox mode.
#[test]
fn a_window_that_draws_freely_has_the_monitor_drawn_ten_times_a_second() {
    let mut o = pinned();
    let buffers = [0x00ff_0000, 0x0000_ff00].map(|c| o.painted(c));
    o.show(buffers[0]);
    o.wait(200);
    o.server.picture();
    o.server.take_changed();
    let mut drawn = 0;
    for n in 0..100 {
        o.show(buffers[n % 2]);
        o.wait(10);
        drawn += u32::from(o.server.take_changed());
        o.server.picture();
    }
    assert!((5..=11).contains(&drawn), "drawn {drawn} times in a second");
}

#[test]
fn what_a_pinned_window_drew_last_is_drawn_within_the_pace() {
    let mut o = pinned();
    let [red, green] = [0x00ff_0000, 0x0000_ff00].map(|c| o.painted(c));
    o.show(red);
    o.wait(30);
    o.server.picture();
    o.server.take_changed();
    o.show(green);
    assert!(!o.server.take_changed(), "too soon after the last");
    o.wait(70);
    o.server.input(Input::Due);
    assert!(o.server.take_changed());
    assert_eq!(o.server.server().pin_deadline(), None, "then nothing");
}
