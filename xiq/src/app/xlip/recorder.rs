//! What xic records, and what is kept of it: the settings under the gear. Pure.

use super::view::{size, Page, Recorder, SMOOTH, SOUNDS};
use super::*;
use crate::ui::scene::HAlign;

const ROW: u32 = 46;
const HEAD: u32 = 34;
/// Between what is under one heading and the next.
const APART: u32 = 24;
/// The two columns: how wide each is at most, and how far apart.
const WIDE: u32 = 520;
const GAP: u32 = 64;
/// With less than this free, xic soon records no more.
const LITTLE: u64 = 5_000_000_000;

/// A column of rows, filled from the top down.
struct Column {
    x: u32,
    w: u32,
    y: u32,
}

impl Column {
    fn head(&mut self, page: &mut Page, what: &str) -> Rect {
        let at = Rect::new(self.x, self.y, self.w, 26);
        page.text(at, what, N::fg(), 18.0, HAlign::Left);
        self.y += HEAD;
        at
    }

    /// `label` in front of what is set, which is `control` wide; returns where
    /// that goes.
    fn row(&mut self, page: &mut Page, label: &str, control: u32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, ROW);
        self.y += ROW;
        page.text(Rect::new(r.x, r.y, r.w.saturating_sub(control + 8), r.h), label, N::fg(), 13.0, HAlign::Left);
        Rect::new(r.right().saturating_sub(control), r.y + (r.h - 28) / 2, control, 28)
    }

    fn hint(&mut self, page: &mut Page, what: &str) {
        page.text(Rect::new(self.x, self.y - 6, self.w, 18), what, N::dim(), 12.0, HAlign::Left);
        self.y += 14;
    }
}

pub fn draw(page: &mut Page, p: &Panel, rules: Rules, rec: Option<&Recorder>, r: Rect) {
    let rules = match p.ask {
        Some(Ask::Rules(wanted, _)) => wanted,
        _ => rules,
    };
    let w = ((r.w - GAP) / 2).min(WIDE);
    let x = r.x + (r.w - 2 * w - GAP) / 2;
    let mut left = Column { x, w, y: r.y + 6 };
    let mut right = Column { x: x + w + GAP, w, y: r.y + 6 };
    if let Some(rec) = rec {
        clips(page, p, rec, &mut left);
        recordings(page, p, rec, &mut right);
    } else {
        left.head(page, "Recording");
        left.hint(page, "Only xic can record");
    }
    let head = right.head(page, "Storage");
    let free = p.room.map_or(String::new(), |room| format!("  \u{b7}  {} free on the disk", size(room)));
    page.text(head, &format!("{} now{free}", size(p.bytes)), if p.room.is_some_and(|r| r < LITTLE) { N::fg() } else { N::dim() }, 13.0, HAlign::Right);
    let days = rules.days.map_or("never".into(), |d| if d == 1 { "1 day".to_string() } else { format!("{d} days") });
    let at = right.row(page, "Delete clips after", 170);
    page.stepper(at, "", &days, Act::Days);
    let most = rules.gigabytes.map_or("any size".into(), |g| format!("{g} GB"));
    let at = right.row(page, "Keep at most", 170);
    page.stepper(at, "", &most, Act::Gigabytes);
    let said = Rect::new(right.x, right.y + 8, right.w, 20);
    match &p.ask {
        Some(ask) => share::asked(page, ask, said, Rect::new(right.x + 60, said.y + 30, right.w - 120, 40)),
        None if !p.note.is_empty() => page.text(said, &p.note, N::fg(), 13.0, HAlign::Left),
        None => page.text(said, "Clips with a star, and files xlip did not make, are never deleted", N::dim(), 12.0, HAlign::Left),
    }
}

/// What is kept of games by itself.
fn clips(page: &mut Page, p: &Panel, rec: &Recorder, to: &mut Column) {
    to.head(page, "Clips of games");
    let at = to.row(page, "Keep the last seconds of games", 40);
    page.switch(at, rec.on, Act::Record);
    let at = to.row(page, if rec.on { "Key that saves them" } else { "Key that saves them (does nothing while off)" }, 170);
    page.button(at, if p.keying == Some(false) { "press a key" } else { &rec.key }, Act::Key(false), p.keying == Some(false));
    let at = to.row(page, "How long a clip is", 170);
    page.stepper(at, "", &format!("{} s", rec.seconds), Act::Seconds);
    let at = to.row(page, "Sound of", 220);
    let whose: Vec<_> = SOUNDS.iter().enumerate().map(|(k, s)| (s.1.to_string(), Some(Act::Whose(k as u8)))).collect();
    page.choices(at, &whose, SOUNDS.iter().position(|s| s.0 == rec.sound));
    let at = to.row(page, "Record my microphone too", 40);
    page.switch(at, rec.microphone, Act::Microphone);
}

/// What is recorded when it is asked for, and how good that and the clips are.
fn recordings(page: &mut Page, p: &Panel, rec: &Recorder, to: &mut Column) {
    to.head(page, "Recording");
    if let Some(key) = &rec.record {
        let at = to.row(page, "Start and stop", 304);
        let does = if rec.recording { "Stop recording" } else { "Record now" };
        page.button(Rect { w: 146, ..at }, does, Act::RecordNow, rec.recording);
        let picks = p.keying == Some(true);
        page.button(Rect { x: at.right() - 150, w: 150, ..at }, if picks { "press a key" } else { key }, Act::Key(true), picks);
        to.hint(page, "The key asks what to record: a screen, a window or an area");
    }
    let at = to.row(page, "Quality", 170);
    page.stepper(at, "", &format!("{} Mbit/s", rec.megabits), Act::Quality);
    if let Some(rate) = &rec.rate {
        let at = to.row(page, "Smoothness", 170);
        let rates: Vec<_> = SMOOTH.iter().enumerate().map(|(k, s)| (s.1.to_string(), Some(Act::Smooth(k as u8)))).collect();
        page.choices(at, &rates, SMOOTH.iter().position(|s| s.0 == rate));
    }
    to.hint(page, "Of games\u{2019} clips too, from the next game on");
    to.y += APART;
}
