//! A fullscreen game drawing at its own rate on a display that takes one
//! picture a refresh: how old what it shows is, and that no refresh goes by
//! without a new one. The display is made up, and so is the clock.

mod client;

use std::time::Duration;

use client::{Shell, TestClient, Window, screen};
use wire::proto::wp_presentation_feedback::kind;
use wire::proto::{wl_subsurface, wl_surface, xdg_toplevel};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const AT_60: Duration = Duration::from_micros(16_667);
const AT_165: Duration = Duration::from_micros(6_061);
const STEP: Duration = Duration::from_micros(50);
/// How long before a refresh the kernel must have a picture.
const KERNEL: Duration = Duration::from_micros(800);
const SCANNED_OUT: u32 = kind::VSYNC | kind::ZERO_COPY;
const COMPOSED: u32 = kind::VSYNC;

struct Picture {
    number: u32,
    /// When the frame it holds was drawn.
    drawn: Duration,
    made: Duration,
    again: bool,
}

struct Screen {
    server: EventLoop,
    c: TestClient,
    window: Window,
    /// What the game draws in.
    canvas: u32,
    buffers: Vec<u32>,
    refresh: Duration,
    kernel: Duration,
    flags: u32,
    now: Duration,
    next: Duration,
    pending: Option<Picture>,
    pictures: u32,
    /// The newest frame, until a picture holds it.
    fresh: Option<Duration>,
    drawn: usize,
    /// How old what each picture showed was, and the refreshes that had none.
    ages: Vec<Duration>,
    missed: usize,
}

impl Screen {
    fn new(refresh: Duration, flags: u32) -> Self {
        Self::with(refresh, flags, false)
    }

    /// A game that draws in its window, or as Wine has it, in a subsurface
    /// over all of that.
    fn with(refresh: Duration, flags: u32, wine: bool) -> Self {
        let mut server = screen();
        let mut c = TestClient::connect(&mut server);
        c.get_registry();
        c.roundtrip(&mut server);
        let s = c.shell();
        c.roundtrip(&mut server);
        let window = c.open_window(&mut server, s);
        let buffers = (0..4).map(|_| c.buffer(s.graphics)).collect();
        let toplevel = window.toplevel;
        c.send(|o| xdg_toplevel::req::set_fullscreen(o, toplevel, None));
        c.roundtrip(&mut server);
        let canvas = match wine {
            true => over(&mut c, s, window),
            false => window.surface,
        };
        let mut screen = Screen {
            server,
            c,
            window,
            canvas,
            buffers,
            refresh,
            kernel: KERNEL,
            flags,
            now: Duration::ZERO,
            next: refresh,
            pending: None,
            pictures: 0,
            fresh: None,
            drawn: 0,
            ages: Vec::new(),
            missed: 0,
        };
        screen.draw();
        assert!(screen.server.desktop().scanned_on(0).is_some());
        screen
    }

    fn draw(&mut self) {
        let (surface, window) = (self.canvas, self.window.surface);
        let buffer = self.buffers[self.drawn % self.buffers.len()];
        self.c.attach(surface, Some(buffer));
        self.c
            .send(|o| wl_surface::req::damage(o, surface, 0, 0, 100, 100));
        self.c.commit(surface);
        if surface != window {
            // Wine commits it too, with nothing new.
            self.c.commit(window);
        }
        self.c.pump(&mut self.server);
        self.c.seen.clear();
        self.drawn += 1;
        self.fresh = Some(self.now);
        self.look();
    }

    /// `EventLoop::show` with `Screen::present`.
    fn look(&mut self) {
        let again = self.server.wants_frames(0);
        let Some(drawn) = self.fresh.filter(|_| self.pending.is_none()) else {
            return;
        };
        if self.server.holds_back(0) {
            return;
        }
        self.fresh = None;
        self.pictures += 1;
        self.pending = Some(Picture {
            number: self.pictures,
            drawn,
            made: self.now,
            again,
        });
        let picture = self.pictures;
        self.server
            .input(Input::Backend(Event::Composed { picture }));
    }

