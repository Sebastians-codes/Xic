use super::*;

const AT_165: Duration = Duration::from_micros(6_061);
const AT_60: Duration = Duration::from_micros(16_667);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Pictures that took `took` each to draw.
fn drawn(took: Duration) -> Drawing {
    let mut drawing = Drawing::default();
    (0..ENOUGH).for_each(|_| drawing.learn(took));
    drawing
}

/// Picture after picture on a display of `period`, each made as late as is
/// allowed and shown `late` after its refresh.
struct Shows {
    drawing: Drawing,
    period: Duration,
    at: Duration,
    picture: u32,
}

impl Shows {
    fn new(period: Duration) -> Self {
        let mut shows = Shows {
            drawing: drawn(ms(1)),
            period,
            at: ms(1000),
            picture: 0,
        };
        shows.show(Duration::ZERO, kind::VSYNC);
        shows
    }

    fn kept(&mut self) -> Duration {
        self.drawing.kept(0, self.period)
    }

    fn show(&mut self, late: Duration, flags: u32) -> bool {
        self.picture += 1;
        let made = self.at + self.period - self.drawing.kept(0, self.period);
        self.drawing.made(0, self.picture, made);
        self.at += self.period + late;
        let shown = Shown {
            at: self.at,
            refresh: self.period.as_nanos() as u32,
            sequence: 0,
            flags,
        };
        self.drawing.shown(0, self.picture, shown)
    }
}

#[test]
fn quick_pictures_leave_clients_more_of_a_refresh() {
    let before = Drawing::default().kept(0, AT_165);
    assert_eq!(before, UNKNOWN, "nothing known yet");
    let kept = drawn(Duration::from_micros(400)).kept(0, AT_165);
    assert_eq!(kept, Duration::from_micros(2_500));
    assert_eq!(Drawing::default().kept(0, AT_60), AT_60 / 3);
}

#[test]
fn slow_pictures_have_no_more_kept_than_before_it_was_known() {
    assert_eq!(drawn(ms(9)).kept(0, AT_165), UNKNOWN);
    assert_eq!(drawn(ms(9)).kept(0, AT_60), AT_60 / 3);
}

#[test]
fn a_slow_picture_counts_at_once_and_is_forgotten_slowly() {
    let mut drawing = drawn(Duration::from_micros(200));
    let quick = drawing.kept(0, AT_60);
    drawing.learn(ms(2));
    assert_eq!(drawing.kept(0, AT_60), FLIP + Duration::from_micros(2_500));
    (0..10).for_each(|_| drawing.learn(Duration::from_micros(200)));
    assert!(drawing.kept(0, AT_60) > quick + ms(1));
    (0..600).for_each(|_| drawing.learn(Duration::from_micros(200)));
    assert!(drawing.kept(0, AT_60) < quick + Duration::from_micros(50));
}

#[test]
fn accepts_refreshes_missed_twice_as_a_reason_to_keep_more() {
    let mut shows = Shows::new(AT_165);
    let kept = shows.kept();
    assert!(!shows.show(AT_165, kind::VSYNC), "one may be anything");
    assert_eq!(shows.kept(), kept);
    assert!(shows.show(AT_165, kind::VSYNC));
    assert_eq!(shows.kept(), kept + AT_165 / 12);
    (0..50).for_each(|_| {
        let _ = shows.show(AT_165, kind::VSYNC);
    });
    assert_eq!(shows.kept(), kept + AT_165 / 2, "but no more than half");
}

#[test]
fn rejects_misses_far_apart_or_of_pictures_that_were_not_drawn_in_time() {
    let mut shows = Shows::new(AT_165);
    let kept = shows.kept();
    for _ in 0..3 {
        shows.show(AT_165, kind::VSYNC);
        (0..1000).for_each(|_| {
            let _ = shows.show(Duration::ZERO, kind::VSYNC);
        });
    }
    assert_eq!(shows.kept(), kept);
    // Scanned out, or shown at once: nothing of ours was late.
    for flags in [kind::VSYNC | kind::ZERO_COPY, 0] {
        (0..5).for_each(|_| {
            let _ = shows.show(AT_165, flags);
        });
        assert_eq!(shows.kept(), kept);
    }
    // Made with less time than is kept, it may well be late.
    shows.show(Duration::ZERO, kind::VSYNC);
    for picture in 5000..5005 {
        let at = shows.at + AT_165 - ms(1);
        shows.drawing.made(0, picture, at);
        shows.at += AT_165 * 2;
        let shown = Shown {
            at: shows.at,
            refresh: AT_165.as_nanos() as u32,
            sequence: 0,
            flags: kind::VSYNC,
        };
        shows.drawing.shown(0, picture, shown);
    }
    assert_eq!(shows.kept(), kept);
}

#[test]
fn after_a_calm_minute_less_is_tried_again() {
    let mut shows = Shows::new(AT_60);
    let kept = shows.kept();
    (0..3).for_each(|_| {
        let _ = shows.show(AT_60, kind::VSYNC);
    });
    assert!(shows.kept() > kept);
    (0..3 * 61 * 60).for_each(|_| {
        let _ = shows.show(Duration::ZERO, kind::VSYNC);
    });
    assert_eq!(shows.kept(), kept);
}

#[test]
fn each_monitor_has_its_own_misses() {
    let mut shows = Shows::new(AT_165);
    (0..3).for_each(|_| {
        let _ = shows.show(AT_165, kind::VSYNC);
    });
    let own = shows.kept();
    assert!(shows.drawing.kept(1, AT_165) < own);
}
