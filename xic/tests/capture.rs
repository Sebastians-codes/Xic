//! Screen capture over the wire, headless: the CPU draws what a monitor shows
//! into the capturing program's shared memory.

mod client;

use std::os::unix::fs::FileExt;
use std::time::Duration;

use client::{Capture, Graphics, Heard, Seen, TestClient, scratch};
use layout::{Point, Size};
use wire::proto::ext_image_copy_capture_cursor_session_v1::req as cursor;
use wire::proto::ext_image_copy_capture_frame_v1::{error as frame_error, failure_reason};
use wire::proto::ext_image_copy_capture_manager_v1::{self as manager, options};
use wire::proto::ext_image_copy_capture_session_v1::req as sessions;
use wire::proto::{Iface, wl_pointer, wl_seat, wl_shm::format};
use xic::backend::Event;
use xic::backend::drm_node::DrmNode;
use xic::backend::xcursor::Themes;
use xic::config;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;
use xic::surface::dmabuf::{ARGB, Offered, XRGB};

const SIZE: (i32, i32) = (64, 48);
const JUNK: u32 = 0x00ab_cdef;

struct Setup {
    server: EventLoop,
    c: TestClient,
    graphics: Graphics,
    capture: Capture,
}

fn screen() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let (w, h) = SIZE;
    server.input(Input::Backend(Event::Resized(Size { w, h })));
    server
}

fn tool(mut server: EventLoop) -> Setup {
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let graphics = c.graphics();
    let capture = c.capture_globals();
    c.roundtrip(&mut server);
    Setup {
        server,
        c,
        graphics,
        capture,
    }
}

fn setup() -> Setup {
    tool(screen())
}

impl Setup {
    fn session(&mut self, options: u32) -> u32 {
        let session = self.c.capture_session(self.capture, options);
        self.c.heard(&mut self.server, session);
        session
    }

    /// A capture of `session` into a new buffer of junk, `stale` of it said
    /// to be so.
    fn take(&mut self, session: u32, stale: &[[i32; 4]]) -> (u32, std::fs::File) {
        let (buffer, file) = self.c.picture(self.graphics, SIZE, JUNK);
        let frame = self.c.capture_frame(session);
        self.c.attach_capture(frame, buffer);
        for &rect in stale {
            self.c.stale(frame, rect);
        }
        self.c.take(frame);
        (frame, file)
    }

    fn heard(&mut self, object: u32) -> Vec<Heard> {
        self.c.heard(&mut self.server, object)
    }

    fn refused(&mut self, object: u32, code: u32) {
        self.c.pump(&mut self.server);
        assert_eq!(self.c.error(), Some((object, code)), "{:?}", self.c.seen);
    }
}

fn pixels(file: &std::fs::File) -> Vec<u32> {
    let mut bytes = vec![0; (SIZE.0 * SIZE.1 * 4) as usize];
    file.read_exact_at(&mut bytes, 0).unwrap();
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&w| u32::from_ne_bytes(w)).collect()
}

fn at(file: &std::fs::File, x: i32, y: i32) -> u32 {
    pixels(file)[(y * SIZE.0 + x) as usize]
}

#[test]
fn a_program_nobody_trusts_is_offered_no_capture() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    assert!(c.global("ext_image_copy_capture_manager_v1").is_none());
    assert!(
        c.global("ext_output_image_capture_source_manager_v1")
            .is_none()
    );
}

#[test]
fn a_session_is_told_the_monitors_size_and_what_buffers_to_bring() {
    let mut s = setup();
    let session = s.c.capture_session(s.capture, 0);
    assert_eq!(
        s.heard(session),
        [
            Heard::Size(64, 48),
            Heard::Format(format::XRGB8888),
            Heard::Done
        ]
    );
}

