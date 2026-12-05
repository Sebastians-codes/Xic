//! What a replay needs that no input of the loop says: the dmabufs the
//! renderer offered, how long clients' descriptors were found to be, and
//! whether their buffers were ready. A recording made live, with stand-in
//! fences for a GPU, replays to the same state at every step that matters.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use client::{Scratch, Seen, TestClient, pool_file, scratch};
use sharing::{NODE, Sharing, offered};
use wire::proto::wp_linux_drm_syncobj_manager_v1 as manager;
use wire::proto::wp_linux_drm_syncobj_surface_v1 as synced;
use wire::proto::{Iface, wl_shm_pool, wp_linux_drm_syncobj_timeline_v1};
use xic::backend::fence::Fake;
use xic::event_loop::EventLoop;
use xic::record::{self, Record, Replayed};
use xic::server::Settings;
use xic::surface::dmabuf::XRGB;

/// A recording's path, and the directory it goes with.
fn temporary(name: &str) -> (Scratch, PathBuf) {
    let dir = scratch(name);
    let path = dir.join("run.xicrec");
    (dir, path)
}

fn connected(server: &mut EventLoop) -> TestClient {
    let mut client = TestClient::connect(server);
    client.get_registry();
    client.roundtrip(server);
    client
}

fn replayed(path: &Path, until: Option<usize>) -> Replayed {
    let file = std::fs::read(path).unwrap();
    record::replay(&file, Settings::default(), until).unwrap()
}

/// How many records come before the first that is `wanted`.
fn before(path: &Path, wanted: fn(&Record) -> bool) -> usize {
    let file = std::fs::read(path).unwrap();
    let (_, records) = record::parse(&file).unwrap();
    records.iter().position(wanted).expect("recorded")
}

/// Throws a client out for what `ask` does, and replays up to where it left
/// by itself: the replay must have thrown it out too.
fn thrown_out(name: &str, ask: fn(&mut TestClient, client::Graphics)) {
    let (_dir, path) = temporary(name);
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(&path).unwrap();
    let mut c = connected(&mut server);
    let g = c.graphics();
    c.roundtrip(&mut server);
    ask(&mut c, g);
    c.pump(&mut server);
    assert!(c.error().is_some(), "{:?}", c.seen);
    let gone = before(&path, |r| matches!(r, Record::Gone { .. }));
    let again = replayed(&path, Some(gone));
    assert_eq!(again.server.server().clients().count(), 0, "{name}");
    assert_eq!(replayed(&path, None).server.dump(), server.dump());
}

#[test]
fn a_pool_larger_than_its_file_is_refused_in_a_replay_too() {
    thrown_out("short-pool", |c, g| {
        c.pool(g, pool_file(64), 4096);
    });
}

#[test]
fn a_pool_grown_past_its_file_is_refused_in_a_replay_too() {
    thrown_out("short-resize", |c, g| {
        let pool = c.pool(g, pool_file(64), 64);
        c.send(|out| wl_shm_pool::req::resize(out, pool, 4096));
    });
}

#[test]
fn a_plane_outside_its_buffer_is_refused_in_a_replay_too() {
    let (_dir, path) = temporary("short-plane");
    let (mut s, _) = recorded(&path);
    let params = s.params();
    s.plane(params, 0, pool_file(16), 64, 0);
    s.immediately(params, (16, 16), XRGB, 0);
    s.client.pump(&mut s.server);
    assert!(s.client.error().is_some(), "{:?}", s.client.seen);
    let gone = before(&path, |r| matches!(r, Record::Gone { .. }));
    let again = replayed(&path, Some(gone));
    assert_eq!(again.server.server().clients().count(), 0);
    // It was thrown out for this, not for the globals being missing.
    let file = std::fs::read(&path).unwrap();
    let (_, records) = record::parse(&file).unwrap();
    let last = records[..gone]
        .iter()
        .rposition(|r| matches!(r, Record::Read { .. }));
    let until = replayed(&path, last);
    assert_eq!(until.server.server().clients().count(), 1);
}

