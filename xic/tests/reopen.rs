//! Remembering the open windows for the next start (SPEC.md, Session): what
//! is written, when, and what is left out.

mod client;

use std::path::PathBuf;
use std::time::Duration;

use client::{Scratch, Seen, Shell, TestClient, Window, scratch, screen};
use layout::Stand;
use wire::proto::{Iface, xdg_dialog_v1, xdg_toplevel, xdg_wm_base, xdg_wm_dialog_v1};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::reopen::{LONGEST_APP, Session, parse};
use xic::rules::{Rule, Set};

struct Run {
    server: EventLoop,
    client: TestClient,
    shell: Shell,
    file: PathBuf,
    _dir: Scratch,
}

impl Run {
    fn new() -> Self {
        Self::with(TestClient::connect)
    }

    fn with(connect: fn(&mut EventLoop) -> TestClient) -> Self {
        let dir = scratch("reopen");
        let file = dir.join("reopen");
        let mut server = screen();
        server.remember_windows(file.clone());
        server.input(Input::Set {
            key: "reopen".into(),
            value: "on".into(),
        });
        let mut client = connect(&mut server);
        client.get_registry();
        client.roundtrip(&mut server);
        let shell = client.shell();
        client.roundtrip(&mut server);
        Run {
            server,
            client,
            shell,
            file,
            _dir: dir,
        }
    }

    fn open(&mut self, app: &str, parent: Option<Window>) -> Window {
        let window = self.named(app, parent);
        self.show(window);
        window
    }

    /// Not shown yet.
    fn named(&mut self, app: &str, parent: Option<Window>) -> Window {
        let c = &mut self.client;
        let window = c.unmapped(self.shell);
        c.send(|out| {
            xdg_toplevel::req::set_title(out, window.toplevel, "a private title")?;
            if let Some(parent) = parent {
                xdg_toplevel::req::set_parent(out, window.toplevel, Some(parent.toplevel))?;
            }
            xdg_toplevel::req::set_app_id(out, window.toplevel, app)
        });
        window
    }

    fn show(&mut self, window: Window) {
        let (c, server) = (&mut self.client, &mut self.server);
        c.commit(window.surface);
        c.pump(server);
        c.acknowledge(window.xdg);
        let buffer = c.buffer(self.shell.graphics);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        answer(c, self.shell);
        c.roundtrip(server);
    }

    /// The window's dialog object, saying whether it is modal as GTK 4 does
    /// for every window it has.
    fn dialog(&mut self, window: Window, modal: bool) -> u32 {
        let from = self.client.bound("xdg_wm_dialog_v1");
        let id = self.client.new_object(Iface::XdgDialogV1);
        self.client
            .send(|out| xdg_wm_dialog_v1::req::get_xdg_dialog(out, from, id, window.toplevel));
        self.say_modal(id, modal);
        id
    }

    fn say_modal(&mut self, dialog: u32, modal: bool) {
        self.client.send(|out| match modal {
            true => xdg_dialog_v1::req::set_modal(out, dialog),
            false => xdg_dialog_v1::req::unset_modal(out, dialog),
        });
        self.client.roundtrip(&mut self.server);
    }

