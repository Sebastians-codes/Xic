//! A client that asks for too much ends at most itself: not the others, and
//! not by using up what the server has for all of them.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::sync::mpsc::{Receiver, Sender, channel};

use client::{Heard, Seen, Shell, TestClient, pool_file, screen};
use sharing::{Sharing, TILED, sharing};
use wire::proto::wl_shm::format;
use wire::proto::{wl_buffer, wl_data_device, wl_data_offer};
use xic::event_loop::EventLoop;
use xic::render::cpu::Pixels;
use xic::render::vulkan::ahead::{Ahead, Driver, Handles, MOST_AHEAD, Order};
use xic::render::vulkan::cache::Cache;
use xic::surface::dmabuf::{ARGB, MAX_PLANES_HELD};

fn connect(server: &mut EventLoop) -> (TestClient, Shell, [u32; 2]) {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let clipboard = c.clipboard(s);
    c.keyboard(s);
    c.roundtrip(server);
    (c, s, clipboard)
}

#[test]
fn a_flood_of_pastes_does_not_end_whoever_copied() {
    let mut server = screen();
    let (mut a, shell, [manager, device]) = connect(&mut server);
    a.open_window(&mut server, shell);
    let source = a.source(manager, &["text/plain"]);
    let serial = a.serial;
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    a.roundtrip(&mut server);
    let (mut b, shell, _) = connect(&mut server);
    b.open_window(&mut server, shell);
    b.roundtrip(&mut server);
    let offer = b.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => *offer,
        _ => None,
    });
    let offer = offer.expect("a selection");
    // The one that copied is busy and reads nothing meanwhile.
    for _ in 0..400 {
        for _ in 0..20 {
            let into: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
            b.send(|out| wl_data_offer::req::receive(out, offer, "text/plain", into));
        }
        b.roundtrip(&mut server);
    }
    a.roundtrip(&mut server);
    assert_eq!(server.server().clients().count(), 2);
}

/// Dmabufs of one plane each, until `count` are made; the clients left and
/// the error told.
fn dmabufs(count: usize) -> (usize, Option<(u32, u32)>) {
    let mut s = sharing(4);
    for _ in 0..count {
        let params = s.params();
        s.plane(params, 0, pool_file(16_384), 256, TILED);
        s.immediately(params, (64, 64), ARGB, 0);
        s.client.pump(&mut s.server);
        if s.client.closed {
            break;
        }
    }
    (s.server.server().clients().count(), s.client.error())
}

#[test]
fn accepts_dmabufs_up_to_the_most_planes_a_client_may_hold_and_rejects_one_more() {
    assert_eq!(dmabufs(MAX_PLANES_HELD), (1, None));
    let (left, error) = dmabufs(MAX_PLANES_HELD + 1);
    assert_eq!(left, 0);
    let code = wire::proto::wl_display::error::NO_MEMORY;
    assert_eq!(error.map(|e| e.1), Some(code));
}

/// Counts what it makes.
struct Counting(Sender<()>);

impl Driver for Counting {
    fn make(&self, _: &Order) -> Option<Handles> {
        let _ = self.0.send(());
        None
    }

    fn free(&self, _: Handles) {}
}

/// How many of `count` buffers a client keeps are imported ahead.
fn ahead_of(count: usize) -> usize {
    let mut s = sharing(4);
    let (made, makes) = channel();
    let ahead = Ahead::start(Counting(made), Default::default());
    s.server.use_importer(ahead.importer().clone());
    for _ in 0..count {
        let params = s.params();
        s.plane(params, 0, pool_file(16_384), 256, TILED);
        s.immediately(params, (64, 64), ARGB, 0);
        s.client.pump(&mut s.server);
    }
    // The thread has done all it was given once it is gone.
    drop(ahead);
    makes.try_iter().count()
}

#[test]
fn accepts_imports_ahead_up_to_the_most_a_client_may_have_and_rejects_one_more() {
    assert_eq!(ahead_of(MOST_AHEAD), MOST_AHEAD);
    assert_eq!(ahead_of(MOST_AHEAD + 1), MOST_AHEAD);
}

/// Makes nothing until told to, or never told again.
struct Stuck(Receiver<()>);

impl Driver for Stuck {
    fn make(&self, _: &Order) -> Option<Handles> {
        let _ = self.0.recv();
        None
    }

    fn free(&self, _: Handles) {}
}

/// A client that destroys each of `count` buffers but the first, whose import
/// has the thread stuck, so that it holds the others' descriptors.
fn destroyed_behind_a_stuck_import(count: usize) -> (Sharing, Ahead, Sender<()>) {
    let mut s = sharing(4);
    let (go, wait) = channel();
    let ahead = Ahead::start(Stuck(wait), Default::default());
    s.server.use_importer(ahead.importer().clone());
    make(&mut s);
    for _ in 1..count {
        let buffer = make(&mut s);
        s.client.send(|out| wl_buffer::req::destroy(out, buffer));
        s.client.pump(&mut s.server);
    }
    (s, ahead, go)
}

fn make(s: &mut Sharing) -> u32 {
    let params = s.params();
    s.plane(params, 0, pool_file(16_384), 256, TILED);
    let buffer = s.immediately(params, (64, 64), ARGB, 0);
    s.client.pump(&mut s.server);
    buffer
}

