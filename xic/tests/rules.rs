//! Window rules over the wire: what opens how, what a late name still gets,
//! and what a screen share sees.

mod client;

use std::os::unix::fs::FileExt;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::{Placement, Size, WindowId, WorkspaceId};
use std::time::Duration;
use wire::proto::xdg_surface;
use wire::proto::xdg_toplevel::{self, state};

use xic::backend::Event;
use xic::config;
use xic::event_loop::{EventLoop, Input};
use xic::render::scene::{Content, Element};
use xic::rules::{Rule, Set};
use xic::server::Settings;

const RULES: &[Rule] = &[
    Rule {
        app_id: Some("*.calc"),
        set: Set {
            place: Some((100, 100)),
            size: Some((200, 100)),
            focus: Some(false),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        title: Some("Elsewhere"),
        set: Set {
            workspace: Some(3),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        app_id: Some("secret"),
        set: Set {
            hidden_from_shares: Some(true),
            opacity: Some(50),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        dialog: Some(true),
        app_id: Some("tiler"),
        set: Set {
            float: Some(false),
            ..Set::NONE
        },
        ..Rule::ANY
    },
    Rule {
        title: Some("Small"),
        set: Set {
            float: Some(true),
            ..Set::NONE
        },
        ..Rule::ANY
    },
];

fn setup(mut server: EventLoop) -> (EventLoop, TestClient, Shell) {
    server.use_rules(RULES);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    (server, c, shell)
}

fn app_id(c: &mut TestClient, window: Window, app_id: &str) {
    c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, app_id));
}

fn title(c: &mut TestClient, window: Window, title: &str) {
    c.send(|out| xdg_toplevel::req::set_title(out, window.toplevel, title));
}

/// Opens a toplevel that says `what` of itself first.
fn open(
    server: &mut EventLoop,
    c: &mut TestClient,
    s: Shell,
    what: impl FnOnce(&mut TestClient, Window),
) -> Window {
    let window = c.unmapped(s);
    what(c, window);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    c.send(|out| xdg_surface::req::set_window_geometry(out, window.xdg, 0, 0, 200, 100));
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

fn named(server: &mut EventLoop, c: &mut TestClient, s: Shell, name: &str) -> Window {
    open(server, c, s, |c, w| {
        app_id(c, w, name);
        title(c, w, name);
    })
}

/// The newest window of the layout, on whatever workspace.
fn newest(server: &EventLoop) -> (WorkspaceId, WindowId) {
    let layout = server.desktop().layout();
    let all = (0..10).map(WorkspaceId).flat_map(|id| {
        let ws = layout.workspace(id).unwrap();
        let tiled = ws.columns().iter().flat_map(|c| c.windows());
        tiled.chain(ws.floating()).map(move |&w| (id, w))
    });
    // Named w0, w1, ...: the handles of fewer than ten sort by age.
    all.max_by_key(|&(_, w)| format!("{w:?}")).unwrap()
}

fn placed(server: &EventLoop) -> Placement {
    let layout = server.desktop().layout();
    layout.placement(newest(server).1).unwrap()
}

#[test]
fn accepts_a_window_floated_placed_and_sized_without_the_focus() {
    let (mut server, mut c, s) = setup(screen());
    let first = named(&mut server, &mut c, s, "first");
    let had = server.desktop().layout().focus();
    let window = named(&mut server, &mut c, s, "org.calc");
    let float = placed(&server);
    assert!(float.floating);
    assert_eq!(float.rect.size, Size { w: 200, h: 100 });
    let layout = server.desktop().layout();
    let work = layout.focused_info().unwrap().work;
    assert_eq!(float.rect.right(), work.right());
    assert_eq!(float.rect.bottom(), work.bottom());
    assert_eq!(layout.focus(), had);
    assert!(c.has_state(first, state::ACTIVATED));
    assert!(!c.has_state(window, state::ACTIVATED));
    // Told so before it drew anything.
    assert!(!c.has_state(window, state::TILED_LEFT));
}

#[test]
fn accepts_a_window_opened_on_its_workspace_by_title() {
    let (mut server, mut c, s) = setup(screen());
    named(&mut server, &mut c, s, "first");
    let had = server.desktop().layout().focus();
    named(&mut server, &mut c, s, "Elsewhere");
    assert_eq!(newest(&server).0, WorkspaceId(2));
    assert_eq!(server.desktop().layout().focus(), had);
}

#[test]
fn accepts_a_name_that_comes_late_once() {
    let (mut server, mut c, s) = setup(screen());
    let window = open(&mut server, &mut c, s, |_, _| {});
    assert_eq!(newest(&server).0, WorkspaceId(0));
    title(&mut c, window, "Elsewhere");
    c.roundtrip(&mut server);
    assert_eq!(newest(&server).0, WorkspaceId(2));
    app_id(&mut c, window, "org.calc");
    c.roundtrip(&mut server);
    let layout = server.desktop().layout();
    assert!(layout.is_floating(newest(&server).1));
}

#[test]
fn rejects_a_name_changed_after_the_window_had_both() {
    let (mut server, mut c, s) = setup(screen());
    let window = named(&mut server, &mut c, s, "first");
    title(&mut c, window, "Elsewhere");
    c.roundtrip(&mut server);
    assert_eq!(newest(&server).0, WorkspaceId(0));
}

#[test]
fn accepts_a_dialog_a_rule_tiles() {
    let (mut server, mut c, s) = setup(screen());
    let parent = named(&mut server, &mut c, s, "first");
    open(&mut server, &mut c, s, |c, w| {
        app_id(c, w, "tiler");
        c.send(|out| xdg_toplevel::req::set_parent(out, w.toplevel, Some(parent.toplevel)));
    });
    assert!(!placed(&server).floating);
}

#[test]
fn accepts_the_windows_listed_with_the_rules_that_matched() {
    let (mut server, mut c, s) = setup(screen());
    named(&mut server, &mut c, s, "secret");
    named(&mut server, &mut c, s, "plain");
    assert_eq!(
        server.list_windows(),
        "app_id \"secret\"  title \"secret\"  on nested  window 1  rules 3\n\
         app_id \"plain\"  title \"plain\"  on nested  window 2\n"
    );
}

#[test]
fn accepts_black_for_a_screen_share_where_the_monitor_shows_a_hidden_window() {
    let mut server = EventLoop::headless(Settings::default());
    let (w, h) = (64, 48);
    server.input(Input::Backend(Event::Resized(Size { w, h })));
    server.use_rules(RULES);
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let graphics = c.graphics();
    let capture = c.capture_globals();
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.unmapped(s);
    app_id(&mut c, window, "secret");
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let (drawn, _) = c.picture(graphics, (w, h), 0x00ff_0000);
    c.attach(window.surface, Some(drawn));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    while server.desktop().animating() {
        server.advance(Duration::from_millis(16));
        server.frame();
    }

    // The monitor shows it, half through.
    let strength = server.with_pixels(|scene, _| {
        let surface = |e: &&Element| matches!(e.content, Content::Surface(_));
        scene.elements.iter().find(surface).map(|e| e.opacity)
    });
    assert_eq!(strength, Some(0.5));
    let middle = (w * (h / 2) + w / 2) as usize;
    assert_ne!(server.picture().1[middle], 0);

    let session = c.capture_session(capture, 0);
    c.heard(&mut server, session);
    let (buffer, file) = c.picture(graphics, (w, h), 0x00ab_cdef);
    let frame = c.capture_frame(session);
    c.attach_capture(frame, buffer);
    c.take(frame);
    c.heard(&mut server, frame);
    let mut pixel = [0; 4];
    file.read_exact_at(&mut pixel, middle as u64 * 4).unwrap();
    assert_eq!(u32::from_ne_bytes(pixel) & 0x00ff_ffff, 0);
}

/// A trusted viewer, and a window hidden from shares that fills the 64x48
/// screen in red, settled.
fn secret() -> (EventLoop, TestClient, Shell) {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(Size { w: 64, h: 48 })));
    server.use_rules(RULES);
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.unmapped(s);
    app_id(&mut c, window, "secret");
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let (drawn, _) = c.picture(s.graphics, (64, 48), 0x00ff_0000);
    c.attach(window.surface, Some(drawn));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    settle(&mut server);
    (server, c, s)
}

