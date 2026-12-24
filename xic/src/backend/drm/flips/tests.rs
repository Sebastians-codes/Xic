use super::*;
use crate::handles::Handle;

fn shown(flips: &mut Flips) -> Commit {
    let commit = flips.picture(Source::Image(flips.back()), true);
    flips.committed(commit);
    assert_eq!(flips.flipped(commit.picture), Some(commit));
    commit
}

#[test]
fn accepts_a_picture_only_once_the_last_one_is_on_screen() {
    let mut flips = Flips::new();
    assert!(flips.ready() && flips.modeset_due());
    let commit = flips.picture(Source::Image(flips.back()), false);
    flips.committed(commit);
    assert!(!flips.ready() && !flips.modeset_due());
    assert_eq!(flips.flipped(commit.picture), Some(commit));
    assert!(flips.ready());
    assert_eq!((flips.front(), flips.back()), (Some(Source::Image(0)), 1));
    shown(&mut flips);
    assert_eq!((flips.front(), flips.back()), (Some(Source::Image(1)), 0));
}

#[test]
fn a_picture_the_gpu_draws_holds_the_next_one_back() {
    let mut flips = Flips::new();
    let commit = flips.picture(Source::Image(0), false);
    flips.draw(commit);
    assert!(!flips.ready() && flips.awaits_gpu());
    assert_eq!(flips.drawn(), Some(commit));
    assert_eq!(flips.drawn(), None);
}

#[test]
fn rejects_the_flip_of_another_picture() {
    let mut flips = Flips::new();
    let commit = flips.picture(Source::Image(0), false);
    flips.committed(commit);
    assert_eq!(flips.flipped(commit.picture + 1), None);
    assert!(!flips.ready());
}

const MS: Duration = Duration::from_millis(1);

/// A commit refused at `now`, and the wait it asks for sat out; when
/// that was over.
fn refused_at(flips: &mut Flips, now: Duration) -> Duration {
    flips.refused();
    let at = flips.held_until(now).unwrap_or(now);
    flips.release(at);
    at
}

#[test]
fn accepts_another_try_with_a_mode_set_some_time_after_a_refused_commit() {
    let mut flips = Flips::new();
    shown(&mut flips);
    flips.refused();
    flips.darkened();
    assert_eq!(flips.front(), None);
    assert!(!flips.ready() && flips.modeset_due());
    assert_eq!(flips.held_until(7 * MS), Some(107 * MS));
    // The time named first stays, and only its coming lets go.
    assert_eq!(flips.held_until(50 * MS), Some(107 * MS));
    flips.release(106 * MS);
    assert!(!flips.ready());
    flips.release(107 * MS);
    assert!(flips.ready());
    assert_eq!(flips.held_until(108 * MS), None);
    // The mode set and a flip go through: all is forgotten.
    shown(&mut flips);
    shown(&mut flips);
    flips.refused();
    assert_eq!(flips.held_until(200 * MS), Some(300 * MS));
}

#[test]
fn rejects_further_pictures_once_commit_after_commit_is_refused() {
    let mut flips = Flips::new();
    let mut now = Duration::ZERO;
    // Mode sets going through between refused flips do not count.
    for _ in 0..REFUSALS {
        assert!(!flips.hopeless() && flips.ready());
        shown(&mut flips);
        now = refused_at(&mut flips, now);
    }
    assert!(flips.hopeless() && !flips.ready());
    assert_eq!(flips.held_until(now), None, "nothing to wait for");
    // Longer the second time: over a second in all.
    assert_eq!(now, 1100 * MS);
    // Taken from us and given back, it is tried anew.
    flips.pause();
    flips.resume();
    assert!(flips.ready());
}

#[test]
fn a_pause_ends_the_wait_for_a_refused_commit() {
    let mut flips = Flips::new();
    flips.refused();
    flips.pause();
    flips.resume();
    assert!(flips.ready());
}

#[test]
fn a_pause_loses_what_was_under_way_and_ends_in_a_modeset() {
    let mut flips = Flips::new();
    shown(&mut flips);
    let commit = flips.picture(Source::Image(flips.back()), false);
    flips.committed(commit);
    assert_eq!(flips.pause(), Some(commit.picture));
    assert!(!flips.ready() && flips.paused());
    // Its flip may still arrive.
    assert_eq!(flips.flipped(commit.picture), None);
    flips.resume();
    assert!(flips.ready() && flips.modeset_due());
    assert_eq!(flips.front(), None);
    assert_eq!(flips.pause(), None);
}

