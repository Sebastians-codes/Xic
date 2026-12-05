//! The frame pacing guard: clients drawing at video rates inside xic nested
//! in a host that refreshes at 165.04 Hz. Every picture must be shown at the
//! first refresh after it was committed, once, and the client told the
//! host's time and refresh rate.

mod client;
mod host;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window};
use host::Host;
use xic::desktop::Options;
use xic::event_loop::EventLoop;

/// 165.040 Hz, as a laptop panel's.
const REFRESH: u32 = 6_059_138;
const MILLIHERTZ: i32 = 165_040;

struct Playing {
    host: Host,
    server: EventLoop,
    client: TestClient,
    window: Window,
    buffers: [u32; 2],
    presentation: u32,
    /// Where in what the client saw each feedback was asked.
    asked: Vec<(u32, usize)>,
}

fn playing(callbacks_first: bool, clock: Option<u32>) -> Playing {
    let (host, server) = nested(callbacks_first, clock);
    joined(host, server)
}

/// xic nested in a host with a display.
fn nested(callbacks_first: bool, clock: Option<u32>) -> (Host, EventLoop) {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((640, 480), options);
    host.display.refresh = Some(REFRESH);
    host.display.callbacks_first = callbacks_first;
    host.display.clock = clock;
    host.pump(&mut server);
    (host, server)
}

/// A new client of it with a window, grown in.
fn joined(host: Host, server: EventLoop) -> Playing {
    let mut playing = joined_moving(host, server);
    while playing.server.desktop().animating() {
        playing.refresh();
    }
    playing
}

/// The same while it is still growing in.
fn joined_moving(host: Host, mut server: EventLoop) -> Playing {
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.pump(&mut server);
    let shell: Shell = client.shell();
    client.pump(&mut server);
    let presentation = client.bound("wp_presentation");
    let window = client.open_window(&mut server, shell);
    let buffers = [client.buffer(shell.graphics), client.buffer(shell.graphics)];
    let (name, version) = client.global("wl_output").expect("a monitor");
    client.bind(name, "wl_output", version);
    let mut playing = Playing {
        host,
        server,
        client,
        window,
        buffers,
        presentation,
        asked: Vec::new(),
    };
    // The window's first pictures reach the screen.
    for _ in 0..4 {
        playing.refresh();
    }
    playing
}

impl Playing {
    fn settle(&mut self) {
        self.client.pump(&mut self.server);
        self.host.exchange(&mut self.server);
        self.client.pump(&mut self.server);
    }

    fn refresh(&mut self) {
        self.host.refresh(&mut self.server);
        self.settle();
    }

    /// Commits a new picture as a video player does, and returns its
    /// feedback.
    fn draw(&mut self, picture: usize) -> u32 {
        let surface = self.window.surface;
        self.client.attach(surface, Some(self.buffers[picture % 2]));
        self.client.frame(surface);
        let feedback = self.client.feedback(self.presentation, surface);
        // Ids come round again: only what is told from now on is about it.
        self.asked.push((feedback, self.client.seen.len()));
        self.client.commit(surface);
        self.settle();
        feedback
    }

    /// Sends a picture to wait its turn behind those before it.
    fn queue(&mut self, fifo: u32, picture: usize) -> u32 {
        let surface = self.window.surface;
        self.client.attach(surface, Some(self.buffers[picture % 2]));
        self.client.barrier(fifo, true);
        let feedback = self.client.feedback(self.presentation, surface);
        self.asked.push((feedback, self.client.seen.len()));
        self.client.commit(surface);
        feedback
    }

    fn presented(&self, feedback: u32) -> Vec<(Duration, u32)> {
        let since = self
            .asked
            .iter()
            .rfind(|a| a.0 == feedback)
            .expect("asked")
            .1;
        let of = |e: &Seen| match e {
            Seen::Presented(found, at, refresh) if *found == feedback => Some((*at, *refresh)),
            _ => None,
        };
        self.client.seen[since..].iter().filter_map(of).collect()
    }
}

/// Plays two seconds of video at `rate` frames a second, and checks that
/// each frame was shown once, at the refresh after it was due.
fn paced(rate: u32, callbacks_first: bool) {
    play(playing(callbacks_first, None), rate);
}

fn play(mut p: Playing, rate: u32) {
    let start = p.host.shown_at();
    let (mut frame, mut shown) = (0_u64, Vec::new());
    while p.host.shown_at() - start < Duration::from_secs(2) {
        let due = Duration::from_nanos(frame * 1_000_000_000 / u64::from(rate));
        let drawn = (p.host.shown_at() - start >= due).then(|| {
            frame += 1;
            (p.draw(frame as usize), p.host.shown_at())
        });
        p.refresh();
        if let Some((feedback, committed)) = drawn {
            let told = p.presented(feedback);
            let next = committed + Duration::from_nanos(REFRESH.into());
            assert_eq!(told, [(next, REFRESH)], "frame {frame} at {rate} fps");
            shown.push(next);
        }
    }
    // Two seconds' worth, but never more than the display can take.
    let most = 2 * u64::from(rate.min(165));
    assert!(frame >= most - 1, "only {frame} frames at {rate} fps");
    // And even: gaps differ by one refresh at most.
    let gaps: Vec<u128> = shown.windows(2).map(|w| (w[1] - w[0]).as_nanos()).collect();
    let (least, widest) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
    assert!(
        widest - least <= u128::from(REFRESH),
        "{least} to {widest} ns at {rate} fps"
    );
    assert!(
        !p.client
            .seen
            .iter()
            .any(|e| matches!(e, Seen::Discarded(_)))
    );
}

#[test]
fn video_at_24_and_30_fps_is_shown_evenly() {
    paced(24, false);
    paced(30, true);
}

