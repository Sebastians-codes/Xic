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

/// A new client of it with a window.
fn joined(host: Host, mut server: EventLoop) -> Playing {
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
    // The picture still counts as shown, with the frame.
    assert_eq!(p.presented(feedback).len(), 1);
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
