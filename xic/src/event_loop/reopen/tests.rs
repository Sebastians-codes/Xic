use super::*;
use crate::scratch::Scratch;
use crate::server::Settings;

/// With a change not yet written down.
fn changed(file: PathBuf) -> EventLoop {
    let mut event_loop = EventLoop::headless(Settings::default());
    event_loop.remember_windows(file);
    event_loop.input(Input::Set {
        key: "reopen".into(),
        value: "on".into(),
    });
    event_loop.reopening.due.changed(event_loop.now(), false);
    event_loop
}

#[test]
fn accepts_a_last_note_at_a_quit() {
    let dir = Scratch::beside_the_tests("reopen");
    changed(dir.join("note")).last_note();
    assert!(dir.join("note").exists());
}

#[test]
fn rejects_a_last_note_after_a_signal_and_after_a_failure() {
    let dir = Scratch::beside_the_tests("reopen");
    let mut signalled = changed(dir.join("note"));
    signalled.keep_note();
    signalled.last_note();
    let mut failed = changed(dir.join("note"));
    failed.fail(std::io::Error::other("a test"));
    failed.last_note();
    assert!(!dir.join("note").exists());
}

/// Its windows are being opened again.
fn trying(file: &std::path::Path) -> EventLoop {
    std::fs::write(state_file::trying(file), "before").unwrap();
    let mut event_loop = changed(file.to_owned());
    event_loop.reopening.phase = Phase::Coming {
        starts: Starts::default(),
        trial: Some(TRIAL),
    };
    event_loop
}

#[test]
fn accepts_a_signal_during_the_trial_as_no_failure() {
    let dir = Scratch::beside_the_tests("reopen");
    let file = dir.join("note");
    let mut signalled = trying(&file);
    signalled.keep_note();
    signalled.last_note();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");
}

#[test]
fn rejects_an_error_during_the_trial_as_a_quit() {
    let dir = Scratch::beside_the_tests("reopen");
    let file = dir.join("note");
    let mut failed = trying(&file);
    failed.fail(std::io::Error::other("a test"));
    failed.last_note();
    assert!(!file.exists() && state_file::trying(&file).exists());
}
