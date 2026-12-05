use std::os::unix::net::UnixStream;

use super::*;
use crate::server::{Server, Trust};
use wire::conn::Conn;

/// A lock object of each of two clients.
fn two() -> [LockRef; 2] {
    let mut server = Server::new(&[]);
    [3, 4].map(|object| {
        let (socket, _) = UnixStream::pair().unwrap();
        let conn = Conn::new(socket, 4096).unwrap();
        let client = server.add(conn, Trust::Trusted);
        LockRef { client, object }
    })
}

#[test]
fn accepts_one_holder_and_rejects_another_while_it_lives() {
    let [first, second] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first) && lock.covered());
    assert!(!lock.ask(second));
    lock.gone(second.client);
    assert!(!lock.ask(second), "the holder is still there");
    lock.gone(first.client);
    assert!(lock.covered(), "its death unlocks nothing");
    assert!(lock.ask(second));
}

#[test]
fn rejects_unlocking_by_anyone_but_a_holder_that_was_told() {
    let [first, second] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    assert!(!lock.unlock(first), "not told yet");
    lock.drawn(0);
    assert_eq!(lock.frame(), Some(first));
    assert!(!lock.unlock(second));
    assert!(lock.covered());
    assert!(lock.unlock(first));
    assert!(!lock.covered() && lock.holder().is_none());
}

#[test]
fn accepts_a_shown_picture_of_the_cover_and_rejects_earlier_or_lost_ones() {
    let [first, _] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    assert_eq!(lock.frame(), None, "nothing drawn since");
    assert_eq!(lock.answered(9, true), None);
    lock.drawn(7);
    assert_eq!(lock.frame(), None, "this display answers for pictures");
    assert_eq!(lock.answered(6, true), None, "an earlier picture");
    assert_eq!(lock.answered(7, false), None, "never shown");
    assert!(lock.undrawn(), "so another is drawn");
    lock.drawn(8);
    assert_eq!(lock.answered(8, true), Some(first));
    assert_eq!(lock.answered(9, true), None, "told once");
}

#[test]
fn withdrawing_undoes_a_first_lock_but_never_uncovers_a_taken_over_one() {
    let [first, second] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    lock.withdraw(first);
    assert!(!lock.covered());
    assert!(lock.ask(first));
    lock.gone(first.client);
    assert!(lock.ask(second));
    lock.withdraw(second);
    assert!(lock.covered() && lock.holder().is_none());
}
