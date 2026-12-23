//! Opening the windows of before a restart again (SPEC.md, Session): what is
//! started, when, and where each window goes. Every app here is made up.

mod client;

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use client::{Scratch, Seen, Shell, TestClient, Window, scratch, screen};
use layout::{Stand, Width};
use wire::proto::{xdg_toplevel, xdg_wm_base};
use xic::backend::Event;
use xic::config::X11_SETTLE;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::reopen::{LAPSE, SETTLED, Session, end, parse, program, write};
use xic::rules::{Rule, Set};

const WEB: &str = "org.example.web";
const TERM: &str = "org.example.term";

/// A window remembered: its app, process, workspace and column.
type Was<'a> = (&'a str, u32, usize, usize);

struct Run {
    server: EventLoop,
    dir: Scratch,
    clients: Vec<(TestClient, Shell)>,
}

fn tiled(column: usize) -> Stand {
    Stand::Tiled {
        column,
        row: 0,
        width: Width::User(0.25),
        pinned: false,
        share: None,
    }
}

impl Run {
    /// A start of xic with these remembered, the last of each workspace with
    /// its focus and the first's workspace in front; nothing has run yet.
    fn new(windows: &[Was<'_>]) -> Self {
        let run = Run {
            server: screen(),
            dir: scratch("ro"),
            clients: Vec::new(),
        };
        let names: Vec<String> = {
            let layout = run.server.desktop().layout();
            layout
                .workspaces()
                .iter()
                .map(|w| w.name().into())
                .collect()
        };
        let last = |at: usize| !windows[at + 1..].iter().any(|w| w.2 == windows[at].2);
        let session = Session {
            focus: windows.first().map(|w| names[w.2].clone()),
            windows: (0..windows.len())
                .map(|at| xic::reopen::Window {
                    app: windows[at].0.into(),
                    process: windows[at].1,
                    workspace: names[windows[at].2].clone(),
                    stand: tiled(windows[at].3),
                    fullscreen: false,
                    focused: last(at),
                })
                .collect(),
            ..Session::default()
        };
        let mut text = String::new();
        write(&session, &mut text);
        program(99, b"/bin/sh", &mut text);
        end(&mut text);
        std::fs::write(run.file(), text).unwrap();
        run.entry(WEB, "web --new", "Network");
        run.entry(TERM, "term", "System;TerminalEmulator");
        run
    }

    fn file(&self) -> PathBuf {
        self.dir.join("reopen")
    }

    fn entry(&self, id: &str, exec: &str, categories: &str) {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=x\nExec={exec}\nCategories={categories};\n"
        );
        let folder = self.dir.join("applications");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{id}.desktop")), text).unwrap();
    }

    /// The session begins.
    fn begin(&mut self) {
        self.server.listen(&self.dir).unwrap();
        self.server.remember_windows(self.file());
        let folders = vec![self.dir.join("applications")];
        self.server.reopen_windows(folders);
        self.turns();
    }

