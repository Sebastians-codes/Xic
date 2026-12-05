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

/// Whom to tell, with the one monitor there is.
fn told(lock: &mut Lock) -> Option<LockRef> {
    lock.confirm([0].into_iter())
}

#[test]
fn rejects_unlocking_by_anyone_but_a_holder_that_was_told() {
    let [first, second] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    assert!(!lock.unlock(first), "not told yet");
    lock.drawn(0, 0);
    lock.frame(None);
    assert_eq!(told(&mut lock), Some(first));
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
    lock.frame(None);
    assert_eq!(told(&mut lock), None, "nothing drawn since");
    lock.answered(0, 9, true);
    assert_eq!(told(&mut lock), None);
    lock.drawn(0, 7);
    lock.frame(None);
    assert_eq!(told(&mut lock), None, "this display answers for pictures");
    lock.answered(0, 6, true);
    assert_eq!(told(&mut lock), None, "an earlier picture");
    lock.answered(0, 7, false);
    assert!(lock.undrawn(0), "never shown, so another is drawn");
    lock.drawn(0, 8);
    lock.answered(0, 8, true);
    assert_eq!(told(&mut lock), Some(first));
    lock.answered(0, 9, true);
    assert_eq!(told(&mut lock), None, "told once");
}

#[test]
fn accepts_a_lock_only_once_every_monitor_has_shown_the_cover() {
    let [first, _] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    lock.drawn(0, 5);
    assert!(lock.undrawn(1) && !lock.undrawn(0));
    lock.answered(0, 5, true);
    assert_eq!(lock.confirm([0, 1].into_iter()), None);
    // A picture's number says nothing of another monitor's.
    lock.drawn(1, 3);
    lock.answered(0, 9, true);
    assert_eq!(lock.confirm([0, 1].into_iter()), None);
    lock.answered(1, 3, true);
    assert_eq!(lock.confirm([0, 1].into_iter()), Some(first));
}

#[test]
fn rejects_a_lock_while_a_monitor_plugged_in_meanwhile_shows_no_cover() {
    let [first, _] = two();
    let mut lock = Lock::default();
    assert!(lock.ask(first));
    lock.drawn(0, 0);
    lock.drawn(1, 0);
    lock.frame(Some(0));
    assert_eq!(lock.confirm([0, 1].into_iter()), None);
    // Gone, it holds nothing up; back, it starts anew.
    lock.left(1);
    assert!(lock.undrawn(1));
    assert_eq!(lock.confirm([0, 1].into_iter()), None);
    assert_eq!(lock.confirm(std::iter::empty()), None, "nothing to show it");
    assert_eq!(lock.confirm([0].into_iter()), Some(first));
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

#[test]
fn accepts_a_locker_taking_over_a_screen_covered_from_the_start() {
    let [first, _] = two();
    let mut lock = Lock::default();
    lock.cover();
    assert!(lock.covered() && lock.holder().is_none());
    assert!(lock.ask(first));
    // Giving up before being told leaves it covered.
    lock.withdraw(first);
    assert!(lock.covered() && lock.holder().is_none());
}

#[test]
fn rejects_unlocking_a_screen_covered_from_the_start_without_having_locked_it() {
    let [first, _] = two();
    let mut lock = Lock::default();
    lock.cover();
    assert!(!lock.unlock(first));
    assert!(lock.covered());
}
