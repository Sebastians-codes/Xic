use super::*;
use crate::handles::Handle;

const PERIOD: Duration = Duration::from_micros(6_061);
const STRAIGHT: u32 = kind::VSYNC | kind::ZERO_COPY;

fn game() -> SurfaceKey {
    SurfaceKey {
        client: Handle::dangling(),
        surface: Handle::dangling(),
    }
}

/// One whose pictures are each made of the `frames`th frame since the last
/// and shown on time, or `late` after it.
struct Played {
    newest: Newest,
    version: u64,
    at: Duration,
}

impl Played {
    fn new() -> Self {
        let mut played = Played {
            newest: Newest::of(0),
            version: 0,
            at: Duration::from_secs(1),
        };
        played.refresh(1, STRAIGHT, Duration::ZERO);
        played
    }

    fn refresh(&mut self, frames: u64, flags: u32, late: Duration) {
        self.version += frames;
        self.newest.late = self.until().is_some();
        self.newest.made(Some((game(), self.version)));
        self.at += PERIOD + late;
        self.newest.shown(Shown {
            at: self.at,
            refresh: PERIOD.as_nanos() as u32,
            sequence: 0,
            flags,
        });
    }

    fn until(&self) -> Option<Duration> {
        self.newest.until(self.at)
    }
}

/// One seen to draw three frames a refresh.
fn fast() -> Played {
    let mut played = Played::new();
    (0..5).for_each(|_| played.refresh(3, STRAIGHT, Duration::ZERO));
    played
}

#[test]
fn accepts_a_game_whose_frames_go_to_waste_until_just_before_the_refresh() {
    let played = fast();
    assert_eq!(played.until(), Some(played.at + PERIOD - RESERVE));
}

#[test]
fn accepts_a_game_with_a_frame_to_spare_at_every_other_refresh() {
    let mut played = Played::new();
    (0..100).for_each(|n| played.refresh(1 + n % 2, STRAIGHT, Duration::ZERO));
    assert!(played.until().is_some());
}

#[test]
fn rejects_a_game_whose_every_frame_is_shown_or_nearly() {
    let mut played = Played::new();
    (0..100).for_each(|_| played.refresh(1, STRAIGHT, Duration::ZERO));
    assert_eq!(played.until(), None);
    for n in 0..200 {
        let spare = u64::from(n % 10 == 0);
        played.refresh(1 + spare, STRAIGHT, Duration::ZERO);
        assert_eq!(played.until(), None);
    }
}

#[test]
fn rejects_one_that_was_fast_a_while_ago() {
    let mut played = Played::new();
    (0..200).for_each(|_| played.refresh(9, STRAIGHT, Duration::ZERO));
    (0..40).for_each(|_| played.refresh(1, STRAIGHT, Duration::ZERO));
    assert!(played.until().is_some());
    (0..40).for_each(|_| played.refresh(1, STRAIGHT, Duration::ZERO));
    assert_eq!(played.until(), None);
}

#[test]
fn rejects_a_picture_that_was_torn_or_composed() {
    for flags in [kind::VSYNC, kind::ZERO_COPY] {
        let mut played = fast();
        played.refresh(3, flags, Duration::ZERO);
        assert_eq!(played.until(), None, "{flags:#x}");
    }
}

#[test]
fn rejects_waiting_once_its_time_has_come() {
    let played = fast();
    let until = played.until().unwrap();
    assert_eq!(played.newest.until(until), None);
}

#[test]
fn another_game_is_not_known_to_be_fast() {
    let mut played = fast();
    played.newest.made(None);
    assert_eq!(played.until(), None);
}

#[test]
fn a_refresh_missed_alone_changes_nothing() {
    let mut played = fast();
    for _ in 0..3 {
        played.refresh(3, STRAIGHT, PERIOD);
        played.at += AGAIN;
        // Heard of nothing for so long, it was not waiting for a refresh.
        played.refresh(3, STRAIGHT, Duration::ZERO);
    }
    assert_eq!(played.newest.reserve, RESERVE);
}

#[test]
fn refreshes_missed_again_and_again_keep_more_of_each_and_then_give_it_up() {
    let mut played = fast();
    played.refresh(3, STRAIGHT, PERIOD);
    played.refresh(3, STRAIGHT, PERIOD);
    assert!(played.newest.reserve > RESERVE);
    assert!(played.until().is_some());
    (0..10).for_each(|_| played.refresh(3, STRAIGHT, PERIOD));
    assert_eq!(played.until(), None);
}
