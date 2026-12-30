//! When windows are not opened again (SPEC.md, Session): after a start that
//! failed over them, with the setting off, and when the user says so.

mod before;
mod client;

use std::time::Duration;

use before::{Run, TERM, WEB, start};
use xic::backend::Event;
use xic::backend::state_file::{kept, trying};
use xic::control::Request;
use xic::event_loop::Input;
use xic::reopen::TRIAL;

const LOGO: u32 = 0x40;

/// Two windows are being opened again, and the note says so.
fn tried() -> Run {
    let mut run = Run::started(&[(WEB, 1, 0, 0), (TERM, 2, 1, 0)]);
    run.until(|run| trying(&run.file()).exists());
    assert!(!run.file().exists());
    run
}

/// The next start after one that failed over the windows.
fn failed() -> Run {
    let mut run = tried();
    run.pass(TRIAL - Duration::from_secs(1));
    run.next();
    run.begin();
    run
}

fn set(run: &mut Run, value: &str) {
    let (key, value) = ("reopen".into(), value.into());
    assert_eq!(run.ask(&Request::Set { key, value }), Ok(String::new()));
}

fn notes(run: &Run) -> usize {
    let file = run.file();
    let all = [file.clone(), trying(&file), kept(&file)];
    all.iter().filter(|f| f.exists()).count()
}

#[test]
fn accepts_a_failure_after_the_trial_as_a_restart() {
    let mut run = tried();
    run.pass(TRIAL);
    run.until(|run| run.file().exists());
    run.next();
    run.begin();
    assert_eq!(run.starts(), [start("web --new", 0), start("term", 1)]);
}

#[test]
fn rejects_opening_them_after_a_failure_during_it_but_only_once() {
    let mut run = failed();
    assert_eq!(run.starts(), []);
    assert!(kept(&run.file()).exists());
    let web = run.connect(None);
    run.open(web, WEB, None);
    run.quit();
    run.next();
    run.begin();
    assert_eq!(run.starts(), [start("web --new", 0)]);
    assert!(!kept(&run.file()).exists());
}

#[test]
fn accepts_a_quit_during_the_trial_as_no_failure() {
    let mut run = tried();
    run.quit();
    assert!(!trying(&run.file()).exists());
    run.next();
    run.begin();
    assert_eq!(run.starts().len(), 2);
}

#[test]
fn what_a_failed_start_left_closed_opens_when_asked_for() {
    let mut run = failed();
    assert_eq!(run.ask(&Request::Reopen), Ok(String::new()));
    run.turns();
    assert_eq!(run.starts().len(), 2);
    assert!(run.ask(&Request::Reopen).is_err(), "they are coming");
    // Tried again, and it may fail again.
    run.until(|run| trying(&run.file()).exists());
    assert_eq!(notes(&run), 1);
}

#[test]
fn nothing_starts_before_a_failure_over_it_would_be_known() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    run.begin();
    assert_eq!(run.starts().len(), 1);
    assert!(trying(&run.file()).exists() && !run.file().exists());
}

#[test]
fn the_note_is_of_the_windows_now_after_those_asked_for_never_came() {
    let mut run = failed();
    let c = run.connect(None);
    run.open(c, "org.example.now", None);
    let now = |run: &Run| {
        let noted = run.noted(&run.file());
        noted.is_some_and(|s| s.windows.len() == 1 && s.windows[0].app == "org.example.now")
    };
    run.until_later(now);
    run.ask(&Request::Reopen).unwrap();
    run.turns();
    run.pass(TRIAL * 3);
    run.until(|run| !trying(&run.file()).exists());
    run.until_later(now);
}

#[test]
fn rejects_being_asked_with_nothing_kept_and_while_locked() {
    let mut run = Run::started(&[]);
    run.pass(TRIAL * 3);
    let said = run.ask(&Request::Reopen).unwrap_err();
    assert!(said.contains("no windows"), "{said}");
    let mut run = failed();
    run.server.cover();
    for request in [Request::Reopen, Request::ReopenSkip] {
        assert_eq!(run.ask(&request), Err("the screen is locked".into()));
    }
    assert_eq!(run.starts(), []);
    assert!(kept(&run.file()).exists());
}

#[test]
fn a_skip_leaves_nothing_for_the_next_start() {
    let mut run = tried();
    assert_eq!(run.ask(&Request::ReopenSkip), Ok(String::new()));
    let web = run.connect(None);
    run.open(web, WEB, None);
    run.pass(TRIAL * 3);
    run.quit();
    assert_eq!(notes(&run), 0);
}

#[test]
fn switched_off_the_note_is_gone_and_on_again_it_is_kept_up() {
    let mut run = tried();
    let web = run.connect(None);
    run.open(web, WEB, None);
    set(&mut run, "off");
    run.until(|run| notes(run) == 0);
    run.open(web, WEB, None);
    run.pass(Duration::from_secs(60));
    assert_eq!(run.server.sleep_limit(), None);
    assert_eq!(notes(&run), 0);
    assert!(run.ask(&Request::Reopen).is_err());
    set(&mut run, "on");
    run.until_later(|run| run.file().exists());
    assert_eq!(run.remembered().windows.len(), 2);
}

/// As `xic set` lists it.
fn setting(run: &Run) -> String {
    let all = run.server.desktop().settings();
    let mut lines = all.lines().filter_map(|l| l.strip_prefix("reopen "));
    let line = lines.next().unwrap();
    line.split(' ').next().unwrap().to_owned()
}

#[test]
fn a_note_says_that_it_was_on_before_the_shell_can() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    assert_eq!(setting(&run), "off");
    run.begin();
    assert_eq!(setting(&run), "on");
    assert_eq!(run.starts(), [start("web --new", 0)]);
    // So does one that a start failed over.
    assert_eq!(setting(&failed()), "on");
}

#[test]
fn rejects_a_note_from_when_nobody_had_to_ask_for_it() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    let text = std::fs::read_to_string(run.file()).unwrap();
    let old = text.replace("xic-reopen 2", "xic-reopen 1");
    assert_ne!(old, text);
    std::fs::write(run.file(), old).unwrap();
    run.begin();
    assert_eq!((run.starts(), setting(&run)), (vec![], "off".into()));
    run.until(|run| notes(run) == 0);
    assert_eq!(run.server.sleep_limit(), None);
}

#[test]
fn a_quit_with_it_off_leaves_nothing() {
    let mut run = tried();
    set(&mut run, "off");
    let web = run.connect(None);
    run.open(web, WEB, None);
    run.quit();
    assert_eq!(notes(&run), 0);
}

#[test]
fn accepts_mod_held_at_the_start_as_a_start_without_them() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    run.server.input(Input::Backend(Event::Modifiers(LOGO)));
    run.begin();
    assert_eq!(run.starts(), []);
    run.until(|run| kept(&run.file()).exists());
    assert!(!run.file().exists());
    // Still there to be asked for, Mod held or not.
    assert_eq!(run.ask(&Request::Reopen), Ok(String::new()));
    run.turns();
    assert_eq!(run.starts(), [start("web --new", 0)]);
}

#[test]
fn rejects_other_modifiers_as_a_wish_for_none() {
    let mut run = Run::new(&[(WEB, 1, 0, 0)]);
    let shift = 1;
    run.server.input(Input::Backend(Event::Modifiers(shift)));
    run.begin();
    assert_eq!(run.starts(), [start("web --new", 0)]);
}