    fn started(windows: &[Was<'_>]) -> Self {
        let mut run = Self::new(windows);
        run.begin();
        run
    }

    fn turns(&mut self) {
        for _ in 0..3 {
            self.server.turn(Some(Duration::ZERO)).unwrap();
        }
    }

    fn pass(&mut self, time: Duration) {
        self.server.advance(time);
        self.turns();
    }

    /// What was started, with the start each was told it is.
    fn starts(&self) -> Vec<(String, Option<String>)> {
        let said = |c: &Command| {
            let words = c.get_args().skip(3).map(OsStr::to_string_lossy);
            let words: Vec<_> = words.collect();
            (words.join(" "), value(c, "XIC_REOPENED"))
        };
        self.server.spawned().iter().map(said).collect()
    }

    /// A program connects, by this start if one is given.
    fn connect(&mut self, start: Option<u32>) -> usize {
        let mut c = TestClient::connect(&mut self.server);
        if let Some(start) = start {
            self.server.input(Input::Started(c.id, start));
        }
        c.get_registry();
        c.roundtrip(&mut self.server);
        let shell = c.shell();
        c.roundtrip(&mut self.server);
        self.clients.push((c, shell));
        self.clients.len() - 1
    }

    fn open(&mut self, client: usize, app: &str, parent: Option<Window>) -> Window {
        let (c, shell) = &mut self.clients[client];
        let (shell, server) = (*shell, &mut self.server);
        let window = c.unmapped(shell);
        c.send(|out| {
            if let Some(parent) = parent {
                xdg_toplevel::req::set_parent(out, window.toplevel, Some(parent.toplevel))?;
            }
            xdg_toplevel::req::set_app_id(out, window.toplevel, app)
        });
        c.commit(window.surface);
        c.pump(server);
        c.acknowledge(window.xdg);
        let buffer = c.buffer(shell.graphics);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        answer(c, shell);
        c.roundtrip(server);
        window
    }

    /// Each window's workspace and column, in the order of the workspaces.
    fn places(&self) -> Vec<(usize, usize)> {
        let seats = self.server.desktop().layout().seats();
        let places = seats.filter_map(|(_, seat)| match seat.stand {
            Stand::Tiled { column, .. } => Some((seat.workspace.0, column)),
            _ => None,
        });
        places.collect()
    }

    fn in_front(&self) -> usize {
        self.server.desktop().layout().current_workspace().0
    }

    fn coming(&self) -> bool {
        self.server.desktop().returning().is_some()
    }

    fn remembered(&self) -> Session {
        parse(&std::fs::read_to_string(self.file()).unwrap()).unwrap()
    }
}

fn value(command: &Command, name: &str) -> Option<String> {
    let mut all = command.get_envs();
    let (_, value) = all.find(|(k, _)| *k == OsStr::new(name))?;
    Some(value?.to_string_lossy().into_owned())
}

fn answer(c: &mut TestClient, shell: Shell) {
    let pings = c.seen.iter().filter_map(|s| match s {
        Seen::Ping(serial) => Some(*serial),
        _ => None,
    });
    for serial in pings.collect::<Vec<_>>() {
        c.send(|out| xdg_wm_base::req::pong(out, shell.base, serial));
    }
}

fn start(command: &str, number: u32) -> (String, Option<String>) {
    (command.to_owned(), Some(number.to_string()))
}

#[test]
fn accepts_a_session_without_a_lock_at_its_first_turn() {
    let run = Run::started(&[(WEB, 1, 2, 0), (WEB, 1, 2, 1), (TERM, 2, 1, 0)]);
    assert_eq!(run.starts(), [start("web --new", 0), start("term", 1)]);
    assert_eq!(run.in_front(), 2, "its workspace is in front before it is");
    let started = &run.server.spawned()[0];
    assert!(value(started, "WAYLAND_DISPLAY").is_some());
    assert_eq!(value(started, "XDG_ACTIVATION_TOKEN"), None);
}

#[test]
fn rejects_starting_anything_until_the_first_unlock() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    run.server.cover();
    run.begin();
    assert_eq!(run.starts(), []);
    let mut c = TestClient::connect_trusted(&mut run.server);
    c.get_registry();
    c.roundtrip(&mut run.server);
    let shell = c.shell();
    let (manager, output) = (c.bound("ext_session_lock_manager_v1"), c.bound("wl_output"));
    let lock = c.lock(manager);
    let surface = c.surface(shell.graphics);
    let cover = c.lock_surface(lock, surface, output);
    c.roundtrip(&mut run.server);
    let (serial, size) = c.cover(cover);
    c.ack_cover(cover, serial);
    let buffer = c.painted(shell.graphics, size, 0);
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(&mut run.server);
    run.server.input(Input::Frame);
    run.turns();
    c.roundtrip(&mut run.server);
    assert_eq!(run.starts(), []);
    c.unlock(lock);
    c.roundtrip(&mut run.server);
    run.turns();
    assert_eq!(run.starts(), [start("web --new", 0)]);
}

#[test]
fn a_terminals_windows_get_a_start_and_their_own_place_each_also_of_one_process() {
    let mut run = Run::started(&[(TERM, 1, 0, 0), (TERM, 1, 0, 1), (TERM, 1, 3, 0)]);
    assert_eq!(run.starts(), [0, 1, 2].map(|n| start("term", n)));
    // The last is there first.
    for (start, places) in [
        (2, vec![(3, 0)]),
        (1, vec![(0, 0), (3, 0)]),
        (0, vec![(0, 0), (0, 1), (3, 0)]),
    ] {
        let c = run.connect(Some(start));
        run.open(c, TERM, None);
        assert_eq!(run.places(), places);
    }
    let layout = run.server.desktop().layout();
    let widths = layout.seats().map(|(_, seat)| seat.stand);
    let kept = |s: Stand| matches!(s, Stand::Tiled { width: Width::User(w), .. } if w == 0.25);
    assert!(widths.into_iter().all(kept), "at the size it had");
}

