//! The session lock: the screen is covered until the locker unlocks it, and
//! stays covered if the locker dies.

mod client;

use client::{Graphics, Seen, Shell, TestClient, Window};
use layout::Size;
use wire::proto::ext_session_lock_surface_v1::error as cover_error;
use wire::proto::ext_session_lock_v1::error as lock_error;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::Settings;

const SCREEN: (i32, i32) = (200, 120);
const BLUE: u32 = 0x00_0000ff;
const LOGO: u32 = 0x40;
const LOGO_CTRL: u32 = 0x44;
const LEFT_BUTTON: u32 = 0x110;

fn server() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let size = Size {
        w: SCREEN.0,
        h: SCREEN.1,
    };
    server.input(Input::Backend(Event::Resized(size)));
    server
}

struct App {
    c: TestClient,
    window: Window,
    keyboard: u32,
}

/// An ordinary client with a window, which has the keyboard and pointer.
fn app(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let keyboard = c.keyboard(s);
    c.pointer(s);
    let window = c.open_window(server, s);
    server.input(Input::Backend(Event::Pointer { x: 10, y: 10 }));
    c.roundtrip(server);
    c.seen.clear();
    App {
        c,
        window,
        keyboard,
    }
}

struct Locker {
    c: TestClient,
    s: Shell,
    manager: u32,
    output: u32,
    keyboard: u32,
}

fn locker(server: &mut EventLoop) -> Locker {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let manager = c.bound("ext_session_lock_manager_v1");
    let output = c.bound("wl_output");
    let keyboard = c.keyboard(s);
    c.pointer(s);
    c.roundtrip(server);
    Locker {
        c,
        s,
        manager,
        output,
        keyboard,
    }
}

impl Locker {
    fn g(&self) -> Graphics {
        self.s.graphics
    }

    /// Asks for the lock and shows a blue surface over the screen.
    fn lock(&mut self, server: &mut EventLoop) -> (u32, u32) {
        let lock = self.c.lock(self.manager);
        let surface = self.c.surface(self.g());
        let cover = self.c.lock_surface(lock, surface, self.output);
        self.c.roundtrip(server);
        let (serial, size) = self.c.cover(cover);
        assert_eq!(size, SCREEN);
        self.c.ack_cover(cover, serial);
        let buffer = self.c.painted(self.g(), size, BLUE);
        self.c.attach(surface, Some(buffer));
        self.c.commit(surface);
        self.c.roundtrip(server);
        (lock, surface)
    }
}

/// A frame is shown.
fn shown(server: &mut EventLoop, clients: &mut [&mut TestClient]) {
    server.input(Input::Frame);
    for c in clients {
        c.pump(server);
    }
}

fn colours(server: &mut EventLoop) -> Vec<u32> {
    let (_, mut pixels) = server.picture();
    pixels.iter_mut().for_each(|p| *p &= 0x00ff_ffff);
    pixels.sort_unstable();
    pixels.dedup();
    pixels
}

