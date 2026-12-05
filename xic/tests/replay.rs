//! Record and replay: a scripted session written down, run again and compared.
//! `tests/recordings/` holds a recording kept as a regression test;
//! `XIC_BLESS=1` makes it anew.

mod client;

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::{Graphics, Scratch, pool_file, scratch};
use client::{Scenario, TestClient};
use layout::Size;
use wire::codec::Out;
use wire::proto::{wl_display, wl_shm, wl_shm_pool};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::record::{self, Record};
use xic::server::Settings;

const LOGO: u32 = 0x40;
const RECORDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recordings");

/// A recording's path, and the directory it goes with.
fn temporary(name: &str) -> (Scratch, PathBuf) {
    let dir = scratch(name);
    let path = dir.join("run.xicrec");
    (dir, path)
}

fn event(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn chord(server: &mut EventLoop, code: u32) {
    event(server, Event::Modifiers(LOGO));
    for pressed in [true, false] {
        event(server, Event::Key { code, pressed });
    }
}

/// Windows opened and moved about while a scroll runs, and two clients: one
/// well behaved and one that sends a descriptor and is thrown out.
fn session(path: &Path) -> String {
    let mut scenario = Scenario::demo();
    scenario.server.record_to(path).unwrap();
    event(
        &mut scenario.server,
        Event::Resized(Size { w: 1000, h: 600 }),
    );
    for _ in 0..4 {
        chord(&mut scenario.server, key::ENTER);
    }
    for code in [key::H, key::H, key::R] {
        chord(&mut scenario.server, code);
        for _ in 0..3 {
            scenario.server.advance(Duration::from_millis(16));
            event(&mut scenario.server, Event::Frame);
        }
    }
    let mut scenario = scenario
        .client("good")
        .bind("wl_fixes")
        .client("bad")
        .run(|c| {
            c.send(|out: &mut Out| {
                out.fds
                    .push_back(std::fs::File::open("/dev/null").unwrap().into());
                out.message(99, 0, |_| Ok(()))
            });
        })
        .expect_error(wl_display::error::INVALID_OBJECT)
        .client("good")
        .expect_alive();
    // Still scrolling when the recording ends.
    chord(&mut scenario.server, key::H);
    scenario = scenario.expect_alive();
    scenario.server.dump()
}

fn replayed(file: &[u8], until: Option<usize>) -> record::Replayed {
    record::replay(file, Settings::default(), until).unwrap()
}

#[test]
fn a_recorded_session_replays_to_the_same_state() {
    let (_path_dir, path) = temporary("session");
    let live = session(&path);
    let file = std::fs::read(&path).unwrap();
    let again = replayed(&file, None);
    assert_eq!(again.server.dump(), live);
    assert!(live.contains("moving from"), "{live}");
    assert!(live.contains("wl_fixes@"), "{live}");
}

#[test]
fn two_replays_give_the_same_dump_answers_included() {
    let (_path_dir, path) = temporary("twice");
    session(&path);
    let file = std::fs::read(&path).unwrap();
    let (first, second) = (replayed(&file, None), replayed(&file, None));
    assert_eq!(first.dump(), second.dump());
    assert!(first.dump().contains("client 2 was sent"));
}

#[test]
fn the_recording_holds_connections_reads_descriptors_and_departures() {
    let (_path_dir, path) = temporary("holds");
    session(&path);
    let file = std::fs::read(&path).unwrap();
    let (_, records) = record::parse(&file).unwrap();
    let has = |wanted: fn(&Record) -> bool| records.iter().any(wanted);
    assert!(has(|r| matches!(r, Record::Connect { number: 2, .. })));
    assert!(has(
        |r| matches!(r, Record::Read { fds, .. } if fds == &[0])
    ));
    assert!(has(|r| matches!(r, Record::Gone { number: 2 })));
    assert!(has(|r| matches!(r, Record::Clock(_))));
    assert!(has(|r| matches!(r, Record::Event(Event::Frame))));
}

#[test]
fn a_replay_can_stop_at_any_step() {
    let (_path_dir, path) = temporary("steps");
    session(&path);
    let file = std::fs::read(&path).unwrap();
    let total = replayed(&file, None).steps;
    for until in 0..=total {
        assert_eq!(replayed(&file, Some(until)).steps, until);
    }
    assert!(replayed(&file, Some(1)).dump().contains("monitor"));
}

#[test]
fn cut_and_damaged_recordings_are_errors_never_panics() {
    let (_path_dir, path) = temporary("damaged");
    session(&path);
    let file = std::fs::read(&path).unwrap();
    let run = |bytes: &[u8]| record::replay(bytes, Settings::default(), None).map(|_| ());
    assert!(run(&file[..file.len() - 1]).is_err());
    assert!(run(b"not a recording").is_err());
    let mut seed = 0x5851_f42d_4c95_7f2d_u64;
    let mut below = move |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for _ in 0..300 {
        let mut bad = file.clone();
        for _ in 0..1 + below(6) {
            let at = 15 + below(bad.len() - 15);
            bad[at] ^= 1 << below(8);
        }
        let _ = run(&bad);
    }
}

/// The kept recording still leads where it led when it was approved.
#[test]
fn the_kept_recording_still_replays_to_its_dump() {
    let file = format!("{RECORDINGS}/session.xicrec");
    let dump = format!("{RECORDINGS}/session.txt");
    if std::env::var_os("XIC_BLESS").is_some() {
        session(Path::new(&file));
        let kept = std::fs::read(&file).unwrap();
        std::fs::write(&dump, replayed(&kept, None).dump()).unwrap();
    }
    let got = replayed(&std::fs::read(&file).unwrap(), None).dump();
    assert_eq!(
        got,
        std::fs::read_to_string(&dump).unwrap(),
        "XIC_BLESS=1 approves"
    );
}

/// A client drawing: a pool that grows after it was sent, a surface that is
/// shown, hidden and given frames.
fn drawing(path: &Path) -> String {
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(path).unwrap();
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let g = client.graphics();
    let fd = pool_file(64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    let pool = client.pool(g, fd, 64);
    client.roundtrip(&mut server);
    file.set_len(256).unwrap();
    client.send(|out| wl_shm_pool::req::resize(out, pool, 256));
    let buffer = client.buffer_in(pool, [128, 4, 4, 16], wl_shm::format::XRGB8888);
    let surface = client.surface(g);
    client.attach(surface, Some(buffer));
    client.frame(surface);
    client.commit(surface);
    client.pump(&mut server);
    let id = server.server().clients().next().unwrap().0;
    server.set_shown(id, surface, true);
    server.advance(Duration::from_millis(16));
    server.frame();
    client.roundtrip(&mut server);
    assert!(client.error().is_none(), "{:?}", client.seen);
    server.dump()
}

#[test]
fn a_drawing_client_replays_with_its_growing_pool_and_frames() {
    let (_path_dir, path) = temporary("drawing");
    let live = drawing(&path);
    let file = std::fs::read(&path).unwrap();
    let (_, records) = record::parse(&file).unwrap();
    let has = |wanted: fn(&Record) -> bool| records.iter().any(wanted);
    assert!(has(|r| matches!(r, Record::Shown { shown: true, .. })));
    assert!(has(|r| matches!(r, Record::Frame)));
    let again = replayed(&file, None);
    assert_eq!(again.server.dump(), live);
    assert!(
        live.contains("wl_surface@") && live.contains("wl_buffer@"),
        "{live}"
    );
}

/// A recording holds keystrokes and client bytes: nobody else may read it,
/// whether the file is new or was there before.
#[test]
fn a_recording_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let (_fresh_dir, fresh) = temporary("private-new");
    let (_old_dir, old) = temporary("private-old");
    let _ = std::fs::remove_file(&fresh);
    std::fs::write(&old, "left over").unwrap();
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
    for path in [fresh, old] {
        let mut server = EventLoop::headless(Settings::default());
        server.record_to(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    }
}

#[test]
fn recording_into_a_device_still_works() {
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(Path::new("/dev/null")).unwrap();
    server.advance(Duration::from_millis(1));
}

/// A recorded client with its drawing globals bound.
fn drawer(path: &Path) -> (EventLoop, TestClient, Graphics) {
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(path).unwrap();
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let graphics = client.graphics();
    client.roundtrip(&mut server);
    (server, client, graphics)
}

#[test]
fn the_oldest_of_many_pools_still_grows_in_a_replay() {
    let (_path_dir, path) = temporary("many-pools");
    let (mut server, mut client, g) = drawer(&path);
    let fd = pool_file(64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    let first = client.pool(g, fd, 64);
    for _ in 0..50 {
        client.pool(g, pool_file(64), 64);
    }
    client.roundtrip(&mut server);
    file.set_len(4096).unwrap();
    client.send(|out| wl_shm_pool::req::resize(out, first, 4096));
    client.buffer_in(first, [1024, 4, 4, 16], wl_shm::format::XRGB8888);
    client.roundtrip(&mut server);
    let live = server.dump();
    let file = std::fs::read(&path).unwrap();
    assert_eq!(replayed(&file, None).server.dump(), live);
}

fn open_descriptors() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

/// A long session sends far more descriptors than a process may hold.
#[test]
fn a_replay_keeps_no_descriptor_of_a_pool_that_is_gone() {
    const POOLS: usize = 1500;
    let (_path_dir, path) = temporary("churn");
    let (mut server, mut client, g) = drawer(&path);
    for _ in 0..POOLS / 20 {
        for _ in 0..20 {
            let pool = client.pool(g, pool_file(64), 64);
            client.send(|out| wl_shm_pool::req::destroy(out, pool));
        }
        client.roundtrip(&mut server);
    }
    let file = std::fs::read(&path).unwrap();
    let before = open_descriptors();
    let again = replayed(&file, None);
    // Tests beside this one open some of their own.
    let kept = open_descriptors().saturating_sub(before);
    assert!(kept < POOLS / 3, "{kept} descriptors kept");
    assert_eq!(again.server.dump(), server.dump());
}

#[test]
fn a_keymap_from_the_backend_is_replayed() {
    let (_path_dir, path) = temporary("keymap");
    let (mut server, mut client, _) = drawer(&path);
    server.input(Input::Keymap(pool_file(100), 100));
    client.roundtrip(&mut server);
    let file = std::fs::read(&path).unwrap();
    let again = replayed(&file, None);
    let keymap = again.server.server().shared.keymap.as_ref();
    assert_eq!(keymap.map(|k| k.1), Some(100));
}