fn client(serial: u64) -> Source {
    let lent = Lent {
        client: Handle::dangling(),
        buffer: Handle::dangling(),
    };
    Source::Client { serial, lent }
}

fn flip(flips: &mut Flips, source: Source) {
    let commit = flips.picture(source, false);
    flips.committed(commit);
    assert_eq!(flips.flipped(commit.picture), Some(commit));
}

/// How many loans are over since the last time.
fn returned(flips: &mut Flips) -> usize {
    let mut loans = Vec::new();
    flips.take_returned(&mut loans);
    loans.len()
}

#[test]
fn a_clients_buffer_is_on_loan_until_the_flip_that_replaces_it() {
    let mut flips = Flips::new();
    flip(&mut flips, Source::Image(0));
    flip(&mut flips, client(1));
    assert_eq!(returned(&mut flips), 0, "it is on screen");
    let next = flips.picture(client(2), false);
    flips.committed(next);
    assert_eq!(returned(&mut flips), 0, "until the flip, still on screen");
    flips.flipped(next.picture);
    assert_eq!(returned(&mut flips), 1);
    // Shown again, it is lent again, and the older loan ends.
    flip(&mut flips, client(2));
    assert_eq!(returned(&mut flips), 1);
    // Composing takes over: an image of ours, any of them, and the loan ends.
    let back = flips.back();
    flip(&mut flips, Source::Image(back));
    assert_eq!(returned(&mut flips), 1);
    assert_eq!(returned(&mut flips), 0);
}

#[test]
fn a_pause_and_a_darkened_screen_end_every_loan() {
    let mut flips = Flips::new();
    flip(&mut flips, client(1));
    let next = flips.picture(client(2), false);
    flips.committed(next);
    flips.pause();
    assert_eq!(returned(&mut flips), 2);
    flips.resume();
    flip(&mut flips, client(1));
    flips.refused();
    assert_eq!(returned(&mut flips), 0, "a refused flip leaves it there");
    flips.darkened();
    assert_eq!(returned(&mut flips), 1);
}

#[test]
fn a_commit_of_another_plane_alone_leaves_the_screen_as_it_is() {
    let mut flips = Flips::new();
    flip(&mut flips, client(1));
    let kept = flips.picture(Source::Kept, false);
    flips.committed(kept);
    assert!(!flips.ready());
    assert_eq!(flips.flipped(kept.picture), Some(kept));
    assert_eq!(flips.front(), Some(client(1)));
    assert_eq!(returned(&mut flips), 0);
    let kept = flips.picture(Source::Kept, false);
    flips.committed(kept);
    assert_eq!(flips.pause(), None, "no picture of anyone's is lost");
    assert_eq!(returned(&mut flips), 1);
}

#[test]
fn a_display_to_be_off_takes_no_picture_until_it_is_woken() {
    let mut flips = Flips::new();
    let on_its_way = flips.picture(Source::Image(0), false);
    flips.committed(on_its_way);
    flips.sleep();
    assert!(!flips.ready() && !flips.dark());
    assert_eq!(flips.flipped(on_its_way.picture), Some(on_its_way));
    assert!(!flips.ready(), "none after it either");
    // Woken before it was off: what is on screen is there still.
    assert!(!flips.wake());
    assert!(flips.ready() && !flips.modeset_due());
}

#[test]
fn a_display_woken_from_the_dark_has_its_mode_set_with_a_whole_picture() {
    let mut flips = Flips::new();
    shown(&mut flips);
    flips.sleep();
    flips.gone_dark();
    assert!(flips.dark() && !flips.ready());
    assert_eq!(flips.front(), None);
    assert!(flips.wake() && !flips.wake());
    assert!(flips.ready() && flips.modeset_due());
}

/// A terminal switched to meanwhile lights it: ours again, it is not dark.
#[test]
fn a_dark_display_another_had_has_to_be_switched_off_anew() {
    let mut flips = Flips::new();
    shown(&mut flips);
    flips.sleep();
    flips.gone_dark();
    flips.pause();
    flips.resume();
    assert!(!flips.dark() && !flips.ready());
}
