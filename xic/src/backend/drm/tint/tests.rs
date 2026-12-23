use std::cell::{Cell, RefCell};

use super::*;

const LUT: u32 = 50;
const PLANE: u32 = 30;
const SECOND: Duration = Duration::from_secs(1);

/// A card with one display: what its CRTC has for a table, and what it says
/// no to.
#[derive(Default)]
struct Script {
    /// The tables made and not let go, by blob.
    blobs: RefCell<Vec<(u32, Vec<u8>)>>,
    made: Cell<u32>,
    /// The table in force; none is neutral.
    table: RefCell<Option<Vec<u8>>>,
    commits: Cell<u32>,
    refuses_colours: Cell<bool>,
    refuses_all: Cell<bool>,
}

impl Script {
    fn answer(&self, request: &Request) -> bool {
        let coloured = request.arrays().properties.contains(&LUT);
        !(self.refuses_all.get() || coloured && self.refuses_colours.get())
    }

    fn commit(&self, request: &Request) -> bool {
        self.commits.set(self.commits.get() + 1);
        if !self.answer(request) {
            return false;
        }
        let arrays = request.arrays();
        let told = arrays.properties.iter().zip(&arrays.values);
        for (_, &blob) in told.filter(|(property, _)| **property == LUT) {
            let blobs = self.blobs.borrow();
            let found = blobs.iter().find(|b| u64::from(b.0) == blob);
            assert!(blob == 0 || found.is_some(), "a blob let go too early");
            *self.table.borrow_mut() = found.map(|b| b.1.clone());
        }
        true
    }

    /// How much blue white has.
    fn blue(&self) -> u16 {
        let table = self.table.borrow();
        table.as_ref().map_or(u16::MAX, |t| {
            let last = &t[t.len() - 8..];
            u16::from_ne_bytes([last[4], last[5]])
        })
    }
}

impl Tables for Script {
    fn make(&self, table: &[u8]) -> io::Result<u32> {
        self.made.set(self.made.get() + 1);
        let blob = self.made.get();
        self.blobs.borrow_mut().push((blob, table.to_vec()));
        Ok(blob)
    }

    fn free(&self, blob: u32) {
        self.blobs.borrow_mut().retain(|b| b.0 != blob);
    }

    fn takes(&self, request: &Request, _: u32) -> bool {
        self.answer(request)
    }
}

/// A screen, as far as its colours go: `screen/commit.rs` without the rest.
struct Display {
    card: Script,
    pipe: Pipe,
    tint: Tint,
    now: Duration,
    /// The next commit shows a picture of its own.
    drawing: bool,
}

impl Display {
    fn new() -> Self {
        Display {
            card: Script::default(),
            pipe: Pipe {
                crtc: 2,
                plane: 3,
                colours: Some(LUT),
                ..Pipe::default()
            },
            tint: Tint::of(Some(256)),
            now: Duration::ZERO,
            drawing: false,
        }
    }

    /// Commits a picture; whether it was shown, if need be without colours.
    fn picture(&mut self, setting: bool) -> bool {
        let mut request = Request::default();
        request.set(self.pipe.plane, PLANE, 7);
        let (card, now) = (&self.card, self.now);
        let picture = std::mem::take(&mut self.drawing);
        if picture {
            self.tint.pictured(now);
        }
        let how = (setting, picture);
        let told = self.tint.tell(card, &self.pipe, &mut request, now, how);
        let taken = card.commit(&request);
        self.tint.answered(card, taken, now);
        assert!(card.blobs.borrow().is_empty(), "a blob was kept");
        if taken {
            return true;
        }
        told && self.tint.at_fault(card, &self.pipe, &request, 0, now) && self.picture(setting)
    }

    /// Lets `time` pass with nothing drawn: only what is due is committed.
    /// How many commits that were.
    fn idle(&mut self, time: Duration) -> u32 {
        let (end, before) = (self.now + time, self.card.commits.get());
        while let Some(due) = self.tint.due().filter(|&due| due <= end) {
            self.now = self.now.max(due);
            self.picture(false);
        }
        self.now = end;
        self.card.commits.get() - before
    }

    /// Lit, and warm all the way.
    fn warm() -> Self {
        let mut display = Display::new();
        assert!(display.picture(true));
        display.tint.want(3400);
        display.idle(5 * SECOND);
        assert!(display.card.blue() < 40_000 && display.tint.warm());
        display
    }
}

#[test]
fn accepts_a_change_as_a_glide_of_few_commits_and_none_after() {
    let mut display = Display::new();
    assert!(display.picture(true));
    assert_eq!(display.idle(SECOND), 0, "neutral as it is");
    display.tint.want(2500);
    assert_eq!(display.idle(Duration::ZERO), 1, "at once");
    let mut blue = display.card.blue();
    for _ in 0..10 {
        assert_eq!(display.idle(STEP), 1);
        assert!(display.card.blue() < blue, "warmer with each");
        blue = display.card.blue();
    }
    let rest = display.idle(10 * SECOND);
    assert!((15..=25).contains(&rest), "{rest}");
    assert_eq!(display.tint.due(), None);
    assert_eq!(display.idle(1000 * SECOND), 0);
    display.tint.want(6500);
    display.idle(10 * SECOND);
    assert_eq!(*display.card.table.borrow(), None, "no table is neutral");
}