/// A recorded server offering dmabufs with stand-in fences, and a client.
fn recorded(path: &Path) -> (Sharing, Fake) {
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(path).unwrap();
    let fake = Fake::default();
    server.offer_dmabuf(NODE, offered());
    server.use_fences(fake.clone());
    let mut client = connected(&mut server);
    let graphics = client.graphics();
    let (name, _) = client.global("zwp_linux_dmabuf_v1").expect("offered");
    let dmabuf = client.bind(name, "zwp_linux_dmabuf_v1", 4);
    client.roundtrip(&mut server);
    let sharing = Sharing {
        server,
        client,
        graphics,
        dmabuf,
    };
    (sharing, fake)
}

/// A dmabuf over `file`, attached to a new surface and committed with a sync
/// behind it.
fn show(s: &mut Sharing, file: &OwnedFd) -> (u32, u32) {
    let params = s.params();
    s.plane(params, 0, file.try_clone().unwrap(), 64, 0);
    let buffer = s.immediately(params, (16, 16), XRGB, 0);
    let surface = s.client.surface(s.graphics);
    s.client.attach(surface, Some(buffer));
    s.client.commit(surface);
    (surface, s.client.sync())
}

fn held(replayed: &Replayed) -> bool {
    replayed.server.server().clients().any(|(_, c)| c.held())
}

/// Held live until the buffer was written: so it is in the replay, and let
/// go at the same record.
fn holds_and_lets_go(path: &Path, live: &EventLoop) {
    let ready = before(path, |r| matches!(r, Record::Ready { .. }));
    assert!(held(&replayed(path, Some(ready))), "held up to the record");
    assert!(!held(&replayed(path, Some(ready + 1))), "let go by it");
    let end = replayed(path, None);
    assert_eq!(end.server.dump(), live.dump());
    assert!(end.server.dump().contains("zwp_linux_dmabuf_v1@"));
}

#[test]
fn a_gpu_client_replays_with_the_offer_and_its_commit_held_until_ready() {
    let (_dir, path) = temporary("held");
    let (mut s, fake) = recorded(&path);
    let ready = pool_file(1024);
    show(&mut s, &ready);
    s.roundtrip();
    let file = pool_file(1024);
    fake.start(&file).unwrap();
    let (_, after) = show(&mut s, &file);
    s.client.pump(&mut s.server);
    assert!(!s.client.seen.contains(&Seen::Done(after)));
    fake.finish(&file).unwrap();
    s.client.pump(&mut s.server);
    assert!(s.client.seen.contains(&Seen::Done(after)));
    holds_and_lets_go(&path, &s.server);
    // The first buffer was ready at once, live and again.
    let first = before(&path, |r| matches!(r, Record::Ready { .. }));
    assert!(first > 0);
}

#[test]
fn a_commit_held_for_its_acquire_point_replays_the_same_way() {
    let (_dir, path) = temporary("acquire");
    let (mut s, fake) = recorded(&path);
    s.client.get_registry();
    s.roundtrip();
    let (name, _) = s.client.global("wp_linux_drm_syncobj_manager_v1").unwrap();
    let from = s.client.bind(name, "wp_linux_drm_syncobj_manager_v1", 1);
    let surface = s.client.surface(s.graphics);
    let on = s.client.new_object(Iface::WpLinuxDrmSyncobjSurfaceV1);
    s.client
        .send(|out| manager::req::get_surface(out, from, on, surface));
    let timeline_file = pool_file(8);
    let timeline = s.client.new_object(Iface::WpLinuxDrmSyncobjTimelineV1);
    let fd = timeline_file.try_clone().unwrap();
    s.client
        .send(|out| manager::req::import_timeline(out, from, timeline, fd));
    let params = s.params();
    s.plane(params, 0, pool_file(1024), 64, 0);
    let buffer = s.immediately(params, (16, 16), XRGB, 0);
    s.client.attach(surface, Some(buffer));
    s.client.send(|out| {
        synced::req::set_acquire_point(out, on, timeline, 0, 1)?;
        synced::req::set_release_point(out, on, timeline, 0, 2)?;
        wp_linux_drm_syncobj_timeline_v1::req::destroy(out, timeline)
    });
    s.client.commit(surface);
    let after = s.client.sync();
    s.client.pump(&mut s.server);
    assert!(!s.client.seen.contains(&Seen::Done(after)));
    fake.signal(&timeline_file, 1).unwrap();
    s.client.pump(&mut s.server);
    assert!(s.client.seen.contains(&Seen::Done(after)));
    holds_and_lets_go(&path, &s.server);
}
