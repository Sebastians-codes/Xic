//! Clients drawing when told, on a display that takes one picture a refresh,
//! as a monitor on a terminal does. The display here follows the tty backend's
//! rules; the clock is made up.

mod client;

use std::time::Duration;

use client::{Seen, TestClient, Window, screen};
use layout::{MonitorId, Point, Size};
use wire::proto::{wl_surface, xdg_toplevel};
use xic::backend::Event;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};

const AT_60: Duration = Duration::from_micros(16_667);
const AT_165: Duration = Duration::from_micros(6_061);
const SOON: Duration = Duration::from_micros(400);

struct Display {
    refresh: Duration,
    /// The picture on its way, and whether someone waits for the refresh.
    pending: Option<(u32, bool)>,
    pictures: u32,
    /// What making one takes.
    drawing: Duration,
    /// Refreshes that came with something drawn that no picture held yet.
    behind: u32,
    want: bool,
    /// Something was committed that no picture holds.
    stale: bool,
    now: Duration,
    /// How long after a flip it is heard of.
    late: Duration,
}

impl Display {
    fn new(refresh: Duration) -> Self {
        Display {
            refresh,
            pending: None,
            pictures: 0,
            drawing: Duration::from_millis(3),
            behind: 0,
            want: false,
            stale: false,
            now: Duration::ZERO,
            late: Duration::ZERO,
        }
    }

    fn advance(&mut self, server: &mut EventLoop, by: Duration) {
        self.now += by;
        server.advance(by);
        server.input(Input::Due);
        self.look(server);
    }

    /// `EventLoop::show` with `Screen::present`.
    fn look(&mut self, server: &mut EventLoop) {
        if server.desktop().frame_held() && !self.stale {
            return;
        }
        let waiting = server.wants_frames(0);
        self.want |= self.stale;
        if !(self.want || waiting) || self.pending.is_some() || server.holds_back(0) {
            return;
        }
        if !self.stale && !waiting {
            self.want = false;
            return;
        }
        self.pictures += 1;
        self.pending = Some((self.pictures, waiting));
        (self.stale, self.want) = (false, false);
        server.drew(Duration::ZERO, Some(self.drawing));
        server.input(Input::Backend(Event::Composed {
            picture: self.pictures,
        }));
    }

    fn flip(&mut self, server: &mut EventLoop) {
        self.behind += u32::from(self.stale);
        if let Some((picture, again)) = self.pending.take() {
            let at = self.now;
            self.now += self.late;
            server.advance(self.late);
            server.input(Input::Backend(Event::Flipped { at }));
            server.input(Input::Backend(Event::Presented {
                picture,
                at,
                refresh: self.refresh.as_nanos() as u32,
                sequence: picture.into(),
                flags: 1,
            }));
            if again {
                server.input(Input::Backend(Event::Frame));
            }
        }
        self.look(server);
    }
}

struct Drawer {
    c: TestClient,
    window: Window,
    buffers: [u32; 2],
    callback: Option<u32>,
    drawn: usize,
}

impl Drawer {
    fn new(server: &mut EventLoop) -> Self {
        let mut c = TestClient::connect(server);
        c.get_registry();
        c.roundtrip(server);
        let s = c.shell();
        c.roundtrip(server);
        let window = c.open_window(server, s);
        let buffers = [c.buffer(s.graphics), c.buffer(s.graphics)];
        c.attach(window.surface, Some(buffers[0]));
        c.commit(window.surface);
        c.roundtrip(server);
        Drawer {
            c,
            window,
            buffers,
            callback: None,
            drawn: 0,
        }
    }

    fn told(&mut self, server: &mut EventLoop) -> bool {
        self.c.pump(server);
        self.callback
            .is_none_or(|w| self.c.seen.contains(&Seen::Done(w)))
    }

