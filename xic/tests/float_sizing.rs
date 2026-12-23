//! A float sized from its top left: the far corner stays put however the
//! client answers, and only its answers are placed so.

mod client;

use client::{Seen, TestClient, Window, screen};
use layout::Rect;
use wire::proto::xdg_surface;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const LOGO: u32 = 0x40;
const RIGHT: u32 = 0x111;

fn input(s: &mut EventLoop, e: Event) {
    s.input(Input::Backend(e));
}

struct D {
    server: EventLoop,
    c: TestClient,
    window: Window,
    start: Rect,
    hold: (i32, i32),
    acked: u32,
}

impl D {
    /// A float of 400x300, held by the right button near its top left corner.
    fn new() -> D {
        let mut server = screen();
        let mut c = TestClient::connect(&mut server);
        c.get_registry();
        c.roundtrip(&mut server);
        let s = c.shell();
        c.pointer(s);
        let window = c.open_window(&mut server, s);
        for pressed in [true, false] {
            input(&mut server, Event::Modifiers(LOGO));
            input(&mut server, Event::Key { code: 47, pressed });
        }
        c.roundtrip(&mut server);
        let zero = Rect::new(0, 0, 0, 0);
        let mut d = D {
            server,
            c,
            window,
            start: zero,
            hold: (0, 0),
            acked: 0,
        };
        d.ack();
        d.draw((400, 300));
        d.ack();
        d.draw((400, 300));
        d.start = d.rect();
        let r = d.start;
        d.hold = (r.loc.x + 2, r.loc.y + 2);
        let (x, y) = d.hold;
        input(&mut d.server, Event::Pointer { x, y });
        input(
            &mut d.server,
            Event::Button {
                code: RIGHT,
                pressed: true,
            },
        );
        d.c.roundtrip(&mut d.server);
        d
    }
    fn rect(&self) -> Rect {
        let l = self.server.desktop().layout();
        l.placement(l.focus().expect("focus")).expect("placed").rect
    }
    fn by(&mut self, dx: i32, dy: i32) {
        let (x, y) = (self.hold.0 + dx, self.hold.1 + dy);
        input(&mut self.server, Event::Pointer { x, y });
        input(&mut self.server, Event::Frame);
        input(&mut self.server, Event::Frame);
        self.c.roundtrip(&mut self.server);
    }
    fn ack(&mut self) {
        let serial = self.c.serial(self.window.xdg);
        if std::mem::replace(&mut self.acked, serial) != serial {
            self.c.acknowledge(self.window.xdg);
        }
    }
    fn draw(&mut self, (w, h): (i32, i32)) {
        let xdg = self.window.xdg;
        self.c
            .send(|out| xdg_surface::req::set_window_geometry(out, xdg, 0, 0, w, h));
        self.c.commit(self.window.surface);
        self.c.roundtrip(&mut self.server);
    }
    fn release(&mut self) {
        input(
            &mut self.server,
            Event::Button {
                code: RIGHT,
                pressed: false,
            },
        );
        input(&mut self.server, Event::Frame);
        self.c.roundtrip(&mut self.server);
    }
    /// How far the far corner of a picture `drawn` large is from where it
    /// was to start with.
    fn off(&self, drawn: (i32, i32)) -> (i32, i32) {
        let r = self.rect();
        let right = r.loc.x + drawn.0 - self.start.right();
        (right, r.loc.y + drawn.1 - self.start.bottom())
    }
    fn told(&self) -> Option<(i32, i32)> {
        self.c.seen.iter().rev().find_map(|s| match s {
            Seen::Shape { size, .. } => Some(*size),
            _ => None,
        })
    }
}

/// The client acks, draws a frame it had begun at the old size, then the new
/// one.
#[test]
fn a_frame_begun_before_the_answer_leaves_the_far_corner_still() {
    for step in [-20, 20, -100] {
        let mut d = D::new();
        d.by(step, step);
        d.ack();
        d.draw((400, 300));
        let new = (400 - step, 300 - step);
        d.draw(new);
        assert_eq!(d.off(new), (0, 0), "{step}");
        d.release();
        d.ack();
        let told = d.told().expect("told");
        d.draw(told);
        assert_eq!(d.off(told), (0, 0), "{step}, let go");
    }
}

#[test]
fn late_frames_all_the_way_leave_the_far_corner_still() {
    let mut d = D::new();
    let mut had = (400, 300);
    for i in 1..=10 {
        d.by(-7 * i, -7 * i);
        d.ack();
        d.draw(had);
        had = (400 + 7 * i, 300 + 7 * i);
        d.draw(had);
        assert_eq!(d.off(had), (0, 0), "step {i}");
    }
    d.release();
    d.ack();
    assert_eq!(d.off(had), (0, 0));
}

#[test]
fn an_app_resizing_itself_after_a_drag_keeps_its_top_left_corner() {
    let mut d = D::new();
    d.by(-50, -50);
    d.ack();
    d.draw((450, 350));
    d.release();
    d.ack();
    d.draw((450, 350));
    let at = d.rect().loc;
    d.draw((200, 100));
    assert_eq!(d.rect().loc, at);
    d.draw((450, 350));
    assert_eq!(d.rect().loc, at);
}