#[test]
fn where_dmabufs_are_offered_a_session_names_the_device_and_modifiers() {
    let mut server = screen();
    let node = DrmNode {
        major: 226,
        minor: 129,
    };
    let offered = |fourcc, modifier, drawable| Offered {
        fourcc,
        modifier,
        planes: 1,
        drawable,
    };
    server.offer_dmabuf(
        node,
        vec![
            offered(XRGB, 7, true),
            offered(ARGB, 8, true),
            offered(XRGB, 9, true),
            // Sampled only.
            offered(XRGB, 0, false),
        ],
    );
    let mut s = tool(server);
    let session = s.c.capture_session(s.capture, 0);
    let heard = s.heard(session);
    let device = Heard::Device(node.device().to_ne_bytes().to_vec());
    assert!(heard.contains(&device), "{heard:?}");
    let modifiers = [7_u64.to_ne_bytes(), 9_u64.to_ne_bytes()].concat();
    assert!(heard.contains(&Heard::Dmabuf(XRGB, modifiers)), "{heard:?}");
}

#[test]
fn the_first_capture_is_made_at_once_and_holds_the_whole_screen() {
    let mut s = setup();
    s.server.advance(Duration::from_millis(1500));
    let session = s.session(0);
    let (frame, file) = s.take(session, &[]);
    assert_eq!(
        s.heard(frame),
        [
            Heard::Transform(0),
            Heard::Damage([0, 0, 64, 48]),
            Heard::Time(1, 500_000_000),
            Heard::Ready,
        ]
    );
    assert_eq!(pixels(&file), s.server.picture().1);
}

#[test]
fn a_later_capture_waits_until_the_screen_shows_something_else() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (second, file) = s.take(session, &[[0, 0, 2, 2]]);
    assert_eq!(s.heard(second), [], "nothing changed");
    assert!(pixels(&file).iter().all(|&p| p == JUNK));
    s.server.cover();
    let heard = s.heard(second);
    assert_eq!(heard.last(), Some(&Heard::Ready), "{heard:?}");
    assert!(heard.contains(&Heard::Damage([0, 0, 64, 48])), "{heard:?}");
    assert!(pixels(&file).iter().all(|&p| p == config::LOCK_BLANK));
}

#[test]
fn only_what_changed_or_is_stale_in_the_buffer_is_written() {
    let mut s = setup();
    let session = s.session(options::PAINT_CURSORS);
    let empty = scratch("capture-pointer");
    s.server
        .capture_pointer(Themes::new(None, empty.to_str(), None), 8);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (second, file) = s.take(session, &[[60, 44, 2, 2]]);
    s.server
        .input(Input::Backend(Event::Pointer { x: 10, y: 10 }));
    let heard = s.heard(second);
    assert_eq!(heard.last(), Some(&Heard::Ready), "{heard:?}");
    let shown = s.server.picture().1;
    let place = |x: i32, y: i32| (y * SIZE.0 + x) as usize;
    assert_eq!(at(&file, 61, 45), shown[place(61, 45)], "stale");
    assert_eq!(at(&file, 40, 40), JUNK, "neither changed nor stale");
    assert_ne!(at(&file, 10, 10), JUNK, "the pointer's tip");
    assert_ne!(at(&file, 10, 10), shown[place(10, 10)]);
}

#[test]
fn the_pointer_is_left_out_of_a_capture_that_does_not_ask_for_it() {
    let mut s = setup();
    let empty = scratch("capture-no-pointer");
    s.server
        .capture_pointer(Themes::new(None, empty.to_str(), None), 8);
    s.server
        .input(Input::Backend(Event::Pointer { x: 10, y: 10 }));
    let session = s.session(0);
    let (frame, file) = s.take(session, &[]);
    s.heard(frame);
    assert_eq!(pixels(&file), s.server.picture().1);
}

#[test]
fn a_buffer_of_another_size_fails_the_capture() {
    let mut s = setup();
    let session = s.session(0);
    let (buffer, _) = s.c.picture(s.graphics, (64, 47), 0);
    let frame = s.c.capture_frame(session);
    s.c.attach_capture(frame, buffer);
    s.c.take(frame);
    assert_eq!(
        s.heard(frame),
        [Heard::Failed(failure_reason::BUFFER_CONSTRAINTS)]
    );
}

