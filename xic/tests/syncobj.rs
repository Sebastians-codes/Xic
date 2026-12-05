//! `wp_linux_drm_syncobj_v1` over the wire, with stand-in timelines: what a
//! commit waits for, when release points signal, and every refusal.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::time::Duration;

use client::{Seen, pool_file};
use sharing::{Sharing, sharing};
use wire::proto::wp_linux_drm_syncobj_manager_v1 as manager;
use wire::proto::wp_linux_drm_syncobj_surface_v1 as synced;
use wire::proto::{Iface, wl_surface, wp_linux_drm_syncobj_timeline_v1};
use xic::backend::Event;
use xic::backend::fence::Fake;
use xic::event_loop::Input;
use xic::surface::dmabuf::XRGB;

struct Explicit {
    s: Sharing,
    fake: Fake,
    manager: u32,
    surface: u32,
    synced: u32,
}

fn explicit() -> Explicit {
    let (mut s, fake) = (sharing(4), Fake::default());
    s.server.use_fences(fake.clone());
    // A registry of its own, asked now that timelines are offered.
    s.client.get_registry();
    s.roundtrip();
    let (name, _) = s.client.global("wp_linux_drm_syncobj_manager_v1").unwrap();
    let manager = s.client.bind(name, "wp_linux_drm_syncobj_manager_v1", 1);
    let surface = s.client.surface(s.graphics);
    let mut e = Explicit {
        s,
        fake,
        manager,
        surface,
        synced: 0,
    };
    e.synced = e.synchronize(surface);
    e
}

impl Explicit {
    fn synchronize(&mut self, surface: u32) -> u32 {
        let id = self.s.client.new_object(Iface::WpLinuxDrmSyncobjSurfaceV1);
        let from = self.manager;
        self.s
            .client
            .send(|out| manager::req::get_surface(out, from, id, surface));
        id
    }

    fn import(&mut self, fd: OwnedFd) -> u32 {
        let id = self.s.client.new_object(Iface::WpLinuxDrmSyncobjTimelineV1);
        let from = self.manager;
        self.s
            .client
            .send(|out| manager::req::import_timeline(out, from, id, fd));
        id
    }

    /// A timeline and the file standing for it.
    fn timeline(&mut self) -> (u32, OwnedFd) {
        let file = pool_file(8);
        let id = self.import(file.try_clone().unwrap());
        (id, file)
    }

    fn acquire(&mut self, timeline: u32, point: u32) {
        let on = self.synced;
        self.s
            .client
            .send(|out| synced::req::set_acquire_point(out, on, timeline, 0, point));
    }

    fn release(&mut self, timeline: u32, point: u32) {
        let on = self.synced;
        self.s
            .client
            .send(|out| synced::req::set_release_point(out, on, timeline, 0, point));
    }

    fn dmabuf(&mut self) -> u32 {
        let params = self.s.params();
        self.s.add(params, 0, 64, 0);
        self.s.immediately(params, (16, 16), XRGB, 0)
    }

    fn show(&mut self, buffer: Option<u32>) {
        self.s.client.attach(self.surface, buffer);
        self.s.client.commit(self.surface);
    }

    fn refused_with(self, code: u32) {
        self.s.refused_with(code);
    }
}

#[test]
fn it_is_offered_only_with_timelines() {
    let s = sharing(4);
    assert!(s.client.global("wp_linux_drm_syncobj_manager_v1").is_none());
}

#[test]
fn a_commit_waits_for_its_acquire_point_and_the_release_point_for_the_next_buffer() {
    let mut e = explicit();
    let ((acquire, acquired), (release, released)) = (e.timeline(), e.timeline());
    let first = e.dmabuf();
    e.acquire(acquire, 3);
    e.release(release, 1);
    e.show(Some(first));
    // The timeline objects may go; the points stay.
    for timeline in [acquire, release] {
        e.s.client
            .send(|out| wp_linux_drm_syncobj_timeline_v1::req::destroy(out, timeline));
    }
    let after = e.s.client.sync();
    e.s.client.pump(&mut e.s.server);
    assert!(!e.s.client.seen.contains(&Seen::Done(after)));
    e.fake.signal(&acquired, 2).unwrap();
    e.s.client.pump(&mut e.s.server);
    assert!(
        !e.s.client.seen.contains(&Seen::Done(after)),
        "not that point yet"
    );
    assert_eq!(
        e.s.server.turn(Some(Duration::ZERO)).unwrap(),
        0,
        "no spinning"
    );
    e.fake.signal(&acquired, 3).unwrap();
    e.s.client.pump(&mut e.s.server);
    assert!(e.s.client.seen.contains(&Seen::Done(after)));
    assert_eq!(e.fake.reached(&released).unwrap(), 0, "still shown");

    let ((acquire, acquired), (release, _)) = (e.timeline(), e.timeline());
    e.fake.signal(&acquired, 1).unwrap();
    let second = e.dmabuf();
    e.acquire(acquire, 1);
    e.release(release, 1);
    e.show(Some(second));
    e.s.roundtrip();
    assert_eq!(e.fake.reached(&released).unwrap(), 1, "replaced");
}

