use std::cell::RefCell;
use std::io::Write;
use std::os::unix::net::UnixStream;

use wire::conn::Conn;

use super::*;
use crate::server::{Settings, Trust};

/// The entries a source adds to the poll set now.
fn watched(event_loop: &mut EventLoop, source: &Source) -> usize {
    event_loop.polled.clear();
    (source.watch)(event_loop);
    event_loop.polled.len()
}

fn with_client() -> (EventLoop, UnixStream) {
    let mut event_loop = EventLoop::headless(Settings::default());
    let (ours, theirs) = UnixStream::pair().unwrap();
    let conn = Conn::new(theirs, 4096).unwrap();
    event_loop.input(Input::Connected(Box::new(conn), Trust::Untrusted));
    (event_loop, ours)
}

#[test]
fn a_source_that_is_off_watches_nothing_and_asks_for_no_turn() {
    let mut idle = EventLoop::headless(Settings::default());
    for source in &SOURCES {
        assert_eq!(watched(&mut idle, source), 0);
        assert_eq!((source.due)(&idle), None);
    }
}

#[test]
fn each_source_watches_only_its_own_sockets() {
    let (mut event_loop, _client) = with_client();
    assert_eq!(watched(&mut event_loop, &CLIENTS), 1);
    for source in [&GPU, &HOST, &HELD, &TIMERS, &LISTENER] {
        assert_eq!(watched(&mut event_loop, source), 0);
    }
}

thread_local! {
    /// Which of the two test sources were given a turn, with their entries.
    static TURNS: RefCell<Vec<(u8, Range<usize>)>> = const { RefCell::new(Vec::new()) };
}

fn turns() -> Vec<(u8, Range<usize>)> {
    TURNS.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

fn note(which: u8, entries: Range<usize>) {
    TURNS.with(|t| t.borrow_mut().push((which, entries)));
}

/// A source of sockets, and one with none that is due at once.
fn table() -> [Source; 3] {
    [
        Source {
            inputs_only: false,
            closes: true,
            watch: CLIENTS.watch,
            due: never,
            ready: |_, entries| note(1, entries),
        },
        Source {
            inputs_only: false,
            closes: true,
            watch: |_| {},
            due: never,
            ready: |_, entries| note(2, entries),
        },
        Source {
            inputs_only: false,
            closes: true,
            watch: |_| {},
            due: |_| Some(Duration::ZERO),
            ready: |_, entries| note(3, entries),
        },
    ]
}

#[test]
fn a_turn_goes_to_each_source_that_has_something_and_to_no_other() {
    let (mut event_loop, mut client) = with_client();
    let sources = table();
    // Nothing sent: only the one that is due.
    event_loop
        .turn_with(&sources, Some(Duration::ZERO))
        .unwrap();
    assert_eq!(turns(), [(3, 1..1)]);
    client.write_all(b"x").unwrap();
    event_loop
        .turn_with(&sources, Some(Duration::ZERO))
        .unwrap();
    assert_eq!(turns(), [(1, 0..1), (3, 1..1)]);
}