#[test]
fn pictures_take_the_steps_along_no_faster_than_they_are_due() {
    let mut display = Display::new();
    display.picture(true);
    display.tint.want(2500);
    for _ in 0..60 {
        display.now += Duration::from_millis(16);
        assert!(display.picture(false));
    }
    assert!((8..=10).contains(&display.card.made.get()));
}

#[test]
fn a_game_takes_a_change_in_one_step_along_with_its_own_picture() {
    let mut display = Display::warm();
    let frame = Duration::from_millis(16);
    display.drawing = true;
    display.picture(false);
    display.tint.rides(true);
    display.tint.want(6500);
    for _ in 0..30 {
        assert_eq!(display.idle(frame), 0, "a flip of the old picture");
        display.drawing = true;
        assert!(display.picture(false));
        assert_eq!(*display.card.table.borrow(), None, "all in one step");
    }
    assert_eq!(display.tint.due(), None);
}

#[test]
fn a_game_that_draws_nothing_is_told_after_a_while() {
    let mut display = Display::warm();
    display.drawing = true;
    display.picture(false);
    display.tint.rides(true);
    display.tint.want(6500);
    assert_eq!(display.idle(PATIENCE - STEP), 0);
    assert_eq!(display.idle(SECOND), 1);
    assert_eq!(*display.card.table.borrow(), None);
}

#[test]
fn rejects_a_display_without_a_table() {
    let mut display = Display::new();
    display.tint = Tint::of(None);
    assert!(!display.tint.want(6500));
    assert!(display.tint.want(3000), "said once, as it turns warm");
    assert!(!display.tint.want(2500));
    assert!(display.picture(true) && display.picture(false));
    assert_eq!((display.tint.due(), display.card.made.get()), (None, 0));
    assert!(!display.tint.warm());
}

#[test]
fn a_mode_set_goes_straight_to_the_colours_wanted() {
    // As a display plugged in at night has it, or one that comes back.
    let mut display = Display::new();
    display.tint.want(3400);
    assert!(display.picture(true));
    let blue = display.card.blue();
    assert!(blue < 40_000);
    assert_eq!(display.idle(5 * SECOND), 0);
    assert_eq!(display.card.blue(), blue);
}

#[test]
fn a_first_mode_set_clears_the_table_another_left() {
    let mut display = Display::new();
    *display.card.table.borrow_mut() = Some(vec![0; 2048]);
    display.picture(true);
    assert_eq!(*display.card.table.borrow(), None);
}

#[test]
fn a_display_ours_again_has_its_colours_anew() {
    let mut display = Display::warm();
    let warm = display.card.blue();
    // Given up neutral, and the next one leaves a table of its own.
    display.tint.neutral();
    *display.card.table.borrow_mut() = Some(vec![0; 2048]);
    display.tint.doubt();
    assert!(display.picture(true));
    assert_eq!(display.card.blue(), warm);
}

#[test]
fn a_display_that_slept_is_told_again_once() {
    let mut display = Display::warm();
    let warm = display.card.blue();
    *display.card.table.borrow_mut() = None;
    display.tint.doubt();
    assert_eq!(display.idle(SECOND), 1);
    assert_eq!(display.card.blue(), warm);
}

#[test]
fn a_refusal_costs_no_picture_and_is_tried_again_a_few_times() {
    let mut display = Display::new();
    display.picture(true);
    display.card.refuses_colours.set(true);
    display.tint.want(3400);
    assert!(display.picture(false), "shown without");
    assert!(display.picture(true), "and so is a mode set");
    display.idle(1000 * SECOND);
    assert_eq!((display.card.made.get(), display.tint.due()), (3, None));
    // Morning, and evening again: another few.
    display.tint.want(6500);
    display.card.refuses_colours.set(false);
    display.tint.want(3400);
    display.idle(100 * SECOND);
    assert!(display.card.blue() < 40_000);
}

#[test]
fn a_refusal_that_passes_ends_in_the_right_colours() {
    let mut display = Display::warm();
    display.card.refuses_colours.set(true);
    display.tint.want(6500);
    display.picture(false);
    display.card.refuses_colours.set(false);
    display.idle(10 * SECOND);
    assert_eq!(*display.card.table.borrow(), None);
}

#[test]
fn rejects_the_blame_for_what_is_refused_without_colours_too() {
    let mut display = Display::new();
    display.picture(true);
    display.tint.want(3400);
    display.card.refuses_all.set(true);
    assert!(!display.picture(false));
    // The next is made without them, whatever was at fault.
    display.card.refuses_all.set(false);
    display.card.refuses_colours.set(true);
    let made = display.card.made.get();
    assert!(display.picture(true));
    assert_eq!(display.card.made.get(), made);
}