#[test]
fn a_surface_that_goes_signals_the_release_point_of_what_it_showed() {
    let mut e = explicit();
    let (timeline, file) = e.timeline();
    e.fake.signal(&file, 1).unwrap();
    let buffer = e.dmabuf();
    e.acquire(timeline, 1);
    e.release(timeline, 2);
    e.show(Some(buffer));
    let surface = e.surface;
    e.s.client
        .send(|out| wl_surface::req::destroy(out, surface));
    e.s.roundtrip();
    assert_eq!(e.fake.reached(&file).unwrap(), 2);
}

#[test]
fn a_commit_without_a_buffer_needs_no_points() {
    let mut e = explicit();
    e.show(None);
    e.s.client.commit(e.surface);
    e.s.roundtrip();
}

#[test]
fn each_wrong_commit_is_its_protocol_error() {
    let case = |setup: fn(&mut Explicit, u32, u32), code| {
        let mut e = explicit();
        let (timeline, _) = e.timeline();
        let buffer = e.dmabuf();
        setup(&mut e, timeline, buffer);
        e.refused_with(code);
    };
    case(
        |e, t, _| {
            e.acquire(t, 1);
            e.show(None);
        },
        synced::error::NO_BUFFER,
    );
    case(
        |e, t, b| {
            e.release(t, 1);
            e.show(Some(b));
        },
        synced::error::NO_ACQUIRE_POINT,
    );
    case(
        |e, t, b| {
            e.acquire(t, 1);
            e.show(Some(b));
        },
        synced::error::NO_RELEASE_POINT,
    );
    case(
        |e, t, b| {
            e.acquire(t, 2);
            e.release(t, 2);
            e.show(Some(b));
        },
        synced::error::CONFLICTING_POINTS,
    );
    case(
        |e, t, _| {
            let shm = e.s.client.buffer(e.s.graphics);
            e.acquire(t, 1);
            e.release(t, 2);
            e.show(Some(shm));
        },
        synced::error::UNSUPPORTED_BUFFER,
    );
    case(
        |e, t, _| {
            let surface = e.surface;
            e.s.client
                .send(|out| wl_surface::req::destroy(out, surface));
            e.acquire(t, 1);
        },
        synced::error::NO_SURFACE,
    );
}

#[test]
fn a_surface_synchronizes_once_at_a_time() {
    let mut e = explicit();
    let (on, surface) = (e.synced, e.surface);
    e.s.client.send(|out| synced::req::destroy(out, on));
    e.synchronize(surface);
    e.s.roundtrip();
    e.synchronize(surface);
    e.refused_with(manager::error::SURFACE_EXISTS);
}

#[test]
fn what_is_no_timeline_is_refused() {
    let mut e = explicit();
    let (reading, _writing) = std::io::pipe().unwrap();
    e.import(reading.into());
    e.refused_with(manager::error::INVALID_TIMELINE);
}

#[test]
fn a_client_keeps_only_so_many_timelines() {
    let mut e = explicit();
    let file = pool_file(8);
    for _ in 0..xic::server::MOST_TIMELINES {
        e.import(file.try_clone().unwrap());
        e.s.roundtrip();
    }
    e.import(file.try_clone().unwrap());
    e.refused_with(manager::error::INVALID_TIMELINE);
}

/// While a frame reads clients' dmabufs and nothing tells them when it is
/// done, what is let go is given back only once it is drawn.
#[test]
fn a_buffer_let_go_while_a_frame_reads_it_is_given_back_after() {
    let mut e = explicit();
    let ((acquire, acquired), (release, released)) = (e.timeline(), e.timeline());
    e.fake.signal(&acquired, 9).unwrap();
    let first = e.dmabuf();
    e.acquire(acquire, 1);
    e.release(release, 1);
    e.show(Some(first));
    e.s.roundtrip();
    e.s.server.input(Input::Backend(Event::Reading));
    let second = e.dmabuf();
    e.acquire(acquire, 2);
    e.release(release, 2);
    e.show(Some(second));
    e.s.roundtrip();
    assert_eq!(e.fake.reached(&released).unwrap(), 0, "still being read");
    assert!(!e.s.client.seen.contains(&Seen::Released(first)));
    e.s.server.input(Input::Backend(Event::Drawn));
    e.s.roundtrip();
    assert_eq!(e.fake.reached(&released).unwrap(), 1);
    assert!(e.s.client.seen.contains(&Seen::Released(first)));
}

#[test]
fn shared_memory_is_given_back_at_once_even_while_a_frame_reads() {
    let mut s = sharing(4);
    s.server.input(Input::Backend(Event::Reading));
    let surface = s.client.surface(s.graphics);
    let (first, second) = (s.client.buffer(s.graphics), s.client.buffer(s.graphics));
    for buffer in [first, second] {
        s.client.attach(surface, Some(buffer));
        s.client.commit(surface);
    }
    s.roundtrip();
    assert!(s.client.seen.contains(&Seen::Released(first)));
}