fn settle(server: &mut EventLoop) {
    while server.desktop().animating() {
        server.advance(Duration::from_millis(16));
        server.frame();
    }
}

/// The picker open, with the pointer beside the window, so that the monitor's
/// picture shows, or on it, so that its own does.
fn picking(server: &mut EventLoop, marked: bool) {
    const PRINT: u32 = 99;
    let at = if marked { 32 } else { 0 };
    server.input(Input::Backend(Event::Pointer { x: at, y: at / 2 }));
    for pressed in [true, false] {
        let code = PRINT;
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.desktop().picking());
    settle(server);
}

fn middle(server: &mut EventLoop) -> u32 {
    server.picture().1[64 * 24 + 32] & 0x00ff_ffff
}

/// The picker shows the very pictures that are saved.
#[test]
fn accepts_black_for_a_hidden_window_in_what_a_screenshot_saves() {
    for marked in [false, true] {
        let (mut server, _c, _) = secret();
        assert_ne!(middle(&mut server), 0);
        picking(&mut server, marked);
        assert_eq!(middle(&mut server), 0, "marked: {marked}");
    }
}

#[test]
fn accepts_black_for_a_screen_share_while_a_screenshot_is_picked() {
    for marked in [false, true] {
        let (mut server, mut c, s) = secret();
        picking(&mut server, marked);
        assert_eq!(captured(&mut server, &mut c, s), 0, "marked: {marked}");
    }
}

