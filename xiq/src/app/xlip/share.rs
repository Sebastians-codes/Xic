//! The column beside the player: what the clip is, how large its copy is to
//! be, and the button that makes and copies it. What xlip asks or says is
//! there too, where the eye is. Pure.

use super::view::{fit, size, title, Page};
use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::keep::days_left;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

const OPTION: u32 = 40;
const COPY: u32 = 44;

/// What a copy is for: its choice, its name, and whom it suits.
const WAYS: [(Act, &str, &str); 3] =
    [(Act::Size(0), "Best quality", ""), (Act::Size(3), "50 MB", "Discord Nitro Basic"), (Act::Size(1), "10 MB", "Discord without Nitro")];

pub fn column(page: &mut Page, p: &Panel, rules: Rules, r: Rect, now: u64) {
    let foot = Rect::new(r.x, r.bottom() - 30, r.w, 30);
    let main = Rect::new(r.x, foot.y - 8 - COPY, r.w, COPY);
    let said = Rect::new(r.x, main.y - 26, r.w, 20);
    if let Some(ask) = &p.ask {
        asked(page, ask, said, main);
    }
    let Some(clip) = p.clips.get(p.sel) else { return };
    let y = heading(page, p, clip, days_left(clip, rules, now), r);
    let Some(of) = p.source() else {
        let why = if p.found.contains_key(&clip.path) { "This file cannot be read as a video." } else { "" };
        page.text(Rect::new(r.x, y, r.w, 20), why, N::dim(), 13.0, HAlign::Left);
        if p.ask.is_none() {
            page.button(Rect::new(r.x, foot.y, 90, foot.h), "Delete", Act::Delete, false);
        }
        return;
    };
    let edit = p.edit(&of);
    options(page, &edit, &of, Rect::new(r.x, y, r.w, 0));
    if p.ask.is_some() {
        return;
    }
    let each = (foot.w - 16) / 3;
    for (k, (label, act)) in [("Save file", Act::Make), ("Rename", Act::Rename), ("Delete", Act::Delete)].into_iter().enumerate() {
        page.button(Rect::new(foot.x + k as u32 * (each + 8), foot.y, if k == 2 { foot.w - 2 * (each + 8) } else { each }, foot.h), label, act, false);
    }
    if let Some(far) = p.making {
        making(page, main, far);
        page.text(said, "Making the copy", N::dim(), 12.0, HAlign::Center);
        return;
    }
    let fill = if page.over(Act::Copy) { N::fg() } else { N::accent() };
    page.panel(main, fill, 14.0);
    page.text(main, "Copy", N::on_accent(), 15.0, HAlign::Center);
    page.hit(main, main, Act::Copy);
    match p.note.is_empty() {
        true => page.text(said, "or drag the video where you want it", N::dim(), 12.0, HAlign::Center),
        false => page.text(said, &p.note, N::fg(), 12.0, HAlign::Center),
    }
}

/// The clip's name, its star and what it is; returns where that ends.
fn heading(page: &mut Page, p: &Panel, clip: &Kept, days: Option<u64>, r: Rect) -> u32 {
    let (name, when) = title(&clip.path);
    let shown = p.naming.as_ref().map_or(name, |n| format!("{n}\u{2502}"));
    if p.naming.is_some() {
        page.panel(Rect::new(r.x - 8, r.y - 2, r.w - 24, 28), N::field_tint(), 8.0);
    }
    page.text(Rect::new(r.x, r.y, r.w - 40, 24), &shown, N::fg(), 18.0, HAlign::Left);
    let star = Rect::new(r.right() - 26, r.y - 1, 26, 26);
    let color = if clip.starred { N::accent_solid() } else if page.over(Act::Star) { N::fg() } else { N::dot() };
    page.items.push(Item::Icon { rect: Rect::new(star.x + 4, star.y + 4, 18, 18), icon: Icon::Star, color });
    page.hit(star, star, Act::Star);
    let mut about: Vec<String> = when.into_iter().collect();
    match days {
        Some(0) => about.push("deleted today".into()),
        Some(1) => about.push("deleted in 1 day".into()),
        Some(d) => about.push(format!("deleted in {d} days")),
        None => about.push(size(clip.bytes)),
    }
    page.text(Rect::new(r.x, r.y + 26, r.w, 18), &about.join("  \u{b7}  "), N::dim(), 12.0, HAlign::Left);
    r.y + 26 + 18 + 14
}