#[test]
fn planes_of_destroyed_buffers_count_until_the_import_thread_closes_them() {
    let (mut s, ahead, go) = destroyed_behind_a_stuck_import(MAX_PLANES_HELD);
    assert_eq!((s.client.closed, s.client.error()), (false, None));
    // The thread has closed all it was given once it is gone.
    drop((go, ahead));
    make(&mut s);
    assert_eq!((s.client.closed, s.client.error()), (false, None));

    let (mut s, ahead, go) = destroyed_behind_a_stuck_import(MAX_PLANES_HELD);
    make(&mut s);
    let code = wire::proto::wl_display::error::NO_MEMORY;
    assert!(s.client.closed);
    assert_eq!(s.client.error().map(|e| e.1), Some(code));
    drop((go, ahead));
}

/// A client showing buffers of nothing, all but a sliver of what all
/// textures may take, then one with a terminal's window: how many textures
/// each of the two gets, the first one `proxy` or not.
fn textures_beside_a_huge_client(proxy: bool) -> (usize, usize) {
    let mut server = screen();
    let (mut greedy, shell, _) = connect(&mut server);
    if proxy {
        server.stands_for_many(greedy.id);
    }
    let window = greedy.open_window(&mut server, shell);
    const SIZE: i32 = 8192 * 4096 * 4;
    let pool = greedy.pool(shell.graphics, pool_file(SIZE as u64), SIZE);
    for height in [4096, 4096, 4096, 4095] {
        let child = greedy.surface(shell.graphics);
        greedy.subsurface(shell.graphics, child, window.surface);
        let shape = [0, 8192, height, 8192 * 4];
        let buffer = greedy.buffer_in(pool, shape, format::ARGB8888);
        greedy.attach(child, Some(buffer));
        greedy.commit(child);
    }
    greedy.commit(window.surface);
    greedy.roundtrip(&mut server);
    let (mut next, shell, _) = connect(&mut server);
    let window = next.open_window(&mut server, shell);
    // A terminal's: 1920x1080, more than the sliver.
    let size = 1920 * 1080 * 4;
    let pool = next.pool(shell.graphics, pool_file(size as u64), size);
    let buffer = next.buffer_in(pool, [0, 1920, 1080, 1920 * 4], format::XRGB8888);
    next.attach(window.surface, Some(buffer));
    next.commit(window.surface);
    next.roundtrip(&mut server);
    // An X11 window waits to be taken in.
    server.advance(xic::config::X11_SETTLE);
    server.input(xic::event_loop::Input::Due);
    while server.desktop().animating() {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    let mut uploads = Vec::new();
    server.with_pixels(|scene, pixels| {
        let mut cache = Cache::default();
        cache.proxy = pixels.proxy();
        let image = |key| pixels.image(key);
        cache.plan(scene, 0, image, &mut uploads, &mut Vec::new());
    });
    let of = |id| uploads.iter().filter(|u| u.key.client == id).count();
    (of(greedy.id), of(next.id))
}

#[test]
fn a_clients_huge_buffers_leave_textures_for_the_next_window() {
    let (greedy, next) = textures_beside_a_huge_client(false);
    // Its window's own and two of the huge ones.
    assert_eq!((greedy, next), (3, 1));
}

#[test]
fn the_x11_satellite_gets_more_of_them_and_still_leaves_the_next_window_its_own() {
    let (satellite, next) = textures_beside_a_huge_client(true);
    // Its window's own and three of the huge ones.
    assert_eq!((satellite, next), (4, 1));
}

/// Commits for a time far off, `each` of every one of `surfaces`, then a sync:
/// how many wait, and whether the client is still answered.
fn commits_for_later(surfaces: usize, each: usize) -> (usize, bool) {
    let mut server = screen();
    let (mut c, shell, _) = connect(&mut server);
    let timing = c.bound("wp_commit_timing_manager_v1");
    for _ in 0..surfaces {
        let surface = c.surface(shell.graphics);
        let timer = c.timer(timing, surface);
        for _ in 0..each {
            c.timestamp(timer, std::time::Duration::from_secs(1));
            c.commit(surface);
        }
        c.pump(&mut server);
    }
    c.seen.clear();
    let after = c.sync();
    c.pump(&mut server);
    assert_eq!((c.closed, c.error()), (false, None));
    let state = (c.waiting(&server), c.seen.contains(&Seen::Done(after)));
    // Late, but nothing of it is lost.
    server.advance(std::time::Duration::from_secs(1));
    c.pump(&mut server);
    assert_eq!(c.waiting(&server), 0);
    assert!(c.seen.contains(&Seen::Done(after)));
    state
}

#[test]
fn a_client_with_few_commits_waiting_is_read_on() {
    assert_eq!(commits_for_later(1, 15), (15, true));
    assert_eq!(commits_for_later(17, 15), (255, true));
}

#[test]
fn a_client_with_too_many_commits_waiting_is_read_no_further() {
    assert_eq!(commits_for_later(1, 40), (16, false));
    assert_eq!(commits_for_later(40, 15), (256, false));
}

#[test]
fn a_program_that_asks_the_user_over_and_over_waits_for_one_answer() {
    let mut server = screen();
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let picker = c.bound("xic_picker_v1");
    let picks: Vec<_> = (0..200).map(|_| c.pick(picker, 1, "")).collect();
    c.roundtrip(&mut server);
    let cancelled = |c: &mut TestClient, server: &mut EventLoop, pick| {
        c.heard(server, pick) == [Heard::Cancelled]
    };
    assert!(!cancelled(&mut c, &mut server, picks[0]));
    assert!(
        picks[1..]
            .iter()
            .all(|&p| cancelled(&mut c, &mut server, p))
    );
    assert!(server.server().question().is_some());
}