#[test]
fn a_buffer_destroyed_while_its_capture_waits_fails_it_and_is_not_written() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (buffer, file) = s.c.picture(s.graphics, SIZE, JUNK);
    let frame = s.c.capture_frame(session);
    s.c.attach_capture(frame, buffer);
    s.c.take(frame);
    s.c.destroy_buffer(buffer);
    s.server.cover();
    assert_eq!(s.heard(frame), [Heard::Failed(failure_reason::UNKNOWN)]);
    assert!(pixels(&file).iter().all(|&p| p == JUNK));
}

#[test]
fn a_new_size_is_told_and_fails_the_capture_that_waits() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (second, _) = s.take(session, &[]);
    s.heard(second);
    let smaller = Size { w: 32, h: 24 };
    s.server.input(Input::Backend(Event::Resized(smaller)));
    s.c.roundtrip(&mut s.server);
    assert_eq!(
        s.heard(second),
        [Heard::Failed(failure_reason::BUFFER_CONSTRAINTS)]
    );
    let told = s.heard(session);
    assert_eq!(told.first(), Some(&Heard::Size(32, 24)), "{told:?}");
}

#[test]
fn a_monitor_that_goes_stops_its_sessions() {
    let mut server = screen();
    let (make, model, serial) = config::ASUS;
    server.plug_monitor(xic::desktop::Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: layout::MonitorId::new(make, model, serial),
        window: Size { w: 64, h: 48 },
        origin: Point { x: 64, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let sources = c.bound("ext_output_image_capture_source_manager_v1");
    let manager = c.bound("ext_image_copy_capture_manager_v1");
    let outputs: Vec<_> = c
        .seen
        .iter()
        .filter_map(|s| match s {
            Seen::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => Some((*name, *version)),
            _ => None,
        })
        .collect();
    let output = c.bind(outputs[1].0, "wl_output", outputs[1].1);
    let graphics = c.graphics();
    let capture = Capture {
        sources,
        manager,
        output,
    };
    let session = c.capture_session(capture, 0);
    c.heard(&mut server, session);
    server.input(Input::Unplug(1));
    assert_eq!(c.heard(&mut server, session), [Heard::Stopped]);
    let frame = c.capture_frame(session);
    let (buffer, _) = c.picture(graphics, SIZE, 0);
    c.attach_capture(frame, buffer);
    c.take(frame);
    assert_eq!(
        c.heard(&mut server, frame),
        [Heard::Failed(failure_reason::STOPPED)]
    );
}

#[test]
fn ending_a_session_fails_the_capture_that_waits() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (second, _) = s.take(session, &[]);
    s.c.send(|out| sessions::destroy(out, session));
    assert_eq!(s.heard(second), [Heard::Failed(failure_reason::STOPPED)]);
}

/// xdg-desktop-portal-wlr asks for a frame while one waits, when its stream
/// pauses and resumes, and listens to the new one only.
#[test]
fn a_frame_made_over_a_waiting_one_takes_its_place() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (forgotten, kept) = s.take(session, &[]);
    s.heard(forgotten);
    let (frame, file) = s.take(session, &[]);
    assert_eq!(s.heard(frame), [], "nothing changed");
    s.server.cover();
    let heard = s.heard(frame);
    assert_eq!(heard.last(), Some(&Heard::Ready), "{heard:?}");
    assert!(pixels(&file).iter().all(|&p| p == config::LOCK_BLANK));
    assert_eq!(s.heard(forgotten), []);
    assert!(pixels(&kept).iter().all(|&p| p == JUNK), "written");
    assert_eq!(s.c.error(), None);
}