fn options(page: &mut Page, edit: &Edit, of: &Source, r: Rect) {
    let on = match edit.quality {
        Quality::Best => Some(0),
        Quality::Megabytes(50) => Some(1),
        Quality::Megabytes(10) => Some(2),
        _ => None,
    };
    let own = match edit.quality {
        Quality::Megabytes(m) => format!("{m} MB"),
        Quality::Megabits(m) => format!("{m} Mbit/s"),
        Quality::Best => String::new(),
    };
    let mut y = r.y;
    let mut row = |page: &mut Page, act: Option<Act>, name: &str, whom: &str, on: bool| {
        let at = Rect::new(r.x, y, r.w, OPTION);
        y += OPTION + 6;
        let over = act.is_some_and(|a| page.over(a));
        page.panel(at, if on { N::track() } else if over { N::press_tint() } else { N::hover_tint() }, 12.0);
        let (x, mid) = (at.x as f32 + 14.0, at.y as f32 + at.h as f32 / 2.0);
        page.items.push(Item::Pill { x, y: mid - 7.0, w: 14.0, h: 14.0, color: if on { N::accent_solid() } else { N::dot() } });
        page.items.push(Item::Pill { x: x + 2.0, y: mid - 5.0, w: 10.0, h: 10.0, color: N::solid(N::bar_bg()) });
        if on {
            page.items.push(Item::Pill { x: x + 4.0, y: mid - 3.0, w: 6.0, h: 6.0, color: N::accent_solid() });
        }
        page.text(Rect::new(at.x + 38, at.y, 130, at.h), name, if on || over { N::fg() } else { N::dim() }, 14.0, HAlign::Left);
        page.text(Rect::new(at.x + 150, at.y, at.w - 164, at.h), whom, N::dim(), 12.0, HAlign::Right);
        if let Some(act) = act {
            page.hit(at, at, act);
        }
    };
    for (k, (act, name, whom)) in WAYS.into_iter().enumerate() {
        let about = format!("about {}", size(Edit { quality: Quality::Best, ..edit.clone() }.bytes(of)));
        row(page, Some(act), name, if k == 0 { &about } else { whom }, on == Some(k));
    }
    if on.is_none() {
        row(page, None, &own, "of your own", true);
    }
    let height = edit.height.unwrap_or(of.h).min(of.h);
    let (w, h) = if height == of.h { (of.w, of.h) } else { fit((of.w, of.h), (u32::MAX, height)) };
    let result = format!("{:.1} s  \u{b7}  {w}\u{d7}{h}  \u{b7}  {} fps", edit.length(), edit.rate);
    page.text(Rect::new(r.x, y + 2, r.w, 18), &result, N::dim(), 12.0, HAlign::Left);
}

/// The button while a copy is made: how far it is, and a way to stop.
fn making(page: &mut Page, r: Rect, far: f32) {
    page.panel(r, N::track(), 14.0);
    let w = (r.w as f32 * far) as u32;
    page.panel(Rect::new(r.x, r.y, w.max(28), r.h), N::press_tint(), 14.0);
    page.text(Rect::new(r.x + 16, r.y, 100, r.h), &format!("{:.0}%", far * 100.0), N::fg(), 15.0, HAlign::Left);
    page.button(Rect::new(r.right() - 76, r.y + 8, 66, r.h - 16), "Stop", Act::Stop, false);
}

fn asked(page: &mut Page, ask: &Ask, said: Rect, main: Rect) {
    let (what, yes) = match ask {
        Ask::Delete(_) => ("Delete this clip for good?".to_string(), "Delete"),
        Ask::Rules(_, 1) => ("That deletes 1 clip now.".to_string(), "Delete it"),
        Ask::Rules(_, n) => (format!("That deletes {n} clips now."), "Delete them"),
    };
    page.text(said, &what, N::fg(), 13.0, HAlign::Center);
    let each = (main.w - 8) / 2;
    page.button(Rect::new(main.x, main.y, each, main.h), "Keep", Act::No, false);
    page.button(Rect::new(main.x + each + 8, main.y, each, main.h), yes, Act::Yes, true);
}