    fn draw(&mut self, server: &mut EventLoop, display: &mut Display) {
        if !self.told(server) {
            return;
        }
        self.c.seen.clear();
        let surface = self.window.surface;
        self.c.attach(surface, Some(self.buffers[self.drawn % 2]));
        self.c
            .send(|o| wl_surface::req::damage(o, surface, 0, 0, 100, 100));
        self.callback = Some(self.c.frame(surface));
        self.c.commit(surface);
        self.c.pump(server);
        self.drawn += 1;
        display.stale = true;
        display.look(server);
    }
}

/// Makes the screen's own monitor a 165 Hz one: what a flip says of its
/// refresh does not.
fn plug_at_165(server: &mut EventLoop) {
    let window = Size { w: 2560, h: 1600 };
    server.plug_monitor(Plug {
        number: 0,
        connector: "eDP-1".into(),
        id: MonitorId::new("a", "b", "c"),
        window,
        origin: Point { x: 0, y: 0 },
        scale: 120,
        refresh: 165_000,
    });
    server.input(Input::Backend(Event::Resized(window)));
    let monitors = server.desktop().monitors().map(|m| m.refresh());
    assert_eq!(monitors.collect::<Vec<_>>(), [165_000]);
}

/// A screen whose clients each draw `after` so long past a refresh.
struct Bench {
    server: EventLoop,
    display: Display,
    drawers: Vec<Drawer>,
    after: Vec<Duration>,
}

impl Bench {
    fn new(refresh: Duration, after: &[Duration]) -> Self {
        let mut server = screen();
        if refresh == AT_165 {
            plug_at_165(&mut server);
        }
        let drawers = after.iter().map(|_| Drawer::new(&mut server)).collect();
        Bench {
            server,
            display: Display::new(refresh),
            drawers,
            after: after.to_vec(),
        }
    }

    /// From one refresh to the next, in steps of a tenth of a millisecond;
    /// each client draws at its time, or when told if that is later.
    fn refresh(&mut self) {
        let step = Duration::from_micros(100);
        let mut at = Duration::ZERO;
        let mut drawn = vec![false; self.drawers.len()];
        while at < self.display.refresh {
            at += step;
            self.display.advance(&mut self.server, step);
            for (index, drawer) in self.drawers.iter_mut().enumerate() {
                if !drawn[index] && at >= self.after[index] {
                    let before = drawer.drawn;
                    drawer.draw(&mut self.server, &mut self.display);
                    drawn[index] = drawer.drawn > before;
                }
            }
        }
        self.display.flip(&mut self.server);
    }

    /// What each client drew, and how many pictures went out, over 60
    /// refreshes once things have settled.
    fn count(&mut self) -> (Vec<usize>, u32) {
        (0..20).for_each(|_| self.refresh());
        let before: Vec<usize> = self.drawers.iter().map(|d| d.drawn).collect();
        let pictures = self.display.pictures;
        (0..60).for_each(|_| self.refresh());
        let drawn = self.drawers.iter().zip(before).map(|(d, b)| d.drawn - b);
        (drawn.collect(), self.display.pictures - pictures)
    }
}

#[test]
fn every_client_in_time_draws_every_refresh() {
    let two = |refresh, a, b| Bench::new(refresh, &[a, b]).count();
    assert_eq!(two(AT_60, SOON, SOON * 2), (vec![60, 60], 60));
    let late = Duration::from_millis(9);
    assert_eq!(two(AT_60, SOON, late), (vec![60, 60], 60));
    assert_eq!(two(AT_165, SOON, SOON * 2), (vec![60, 60], 60));
}

#[test]
fn a_client_too_slow_for_a_refresh_does_not_hold_the_others_up() {
    let slow = Duration::from_millis(14);
    let (drawn, pictures) = Bench::new(AT_60, &[SOON, slow]).count();
    assert_eq!((drawn[0], pictures), (60, 60));
    assert!(drawn[1] >= 30, "{drawn:?}");
}