#[test]
fn the_focus_is_as_it_was_whichever_comes_last() {
    let mut run = Run::started(&[(WEB, 1, 0, 0), (WEB, 1, 0, 1), (TERM, 2, 4, 0)]);
    let web = run.connect(Some(0));
    run.open(web, WEB, None);
    let first = run.server.desktop().layout().focus();
    run.open(web, WEB, None);
    let second = run.server.desktop().layout().focus();
    assert_ne!(first, second, "the second had it");
    let term = run.connect(Some(1));
    run.open(term, TERM, None);
    assert_eq!(run.server.desktop().layout().focus(), second);
    assert_eq!(run.in_front(), 0);
}

#[test]
fn a_user_who_has_pressed_something_keeps_the_focus() {
    let mut run = Run::started(&[(WEB, 1, 0, 0), (TERM, 2, 0, 1)]);
    let web = run.connect(Some(0));
    run.open(web, WEB, None);
    let before = run.server.desktop().layout().focus();
    for pressed in [true, false] {
        let code = key::H;
        run.server
            .input(Input::Backend(Event::Key { code, pressed }));
    }
    let term = run.connect(Some(1));
    run.open(term, TERM, None);
    assert_eq!(run.places(), [(0, 0), (0, 1)]);
    assert_eq!(run.server.desktop().layout().focus(), before);
}

#[test]
fn rejects_places_for_dialogs_other_apps_and_what_a_rule_leaves_out() {
    const RULES: &[Rule] = &[Rule {
        app_id: Some(TERM),
        set: Set {
            reopen: Some(false),
            ..Set::NONE
        },
        ..Rule::ANY
    }];
    let mut run = Run::started(&[(TERM, 1, 5, 0), (WEB, 2, 6, 0), (WEB, 2, 6, 1)]);
    run.server.use_rules(RULES);
    let c = run.connect(Some(0));
    run.open(c, TERM, None);
    run.open(c, "org.example.other", None);
    assert!(run.places().iter().all(|p| p.0 == run.in_front()));
    let web = run.connect(None);
    let window = run.open(web, WEB, None);
    run.open(web, WEB, Some(window));
    let there = run.places().iter().filter(|p| p.0 == 6).count();
    assert_eq!(there, 1, "the dialog took no place");
}

#[test]
fn an_x11_window_comes_back_without_the_keyboard() {
    let mut run = Run::new(&[(WEB, 1, 0, 0), ("Tool", 7, 3, 0)]);
    run.entry("tool", "tool", "Utility");
    run.begin();
    let web = run.connect(Some(0));
    run.open(web, WEB, None);
    let before = run.server.desktop().layout().focus();
    let x11 = run.connect(None);
    let id = run.clients[x11].0.id;
    run.server.stands_for_many(id);
    run.open(x11, "Tool", None);
    run.pass(X11_SETTLE);
    assert_eq!(run.places(), [(0, 0), (3, 0)]);
    assert_eq!(run.in_front(), 0);
    assert_eq!(run.server.desktop().layout().focus(), before);
}

#[test]
fn a_few_start_at_once_and_the_rest_as_those_come() {
    let windows: Vec<Was<'_>> = (0..6).map(|n| (TERM, n, 0, n as usize)).collect();
    let mut run = Run::started(&windows);
    assert_eq!(run.starts().len(), 4);
    let c = run.connect(Some(2));
    run.open(c, TERM, None);
    run.turns();
    assert_eq!(run.starts().len(), 5);
    run.pass(Duration::from_secs(3));
    assert_eq!(run.starts().len(), 6, "the others had their time");
}

#[test]
fn the_old_file_stays_until_all_are_back_and_is_then_kept_up() {
    let mut run = Run::started(&[(WEB, 1, 0, 0), (WEB, 1, 0, 1)]);
    let web = run.connect(Some(0));
    run.open(web, WEB, None);
    run.pass(Duration::from_secs(20));
    assert_eq!(run.remembered().windows.len(), 2);
    run.open(web, WEB, None);
    run.pass(SETTLED);
    assert!(!run.coming());
    run.open(web, "org.example.new", None);
    run.pass(Duration::from_secs(5));
    // What is being written is waited for.
    run.server.input(Input::Backend(Event::Closed));
    run.server.run().unwrap();
    assert_eq!(run.remembered().windows.len(), 3);
}

