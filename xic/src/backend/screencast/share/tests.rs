//! A share between xic itself, headless, and a stand-in for PipeWire.

use layout::Size;
use pipewire::parameter::Picture;

use super::*;
use crate::backend::Event;
use crate::backend::pipewire::tests::Server;
use crate::event_loop::{EventLoop, Input};
use crate::server::Settings;

const PICTURE: Picture = Picture {
    width: 64,
    height: 32,
    rate: 60,
};

struct Rig {
    xic: EventLoop,
    server: Server,
    share: Share,
    now: Duration,
}

/// A connection to xic that knows its monitor.
fn screen(xic: &mut EventLoop) -> Screen {
    let (ours, theirs) = UnixStream::pair().unwrap();
    xic.connect_trusted(theirs).unwrap();
    let mut screen = Screen::new(ours).unwrap();
    for _ in 0..8 {
        xic.turn(Some(Duration::ZERO)).unwrap();
        screen.read().unwrap();
    }
    assert_eq!(screen.hear(), Some(Heard::Monitors));
    screen
}

impl Rig {
    fn new() -> Self {
        let mut xic = EventLoop::headless(Settings::default());
        let size = Size { w: 64, h: 32 };
        xic.input(Input::Backend(Event::Resized(size)));
        let screen = screen(&mut xic);
        let monitor = screen.monitors()[0].clone();
        let (server, socket) = Server::alone(1);
        let share = Share::new(screen, monitor, false, socket).unwrap();
        let mut rig = Rig {
            xic,
            server,
            share,
            now: Duration::from_secs(1),
        };
        rig.go_on();
        rig
    }

    /// A viewer agrees on a picture and is given its buffers.
    fn linked(&mut self) {
        self.server.begin();
        self.server.agree(PICTURE);
        self.go_on();
        self.server.link();
        self.go_on();
    }

    fn go_on(&mut self) -> Vec<Said> {
        let mut said = Vec::new();
        for _ in 0..8 {
            self.now += Duration::from_millis(20);
            self.share.turn(self.now, &mut said).unwrap();
            self.xic.turn(Some(Duration::ZERO)).unwrap();
        }
        said
    }
}

#[test]
fn a_viewer_is_handed_the_monitor_s_picture() {
    let mut rig = Rig::new();
    assert!(!rig.share.wants());
    rig.linked();
    assert!(rig.server.view(false).is_some());
    // The next is asked for already, and waits for a change.
    rig.go_on();
    assert!(rig.share.screen.waiting());
}

#[test]
fn one_that_paused_gets_a_picture_at_once_though_nothing_changed() {
    let mut rig = Rig::new();
    rig.linked();
    rig.server.view(false);
    rig.go_on();
    rig.server.command(1);
    rig.go_on();
    assert!(rig.share.due(rig.now).is_none());
    rig.server.command(2);
    rig.go_on();
    assert!(rig.server.view(false).is_some());
}

#[test]
fn with_every_picture_held_none_is_drawn_and_it_looks_again_soon() {
    let mut rig = Rig::new();
    rig.linked();
    for _ in 0..4 {
        assert!(rig.server.view(true).is_some());
        // Something new to capture each time.
        rig.share.afresh().unwrap();
        rig.go_on();
    }
    assert!(!rig.share.screen.waiting());
    assert_eq!(rig.share.due(rig.now), Some(rig.now + AGAIN));
}

#[test]
fn a_viewer_s_rate_bounds_how_often_xic_is_asked() {
    let mut rig = Rig::new();
    rig.share.monitor.refresh = 165_000;
    rig.linked();
    let asked = rig.now + Duration::from_secs(1);
    rig.share.pace.asked(asked);
    let step = Duration::from_secs_f64(1.0 / 60.0);
    assert_eq!(rig.share.pace.due(), asked + step);
}