fn keys(server: &mut EventLoop, mask: u32, code: u32) {
    server.input(Input::Backend(Event::Modifiers(mask)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
}

fn click(server: &mut EventLoop) {
    server.input(Input::Backend(Event::Pointer { x: 20, y: 20 }));
    for pressed in [true, false] {
        let code = LEFT_BUTTON;
        server.input(Input::Backend(Event::Button { code, pressed }));
    }
}

fn input_of(seen: &[Seen]) -> Vec<&Seen> {
    let input = |s: &&Seen| {
        matches!(
            s,
            Seen::Key { .. } | Seen::Button { .. } | Seen::Pointed { .. } | Seen::Entered { .. }
        )
    };
    seen.iter().filter(input).collect()
}

#[test]
fn only_a_program_xic_started_is_offered_the_lock() {
    let mut server = server();
    let l = locker(&mut server);
    assert!(l.c.global("ext_session_lock_manager_v1").is_some());
    let a = app(&mut server);
    assert!(a.c.global("ext_session_lock_manager_v1").is_none());
}

#[test]
fn the_locker_is_told_only_once_the_covered_screen_was_shown() {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    l.c.roundtrip(&mut server);
    assert!(!l.c.seen.contains(&Seen::Locked(lock)));
    assert!(server.server().locked(), "covered at once");
    // The cover is drawn at the loop's next turn, and shown a frame later.
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    shown(&mut server, &mut [&mut l.c]);
    assert!(l.c.seen.contains(&Seen::Locked(lock)), "{:?}", l.c.seen);
}

#[test]
fn a_locked_screen_shows_and_hears_only_the_locker() {
    let mut server = server();
    let mut a = app(&mut server);
    let mut l = locker(&mut server);
    let (_, surface) = l.lock(&mut server);
    a.c.roundtrip(&mut server);
    let gone = Seen::Left {
        keyboard: a.keyboard,
        surface: a.window.surface,
    };
    assert!(a.c.seen.contains(&gone), "{:?}", a.c.seen);
    let entered = Seen::Entered {
        keyboard: l.keyboard,
        surface,
    };
    assert!(l.c.seen.contains(&entered), "{:?}", l.c.seen);
    assert_eq!(colours(&mut server), [BLUE]);
    a.c.seen.clear();
    keys(&mut server, 0, 30);
    click(&mut server);
    a.c.roundtrip(&mut server);
    l.c.roundtrip(&mut server);
    assert_eq!(input_of(&a.c.seen), Vec::<&Seen>::new());
    let key = Seen::Key {
        key: 30,
        pressed: true,
    };
    assert!(l.c.seen.contains(&key), "{:?}", l.c.seen);
    assert!(l.c.seen.iter().any(|s| matches!(s, Seen::Button { .. })));
    assert!(
        l.c.seen
            .iter()
            .any(|s| matches!(s, Seen::Pointed { surface: on, .. } if *on == surface))
    );
}

#[test]
fn a_locked_screen_obeys_media_keys_and_no_other_bind() {
    let mut server = server();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let dir = dir.join(format!("lk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    server.listen(&dir).unwrap();
    let mut a = app(&mut server);
    let mut l = locker(&mut server);
    l.lock(&mut server);
    keys(&mut server, LOGO, key::ENTER);
    keys(&mut server, LOGO, key::BACKSPACE);
    keys(&mut server, LOGO, key::Q);
    assert_eq!(server.spawned().len(), 0, "{:?}", server.spawned());
    keys(&mut server, 0, key::VOLUME_UP);
    keys(&mut server, 0, key::MIC_MUTE);
    keys(&mut server, LOGO_CTRL, key::L);
    assert_eq!(server.spawned().len(), 2, "a locker is there");
    a.c.roundtrip(&mut server);
    assert!(!a.c.seen.iter().any(|s| matches!(s, Seen::CloseAsked(_))));
}

#[test]
fn the_lock_bind_starts_a_locker_only_while_none_holds_the_lock() {
    let mut server = server();
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let dir = dir.join(format!("lb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    server.listen(&dir).unwrap();
    let mut l = locker(&mut server);
    l.lock(&mut server);
    keys(&mut server, LOGO_CTRL, key::L);
    assert_eq!(server.spawned().len(), 0, "never beside a living one");
    drop(l);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    keys(&mut server, LOGO_CTRL, key::L);
    assert_eq!(server.spawned().len(), 1, "{:?}", server.spawned());
}

#[test]
fn windows_get_no_frames_while_locked_and_get_them_again_after() {
    let mut server = server();
    let mut a = app(&mut server);
    let mut l = locker(&mut server);
    let (lock, surface) = l.lock(&mut server);
    let theirs = a.c.frame(a.window.surface);
    a.c.commit(a.window.surface);
    a.c.pump(&mut server);
    let ours = l.c.frame(surface);
    l.c.commit(surface);
    l.c.pump(&mut server);
    shown(&mut server, &mut [&mut a.c, &mut l.c]);
    assert!(l.c.seen.contains(&Seen::Done(ours)));
    assert!(!a.c.seen.contains(&Seen::Done(theirs)));
    l.c.unlock(lock);
    l.c.roundtrip(&mut server);
    shown(&mut server, &mut [&mut a.c]);
    assert!(a.c.seen.contains(&Seen::Done(theirs)));
}

#[test]
fn unlocking_gives_the_windows_the_screen_and_keyboard_back() {
    let mut server = server();
    let mut a = app(&mut server);
    let before = colours(&mut server);
    let mut l = locker(&mut server);
    let (lock, _) = l.lock(&mut server);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    shown(&mut server, &mut [&mut a.c, &mut l.c]);
    a.c.seen.clear();
    l.c.unlock(lock);
    l.c.roundtrip(&mut server);
    a.c.roundtrip(&mut server);
    assert!(!server.server().locked());
    assert_eq!(colours(&mut server), before);
    let entered = Seen::Entered {
        keyboard: a.keyboard,
        surface: a.window.surface,
    };
    assert!(a.c.seen.contains(&entered), "{:?}", a.c.seen);
}

#[test]
fn a_dead_locker_leaves_the_screen_blank_until_another_takes_over() {
    let mut server = server();
    let mut a = app(&mut server);
    let mut l = locker(&mut server);
    l.lock(&mut server);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    shown(&mut server, &mut [&mut l.c]);
    drop(l);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    a.c.seen.clear();
    assert!(server.server().locked());
    assert_eq!(colours(&mut server), [0]);
    let scene = server.with_pixels(|scene, _| scene.dump());
    assert_eq!(scene, "scene 200x120\nFill 0,0 200x120 #000000\n");
    keys(&mut server, 0, 30);
    keys(&mut server, LOGO, key::Q);
    click(&mut server);
    a.c.roundtrip(&mut server);
    assert_eq!(input_of(&a.c.seen), Vec::<&Seen>::new());
    assert!(!a.c.seen.iter().any(|s| matches!(s, Seen::CloseAsked(_))));
    let mut next = locker(&mut server);
    let (lock, _) = next.lock(&mut server);
    assert_eq!(colours(&mut server), [BLUE]);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    shown(&mut server, &mut [&mut next.c]);
    assert!(
        next.c.seen.contains(&Seen::Locked(lock)),
        "{:?}",
        next.c.seen
    );
    next.c.unlock(lock);
    next.c.roundtrip(&mut server);
    assert!(!server.server().locked());
}

#[test]
fn a_second_locker_is_turned_away_and_cannot_unlock() {
    let mut server = server();
    let mut first = locker(&mut server);
    first.lock(&mut server);
    let mut second = locker(&mut server);
    let lock = second.c.lock(second.manager);
    // Its surfaces are made but never shown.
    let surface = second.c.surface(second.g());
    second.c.lock_surface(lock, surface, second.output);
    second.c.roundtrip(&mut server);
    assert!(second.c.seen.contains(&Seen::NotLocked(lock)));
    assert_eq!(colours(&mut server), [BLUE]);
    second.c.unlock(lock);
    second.c.pump(&mut server);
    assert_eq!(second.c.error(), Some((lock, lock_error::INVALID_UNLOCK)));
    assert!(server.server().locked());
}

#[test]
fn unlocking_before_being_told_is_refused_and_the_screen_stays_covered() {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    l.c.unlock(lock);
    l.c.pump(&mut server);
    assert_eq!(l.c.error(), Some((lock, lock_error::INVALID_UNLOCK)));
    assert!(server.server().locked());
}

#[test]
fn destroying_a_held_lock_is_refused_and_one_never_granted_is_withdrawn() {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    l.c.destroy_lock(lock);
    l.c.roundtrip(&mut server);
    assert!(!server.server().locked(), "never granted");
    let (lock, _) = l.lock(&mut server);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    shown(&mut server, &mut [&mut l.c]);
    l.c.destroy_lock(lock);
    l.c.pump(&mut server);
    assert_eq!(l.c.error(), Some((lock, lock_error::INVALID_DESTROY)));
    assert!(server.server().locked());
}

#[test]
fn a_destroyed_lock_surface_leaves_the_blank() {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    let surface = l.c.surface(l.g());
    let cover = l.c.lock_surface(lock, surface, l.output);
    l.c.roundtrip(&mut server);
    let (serial, size) = l.c.cover(cover);
    l.c.ack_cover(cover, serial);
    let buffer = l.c.painted(l.g(), size, BLUE);
    l.c.attach(surface, Some(buffer));
    l.c.commit(surface);
    l.c.roundtrip(&mut server);
    assert_eq!(colours(&mut server), [BLUE]);
    l.c.destroy_cover(cover);
    l.c.roundtrip(&mut server);
    assert_eq!(colours(&mut server), [0]);
}

#[test]
fn a_changed_monitor_is_configured_again() {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    let surface = l.c.surface(l.g());
    let cover = l.c.lock_surface(lock, surface, l.output);
    l.c.roundtrip(&mut server);
    let first = l.c.cover(cover).0;
    let size = Size { w: 300, h: 200 };
    server.input(Input::Backend(Event::Resized(size)));
    l.c.roundtrip(&mut server);
    let (serial, size) = l.c.cover(cover);
    assert_eq!(size, (300, 200));
    assert_ne!(serial, first);
}

/// What one wrong step of a locker is answered with.
fn refused(step: impl FnOnce(&mut Locker, u32, u32, u32)) -> (u32, u32, u32) {
    let mut server = server();
    let mut l = locker(&mut server);
    let lock = l.c.lock(l.manager);
    let surface = l.c.surface(l.g());
    let cover = l.c.lock_surface(lock, surface, l.output);
    l.c.roundtrip(&mut server);
    step(&mut l, lock, surface, cover);
    l.c.pump(&mut server);
    let (object, code) = l.c.error().expect("accepted");
    assert!(server.server().locked(), "a broken locker unlocks nothing");
    let which = [lock, cover].iter().position(|&o| o == object);
    (which.map_or(2, |w| w as u32), code, object)
}

fn painted(l: &mut Locker, surface: u32, size: (i32, i32)) {
    let buffer = l.c.painted(l.g(), size, BLUE);
    l.c.attach(surface, Some(buffer));
    l.c.commit(surface);
}

fn ack(l: &mut Locker, cover: u32) {
    let (serial, _) = l.c.cover(cover);
    l.c.ack_cover(cover, serial);
}

#[test]
fn a_lock_surface_that_breaks_its_rules_is_refused() {
    let early = refused(|l, _, surface, _| painted(l, surface, SCREEN));
    assert_eq!(
        (early.0, early.1),
        (1, cover_error::COMMIT_BEFORE_FIRST_ACK)
    );
    let empty = refused(|l, _, surface, cover| {
        ack(l, cover);
        l.c.commit(surface);
    });
    assert_eq!((empty.0, empty.1), (1, cover_error::NULL_BUFFER));
    let small = refused(|l, _, surface, cover| {
        ack(l, cover);
        painted(l, surface, (10, 10));
    });
    assert_eq!((small.0, small.1), (1, cover_error::DIMENSIONS_MISMATCH));
    let wrong = refused(|l, _, _, cover| {
        let (serial, _) = l.c.cover(cover);
        l.c.ack_cover(cover, serial + 1000);
    });
    assert_eq!((wrong.0, wrong.1), (1, cover_error::INVALID_SERIAL));
}

#[test]
fn a_surface_unfit_to_cover_an_output_is_refused() {
    let twice = refused(|l, lock, _, _| {
        let other = l.c.surface(l.g());
        l.c.lock_surface(lock, other, l.output);
    });
    assert_eq!((twice.0, twice.1), (0, lock_error::DUPLICATE_OUTPUT));
    let reused = refused(|l, lock, surface, _| {
        l.c.lock_surface(lock, surface, l.output);
    });
    assert_eq!((reused.0, reused.1), (0, lock_error::ROLE));
    let window = refused(|l, lock, _, _| {
        let surface = l.c.unmapped(l.s).surface;
        l.c.lock_surface(lock, surface, l.output);
    });
    assert_eq!((window.0, window.1), (0, lock_error::ROLE));
    let drawn = refused(|l, lock, _, _| {
        let (surface, _) = l.c.window(l.g());
        l.c.lock_surface(lock, surface, l.output);
    });
    assert_eq!((drawn.0, drawn.1), (0, lock_error::ALREADY_CONSTRUCTED));
}
