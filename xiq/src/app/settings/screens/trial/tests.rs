use std::cell::RefCell;
use std::rc::Rc;

use super::super::tests::{desk_with, value};
use super::*;

const FULL: (u32, u32) = (1920, 1080);
const LOW: (u32, u32) = (1280, 720);
const FAST: &str = "Asus 27 F9@1920x1080:143.981";

fn mode(size: (u32, u32), rate: i32, current: bool) -> ScreenMode {
    ScreenMode { size, rate, current, usual: (size, rate) == (FULL, 60_000) }
}

/// What the monitor offers while it has this one.
fn offered(has: ((u32, u32), i32)) -> Vec<ScreenMode> {
    [(FULL, 143_981), (FULL, 60_000), (LOW, 60_000)].map(|(size, rate)| mode(size, rate, (size, rate) == has)).to_vec()
}

/// The page on that monitor, what xic was sent without being told to keep it,
/// and what the monitor offers.
struct Desk {
    app: AppState,
    sent: Rc<RefCell<Vec<String>>>,
}

impl Desk {
    fn new() -> Self {
        let sent = Rc::<RefCell<Vec<String>>>::default();
        let mut app = desk_with(sent.clone(), offered((FULL, 60_000)));
        app.settings_tab = Some(1);
        Desk { app, sent }
    }

    fn press(&mut self, act: Act) {
        self.app.settings_press(act.target());
    }

    fn sent(&self) -> Vec<String> {
        self.sent.take()
    }

    /// xic says that the monitor has this now.
    fn has(&mut self, size: (u32, u32), rate: i32) {
        let backend = self.app.backend.take().unwrap();
        let kept = backend.keeps("screens");
        let settings = backend.settings().to_vec();
        self.app.backend = Some(super::super::tests::xic(settings, self.sent.clone(), offered((size, rate)), kept));
        let o = &mut self.app.outs[1];
        (o.geom_w, o.geom_h, o.logical, o.rate) = (size.0, size.1, size, rate);
    }

    fn after(&mut self, seconds: f32) {
        let trial = self.app.screen_trial.as_ref();
        let begun = trial.map_or_else(Instant::now, |t| t.until - FOR);
        self.app.trial_check(begun + Duration::from_secs_f32(seconds));
    }

    fn tried(&self) -> Option<Tried> {
        self.app.settings_view(0).screens.trial
    }
}

#[test]
fn a_rate_nobody_says_they_can_see_goes_back_by_itself() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenRate(0));
    assert_eq!(desk.sent(), [format!("modes={FAST}")]);
    assert_eq!(desk.tried().map(|t| (t.size, t.rate, t.left)), Some((FULL, 143_981, 15)));
    desk.after(14.5);
    assert_eq!(desk.tried().map(|t| t.left), Some(1));
    assert!(desk.sent().is_empty());
    desk.after(15.0);
    assert_eq!((desk.sent(), desk.tried()), (vec!["modes=auto".to_string()], None));
    assert!(!desk.app.settings_view(0).screens.changed, "nothing of it is kept");
}

#[test]
fn it_goes_back_with_the_panel_closed_too() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenRate(0));
    desk.app.finish_settings_close();
    assert!(desk.app.next_trial_deadline(Instant::now()).is_some_and(|d| d > Duration::from_secs(10)), "it wakes for the end alone");
    desk.sent();
    desk.after(15.1);
    assert_eq!(desk.sent(), ["modes=auto"]);
    assert_eq!(desk.app.next_trial_deadline(Instant::now()), None);
}

#[test]
fn accepts_one_the_screen_has_for_good() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenRate(0));
    desk.has(FULL, 143_981);
    assert!(desk.tried().is_some_and(|t| t.there));
    desk.press(Act::ScreenKeep);
    assert_eq!((value(&desk.app, "modes").as_str(), desk.tried()), (FAST, None));
    assert!(desk.app.settings_view(0).screens.changed);
    assert_eq!(value(&desk.app, "screens"), "auto", "nobody put the screens anywhere");
    desk.sent();
    desk.after(60.0);
    assert!(desk.sent().is_empty());
}

#[test]
fn rejects_keeping_one_the_screen_does_not_have() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenRate(0));
    desk.press(Act::ScreenKeep);
    assert!(desk.tried().is_some_and(|t| !t.there), "it is refused, or not there yet");
    assert_eq!(value(&desk.app, "modes"), "auto");
    desk.after(15.0);
    assert_eq!(desk.sent().last().map(String::as_str), Some("modes=auto"));
}

#[test]
fn two_tried_one_after_the_other_go_back_to_what_was_before_both() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenSize(1));
    desk.press(Act::ScreenSize(0));
    desk.press(Act::ScreenRate(0));
    desk.press(Act::ScreenBack);
    let all = ["modes=Asus 27 F9@1280x720:60", "modes=auto", &format!("modes={FAST}"), "modes=auto"];
    assert_eq!(desk.sent(), all, "back at its own there is nothing to ask about");
    assert_eq!(desk.tried(), None);
}

#[test]
fn screens_put_somewhere_are_put_anew_for_the_size_that_is_kept() {
    let mut desk = Desk::new();
    let backend = desk.app.backend.as_mut().unwrap();
    backend.keep_setting("screens", "AU 1 2@1920,0*1; Asus 27 F9@0,0*1");
    desk.press(Act::ScreenSize(1));
    desk.has(LOW, 60_000);
    // xic has moved the laptop's screen along with the edge.
    desk.app.screen_lies(0, Some((1280, 0)), None);
    desk.press(Act::ScreenKeep);
    assert_eq!(value(&desk.app, "modes"), "Asus 27 F9@1280x720:60");
    assert_eq!(value(&desk.app, "screens"), "AU 1 2@1280,0*1; Asus 27 F9@0,0*1");
}

#[test]
fn undoing_all_ends_it() {
    let mut desk = Desk::new();
    desk.press(Act::ScreenRate(0));
    desk.press(Act::ScreensReset);
    desk.sent();
    desk.after(20.0);
    assert_eq!((desk.tried(), desk.sent().len()), (None, 0));
    assert_eq!(value(&desk.app, "modes"), "auto");
}

#[test]
fn the_question_comes_into_sight() {
    let mut desk = Desk::new();
    desk.app.fonts = Some(super::super::super::tests::fonts());
    desk.press(Act::ScreenRate(0));
    let v = desk.app.settings_view(0);
    let f = super::super::super::tests::fonts();
    let shown = super::super::super::layout(&v, None, &f, &SetAnim::default(), desk.app.settings_scroll);
    let at = shown.hits.iter().find(|h| h.target == Act::ScreenBack.target()).expect("its button is there").area;
    assert_eq!(at.h, SEG_H, "all of it");
    // It is said once: who scrolls on is left alone.
    desk.app.settings_scroll = 0;
    desk.after(3.0);
    assert_eq!(desk.app.settings_scroll, 0);
    // On a screen that is smaller now it is looked for again.
    let o = &mut desk.app.outs[0];
    (o.screen_w, o.geom_w, o.geom_h) = (1280, 1280, 600);
    desk.after(3.5);
    assert!(desk.app.settings_scroll > 0);
}