    fn refreshed(&mut self) {
        let (at, before) = (self.now, self.now - self.kernel);
        let Some(shown) = self.pending.take_if(|p| p.made <= before) else {
            self.missed += 1;
            return;
        };
        self.ages.push(at - shown.drawn);
        self.server.input(Input::Backend(Event::Presented {
            picture: shown.number,
            at,
            refresh: self.refresh.as_nanos() as u32,
            sequence: shown.number.into(),
            flags: self.flags,
        }));
        if shown.again {
            self.server.input(Input::Backend(Event::Flipped { at }));
            self.server.input(Input::Backend(Event::Frame));
        }
        self.look();
    }

    /// The game draws a frame `every` so long, for `refreshes`.
    fn play(&mut self, every: Duration, refreshes: u32) {
        let end = self.now + self.refresh * refreshes;
        let mut frame = self.now + every;
        while self.now < end {
            self.now += STEP;
            self.server.advance(STEP);
            self.server.input(Input::Due);
            if self.now >= self.next {
                self.next += self.refresh;
                self.refreshed();
            }
            if self.now >= frame {
                frame += every;
                self.draw();
            }
            self.look();
        }
    }

    /// The mean age of what is shown, and the refreshes missed, once the
    /// game has run for a while.
    fn settled(&mut self, every: Duration) -> (Duration, usize) {
        self.play(every, 30);
        self.ages.clear();
        self.missed = 0;
        self.play(every, 200);
        let mean = self.ages.iter().sum::<Duration>() / self.ages.len().max(1) as u32;
        (mean, self.missed)
    }
}

/// A subsurface on `window` that shows what it is given at once.
fn over(c: &mut TestClient, s: Shell, window: Window) -> u32 {
    let surface = c.surface(s.graphics);
    let sub = c.subsurface(s.graphics, surface, window.surface);
    c.send(|o| wl_subsurface::req::set_desync(o, sub));
    c.commit(window.surface);
    surface
}

fn fps(rate: u32) -> Duration {
    Duration::from_secs(1) / rate
}

#[test]
fn a_game_faster_than_the_display_has_its_newest_frame_shown_at_every_refresh() {
    for (refresh, rate) in [(AT_165, 200), (AT_165, 300), (AT_165, 500), (AT_60, 200)] {
        let (before, _) = Screen::new(refresh, COMPOSED).settled(fps(rate));
        let (after, missed) = Screen::new(refresh, SCANNED_OUT).settled(fps(rate));
        assert_eq!(missed, 0, "{rate} on {refresh:?}");
        assert!(before >= refresh, "{rate} on {refresh:?}: {before:?}");
        let kept = Duration::from_millis(2) + fps(rate);
        assert!(after < kept, "{rate} on {refresh:?}: {after:?}");
    }
}

#[test]
fn a_game_in_a_subsurface_is_one_too() {
    for (refresh, rate) in [(AT_165, 300), (AT_60, 200)] {
        let (after, missed) = Screen::with(refresh, SCANNED_OUT, true).settled(fps(rate));
        assert_eq!(missed, 0, "{rate} on {refresh:?}");
        let kept = Duration::from_millis(2) + fps(rate);
        assert!(after < kept, "{rate} on {refresh:?}: {after:?}");
    }
    let before = Screen::with(AT_165, COMPOSED, true).settled(fps(144));
    let after = Screen::with(AT_165, SCANNED_OUT, true).settled(fps(144));
    assert_eq!(before, after);
}

#[test]
fn a_game_no_faster_than_the_display_or_hardly_is_shown_as_ever() {
    for (refresh, rate) in [(AT_165, 60), (AT_165, 144), (AT_165, 170), (AT_60, 59)] {
        let before = Screen::new(refresh, COMPOSED).settled(fps(rate));
        let after = Screen::new(refresh, SCANNED_OUT).settled(fps(rate));
        assert_eq!(before, after, "{rate} on {refresh:?}");
    }
}