#[test]
fn a_client_told_that_stays_still_is_waited_for_only_until_the_picture_is_due() {
    let mut bench = Bench::new(AT_60, &[SOON]);
    bench.count();
    // Something else changes just after a refresh; the client draws no more.
    bench.display.stale = true;
    bench.display.look(&mut bench.server);
    let pictures = bench.display.pictures;
    let due = bench.server.held_due().expect("a picture is held");
    assert_eq!(bench.display.pictures, pictures);
    let step = Duration::from_millis(12);
    bench.display.advance(&mut bench.server, step);
    assert!(due < bench.display.now + AT_60);
    assert_eq!(bench.display.pictures, pictures + 1);
    assert_eq!(bench.server.held_due(), None);
}

#[test]
fn a_client_too_slow_at_165_hz_does_not_hold_the_others_up() {
    let slow = Duration::from_millis(5);
    let (drawn, pictures) = Bench::new(AT_165, &[SOON, slow]).count();
    assert_eq!((drawn[0], pictures), (60, 60));
}

#[test]
fn quick_pictures_leave_a_slower_client_time_for_the_same_refresh() {
    let behind = |drawing| {
        let mut bench = Bench::new(AT_165, &[SOON, Duration::from_millis(3)]);
        bench.display.drawing = drawing;
        bench.count();
        let before = bench.display.behind;
        assert_eq!(bench.count().0, vec![60, 60]);
        bench.display.behind - before
    };
    assert_eq!(behind(Duration::from_micros(500)), 0);
    // Slower ones need the time themselves: every frame is a refresh late.
    assert_eq!(behind(Duration::from_millis(3)), 80);
}

#[test]
fn the_wait_is_counted_from_the_flip_however_late_it_is_heard_of() {
    let mut bench = Bench::new(AT_60, &[SOON]);
    bench.count();
    let late = Duration::from_millis(3);
    bench.display.late = late;
    bench.refresh();
    let flipped = bench.display.now - late;
    bench.display.stale = true;
    bench.display.look(&mut bench.server);
    let due = bench.server.held_due().expect("a picture is held");
    let left = flipped + AT_60 - due;
    assert!(left >= Duration::from_millis(5), "{left:?}");
}

#[test]
fn a_flip_heard_of_too_late_to_wait_has_its_picture_made_at_once() {
    let mut bench = Bench::new(AT_60, &[SOON]);
    bench.count();
    bench.display.late = Duration::from_millis(12);
    bench.refresh();
    let pictures = bench.display.pictures;
    bench.display.stale = true;
    bench.display.look(&mut bench.server);
    assert_eq!(bench.display.pictures, pictures + 1);
    assert_eq!(bench.server.held_due(), None);
}

#[test]
fn the_picture_frozen_for_a_screenshot_does_not_wait_for_clients() {
    const PRINT: u32 = 99;
    let mut bench = Bench::new(AT_60, &[SOON]);
    bench.count();
    // Told to draw, and yet to, as the key is pressed.
    let pictures = bench.display.pictures;
    for pressed in [true, false] {
        let key = Event::Key {
            code: PRINT,
            pressed,
        };
        bench.server.input(Input::Backend(key));
    }
    assert!(bench.server.desktop().picking());
    bench.display.stale = true;
    bench.display.look(&mut bench.server);
    assert_eq!(bench.display.pictures, pictures + 1);
    assert_eq!(bench.server.held_due(), None);
}

#[test]
fn a_fullscreen_window_is_not_waited_for() {
    let mut bench = Bench::new(AT_60, &[SOON]);
    let drawer = &mut bench.drawers[0];
    let toplevel = drawer.window.toplevel;
    drawer
        .c
        .send(|o| xdg_toplevel::req::set_fullscreen(o, toplevel, None));
    drawer.c.roundtrip(&mut bench.server);
    bench.count();
    let pictures = bench.display.pictures;
    bench.display.stale = true;
    bench.display.look(&mut bench.server);
    assert_eq!(bench.display.pictures, pictures + 1);
    assert_eq!(bench.server.held_due(), None);
}

#[test]
fn nothing_is_waited_for_where_nothing_is_to_be_shown() {
    let mut bench = Bench::new(AT_60, &[SOON, SOON]);
    bench.count();
    bench.after = vec![AT_60 * 2; 2];
    (0..3).for_each(|_| bench.refresh());
    assert_eq!(bench.server.held_due(), None);
}