    /// What changed is written, and then these are the apps in the file.
    #[track_caller]
    fn writes(&mut self, expected: &[&str]) {
        assert!(self.server.sleep_limit().is_some(), "something to write");
        self.pass(5);
        let mut found = Vec::new();
        // By a thread, some moments later.
        for _ in 0..400 {
            let text = std::fs::read_to_string(&self.file).unwrap_or_default();
            found = parse(&text).map_or(Vec::new(), |s| {
                s.windows.into_iter().map(|w| w.app).collect()
            });
            if found == expected {
                return;
            }
            // One still being written holds the next up for a while.
            if self.server.sleep_limit().is_some() {
                self.pass(5);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{found:?} instead of {expected:?}");
    }

    /// Lets this much time pass, and the loop have its turn.
    fn pass(&mut self, seconds: u64) {
        self.server.advance(Duration::from_secs(seconds));
        self.server.turn(Some(Duration::ZERO)).unwrap();
    }

    /// Ends in order, which waits for what is being written.
    fn quit(mut self) -> (Option<String>, Scratch) {
        self.server.input(Input::Backend(Event::Closed));
        self.server.run().unwrap();
        (std::fs::read_to_string(&self.file).ok(), self._dir)
    }

    fn session(self) -> Session {
        parse(&self.quit().0.expect("a file")).unwrap()
    }
}

/// Answers every ping, so that nothing waits for that.
fn answer(c: &mut TestClient, shell: Shell) {
    let pings = c.seen.iter().filter_map(|s| match s {
        Seen::Ping(serial) => Some(*serial),
        _ => None,
    });
    for serial in pings.collect::<Vec<_>>() {
        c.send(|out| xdg_wm_base::req::pong(out, shell.base, serial));
    }
}

fn apps(session: &Session) -> Vec<&str> {
    session.windows.iter().map(|w| w.app.as_str()).collect()
}

#[test]
fn a_quit_in_order_leaves_the_windows_with_their_places_and_no_titles() {
    let mut run = Run::new();
    run.open("org.example.one", None);
    run.open("org.example.two", None);
    let (text, _dir) = run.quit();
    let text = text.expect("a file");
    assert!(!text.contains("private"), "{text}");
    let session = parse(&text).unwrap();
    assert_eq!(apps(&session), ["org.example.one", "org.example.two"]);
    let [one, two] = &session.windows[..] else {
        panic!("{session:?}");
    };
    assert!(matches!(one.stand, Stand::Tiled { column: 0, .. }));
    assert!(matches!(two.stand, Stand::Tiled { column: 1, .. }));
    assert!(two.focused && !one.focused);
    assert_eq!(one.process, two.process, "of one process");
    assert_eq!(session.focus.as_ref(), Some(&one.workspace));
    assert_eq!(session.shown.len(), 1);
}

#[test]
fn a_change_is_written_after_a_while_and_then_nothing_wakes_the_loop() {
    let mut run = Run::new();
    run.open("org.example.one", None);
    run.pass(4);
    assert!(
        run.server
            .sleep_limit()
            .is_some_and(|w| w <= Duration::from_secs(1))
    );
    run.pass(1);
    assert_eq!(run.server.sleep_limit(), None);
    let text = run.quit().0.expect("written");
    assert_eq!(apps(&parse(&text).unwrap()), ["org.example.one"]);
}

#[test]
fn accepts_no_file_named_and_waits_for_nothing() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    c.open_window(&mut server, shell);
    answer(&mut c, shell);
    c.roundtrip(&mut server);
    assert_eq!(server.sleep_limit(), None);
}

#[test]
fn rejects_noting_windows_that_nobody_asked_to_have_back() {
    let dir = scratch("reopen");
    let file = dir.join("reopen");
    let mut server = screen();
    server.remember_windows(file.clone());
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    c.open_window(&mut server, shell);
    answer(&mut c, shell);
    c.roundtrip(&mut server);
    assert_eq!(server.sleep_limit(), None);
    server.input(Input::Backend(Event::Closed));
    server.run().unwrap();
    assert!(!file.exists());
}

#[test]
fn rejects_apps_closing_just_before_the_end_as_the_user_s_doing() {
    let mut run = Run::new();
    let one = run.open("org.example.one", None);
    run.open("org.example.two", None);
    run.pass(5);
    run.client.destroy_toplevel(one);
    run.client.roundtrip(&mut run.server);
    run.pass(9);
    let limit = run.server.sleep_limit().expect("waits still");
    assert!(limit <= Duration::from_secs(1), "{limit:?}");
    // The user quits: then it is as they left it.
    assert_eq!(apps(&run.session()), ["org.example.two"]);
}

#[test]
fn rejects_windows_over_others_games_and_what_a_rule_leaves_out() {
    const RULES: &[Rule] = &[
        Rule {
            app_id: Some("org.example.never"),
            set: Set {
                reopen: Some(false),
                ..Set::NONE
            },
            ..Rule::ANY
        },
        Rule {
            app_id: Some("org.example.game"),
            set: Set {
                game: Some(true),
                ..Set::NONE
            },
            ..Rule::ANY
        },
    ];
    let mut run = Run::new();
    run.server.use_rules(RULES);
    let one = run.open("org.example.one", None);
    run.open("org.example.dialog", Some(one));
    run.open("org.example.never", None);
    run.open("org.example.game", None);
    run.open("", None);
    run.open(&"a".repeat(LONGEST_APP + 1), None);
    assert_eq!(apps(&run.session()), ["org.example.one"]);
}

#[test]
fn rejects_the_windows_of_programs_xic_starts_itself() {
    let mut run = Run::with(TestClient::connect_trusted);
    run.open("org.example.shell", None);
    assert_eq!(run.session().windows, []);
}

#[test]
fn accepts_a_window_with_a_dialog_object_that_is_not_modal() {
    let mut run = Run::new();
    let one = run.named("org.example.gtk", None);
    run.dialog(one, false);
    run.show(one);
    let two = run.named("org.example.modal", None);
    run.dialog(two, true);
    run.show(two);
    let three = run.named("org.example.over", Some(one));
    run.dialog(three, false);
    run.show(three);
    assert_eq!(apps(&run.session()), ["org.example.gtk"]);
}

#[test]
fn a_window_modal_for_a_while_is_left_out_only_that_long() {
    let mut run = Run::new();
    let one = run.named("org.example.one", None);
    let dialog = run.dialog(one, false);
    run.show(one);
    run.writes(&["org.example.one"]);
    run.say_modal(dialog, true);
    run.writes(&[]);
    run.say_modal(dialog, false);
    run.writes(&["org.example.one"]);
    // Saying the same again is no change.
    run.say_modal(dialog, false);
    assert_eq!(run.server.sleep_limit(), None);
}

#[test]
fn a_parent_and_an_app_id_named_late_are_written_down() {
    let mut run = Run::new();
    let one = run.open("org.example.one", None);
    let two = run.open("", None);
    run.writes(&["org.example.one"]);
    let name = |run: &mut Run, app: &str| {
        run.client
            .send(|out| xdg_toplevel::req::set_app_id(out, two.toplevel, app));
        run.client.roundtrip(&mut run.server);
    };
    name(&mut run, "org.example.two");
    run.writes(&["org.example.one", "org.example.two"]);
    let over = |run: &mut Run, parent: Option<u32>| {
        run.client
            .send(|out| xdg_toplevel::req::set_parent(out, two.toplevel, parent));
        run.client.roundtrip(&mut run.server);
    };
    over(&mut run, Some(one.toplevel));
    run.writes(&["org.example.one"]);
    over(&mut run, None);
    run.writes(&["org.example.one", "org.example.two"]);
}

#[test]
fn accepts_a_window_whose_parent_is_gone() {
    let mut run = Run::new();
    let splash = run.open("org.example.splash", None);
    run.open("org.example.main", Some(splash));
    run.client.destroy_toplevel(splash);
    run.client.roundtrip(&mut run.server);
    assert_eq!(apps(&run.session()), ["org.example.main"]);
}
