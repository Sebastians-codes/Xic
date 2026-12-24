//! What xic records, and what is kept of it: the settings under the gear. Pure.

use super::view::{size, Page, Recorder, SOUNDS};
use super::*;
use crate::ui::scene::HAlign;

const ROW: u32 = 46;
const WIDE: u32 = 600;

/// `label` in front of what is set, `w` wide in all; returns where that goes.
fn labelled(page: &mut Page, r: Rect, label: &str, control: u32) -> Rect {
    page.text(Rect::new(r.x, r.y, r.w.saturating_sub(control + 8), r.h), label, N::fg(), 13.0, HAlign::Left);
    Rect::new(r.right().saturating_sub(control), r.y + (r.h - 28) / 2, control, 28)
}

pub fn draw(page: &mut Page, p: &Panel, rules: Rules, rec: Option<&Recorder>, r: Rect) {
    let rules = match p.ask {
        Some(Ask::Rules(wanted, _)) => wanted,
        _ => rules,
    };
    let r = Rect::new(r.x + (r.w - WIDE) / 2, r.y + 6, WIDE, r.h - 6);
    let place = |k: u32| Rect::new(r.x, r.y + 34 + k * ROW, r.w, ROW);
    let head = |page: &mut Page, at: Rect, what: &str| page.text(Rect { h: 26, ..at }, what, N::fg(), 18.0, HAlign::Left);
    head(page, r, "Recording");
    if let Some(rec) = rec {
        let at = labelled(page, place(0), "Keep the last seconds of games", 40);
        page.switch(at, rec.on, Act::Record);
        let at = labelled(page, place(1), if rec.on { "Key that saves them" } else { "Key that saves them (does nothing while switched off)" }, 170);
        page.button(at, if p.keying == Some(false) { "press a key" } else { &rec.key }, Act::Key(false), p.keying == Some(false));
        let at = labelled(page, place(2), "How long a clip is", 170);
        page.stepper(at, "", &format!("{} s", rec.seconds), Act::Seconds);
        let at = labelled(page, place(3), "Recording quality", 170);
        page.stepper(at, "", &format!("{} Mbit/s", rec.megabits), Act::Quality);
        let at = labelled(page, place(4), "Sound of", 220);
        let whose: Vec<_> = SOUNDS.iter().enumerate().map(|(k, s)| (s.1.to_string(), Some(Act::Whose(k as u8)))).collect();
        page.choices(at, &whose, SOUNDS.iter().position(|s| s.0 == rec.sound));
        let at = labelled(page, place(5), "Record my microphone too", 40);
        page.switch(at, rec.microphone, Act::Microphone);
        if let Some(key) = &rec.record {
            let at = labelled(page, place(6), "Record a screen, window or area", 340);
            let half = Rect { w: 162, ..at };
            let does = if rec.recording { "Stop recording" } else { "Record now" };
            page.button(half, does, Act::RecordNow, rec.recording);
            let picks = p.keying == Some(true);
            page.button(Rect { x: at.right() - 170, w: 170, ..at }, if picks { "press a key" } else { key }, Act::Key(true), picks);
            let hint = Rect { y: at.bottom() + 6, h: 18, ..r };
            page.text(hint, "The key asks what to record: a screen, a window or an area", N::dim(), 12.0, HAlign::Left);
        }
    } else {
        page.text(place(0), "Only xic can record", N::dim(), 13.0, HAlign::Left);
    }
    let y = place(7).y + 28;
    let place = |k: u32| Rect::new(r.x, y + 34 + k * ROW, r.w, ROW);
    head(page, Rect { y, ..r }, "Storage");
    page.text(Rect { y, h: 26, ..r }, &format!("{} now", size(p.bytes)), N::dim(), 13.0, HAlign::Right);
    let days = rules.days.map_or("never".into(), |d| if d == 1 { "1 day".to_string() } else { format!("{d} days") });
    let at = labelled(page, place(0), "Delete clips after", 170);
    page.stepper(at, "", &days, Act::Days);
    let most = rules.gigabytes.map_or("any size".into(), |g| format!("{g} GB"));
    let at = labelled(page, place(1), "Keep at most", 170);
    page.stepper(at, "", &most, Act::Gigabytes);
    let said = Rect { y: place(2).y + 8, h: 20, ..r };
    match &p.ask {
        Some(ask) => share::asked(page, ask, said, Rect::new(r.x + 130, said.y + 30, r.w - 260, 40)),
        None if !p.note.is_empty() => page.text(said, &p.note, N::fg(), 13.0, HAlign::Left),
        None => page.text(said, "Clips with a star, and files xlip did not make, are never deleted", N::dim(), 12.0, HAlign::Left),
    }
}
