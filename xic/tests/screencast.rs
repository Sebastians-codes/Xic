//! The screen-share portal's capture client against xic itself.

mod client;

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use client::settle;
use layout::Size;
use xic::backend::Event;
use xic::backend::drm_node::DrmNode;
use xic::backend::pipewire::Plane;
use xic::backend::screencast::screen::{Heard, Screen, Shape};
use xic::backend::shm;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;
use xic::surface::dmabuf::{Offered, XRGB};

const SIZE: Size = Size { w: 64, h: 48 };
const NODE: DrmNode = DrmNode {
    major: 226,
    minor: 129,
};

fn server() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(SIZE)));
    server
}

fn offer(server: &mut EventLoop) {
    let offered = Offered {
        fourcc: XRGB,
        modifier: 7,
        planes: 1,
        drawable: true,
    };
    server.offer_dmabuf(NODE, vec![offered]);
}

fn exchange(server: &mut EventLoop, screen: &mut Screen) -> Vec<Heard> {
    let mut all = Vec::new();
    // Each answer may bring a question.
    for _ in 0..8 {
        settle(server);
        screen.read().unwrap();
        all.extend(std::iter::from_fn(|| screen.hear()));
    }
    all
}

/// A client that knows the monitors.
fn connected(server: &mut EventLoop) -> Screen {
    let (ours, theirs) = UnixStream::pair().unwrap();
    server.connect_trusted(theirs).unwrap();
    let mut screen = Screen::new(ours).unwrap();
    assert_eq!(exchange(server, &mut screen), [Heard::Monitors]);
    screen
}

fn chosen(server: &mut EventLoop) -> Screen {
    let mut screen = connected(server);
    let monitor = screen.monitors()[0].clone();
    screen.choose(&monitor, false).unwrap();
    screen
}

fn plane(size: Size, dmabuf: bool) -> (Plane, File) {
    let bytes = (size.w * size.h * 4) as u32;
    let descriptor: OwnedFd = shm::anonymous(bytes.into()).unwrap();
    let file = File::from(descriptor.try_clone().unwrap());
    let plane = Plane {
        dmabuf,
        descriptor,
        offset: 0,
        stride: size.w as u32 * 4,
        size: bytes,
    };
    (plane, file)
}

fn pixels(file: &File) -> Vec<u32> {
    let mut bytes = vec![0; (SIZE.w * SIZE.h * 4) as usize];
    file.read_exact_at(&mut bytes, 0).unwrap();
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&w| u32::from_ne_bytes(w)).collect()
}

#[test]
fn a_monitor_is_known_by_name_place_and_size() {
    let mut server = server();
    let screen = connected(&mut server);
    let [monitor] = screen.monitors() else {
        panic!("{:?}", screen.monitors());
    };
    assert!(!monitor.name.is_empty());
    assert_eq!((monitor.position, monitor.size), ((0, 0), (64, 48)));
    assert!(monitor.refresh > 0);
}

#[test]
fn a_capture_holds_what_the_monitor_shows_and_when() {
    let mut server = server();
    server.advance(Duration::from_millis(1500));
    let mut screen = chosen(&mut server);
    let shape = Shape {
        size: (64, 48),
        ..Shape::default()
    };
    assert_eq!(exchange(&mut server, &mut screen), [Heard::Shape(shape)]);
    let (plane, file) = plane(SIZE, false);
    let buffer = screen.buffer(&[plane], (64, 48), 0).unwrap();
    screen.ask(buffer).unwrap();
    assert!(screen.waiting() && screen.ask(buffer).is_err());
    let ready = Heard::Ready(Duration::from_millis(1500));
    assert_eq!(exchange(&mut server, &mut screen), [ready]);
    assert!(!screen.waiting());
    assert_eq!(pixels(&file), server.picture().1);
}

