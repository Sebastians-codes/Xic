//! xic's own protocol with its shell: the state it tells, and what it does
//! when asked.

mod client;

use std::path::PathBuf;
use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::xic_shell_v1::{action, error, req};
use wire::proto::{wl_display, xdg_toplevel};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const ACTIVE_FOCUSED: u32 = 3;
const FOCUSED: u32 = 1;
const FULL: u32 = 2;

struct App {
    c: TestClient,
    s: Shell,
}

fn app(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    App { c, s }
}

fn window(server: &mut EventLoop, a: &mut App, title: &str) -> Window {
    let window = a.c.open_window(server, a.s);
    let toplevel = window.toplevel;
    a.c.send(|out| xdg_toplevel::req::set_app_id(out, toplevel, "term"));
    let title = title.to_owned();
    a.c.send(|out| xdg_toplevel::req::set_title(out, toplevel, &title));
    a.c.roundtrip(server);
    window
}

struct Bar {
    c: TestClient,
    id: u32,
}

fn bar(server: &mut EventLoop) -> Bar {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let id = c.bound("xic_shell_v1");
    c.roundtrip(server);
    Bar { c, id }
}

/// What the bar has heard since last asked, sync answers aside.
fn heard(server: &mut EventLoop, b: &mut Bar) -> Vec<Seen> {
    b.c.roundtrip(server);
    let told = |s: &Seen| {
        matches!(
            s,
            Seen::Workspace { .. }
                | Seen::Window { .. }
                | Seen::WindowClosed(_)
                | Seen::FocusedOutput(_)
                | Seen::ShellLocked(_)
                | Seen::ShellDone
        )
    };
    let all = std::mem::take(&mut b.c.seen);
    all.into_iter().filter(told).collect()
}

fn workspace(number: u32, state: u32) -> Seen {
    Seen::Workspace {
        number,
        name: format!("{number}@nested"),
        state,
    }
}

fn shown(number: u32, at: u32, state: u32, title: &str) -> Seen {
    Seen::Window {
        number,
        at: (at, state),
        name: format!("term: {title}"),
    }
}

#[test]
fn only_a_program_xic_started_is_offered_the_shell_protocol() {
    let mut server = screen();
    assert!(bar(&mut server).c.global("xic_shell_v1").is_some());
    assert!(app(&mut server).c.global("xic_shell_v1").is_none());
}

#[test]
fn binding_is_answered_with_the_whole_state_and_then_nothing() {
    let mut server = screen();
    let mut a = app(&mut server);
    window(&mut server, &mut a, "one");
    let mut b = bar(&mut server);
    let all = heard(&mut server, &mut b);
    let mut wanted = vec![workspace(1, ACTIVE_FOCUSED)];
    wanted.extend((2..=10).map(|n| workspace(n, 0)));
    wanted.push(shown(1, 1, FOCUSED, "one"));
    wanted.push(Seen::FocusedOutput("nested".into()));
    wanted.push(Seen::ShellDone);
    assert_eq!(all, wanted);
    // Frames and input that change nothing say nothing.
    server.input(Input::Frame);
    server.input(Input::Backend(Event::Pointer { x: 5, y: 5 }));
    assert_eq!(heard(&mut server, &mut b), []);
}

#[test]
fn changes_are_told_alone_in_batches_ending_in_done() {
    let mut server = screen();
    let mut a = app(&mut server);
    let first = window(&mut server, &mut a, "one");
    let mut b = bar(&mut server);
    heard(&mut server, &mut b);
    a.c.send(|out| xdg_toplevel::req::set_title(out, first.toplevel, "renamed"));
    a.c.roundtrip(&mut server);
    assert_eq!(
        heard(&mut server, &mut b),
        [shown(1, 1, FOCUSED, "renamed"), Seen::ShellDone]
    );
    let second = a.c.open_window(&mut server, a.s);
    a.c.roundtrip(&mut server);
    let new = Seen::Window {
        number: 2,
        at: (1, FOCUSED),
        name: ": ".into(),
    };
    assert_eq!(
        heard(&mut server, &mut b),
        [shown(1, 1, 0, "renamed"), new, Seen::ShellDone]
    );
    a.c.destroy_toplevel(second);
    a.c.roundtrip(&mut server);
    assert_eq!(
        heard(&mut server, &mut b),
        [
            shown(1, 1, FOCUSED, "renamed"),
            Seen::WindowClosed(2),
            Seen::ShellDone
        ]
    );
}