#[test]
fn a_frame_another_took_the_place_of_captures_nothing() {
    let mut s = setup();
    let session = s.session(0);
    let (buffer, file) = s.c.picture(s.graphics, SIZE, JUNK);
    let forgotten = s.c.capture_frame(session);
    s.c.attach_capture(forgotten, buffer);
    let (frame, _) = s.take(session, &[]);
    s.c.take(forgotten);
    let heard = s.heard(frame);
    assert_eq!(heard.last(), Some(&Heard::Ready), "{heard:?}");
    assert_eq!(s.heard(forgotten), []);
    assert!(pixels(&file).iter().all(|&p| p == JUNK), "written");
    // And its end leaves the new one the session's.
    s.c.end_frame(forgotten);
    s.c.end_frame(frame);
    let (next, _) = s.take(session, &[]);
    s.c.end_frame(next);
    s.c.roundtrip(&mut s.server);
    assert_eq!(s.c.error(), None);
}

#[test]
fn a_capture_without_a_buffer_is_refused() {
    let mut s = setup();
    let session = s.session(0);
    let frame = s.c.capture_frame(session);
    s.c.take(frame);
    s.refused(frame, frame_error::NO_BUFFER);
}

#[test]
fn a_frame_takes_nothing_once_captured() {
    let mut s = setup();
    let session = s.session(0);
    let (frame, _) = s.take(session, &[]);
    s.c.stale(frame, [0, 0, 1, 1]);
    s.refused(frame, frame_error::ALREADY_CAPTURED);
}

#[test]
fn damage_before_the_buffers_corner_is_refused() {
    let mut s = setup();
    let session = s.session(0);
    let frame = s.c.capture_frame(session);
    s.c.stale(frame, [-1, 0, 1, 1]);
    s.refused(frame, frame_error::INVALID_BUFFER_DAMAGE);
}

#[test]
fn an_unknown_option_is_refused() {
    let mut s = setup();
    s.c.capture_session(s.capture, 2);
    s.refused(s.capture.manager, manager::error::INVALID_OPTION);
}

#[test]
fn the_pointer_alone_is_not_captured_its_session_is_stopped_at_once() {
    let mut s = setup();
    let seat = s.c.bound("wl_seat");
    let pointer = s.c.new_object(Iface::WlPointer);
    s.c.send(|out| wl_seat::req::get_pointer(out, seat, pointer));
    let source = s.c.capture_source(s.capture);
    let alone = s.c.new_object(Iface::ExtImageCopyCaptureCursorSessionV1);
    let manager = s.capture.manager;
    s.c.send(|out| {
        manager::req::create_pointer_cursor_session(out, manager, alone, source, pointer)
    });
    let session = s.c.new_object(Iface::ExtImageCopyCaptureSessionV1);
    s.c.send(|out| cursor::get_capture_session(out, alone, session));
    assert_eq!(s.heard(session), [Heard::Stopped]);
    let _ = wl_pointer::req::release;
    let again = s.c.new_object(Iface::ExtImageCopyCaptureSessionV1);
    s.c.send(|out| cursor::get_capture_session(out, alone, again));
    s.refused(alone, 1);
}

#[test]
fn a_waiting_capture_leaves_xic_idle() {
    let mut s = setup();
    let session = s.session(0);
    let (first, _) = s.take(session, &[]);
    s.heard(first);
    s.c.end_frame(first);
    let (second, _) = s.take(session, &[]);
    s.heard(second);
    client::settle(&mut s.server);
    let before = s.server.wakeups().total();
    assert_eq!(s.server.turn(Some(Duration::ZERO)).unwrap(), 0);
    assert_eq!(s.server.wakeups().total(), before, "something is due");
    assert!(!s.c.seen.contains(&Seen::Capture(second, Heard::Ready)));
}

#[test]
fn a_capture_made_while_the_loop_shows_reaches_the_program_before_it_sleeps() {
    let mut s = setup();
    let session = s.session(0);
    let (frame, _file) = s.take(session, &[]);
    s.c.conn.flush().unwrap();
    // One turn: it reads the request and draws the capture as it shows.
    s.server.turn(Some(Duration::ZERO)).unwrap();
    // Asleep now, it must have written what that turn made.
    s.c.read_written();
    let ready = Seen::Capture(frame, Heard::Ready);
    assert!(s.c.seen.contains(&ready), "{:?}", s.c.seen);
}