/// The id of the sync that ended the connecting is given out again.
#[test]
fn a_capture_may_have_the_number_a_finished_sync_had() {
    let mut server = server();
    let mut screen = chosen(&mut server);
    exchange(&mut server, &mut screen);
    let buffer = screen.buffer(&[plane(SIZE, false).0], (64, 48), 0).unwrap();
    for _ in 0..8 {
        screen.ask(buffer).unwrap();
        let heard = exchange(&mut server, &mut screen);
        assert!(matches!(heard[..], [Heard::Ready(_)]), "{heard:?}");
        // For another picture at once, with nothing new on the monitor.
        let monitor = screen.monitors()[0].clone();
        screen.choose(&monitor, false).unwrap();
        exchange(&mut server, &mut screen);
    }
}

#[test]
fn nothing_new_on_the_monitor_makes_no_capture() {
    let mut server = server();
    let mut screen = chosen(&mut server);
    exchange(&mut server, &mut screen);
    let buffer = screen.buffer(&[plane(SIZE, false).0], (64, 48), 0).unwrap();
    screen.ask(buffer).unwrap();
    assert_eq!(exchange(&mut server, &mut screen).len(), 1);
    screen.ask(buffer).unwrap();
    assert_eq!(exchange(&mut server, &mut screen), []);
    // Given up, and asked anew: no error, and still nothing.
    screen.cancel().unwrap();
    screen.ask(buffer).unwrap();
    assert_eq!(exchange(&mut server, &mut screen), []);
    // Chosen anew, for viewers that have nothing yet: one is made at once.
    screen.cancel().unwrap();
    let monitor = screen.monitors()[0].clone();
    screen.choose(&monitor, false).unwrap();
    screen.ask(buffer).unwrap();
    let heard = exchange(&mut server, &mut screen);
    assert!(
        matches!(heard[..], [Heard::Shape(_), Heard::Ready(_)]),
        "{heard:?}"
    );
}

#[test]
fn the_gpu_s_layouts_are_told_and_a_dmabuf_of_one_is_taken() {
    let mut server = server();
    offer(&mut server);
    let mut screen = chosen(&mut server);
    let heard = exchange(&mut server, &mut screen);
    let shape = Shape {
        size: (64, 48),
        device: Some(NODE.device()),
        modifiers: vec![7],
    };
    assert_eq!(heard, [Heard::Shape(shape)]);
    screen.buffer(&[plane(SIZE, true).0], (64, 48), 7).unwrap();
    // A refused buffer would be an error, which reading reports.
    assert_eq!(exchange(&mut server, &mut screen), []);
}

#[test]
fn a_monitor_that_changes_size_is_told_of_and_the_old_buffer_refused() {
    let mut server = server();
    let mut screen = chosen(&mut server);
    exchange(&mut server, &mut screen);
    let old = screen.buffer(&[plane(SIZE, false).0], (64, 48), 0).unwrap();
    screen.ask(old).unwrap();
    exchange(&mut server, &mut screen);
    screen.ask(old).unwrap();
    exchange(&mut server, &mut screen);
    let larger = Size { w: 80, h: 60 };
    server.input(Input::Backend(Event::Resized(larger)));
    let heard = exchange(&mut server, &mut screen);
    let shape = Shape {
        size: (80, 60),
        ..Shape::default()
    };
    assert_eq!(heard, [Heard::Shape(shape), Heard::Failed]);
    screen.forget(old).unwrap();
    let new = screen
        .buffer(&[plane(larger, false).0], (80, 60), 0)
        .unwrap();
    screen.ask(new).unwrap();
    let heard = exchange(&mut server, &mut screen);
    assert!(matches!(heard[..], [Heard::Ready(_)]), "{heard:?}");
}

#[test]
fn rejects_a_compositor_that_lets_it_capture_nothing() {
    let mut server = server();
    let (ours, theirs) = UnixStream::pair().unwrap();
    server.connect(theirs).unwrap();
    let mut screen = Screen::new(ours).unwrap();
    settle(&mut server);
    let error = screen.read().unwrap_err().to_string();
    assert!(error.contains("offers no"), "{error}");
}