#[test]
fn it_shows_a_workspace_brings_a_window_and_covers_the_output_when_asked() {
    let mut server = screen();
    let mut a = app(&mut server);
    window(&mut server, &mut a, "one");
    let mut b = bar(&mut server);
    heard(&mut server, &mut b);
    let id = b.id;
    b.c.send(|out| req::focus_workspace(out, id, 3));
    assert_eq!(
        heard(&mut server, &mut b),
        [
            workspace(1, 0),
            workspace(3, ACTIVE_FOCUSED),
            shown(1, 1, 0, "one"),
            Seen::ShellDone
        ]
    );
    b.c.send(|out| req::focus_window(out, id, 1));
    assert_eq!(
        heard(&mut server, &mut b),
        [
            workspace(1, ACTIVE_FOCUSED),
            workspace(3, 0),
            shown(1, 1, FOCUSED, "one"),
            Seen::ShellDone
        ]
    );
    for state in [FOCUSED | FULL, FOCUSED] {
        b.c.send(|out| req::toggle_window_fullscreen(out, id, 1));
        assert_eq!(
            heard(&mut server, &mut b),
            [shown(1, 1, state, "one"), Seen::ShellDone]
        );
    }
    // Numbers that name nothing do nothing.
    b.c.send(|out| {
        req::focus_workspace(out, id, 0)?;
        req::focus_workspace(out, id, 11)?;
        req::focus_window(out, id, 9)?;
        req::close_window(out, id, 9)?;
        req::toggle_window_fullscreen(out, id, 9)
    });
    assert_eq!(heard(&mut server, &mut b), []);
}

#[test]
fn closing_asks_the_window_and_actions_work_as_binds_do() {
    let mut server = screen();
    let mut a = app(&mut server);
    let first = window(&mut server, &mut a, "one");
    window(&mut server, &mut a, "two");
    let mut b = bar(&mut server);
    heard(&mut server, &mut b);
    let id = b.id;
    b.c.act(id, action::FOCUS_COLUMN_LEFT);
    assert_eq!(
        heard(&mut server, &mut b),
        [
            shown(1, 1, FOCUSED, "one"),
            shown(2, 1, 0, "two"),
            Seen::ShellDone
        ]
    );
    a.c.seen.clear();
    b.c.send(|out| req::close_window(out, id, 1));
    b.c.roundtrip(&mut server);
    a.c.roundtrip(&mut server);
    assert!(a.c.seen.contains(&Seen::CloseAsked(first.toplevel)));
    b.c.act(id, 99);
    b.c.pump(&mut server);
    assert_eq!(b.c.error(), Some((id, error::INVALID_ACTION)));
}

#[test]
fn the_state_can_be_had_as_text_and_the_session_ended() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let id = b.id;
    b.c.send(|out| req::dump(out, id));
    b.c.roundtrip(&mut server);
    let text = b.c.seen.iter().find_map(|s| match s {
        Seen::Dumped(text) => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, Some(server.dump()));
    b.c.send(|out| req::quit(out, id));
    b.c.roundtrip(&mut server);
    assert!(server.desktop().wants_to_quit());
}

#[test]
fn a_locked_session_is_neither_rearranged_nor_ended() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let mut locker = TestClient::connect_trusted(&mut server);
    locker.get_registry();
    locker.roundtrip(&mut server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut server);
    heard(&mut server, &mut b);
    let id = b.id;
    b.c.send(|out| req::focus_workspace(out, id, 3));
    assert_eq!(heard(&mut server, &mut b), []);
    assert_eq!(server.desktop().layout().current_workspace().0, 0);
    b.c.send(|out| req::quit(out, id));
    b.c.roundtrip(&mut server);
    assert!(!server.desktop().wants_to_quit());
}

