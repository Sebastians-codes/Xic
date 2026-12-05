use super::*;

const PERIOD: Duration = Duration::from_millis(6);

/// Pictures shown at these refreshes, counted from 100.
fn shown(at: &[u32]) -> Pace {
    let mut pace = Pace::default();
    for &refresh in at {
        pace.shown(PERIOD * (100 + refresh));
    }
    pace
}

fn spares(pace: &Pace, refresh: u32) -> bool {
    pace.spares(PERIOD * (100 + refresh), PERIOD)
}

#[test]
fn rejects_the_next_refresh_while_a_picture_comes_for_each() {
    let pace = shown(&[0, 1, 2, 3]);
    assert!(!spares(&pace, 4));
    // Late by one refresh, it is still expected.
    assert!(!spares(&pace, 5));
    assert!(spares(&pace, 6), "it is not coming");
    // After a single picture nothing is known: as if one came for each.
    assert!(!spares(&shown(&[0]), 1));
}

#[test]
fn accepts_the_refreshes_between_the_pictures_of_a_slower_client() {
    // Every seventh refresh, as 24 pictures a second on 165 Hz.
    let pace = shown(&[0, 7, 14, 21]);
    assert!(!spares(&pace, 22), "the one after a picture is never free");
    for refresh in 23..28 {
        assert!(spares(&pace, refresh), "{refresh}");
    }
    assert!(!spares(&pace, 28), "its picture is due");
    assert!(!spares(&pace, 29));
    assert!(spares(&pace, 30));
}

#[test]
fn the_shortest_of_the_latest_gaps_counts() {
    // Two and three refreshes in turn, as 60 on 144.
    let pace = shown(&[0, 3, 5, 8, 10]);
    assert!(!spares(&pace, 12));
    assert!(!spares(&pace, 13), "or the one after");
    assert!(spares(&pace, 14));
}

#[test]
fn accepts_any_refresh_with_no_picture_shown_and_forgets_a_pace_left_off() {
    assert!(spares(&Pace::default(), 1));
    // A second without a picture, then one: the old pace says nothing.
    let pace = shown(&[0, 1, 2, 200]);
    assert!(!spares(&pace, 201));
    assert!(spares(&pace, 203));
    let slow = shown(&[0, 7, 14, 200, 209]);
    assert!(spares(&slow, 216));
}

/// A client that wants every refresh but missed several in a row: the one it
/// wants next stays its own, so it can get back to its pace.
#[test]
fn rejects_the_refresh_after_a_picture_however_slow_the_last_ones_came() {
    let pace = shown(&[0, 2, 4, 6, 8]);
    assert!(!spares(&pace, 9));
    assert!(!spares(&pace, 10), "where it is expected");
}
