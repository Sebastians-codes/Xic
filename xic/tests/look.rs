//! The look a run of the xic binary starts with. The library begins plain, so
//! that tests and replays say for themselves what they want.

use xic::event_loop::EventLoop;
use xic::server::Settings;

fn has(server: &EventLoop, key: &str, value: &str) -> bool {
    let line = format!("{key} {value}    (");
    server
        .desktop()
        .settings()
        .lines()
        .any(|l| l.starts_with(&line))
}

const STARTS: [(&str, &str); 7] = [
    ("gaps", "8"),
    ("corner-radius", "20"),
    ("layer-corner-radius", "20"),
    ("blur", "on"),
    ("active-opacity", "1"),
    ("inactive-opacity", "1"),
    ("animations", "on"),
];

#[test]
fn a_run_starts_with_the_users_look() {
    let mut server = EventLoop::headless(Settings::default());
    server.start_look();
    for (key, value) in STARTS {
        assert!(
            has(&server, key, value),
            "{key}: {}",
            server.desktop().settings()
        );
    }
}

#[test]
fn the_library_itself_begins_plain() {
    let server = EventLoop::headless(Settings::default());
    for (key, value) in [("gaps", "4"), ("corner-radius", "0"), ("animations", "off")] {
        assert!(
            has(&server, key, value),
            "{key}: {}",
            server.desktop().settings()
        );
    }
}