#[test]
fn video_at_60_fps_is_shown_evenly_whichever_the_host_says_first() {
    paced(60, false);
    paced(60, true);
}

#[test]
fn a_client_as_fast_as_the_display_misses_no_refresh() {
    paced(165, false);
    paced(165, true);
}

#[test]
fn clients_are_told_the_hosts_refresh_rate() {
    let p = playing(false, None);
    let told = |e: &Seen| matches!(e, Seen::Mode { refresh, .. } if *refresh == MILLIHERTZ);
    assert!(p.client.seen.iter().any(told), "{:?}", p.client.seen);
}

#[test]
fn a_host_timing_on_another_clock_is_not_asked() {
    let mut p = playing(false, Some(4));
    let feedback = p.draw(1);
    p.refresh();
    assert_eq!(p.host.display.feedbacks, 0);
    // The picture still counts as shown, with the frame, at a rate nobody
    // knows.
    let told: Vec<u32> = p.presented(feedback).iter().map(|told| told.1).collect();
    assert_eq!(told, [0]);
}

#[test]
fn a_window_opened_after_another_left_is_paced_as_well() {
    let mut first = playing(false, None);
    for picture in 0..20 {
        first.draw(picture);
        first.refresh();
    }
    let Playing {
        mut host,
        mut server,
        client,
        ..
    } = first;
    drop(client);
    for _ in 0..4 {
        host.exchange(&mut server);
        host.refresh(&mut server);
    }
    play(joined(host, server), 60);
}

#[test]
fn an_answer_the_host_never_gives_costs_only_its_own_picture() {
    let mut p = playing(false, None);
    p.host.display.forget = true;
    let lost = p.draw(1);
    p.refresh();
    assert!(p.presented(lost).is_empty());
    let next = p.draw(2);
    let committed = p.host.shown_at();
    p.refresh();
    let wanted = committed + Duration::from_nanos(REFRESH.into());
    assert_eq!(p.presented(next), [(wanted, REFRESH)]);
    let of = |e: &Seen| matches!(e, Seen::Discarded(feedback) if *feedback == lost);
    assert!(p.client.seen.iter().any(of), "{:?}", p.client.seen);
}

/// A Vulkan client in FIFO mode: it queues pictures ahead, each setting a
/// barrier and waiting for the one before. Every one must be shown, one a
/// refresh, none dropped or shown twice.
#[test]
fn pictures_queued_with_fifo_are_shown_one_a_refresh() {
    for callbacks_first in [false, true] {
        let mut p = playing(callbacks_first, None);
        let manager = p.client.bound("wp_fifo_manager_v1");
        let fifo = p.client.fifo(manager, p.window.surface);
        let queued: Vec<u32> = (0..8).map(|n| p.queue(fifo, n)).collect();
        p.settle();
        let start = p.host.shown_at();
        for _ in 0..12 {
            p.refresh();
        }
        let at: Vec<Duration> = queued
            .iter()
            .map(|&feedback| match p.presented(feedback)[..] {
                [(at, REFRESH)] => at,
                ref told => panic!("{feedback}: {told:?}, {:?}", p.client.seen),
            })
            .collect();
        let step = Duration::from_nanos(REFRESH.into());
        let wanted: Vec<Duration> = (1..=8).map(|n| start + step * n).collect();
        assert_eq!(at, wanted, "callbacks first: {callbacks_first}");
    }
}

/// Commits that name a time are shown at the first refresh at or after it,
/// never before, whether or not the time falls on a refresh.
fn timed(late: u32) {
    let mut p = playing(false, None);
    p.host.display.late = late;
    let manager = p.client.bound("wp_commit_timing_manager_v1");
    let timer = p.client.timer(manager, p.window.surface);
    // Pictures shown tell xic where the refreshes fall, and how long after
    // being made one is shown: as many as it remembers.
    for n in 0..10 {
        p.draw(n);
        for _ in 0..=late {
            p.refresh();
        }
    }
    let start = p.host.shown_at();
    let step = Duration::from_nanos(REFRESH.into());
    // In refreshes after the start, as halves: between two, on one, and the
    // next possible one.
    let targets = [11_u32, 18, 25, 28];
    let queued: Vec<u32> = targets
        .iter()
        .enumerate()
        .map(|(n, &halves)| {
            p.client.timestamp(timer, start + step * halves / 2);
            let surface = p.window.surface;
            p.client.attach(surface, Some(p.buffers[n % 2]));
            let feedback = p.client.feedback(p.presentation, surface);
            p.asked.push((feedback, p.client.seen.len()));
            p.client.commit(surface);
            feedback
        })
        .collect();
    p.settle();
    for _ in 0..18 {
        p.refresh();
    }
    let at: Vec<Duration> = queued.iter().map(|&f| p.presented(f)[0].0).collect();
    let wanted: Vec<Duration> = targets
        .iter()
        .map(|&h| start + step * h.div_ceil(2))
        .collect();
    assert_eq!(at, wanted, "shown {late} refreshes late");
}

#[test]
fn a_timed_picture_is_shown_at_the_first_refresh_from_its_time() {
    timed(0);
}

/// A host that shows what it is given a refresh later than the next one, as
/// niri does a nested window's pictures, must not make timed pictures late.
#[test]
fn a_timed_picture_is_on_time_when_the_host_shows_a_refresh_late() {
    timed(1);
}

#[test]
fn video_is_shown_evenly_while_its_window_grows_in() {
    let (host, mut server) = nested(false, None);
    server.input(xic::event_loop::Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    let p = joined_moving(host, server);
    assert!(p.server.desktop().animating(), "still growing in");
    play(p, 60);
}
