//! The column beside the clips: what the open one is, how large its copy is to
//! be, and the button that makes and copies it. What xlip asks or says is
//! there too, where the eye is. Pure.

use super::view::{size, title, Page};
use super::*;
use crate::services::xlip::keep::days_left;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

const COPY: u32 = 44;
/// Lower than this, there is only room for what is asked most.
const TALL: u32 = 390;

/// What a copy can be made to fit, and whom that suits.
const WAYS: [(Act, &str, &str); 4] = [
    (Act::Size(0), "Best", "As good as it was recorded"),
    (Act::Size(1), "10 MB", "Fits Discord without Nitro"),
    (Act::Size(2), "20 MB", "Between the two"),
    (Act::Size(3), "50 MB", "Fits Discord with Nitro Basic"),
];

pub fn column(page: &mut Page, p: &Panel, rules: Rules, r: Rect, now: u64) {
    let foot = Rect::new(r.x, r.bottom() - 30, r.w, 30);
    let main = Rect::new(r.x, foot.y - 8 - COPY, r.w, COPY);
    let said = Rect::new(r.x, main.y - 24, r.w, 20);
    if let Some(ask) = &p.ask {
        asked(page, ask, said, main);
    }
    let Some(clip) = p.clips.get(p.sel) else { return };
    let y = heading(page, p, clip, days_left(clip, rules, now), r);
    let Some(of) = p.source() else {
        let why = match p.found.contains_key(&clip.path) {
            true if clip.sound => "This file cannot be read as sound.",
            true => "This file cannot be read as a video.",
            false => "",
        };
        page.text(Rect::new(r.x, y, r.w, 20), why, N::dim(), 13.0, HAlign::Left);
        if p.ask.is_none() {
            page.button(Rect::new(r.x, foot.y, 90, foot.h), "Delete", Act::Delete, false);
        }
        return;
    };
    let edit = p.edit(&of);
    options(page, p, &edit, &of, Rect::new(r.x, y, r.w, said.y - y), r.h >= TALL);
    if p.ask.is_some() {
        return;
    }
    let all = [("Edit", Tab::Edit.act()), ("Save file", Act::Make), ("Rename", Act::Rename), ("Delete", Act::Delete)];
    let each = (foot.w + 8) / all.len() as u32;
    for (k, (label, act)) in all.into_iter().enumerate() {
        page.button(Rect::new(foot.x + k as u32 * each, foot.y, each - 8, foot.h), label, act, false);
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
        true if r.h < TALL => {}
        true => page.text(said, if of.is_sound() { "or drag it where you want it" } else { "or drag the video where you want it" }, N::dim(), 12.0, HAlign::Center),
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
    if !clip.project {
        let star = Rect::new(r.right() - 26, r.y - 1, 26, 26);
        let color = if clip.starred { N::accent() } else if page.over(Act::Star) { N::fg() } else { N::dot() };
        page.items.push(Item::Icon { rect: Rect::new(star.x + 4, star.y + 4, 18, 18), icon: Icon::Star, color });
        page.hit(star, star, Act::Star);
    }
    let mut about: Vec<String> = when.into_iter().collect();
    match days {
        Some(0) => about.push("deleted today".into()),
        Some(1) => about.push("deleted in 1 day".into()),
        Some(d) => about.push(format!("deleted in {d} days")),
        None if clip.project => about.push(match p.works.clips(&clip.path) {
            1 => "1 clip".into(),
            n => format!("{n} clips"),
        }),
        None => about.push(size(clip.bytes)),
    }
    if clip.used {
        about.push("in a project".into());
    } else if !clip.project && p.works.edits.contains_key(&clip.path) {
        about.push("edited".into());
    }
    page.text(Rect::new(r.x, r.y + 26, r.w, 18), &about.join("  \u{b7}  "), N::dim(), 12.0, HAlign::Left);
    r.y + 26 + 18 + 12
}

/// The choice `by` further along `of` choices that can be had.
fn along(now: usize, up: bool, had: impl Fn(usize) -> bool, of: usize) -> usize {
    let there = if up { (now + 1..of).find(|&k| had(k)) } else { (0..now).rev().find(|&k| had(k)) };
    there.unwrap_or(now)
}

/// The size `now`, of a file that would have `own` MB, made larger or
/// smaller; `None` is as good as it was recorded.
pub fn sized(now: Option<u32>, own: u32, up: bool) -> Option<u32> {
    let step = |m: u32| match m {
        0..10 => 1,
        10..100 => 5,
        100..500 => 25,
        _ => 100,
    };
    let now = now.unwrap_or(own).min(own);
    let next = match up {
        true => (now / step(now) + 1) * step(now),
        false => {
            let by = step(now.saturating_sub(1));
            (now.saturating_sub(1) / by * by).max(1)
        }
    };
    (next < own).then_some(next)
}

/// What a wanted size of `m` MB comes to.
fn comes_to(m: u32, edit: &Edit, of: &Source) -> String {
    let most = m as u64 * 1_000_000;
    let best = Edit { quality: Quality::Best, ..edit.clone() }.bytes(of);
    match () {
        _ if best <= most => format!("It is only {} at its best", size(best)),
        _ if edit.bytes(of) > most => "Too small for so long a video".into(),
        _ => format!("No larger than {m} MB"),
    }
}

/// What the copy of sound alone is.
pub fn comes_out(edit: &Edit, of: &Source) -> String {
    let kind = if edit.is_the_file(of) { "as it is" } else { "MP3" };
    format!("{:.1} s  \u{b7}  {kind}  \u{b7}  about {}", edit.length(), size(edit.bytes(of)))
}

/// How large the copy is to be, in all that means.
pub fn options(page: &mut Page, p: &Panel, edit: &Edit, of: &Source, r: Rect, tall: bool) {
    if of.is_sound() {
        page.text(Rect { h: 20, ..r }, &comes_out(edit, of), N::fg(), 13.0, HAlign::Left);
        if edit.sounds() {
            page.button(Rect::new(r.x, r.y + 30, r.w, 30), "To the soundboard", Act::Board, false);
        }
        return;
    }
    let on = match edit.quality {
        Quality::Best => Some(0),
        Quality::Megabytes(m) => SIZES.iter().position(|s| *s == m).map(|k| k + 1),
        Quality::Megabits(_) => None,
    };
    let ways: Vec<_> = WAYS.iter().map(|w| (w.1.to_string(), Some(w.0))).collect();
    page.choices(Rect::new(r.x, r.y, r.w, 32), &ways, on);
    let whom = match (on, edit.quality) {
        _ if p.typing => "Type the MB it may have, then Enter".into(),
        (Some(k), _) => WAYS[k].2.to_string(),
        (_, Quality::Megabytes(m)) => comes_to(m, edit, of),
        _ => "By the bitrate you set".into(),
    };
    let at = Rect::new(r.x, r.y + 38, r.w, 30);
    page.text(at, "File size", N::fg(), 13.0, HAlign::Left);
    let value = match edit.quality {
        _ if p.typing => format!("{}\u{2502} MB", p.typed),
        Quality::Megabytes(m) => format!("{m} MB"),
        _ => size(edit.bytes(of)),
    };
    page.number(Rect::new(at.right() - 164, at.y, 164, at.h), &value, p.typing, Act::TypeSize, Act::Exact);
    if tall {
        page.text(Rect::new(r.x, r.y + 70, r.w, 18), &whom, N::dim(), 12.0, HAlign::Left);
    }

    // From small to as it was recorded.
    let sizes = HEIGHTS.len() + 1;
    let act_of = |k: usize| Act::Height(if k + 1 == sizes { 0 } else { (sizes - 1 - k) as u8 });
    let had = |k: usize| k + 1 == sizes || HEIGHTS[sizes - 2 - k] < edit.lines(of);
    let size_now = edit.height.and_then(|h| HEIGHTS.iter().position(|x| *x == h)).map_or(sizes - 1, |k| sizes - 2 - k);
    let picture = edit.height.map_or("as recorded".into(), |h| format!("{h}p"));
    let rate_now = RATES.iter().position(|r| *r == edit.rate).unwrap_or(0);
    // No smoother than it was recorded.
    let smooth = |k: usize| RATES[k] <= of.rate;
    let sized = |up: bool| act_of(along(size_now, up, had, sizes));
    let rated = |up: bool| Act::Rate(along(rate_now, up, smooth, RATES.len()) as u8);
    let rate = format!("{} fps", edit.rate);
    let y = r.y + if tall { 94 } else { 70 };
    let y = match tall {
        true => {
            let row = |page: &mut Page, k: u32, label: &str| {
                let at = Rect::new(r.x, y + k * 36, r.w, 30);
                page.text(at, label, N::fg(), 13.0, HAlign::Left);
                Rect::new(at.right() - 164, at.y, 164, at.h)
            };
            let at = row(page, 0, "Picture");
            page.stepper(at, "", &picture, sized);
            let at = row(page, 1, "Smoothness");
            page.stepper(at, "", &rate, rated);
            let at = row(page, 2, "Bitrate");
            let bits = if let Quality::Megabits(m) = edit.quality { format!("{m} Mbit/s") } else { "automatic".into() };
            page.stepper(at, "", &bits, Act::Bits);
            y + 3 * 36
        }
        false => {
            let half = (r.w - 8) / 2;
            page.stepper(Rect::new(r.x, y, half, 30), "", &picture, sized);
            page.stepper(Rect::new(r.x + half + 8, y, half, 30), "", &rate, rated);
            y + 30
        }
    };
    if p.tab.edits() {
        // It is said over the button there.
        return;
    }
    let (w, h) = edit.size(of);
    if !tall && p.typing {
        return page.text(Rect::new(r.x, y + 2, r.w, 18), &whom, N::dim(), 12.0, HAlign::Left);
    }
    let result = format!("{:.1} s  \u{b7}  {w}\u{d7}{h}  \u{b7}  about {}", edit.length(), size(edit.bytes(of)));
    page.text(Rect::new(r.x, y + 2, r.w, 18), &result, N::fg(), 12.0, HAlign::Left);
    let board = Rect::new(r.x, y + 28, r.w, 30);
    if edit.sounds() && board.bottom() + 4 <= r.bottom() {
        page.button(board, "Only its sound, to the soundboard", Act::Board, false);
    }
}

/// The button while a copy is made: how far it is, and a way to stop.
pub fn making(page: &mut Page, r: Rect, far: f32) {
    page.panel(r, N::track(), 14.0);
    let w = (r.w as f32 * far) as u32;
    page.panel(Rect::new(r.x, r.y, w.max(28), r.h), N::press_tint(), 14.0);
    page.text(Rect::new(r.x + 16, r.y, 100, r.h), &format!("{:.0}%", far * 100.0), N::fg(), 15.0, HAlign::Left);
    page.button(Rect::new(r.right() - 76, r.y + 8, 66, r.h - 16), "Stop", Act::Stop, false);
}

pub fn asked(page: &mut Page, ask: &Ask, said: Rect, main: Rect) {
    let (what, yes) = match ask {
        Ask::Delete(path, _) if path.extension().is_some_and(|x| x == "json") => ("Delete this project? Its clips stay.".to_string(), "Delete"),
        Ask::Delete(path, 0) if path.extension().is_some_and(|x| x != "mp4") => ("Delete this sound for good?".to_string(), "Delete"),
        Ask::Delete(_, 0) => ("Delete this clip for good?".to_string(), "Delete"),
        Ask::Delete(_, 1) => ("A project has it, too. Delete it?".to_string(), "Delete"),
        Ask::Delete(_, n) => (format!("{n} projects have it, too. Delete it?"), "Delete"),
        Ask::Rules(_, 1) => ("That deletes 1 clip now.".to_string(), "Delete it"),
        Ask::Rules(_, n) => (format!("That deletes {n} clips now."), "Delete them"),
    };
    page.text(said, &what, N::fg(), 13.0, HAlign::Center);
    let each = (main.w - 8) / 2;
    page.button(Rect::new(main.x, main.y, each, main.h), "Keep", Act::No, false);
    page.button(Rect::new(main.x + each + 8, main.y, each, main.h), yes, Act::Yes, true);
}