#[test]
fn only_the_emergency_exit_ends_a_locked_session() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let manager = b.c.bound("ext_session_lock_manager_v1");
    let id = b.id;
    // In one go: the lock holds for what is read along with it.
    b.c.lock(manager);
    b.c.send(|out| req::quit(out, id));
    b.c.roundtrip(&mut server);
    assert!(server.server().locked());
    assert!(!server.desktop().wants_to_quit());
    // Ctrl+Alt+Backspace.
    server.input(Input::Backend(Event::Modifiers(0x0c)));
    server.input(Input::Backend(Event::Key {
        code: key::BACKSPACE,
        pressed: true,
    }));
    assert!(server.desktop().wants_to_quit());
}

/// The locker, as far as asking for the lock.
fn locker(server: &mut EventLoop) -> (TestClient, u32) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let manager = c.bound("ext_session_lock_manager_v1");
    let lock = c.lock(manager);
    c.roundtrip(server);
    (c, lock)
}

/// The covered screen is drawn at the loop's turn and shown a frame later.
fn cover_shown(server: &mut EventLoop) {
    server.turn(Some(Duration::ZERO)).unwrap();
    server.input(Input::Frame);
}

#[test]
fn the_shell_hears_when_the_screen_is_locked_and_unlocked() {
    let mut server = screen();
    let mut b = bar(&mut server);
    heard(&mut server, &mut b);
    let (mut l, lock) = locker(&mut server);
    assert_eq!(heard(&mut server, &mut b), [], "not before it is shown");
    cover_shown(&mut server);
    assert_eq!(
        heard(&mut server, &mut b),
        [Seen::ShellLocked(1), Seen::ShellDone]
    );
    // A shell that comes now hears it with the rest.
    let mut late = bar(&mut server);
    assert!(heard(&mut server, &mut late).contains(&Seen::ShellLocked(1)));
    l.unlock(lock);
    l.roundtrip(&mut server);
    assert_eq!(
        heard(&mut server, &mut b),
        [Seen::ShellLocked(0), Seen::ShellDone]
    );
}

#[test]
fn a_locker_that_dies_leaves_the_shell_told_locked() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let (l, _) = locker(&mut server);
    cover_shown(&mut server);
    heard(&mut server, &mut b);
    drop(l);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(heard(&mut server, &mut b), []);
    // Nor does the next one, taking over.
    let _next = locker(&mut server);
    assert_eq!(heard(&mut server, &mut b), []);
}

#[test]
fn the_shell_can_have_the_screen_locked() {
    let name = format!("shl-{}", std::process::id());
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = screen();
    server.listen(&dir).unwrap();
    let mut b = bar(&mut server);
    let id = b.id;
    b.c.send(|out| req::lock(out, id));
    b.c.roundtrip(&mut server);
    let [started] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    let said: Vec<_> = started.get_args().map(|a| a.to_string_lossy()).collect();
    assert!(said.join(" ").ends_with("/xiq}\" lock"), "{said:?}");
    // With a locker holding the lock, there is no second.
    let _holder = locker(&mut server);
    b.c.send(|out| req::lock(out, id));
    b.c.roundtrip(&mut server);
    assert_eq!(server.spawned().len(), 1);
    // Should it die, one can be asked for, locked as the screen is.
    drop(_holder);
    server.turn(Some(Duration::ZERO)).unwrap();
    b.c.send(|out| req::lock(out, id));
    b.c.roundtrip(&mut server);
    assert_eq!(server.spawned().len(), 2);
}

#[test]
fn a_shell_of_the_first_version_neither_hears_of_the_lock_nor_asks_for_it() {
    let mut server = screen();
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let (global, version) = c.global("xic_shell_v1").unwrap();
    assert_eq!(version, 2);
    let id = c.bind(global, "xic_shell_v1", 1);
    let mut b = Bar { c, id };
    heard(&mut server, &mut b);
    let _locker = locker(&mut server);
    cover_shown(&mut server);
    assert_eq!(heard(&mut server, &mut b), []);
    b.c.send(|out| req::lock(out, id));
    b.c.pump(&mut server);
    let refused = wl_display::error::INVALID_METHOD;
    assert_eq!(b.c.error(), Some((id, refused)));
}