/// What a capture of the 64x48 screen has in its middle.
fn captured(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> u32 {
    let capture = c.capture_globals();
    c.roundtrip(server);
    let session = c.capture_session(capture, 0);
    c.heard(server, session);
    let (buffer, file) = c.picture(s.graphics, (64, 48), 0x00ab_cdef);
    let frame = c.capture_frame(session);
    c.attach_capture(frame, buffer);
    c.take(frame);
    c.heard(server, frame);
    let mut pixel = [0; 4];
    file.read_exact_at(&mut pixel, (64 * 24 + 32) * 4).unwrap();
    u32::from_ne_bytes(pixel) & 0x00ff_ffff
}

#[test]
fn accepts_black_for_a_screen_share_while_a_hidden_window_fades_out() {
    for gone in [false, true] {
        let mut server = EventLoop::headless(Settings::default());
        server.input(Input::Backend(Event::Resized(Size { w: 64, h: 48 })));
        server.use_rules(RULES);
        let key = "animations".into();
        server.input(Input::Set {
            key,
            value: "on".into(),
        });
        let mut viewer = TestClient::connect_trusted(&mut server);
        viewer.get_registry();
        viewer.roundtrip(&mut server);
        let shell = viewer.shell();
        viewer.roundtrip(&mut server);
        let (mut server, mut c, s) = setup(server);
        let window = c.unmapped(s);
        app_id(&mut c, window, "secret");
        c.commit(window.surface);
        c.pump(&mut server);
        c.acknowledge(window.xdg);
        let (drawn, _) = c.picture(s.graphics, (64, 48), 0x00ff_0000);
        c.attach(window.surface, Some(drawn));
        c.commit(window.surface);
        c.roundtrip(&mut server);
        while server.desktop().animating() {
            server.advance(Duration::from_millis(16));
            server.frame();
        }
        if gone {
            let id = c.id;
            drop(c);
            server.input(Input::Gone(id));
        } else {
            c.destroy_toplevel(window);
            c.roundtrip(&mut server);
        }
        server.advance(Duration::from_millis(16));
        server.frame();
        assert!(server.desktop().animating());
        // Half through on the monitor still, not at the strength of others.
        let strength = server.with_pixels(|scene, _| {
            let surface = |e: &&Element| matches!(e.content, Content::Surface(_));
            scene.elements.iter().find(surface).map(|e| e.opacity)
        });
        assert!(strength.is_some_and(|o| o <= 0.5), "{gone}: {strength:?}");
        // The black fades with the window; none of its red comes through.
        let red = captured(&mut server, &mut viewer, shell) >> 16;
        assert!(red <= 0x20, "gone: {gone}: {red:#x}");
    }
}

#[test]
fn accepts_an_x11_window_opened_elsewhere_leaving_the_user_where_they_are() {
    let (mut server, mut c, s) = setup(screen());
    named(&mut server, &mut c, s, "first");
    let had = server.desktop().layout().focus();
    let (mut server, mut x, s) = setup(server);
    server.stands_for_many(x.id);
    named(&mut server, &mut x, s, "Elsewhere");
    server.advance(config::X11_SETTLE);
    server.input(Input::Due);
    assert_eq!(newest(&server).0, WorkspaceId(2));
    assert_eq!(server.desktop().layout().focus(), had);
}

#[test]
fn rejects_a_title_changed_again_on_a_window_with_no_app_id() {
    let (mut server, mut c, s) = setup(screen());
    let window = open(&mut server, &mut c, s, |_, _| {});
    title(&mut c, window, "first");
    c.roundtrip(&mut server);
    title(&mut c, window, "Elsewhere");
    c.roundtrip(&mut server);
    assert_eq!(newest(&server).0, WorkspaceId(0));
}

#[test]
fn accepts_a_replay_that_follows_the_rules_the_recording_had() {
    let dir = client::scratch("rules-replay");
    let path = dir.join("run.xicrec");
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(&path).unwrap();
    server.input(Input::Backend(Event::Resized(Size { w: 1000, h: 600 })));
    server.start_look();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    named(&mut server, &mut c, s, "org.gnome.Calculator");
    assert!(placed(&server).floating);
    drop(server);
    let recording = std::fs::read(&path).unwrap();
    let replayed = xic::record::replay(&recording, Settings::default(), None).unwrap();
    assert!(placed(&replayed.server).floating);
}

#[test]
fn accepts_a_title_after_the_first_commit_by_telling_the_window_again() {
    let (mut server, mut c, s) = setup(screen());
    let window = c.unmapped(s);
    app_id(&mut c, window, "term");
    c.commit(window.surface);
    c.pump(&mut server);
    assert_ne!(c.told(window).0, (0, 0));
    title(&mut c, window, "Small");
    c.roundtrip(&mut server);
    // A float's size is its own to choose.
    assert_eq!(c.told(window).0, (0, 0));
    assert!(!c.has_state(window, state::TILED_LEFT));
}

#[test]
fn rejects_telling_again_for_a_title_that_changes_nothing() {
    let (mut server, mut c, s) = setup(screen());
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    let shapes = |c: &TestClient| {
        let shape = |s: &&Seen| matches!(s, Seen::Shape { .. });
        c.seen.iter().filter(shape).count()
    };
    let told = shapes(&c);
    title(&mut c, window, "plain");
    c.roundtrip(&mut server);
    assert_eq!(shapes(&c), told);
}
