use super::*;

const MS: Duration = Duration::from_millis(1);
const PERIOD: Duration = Duration::from_millis(10);

/// Makes the commit there is to make.
fn commit(cursor: &mut Cursor) -> Step {
    let step = cursor.step().expect("something to tell");
    cursor.wrote(step);
    cursor.committed(step);
    step
}

fn shown(cursor: &mut Cursor, at: (i32, i32), redrawn: bool) -> Step {
    cursor.want(Some(at), redrawn);
    commit(cursor)
}

#[test]
fn accepts_a_new_picture_into_the_buffer_off_screen_and_moves_without_writing() {
    let mut cursor = Cursor::default();
    let first = shown(&mut cursor, (10, 20), true);
    let (buffer, _) = first.shows.unwrap();
    assert!(first.write);
    assert_eq!(cursor.step(), None, "told");
    let moved = shown(&mut cursor, (11, 20), false);
    assert_eq!(
        (moved.shows, moved.write),
        (Some((buffer, (11, 20))), false)
    );
    let other = shown(&mut cursor, (11, 20), true);
    assert_eq!(
        (other.shows, other.write),
        (Some((1 - buffer, (11, 20))), true)
    );
}

#[test]
fn a_picture_not_committed_leaves_the_one_on_screen_alone() {
    let mut cursor = Cursor::default();
    let (on_screen, _) = shown(&mut cursor, (0, 0), true).shows.unwrap();
    // Two pictures come before a commit is made: neither is written over
    // what is shown.
    for _ in 0..2 {
        cursor.want(Some((0, 0)), true);
        let step = cursor.step().unwrap();
        assert_eq!(step.shows.unwrap().0, 1 - on_screen);
        cursor.wrote(step);
    }
}

#[test]
fn the_plane_is_told_to_go_dark_once() {
    let mut cursor = Cursor::default();
    // Nothing is known of it at first.
    assert_eq!(commit(&mut cursor).shows, None);
    assert_eq!(cursor.step(), None);
    shown(&mut cursor, (0, 0), true);
    cursor.want(None, false);
    assert_eq!(commit(&mut cursor).shows, None);
    assert_eq!(cursor.step(), None);
    // The same picture again is still in its buffer.
    assert!(!shown(&mut cursor, (0, 0), false).write);
}

#[test]
fn after_forgetting_all_of_it_is_said_again() {
    let mut cursor = Cursor::default();
    shown(&mut cursor, (5, 5), true);
    cursor.forget();
    assert_eq!(cursor.step().unwrap().shows, Some((1, (5, 5))));
}

#[test]
fn rejects_a_cursor_once_refused_until_the_display_is_ours_anew() {
    let mut cursor = Cursor::default();
    cursor.want(Some((0, 0)), true);
    cursor.refused();
    assert!(!cursor.works());
    cursor.want(Some((0, 0)), true);
    assert_eq!(commit(&mut cursor).shows, None, "darkened");
    assert_eq!(cursor.step(), None);
    cursor.resume();
    assert!(cursor.works());
    shown(&mut cursor, (0, 0), false);
    // Refused even to be darkened, nothing more is said.
    cursor.refused();
    cursor.refused();
    assert_eq!(cursor.step(), None);
}

#[test]
fn a_commit_of_its_own_is_due_just_before_the_next_refresh_and_stays_due_then() {
    let mut cursor = Cursor::default();
    cursor.want(Some((0, 0)), true);
    let last = 100 * MS;
    cursor.arm(103 * MS, Some(last), PERIOD, None, false);
    assert_eq!(cursor.due(), Some(110 * MS - MARGIN));
    // Another motion does not put it off.
    cursor.want(Some((1, 0)), false);
    cursor.arm(109 * MS, Some(last), PERIOD, None, false);
    assert_eq!(cursor.due(), Some(110 * MS - MARGIN));
    // Too close to a refresh, and long after the last: the one after.
    cursor.forget();
    cursor.arm(109 * MS, Some(last), PERIOD, None, false);
    assert_eq!(cursor.due(), Some(120 * MS - MARGIN));
    cursor.forget();
    cursor.arm(1003 * MS, Some(last), PERIOD, None, false);
    assert_eq!(cursor.due(), Some(1010 * MS - MARGIN));
    cursor.forget();
    cursor.arm(5 * MS, None, PERIOD, None, false);
    assert_eq!(cursor.due(), Some(5 * MS));
}

#[test]
fn with_nothing_to_tell_nothing_is_due() {
    let mut cursor = Cursor::default();
    shown(&mut cursor, (0, 0), true);
    cursor.arm(5 * MS, Some(MS), PERIOD, None, false);
    assert_eq!(cursor.due(), None);
}

#[test]
fn where_refreshes_wait_for_pictures_the_pointer_waits_for_them_too() {
    let mut cursor = Cursor::default();
    cursor.want(Some((0, 0)), true);
    cursor.arm(103 * MS, Some(100 * MS), PERIOD, Some(33 * MS), false);
    assert_eq!(cursor.due(), Some(133 * MS));
    cursor.forget();
    cursor.arm(500 * MS, Some(100 * MS), PERIOD, Some(33 * MS), false);
    assert_eq!(cursor.due(), Some(500 * MS));
}

/// A client at the full rate whose picture comes late in each refresh, with
/// the pointer moving: no commit of the cursor alone takes its refresh.
#[test]
fn rejects_a_commit_of_its_own_while_a_client_fills_every_refresh() {
    let mut cursor = Cursor::default();
    for refresh in 0..4 {
        cursor.shown(PERIOD * (10 + refresh));
    }
    let last = PERIOD * 13;
    cursor.want(Some((0, 0)), true);
    cursor.arm(last + MS, Some(last), PERIOD, None, false);
    let due = cursor.due().unwrap();
    assert_eq!(due, last + PERIOD - MARGIN);
    assert!(!cursor.turn(due, Some(last), PERIOD, false));
    // Put off to the refresh after, not forgotten.
    assert_eq!(cursor.due(), Some(last + 2 * PERIOD - MARGIN));
    // The client stops: some refreshes on, the pointer goes by itself.
    let due = last + 3 * PERIOD - MARGIN;
    assert!(cursor.turn(due, Some(last), PERIOD, false));
}

#[test]
fn accepts_a_commit_of_its_own_between_a_slow_clients_pictures() {
    let mut cursor = Cursor::default();
    for refresh in [0, 7, 14] {
        cursor.shown(PERIOD * (10 + refresh));
    }
    let last = PERIOD * 24;
    cursor.want(Some((0, 0)), true);
    assert!(cursor.turn(last + 2 * PERIOD - MARGIN, Some(last), PERIOD, false));
    // Where the refresh starts with the commit, it is judged as of now.
    assert!(cursor.turn(last + 2 * PERIOD, Some(last), PERIOD, true));
    assert!(!cursor.turn(PERIOD * 31, Some(last), PERIOD, true));
}

#[test]
fn a_refresh_waited_for_is_due_with_nothing_to_tell_until_one_is_told_of() {
    let mut cursor = Cursor::default();
    shown(&mut cursor, (0, 0), true);
    cursor.arm(103 * MS, Some(100 * MS), PERIOD, None, false);
    assert_eq!(cursor.due(), None);
    cursor.arm(103 * MS, Some(100 * MS), PERIOD, Some(33 * MS), true);
    assert_eq!(
        cursor.due(),
        Some(133 * MS),
        "after the game's next pictures"
    );
    cursor.told_nothing();
    assert_eq!(cursor.due(), None);
}
