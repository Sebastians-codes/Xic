//! What can be done to what is picked, just above it on the timeline; with
//! nothing picked, to all of the clip. Pure.

use super::mixer::Picked;
use super::view::{Page, Shape};
use super::*;
use crate::services::xlip::frame::SHAPES;
use crate::ui::scene::HAlign;

const GAP: u32 = 6;
const NAME: u32 = 104;

/// A thing in the bar: how wide it is and how it is drawn.
pub type Thing<'a> = (u32, Box<dyn FnOnce(&mut Page, Rect) + 'a>);

pub fn button<'a>(w: u32, label: &'a str, act: Act, strong: bool) -> Thing<'a> {
    (w, Box::new(move |page, r| page.button(r, label, act, strong)))
}

fn text<'a>(w: u32, what: String) -> Thing<'a> {
    (w, Box::new(move |page, r| page.text(Rect::new(r.x + 8, r.y, r.w - 8, r.h), &what, N::fg(), 13.0, HAlign::Left)))
}

pub fn stepper<'a>(w: u32, label: &'a str, value: String, act: fn(bool) -> Act) -> Thing<'a> {
    (w, Box::new(move |page, r| page.stepper(r, label, &value, act)))
}

fn speeds<'a>(now: f64) -> Thing<'a> {
    let all: Vec<_> = SPEEDS.iter().enumerate().map(|(k, s)| (format!("{s}\u{d7}"), Some(Act::Speed(k as u8)))).collect();
    (SPEEDS.len() as u32 * 44, Box::new(move |page, r| page.choices(r, &all, SPEEDS.iter().position(|s| *s == now))))
}

pub fn tenths(n: u32) -> String {
    if n == 0 { "off".into() } else { format!("{} s", n as f64 / 10.0) }
}

/// `things` in a bar over the middle of `part`, inside `r`.
fn over(page: &mut Page, things: Vec<Thing>, part: Rect, r: Rect) {
    let w = (things.iter().map(|t| t.0 + GAP).sum::<u32>() + GAP).min(r.w);
    let x = (part.x + part.w / 2).saturating_sub(w / 2).max(r.x).min(r.right().saturating_sub(w));
    let bar = Rect::new(x, r.y, w, r.h);
    page.panel(bar, N::press_tint(), 14.0);
    // Down to what it is about.
    let at = (part.x + part.w / 2).clamp(bar.x + 14, bar.right() - 14);
    page.panel(Rect::new(at - 1, bar.bottom(), 2, 8), N::press_tint(), 0.0);
    row(page, things, Rect::new(bar.x + GAP, bar.y + 4, w - GAP, bar.h - 8));
}

/// Side by side, each narrower where they do not fit.
fn row(page: &mut Page, things: Vec<Thing>, r: Rect) -> u32 {
    let mut x = r.x;
    let gaps = things.len() as u32 * GAP;
    let all = things.iter().map(|t| t.0).sum::<u32>().max(1);
    let room = r.w.saturating_sub(gaps).min(all);
    for (w, draw) in things {
        let w = w * room / all;
        draw(page, Rect::new(x, r.y, w, r.h));
        x += w + GAP;
    }
    x
}

fn times(by: f64) -> String {
    format!("{:.2}\u{d7}", by)
}

/// The shape of all of the clip.
fn framed<'a>(edit: &Edit) -> Vec<Thing<'a>> {
    let shapes: Vec<_> = SHAPES.iter().enumerate().map(|(k, s)| (s.0.to_string(), Some(Act::Shape(k as u8)))).collect();
    let on = edit.frame.shape as usize;
    let mut things: Vec<Thing> = vec![(shapes.len() as u32 * 70, Box::new(move |page, r| page.choices(r, &shapes, Some(on))))];
    if on != 0 {
        things.push(button(136, "Blur around it", Act::Whole, edit.frame.whole));
    }
    if !edit.is_whole() {
        things.push(stepper(190, "CLOSER", times(edit.frame.by), Act::FrameBy));
    }
    things
}