#[test]
fn a_kernel_too_slow_for_it_costs_a_few_refreshes_and_then_none() {
    let mut screen = Screen::new(AT_165, SCANNED_OUT);
    screen.kernel = Duration::from_micros(4_500);
    screen.play(fps(500), 60);
    assert!(screen.missed < 8, "{}", screen.missed);
    screen.missed = 0;
    screen.play(fps(500), 400);
    assert_eq!(screen.missed, 0);
}

#[test]
fn a_picture_waiting_for_a_newer_frame_is_made_at_once_when_the_game_is_left() {
    let mut screen = Screen::new(AT_60, SCANNED_OUT);
    screen.play(fps(300), 60);
    // Early in a refresh, a picture waits.
    screen.play(fps(300), 1);
    assert!(screen.server.holds_back(0));
    let toplevel = screen.window.toplevel;
    screen
        .c
        .send(|o| xdg_toplevel::req::unset_fullscreen(o, toplevel));
    screen.c.roundtrip(&mut screen.server);
    assert!(!screen.server.holds_back(0));
}

impl Screen {
    /// The window is a game's by the rules, which a made-up server lacks.
    fn is_game(&mut self) {
        let toplevel = self.window.toplevel;
        self.server.input(Input::Rules);
        self.c
            .send(|o| xdg_toplevel::req::set_app_id(o, toplevel, "gamescope"));
    }
}

/// What `xic frames` says once the window is a game's: the waits for the
/// newest frames, in microseconds, and how many were drawn for each.
fn told(screen: &mut Screen) -> Vec<(u64, u32)> {
    let said = screen.server.list_frames();
    let mut lines = said.lines();
    assert!(lines.next().unwrap().starts_with("now "), "{said}");
    assert_eq!(lines.next(), Some("game \"gamescope\" \"\""), "{said}");
    let refresh = format!("refresh {}", screen.refresh.as_nanos());
    assert_eq!(lines.next(), Some(&*refresh), "{said}");
    let shown = lines.next().unwrap().strip_prefix("shown ").unwrap();
    let frames = shown.split(' ').skip(1).map(|frame| {
        let (after, drawn) = frame.split_once('x').unwrap_or((frame, "1"));
        (after.parse().unwrap(), drawn.parse().unwrap())
    });
    assert_eq!(lines.next(), None, "{said}");
    frames.collect()
}

#[test]
fn what_a_game_drew_and_when_each_of_it_was_shown_is_told_to_who_asks() {
    for (rate, wine) in [(300, false), (300, true), (60, false)] {
        let mut screen = Screen::with(AT_165, SCANNED_OUT, wine);
        screen.play(fps(rate), 20);
        let none = screen.server.list_frames();
        assert_eq!(none.lines().count(), 1, "not a game: {none}");
        screen.is_game();
        screen.play(fps(rate), 400);
        let frames = told(&mut screen);
        let time: u64 = frames.iter().map(|f| f.0).sum();
        let drawn: u32 = frames[1..].iter().map(|f| f.1).sum();
        let found = f64::from(drawn) * 1e6 / time as f64;
        assert!(
            (found / f64::from(rate) - 1.0).abs() < 0.02,
            "{rate}: {found}"
        );
        let all = frames[1..].iter();
        match rate {
            300 => assert!(all.clone().all(|f| f.0.abs_diff(6061) <= 50), "{frames:?}"),
            // Three refreshes or so for each, and none drawn in vain.
            _ => assert!(all.clone().all(|f| f.0 > 12_000 && f.1 == 1), "{frames:?}"),
        }
    }
}

#[test]
fn a_game_that_hangs_for_a_moment_is_told_of_by_the_wait_for_its_next_frame() {
    let mut screen = Screen::new(AT_165, SCANNED_OUT);
    screen.is_game();
    screen.play(fps(165), 100);
    screen.play(Duration::from_secs(9), 20);
    screen.play(fps(165), 100);
    let frames = told(&mut screen);
    let long: Vec<_> = frames.iter().filter(|f| f.0 > 20_000).collect();
    assert!(matches!(long[..], [(120_000..135_000, 1)]), "{long:?}");
}