#[test]
fn places_nobody_comes_for_lapse_and_nothing_wakes_the_loop_after() {
    let mut run = Run::started(&[(WEB, 1, 3, 0)]);
    run.pass(LAPSE - Duration::from_secs(1));
    assert!(run.coming());
    run.pass(Duration::from_secs(1));
    assert!(!run.coming());
    run.pass(Duration::from_secs(5));
    assert_eq!(run.server.sleep_limit(), None);
    let c = run.connect(Some(0));
    run.open(c, WEB, None);
    assert_eq!(run.places(), [(0, 0)].map(|_| (run.in_front(), 0)));
}

#[test]
fn a_quit_while_they_come_leaves_the_file_as_it_was() {
    let mut run = Run::started(&[(WEB, 1, 0, 0), (TERM, 2, 1, 0)]);
    let c = run.connect(Some(0));
    run.open(c, WEB, None);
    run.server.input(Input::Backend(Event::Closed));
    run.server.run().unwrap();
    assert_eq!(run.remembered().windows.len(), 2);
}

#[test]
fn rejects_a_damaged_file_and_accepts_none() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    std::fs::write(run.file(), "xic-reopen 1\nwindow").unwrap();
    run.begin();
    assert_eq!(run.starts(), []);
    let mut run = Run::new(&[]);
    std::fs::remove_file(run.file()).unwrap();
    run.begin();
    assert!(!run.coming() && run.starts().is_empty());
}

#[test]
fn a_recording_brings_the_windows_back_the_same() {
    let mut run = Run::new(&[(TERM, 1, 0, 0), (TERM, 1, 2, 0)]);
    let path = run.dir.join("run.xicrec");
    // From nothing: the monitor comes again, now recorded.
    run.server = EventLoop::headless(xic::server::Settings::default());
    run.server.record_to(&path).unwrap();
    let size = layout::Size { w: 2560, h: 1600 };
    run.server.input(Input::Backend(Event::Resized(size)));
    run.begin();
    for start in [1, 0] {
        let c = run.connect(Some(start));
        run.open(c, TERM, None);
    }
    assert_eq!(run.places(), [(0, 0), (2, 0)]);
    let file = std::fs::read(&path).unwrap();
    let again = xic::record::replay(&file, xic::server::Settings::default(), None).unwrap();
    let (was, is) = (run.server.desktop(), again.server.desktop());
    assert_eq!(is.layout().dump(), was.layout().dump());
}

/// Not a test of its own but the program the next one starts: it connects as
/// any app would and stays until xic is gone.
#[test]
fn stand_in() {
    let var = std::env::var_os;
    let (Some(_), Some(display), Some(directory)) = (
        var("XIC_REOPENED"),
        var("WAYLAND_DISPLAY"),
        var("XIC_TEST_DIR"),
    ) else {
        return;
    };
    let mut socket = UnixStream::connect(PathBuf::from(directory).join(display)).unwrap();
    let limit = Some(Duration::from_secs(2));
    socket.set_read_timeout(limit).unwrap();
    let _ = socket.read(&mut [0]);
}

#[test]
fn programs_really_started_are_known_by_the_start_they_were_given() {
    let mut run = Run::new(&[(TERM, 1, 0, 0), (TERM, 1, 1, 0)]);
    let own = std::env::current_exe().unwrap();
    let exec = format!("\"{}\" --exact stand_in", own.display());
    run.entry(TERM, &exec, "TerminalEmulator");
    run.begin();
    // Kept, not run, by a headless xic: run here as they are.
    let dir = run.dir.to_path_buf();
    let mut found = Vec::new();
    for command in run.server.spawned() {
        let mut again = Command::new(command.get_program());
        again.args(command.get_args()).env("XIC_TEST_DIR", &dir);
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => again.env(name, value),
                None => again.env_remove(name),
            };
        }
        assert!(again.status().unwrap().success());
    }
    let since = std::time::Instant::now();
    while found.len() < 2 {
        assert!(since.elapsed() < Duration::from_secs(2), "{found:?}");
        run.server.turn(Some(Duration::from_millis(100))).unwrap();
        let clients = run.server.server().clients();
        found = clients.filter_map(|(_, c)| c.resources.start).collect();
    }
    found.sort_unstable();
    assert_eq!(found, [0, 1]);
}