pub fn draw(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let edit = p.edit(of);
    let r = shape.actions;
    let inner = Rect::new(r.x, r.y + 4, r.w, r.h - 8);
    if p.tab == Tab::Picture {
        if let Some((k, (from, to))) = p.picked_span(of) {
            let zoom = edit.zooms[k];
            let things = vec![
                text(NAME, format!("{:.1} s closer", to - from)),
                stepper(118, "", times(zoom.by), Act::FrameBy),
                stepper(160, "GENTLY", tenths(zoom.ease), Act::Ease),
                button(80, "Remove", Act::BlockGone, false),
            ];
            return over(page, things, shape.part(of, from, to), r);
        }
        row(page, framed(&edit), inner);
        return;
    }
    if p.tab == Tab::Text {
        if let (Some(text), Some((_, (from, to)))) = (p.text(), p.picked_span(of)) {
            return over(page, titling::things(p, &text), shape.part(of, from, to), r);
        }
        let x = row(page, vec![button(96, "Add text", Act::AddText, true)], inner);
        return page.text(Rect::new(x + 6, r.y, r.right() - x - 6, r.h), "or click below where it is to begin", N::dim(), 13.0, HAlign::Left);
    }
    if let (Tab::Sound, Some((k, (from, to)))) = (p.tab, p.picked_span(of)) {
        return over(page, music::things(&edit.songs[k]), shape.part(of, from, to), r);
    }
    if let Some(q) = p.part.filter(|_| p.tab == Tab::Sound) {
        return over(page, lane(p, &edit, of, q), shape.part(of, q.from, q.to), r);
    }
    if let Some((a, b)) = p.mark {
        return over(page, part(&edit, of, (a, b)), shape.part(of, a, b), r);
    }
    if let Some((k, cut)) = p.cut.and_then(|k| Some((k, *edit.cuts.get(k)?))) {
        let ways: Vec<_> = join::WAYS.iter().enumerate().map(|(k, w)| (w.1.to_string(), Some(Act::Way(k as u8)))).collect();
        let takes = if cut.way == join::Way::Cut { "\u{2013}".into() } else { tenths(cut.takes) };
        let choose: Thing = (ways.len() as u32 * 66, Box::new(move |page, r| page.choices(r, &ways, join::WAYS.iter().position(|w| w.0 == cut.way))));
        let things = vec![
            text(NAME, if cut.is_split() { "Split".into() } else { format!("{:.2} s cut", cut.to - cut.from) }),
            choose,
            stepper(112, "", takes, Act::Takes),
            button(84, if cut.is_split() { "Join" } else { "Put back" }, Act::PutBack(k as u8), false),
        ];
        return over(page, things, shape.part(of, cut.from, cut.to), r);
    }
    if p.tab == Tab::Sound {
        return page.text(inner, "Drag over a lane to mute, raise or fade just that part", N::dim(), 13.0, HAlign::Left);
    }
    let things: Vec<Thing> = vec![
        (80, Box::new(|page, r| page.text(r, "Whole clip", N::fg(), 13.0, HAlign::Left))),
        speeds(edit.speed),
        (8, Box::new(|_, _| {})),
        stepper(166, "FADE IN", tenths(edit.opens), Act::Opens),
        (4, Box::new(|_, _| {})),
        stepper(176, "FADE OUT", tenths(edit.closes), Act::Closes),
    ];
    let x = row(page, things, inner);
    page.text(Rect::new(x, inner.y, inner.right() - x, inner.h), "B splits it, a click picks a part", N::dim(), 12.0, HAlign::Right);
}

/// Of the clip from `a` to `b`.
fn part<'a>(edit: &Edit, of: &Source, (a, b): (f64, f64)) -> Vec<Thing<'a>> {
    let mut things = vec![text(68, format!("{:.2} s", b - a)), speeds(edit.speed_at((a + b) / 2.0))];
    if !of.tracks.is_empty() {
        things.push(button(60, "Mute", Act::Hush, mixer::hushed(edit, a, b)));
    }
    if edit.beside((a, b), false).is_some() {
        things.push(button(64, "Earlier", Act::Swap(false), false));
    }
    if edit.beside((a, b), true).is_some() {
        things.push(button(54, "Later", Act::Swap(true), false));
    }
    things.push(button(54, "Twice", Act::Twice, false));
    things.push(button(104, "Keep only this", Act::KeepOnly, false));
    things.push(button(78, "Cut out", Act::CutOut, true));
    things
}

/// Of one track.
fn lane<'a>(p: &Panel, edit: &Edit, of: &'a Source, q: Picked) -> Vec<Thing<'a>> {
    let part = q.part(edit, p.fade);
    let name = of.tracks.get(q.track).map_or("", |n| n);
    let mut things = vec![
        text(150, format!("{:.1} s  {name}", q.to - q.from)),
        button(60, "Mute", Act::Mute, part.percent == 0),
        stepper(112, "", format!("{}%", part.percent), Act::PartLevel),
        button(70, "Fade in", Act::FadeIn, false),
        button(76, "Fade out", Act::FadeOut, false),
        stepper(144, "FADE", tenths(part.fade), Act::PartFade),
    ];
    if edit.voices.len() > 1 {
        things.push(button(80, "Only this", Act::Alone, q.alone(edit)));
    }
    things
}
