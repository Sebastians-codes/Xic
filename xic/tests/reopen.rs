//! Remembering the open windows for the next start (SPEC.md, Session): what
//! is written, when, and what is left out.

mod client;

use std::path::PathBuf;
use std::time::Duration;

use client::{Scratch, Seen, Shell, TestClient, Window, scratch, screen};
use layout::Stand;
use wire::proto::{xdg_toplevel, xdg_wm_base};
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
        let (c, server) = (&mut self.client, &mut self.server);
        let window = c.unmapped(self.shell);
        c.send(|out| {
            xdg_toplevel::req::set_title(out, window.toplevel, "a private title")?;
            if let Some(parent) = parent {
                xdg_toplevel::req::set_parent(out, window.toplevel, Some(parent.toplevel))?;
            }
            xdg_toplevel::req::set_app_id(out, window.toplevel, app)
        });
        c.commit(window.surface);
        c.pump(server);
        c.acknowledge(window.xdg);
        let buffer = c.buffer(self.shell.graphics);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        answer(c, self.shell);
        c.roundtrip(server);
        window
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
