//! The clip's sound to be mixed: a lane for each program under the strip and
//! on its time, with a switch and how loud it is before it. Pure.

use super::view::{Page, Shape};
use super::*;
use crate::services::xlip::voice::{Part, Voice, LOUDEST};
use crate::services::xlip::sound::MOST;

/// Bars on a lane, or up to as many again.
const BARS: usize = 136;
use crate::ui::render::film::Bars;
use crate::ui::scene::{HAlign, Item};

/// What is before the lanes.
pub const HEAD: u32 = 276;
const NAME: u32 = 106;
const SLIDER: u32 = 78;
/// No lane is higher.
const LANE: u32 = 34;
/// This close to as it was recorded, a slider is there.
const NEAR: u32 = 6;

/// The choices that need no lanes.
pub fn quick(of: &Source) -> [&'static str; 2] {
    match of.tracks.len() {
        0 | 1 => ["On", "Off"],
        _ if of.all => ["First only", "Everything"],
        _ => ["Own sound", "Everything"],
    }
}

/// What the quick choice `k` sets.
pub fn voices(tracks: usize, k: usize) -> Vec<Voice> {
    let on = |t: usize| if tracks > 1 { k == 1 || t == 0 } else { k == 0 };
    (0..tracks).map(|t| Voice { on: on(t), ..Voice::default() }).collect()
}

/// The quick choice that is set, or 2 for a mix of the user's own.
pub fn chosen(edit: &Edit) -> usize {
    (0..2).find(|&k| voices(edit.voices.len(), k) == edit.voices).unwrap_or(2)
}

/// How loud a slider is set that is pressed at `x` along `track`, in percent.
pub fn level(track: Rect, x: f64) -> u32 {
    let far = ((x - track.x as f64) / track.w.max(1) as f64).clamp(0.0, 1.0);
    let percent = (far * LOUDEST as f64).round() as u32;
    if percent.abs_diff(100) <= NEAR { 100 } else { percent }
}

/// A part picked out on a lane, which may be of no other loudness yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    pub track: usize,
    pub from: f64,
    pub to: f64,
}

impl Picked {
    /// It as it is now; what is new gets `fade`.
    pub fn part(&self, edit: &Edit, fade: u32) -> Part {
        let there = edit.voices.get(self.track).and_then(|v| v.part(self.from, self.to));
        there.copied().unwrap_or(Part { from: self.from, to: self.to, percent: 100, fade })
    }

    /// Whether every other track is silent there.
    pub fn alone(&self, edit: &Edit) -> bool {
        let silent = |v: &Voice| v.part(self.from, self.to).is_some_and(|p| p.percent == 0);
        edit.voices.len() > 1 && edit.voices.iter().enumerate().all(|(k, v)| k == self.track || silent(v))
    }
}

/// The highest of `wave` between two shares of it.
fn loudest(wave: &[f32], from: f64, to: f64) -> f32 {
    let last = wave.len().saturating_sub(1);
    let place = |share: f64| ((share * wave.len() as f64).max(0.0) as usize).min(last);
    wave[place(from)..=place(to).max(place(from))].iter().fold(0.0, |a, b| a.max(*b))
}

/// How long each bar is: even parts of the clip, so that they go along with it
/// however it is moved.
fn bar(span: super::span::Span, length: f64) -> f64 {
    length / (length / span.length() * BARS as f64).log2().ceil().exp2()
}

/// How high a bar is of what is `wave` high and played `gain` as loud.
fn height(wave: f32, gain: f64) -> f32 {
    (wave * (gain as f32).powf(0.3)).min(1.0)
}

/// Whether nothing at all is heard from `a` to `b`.
pub fn hushed(edit: &Edit, a: f64, b: f64) -> bool {
    edit.voices.iter().all(|v| v.part(a, b).is_some_and(|p| p.percent == 0))
}

/// How high each of the clip's lanes is, with `room` for all.
fn step(of: &Source, room: u32) -> u32 {
    (room / (of.tracks.len().min(MOST) as u32).max(1)).min(LANE)
}

/// Where they end that begin at `top`; without any, there is a line of text.
pub fn end(of: &Source, (top, bottom): (u32, u32)) -> u32 {
    top + if of.tracks.is_empty() { LANE } else { of.tracks.len().min(MOST) as u32 * step(of, bottom - top) }
}

/// The lanes, from `top` to `bottom`; the strip above them is `strip`.
pub fn lanes(page: &mut Page, p: &Panel, of: &Source, shape: &Shape, (top, bottom): (u32, u32)) {
    let edit = p.edit(of);
    let strip = shape.strip;
    let count = of.tracks.len().min(MOST) as u32;
    let step = step(of, bottom - top);
    let waves = p.waves();
    for (k, (name, voice)) in of.tracks.iter().zip(&edit.voices).take(MOST).enumerate() {
        let r = Rect::new(strip.x, top + k as u32 * step, strip.w, step - 4);
        if k == p.lane {
            page.panel(Rect::new(strip.x - HEAD - 6, r.y, HEAD, r.h), N::hover_tint(), 6.0);
        }
        head(page, name, voice, k as u8, Rect::new(strip.x - HEAD, r.y, HEAD, r.h));
        page.panel(r, N::hover_tint(), 6.0);
        let bars = waves.as_ref().and_then(|w| w.get(k)).map_or(&[][..], |w| w.as_slice());
        let span = shape.span(of);
        let wide = bar(span, of.length);
        let color = if voice.on { N::accent() } else { N::dot() };
        let first = (span.0 / wide).floor();
        let each = (first as u64..(span.1 / wide - 1e-6).ceil() as u64).filter(|_| !bars.is_empty()).map(|n| {
            let from = n as f64 * wide;
            let wave = loudest(bars, from / of.length, (from + wide) / of.length);
            let gain = voice.level(from + wide / 2.0, of.length);
            (height(wave, gain), if gain < 0.01 { N::dot() } else { color })
        });
        let each = each.collect();
        let px = |seconds: f64| (seconds / span.length() * r.w as f64) as f32;
        let inner = Rect::new(r.x, r.y + 2, r.w, r.h - 4);
        page.items.push(Item::Bars { rect: inner, bars: Bars { from: px(first * wide - span.0), wide: px(wide), each } });
        for other in voice.parts.iter().filter(|o| p.part.is_none_or(|q| (q.track, q.from) != (k, o.from))) {
            let part = shape.part(of, other.from, other.to);
            page.panel(Rect::new(part.x, r.y, part.w, r.h), N::press_tint(), 4.0);
        }
        if let Some(q) = p.part.filter(|q| q.track == k) {
            let span = shape.span(of);
            // Its corners are for fading what is not as loud as the rest.
            let part = voice.part(q.from, q.to).copied();
            let fades = part.map(|part| {
                let slope = part.slope(of.length);
                let (a, b) = ((q.from + slope).min(q.to), (q.to - slope).max(q.from));
                [(q.from > 0.0 && span.holds(a), shape.part(of, a, a).x), (q.to < of.length && span.holds(b), shape.part(of, b, b).x)]
            });
            picked(page, shape.part(of, q.from, q.to), (span.holds(q.from), span.holds(q.to)), fades, r);
        }
        page.hit(r, r, Act::Lane(k as u8));
    }
    let end = top + count * step - 4;
    // What is not in the copy is not heard in it either.
    let out = [0, 0, 0, 150];
    let gone = [(0.0, edit.start), (edit.end, of.length)];
    for (a, b) in gone.into_iter().chain(edit.cuts.iter().map(|c| (c.from, c.to))) {
        let part = shape.part(of, a, b);
        page.panel(Rect::new(part.x, top, part.w, end - top), out, 0.0);
    }
    let now = p.place();
    if !shape.span(of).holds(now) {
        return;
    }
    let at = shape.part(of, 0.0, now).right();
    page.panel(Rect::new(at.max(1) - 1, top - 2, 2, end - top + 4), [255, 255, 255, 240], 1.0);
}

/// The part picked out in the lane `r`, with an edge to pull at each end, and
/// a knob on top where it has faded, if it does.
fn picked(page: &mut Page, part: Rect, (start, end): (bool, bool), fades: Option<[(bool, u32); 2]>, r: Rect) {
    // An end out of sight is not there to be pulled.
    let ends = [(start, part.x, Act::PartStart), (end, part.right(), Act::PartEnd)].into_iter().filter(|e| e.0).map(|e| (e.1, e.2));
    let mut tint = N::accent();
    tint[3] = 60;
    page.panel(Rect::new(part.x, r.y, part.w, r.h), tint, 4.0);
    for (k, (there, x)) in fades.into_iter().flatten().enumerate() {
        // Never on the edge it belongs to.
        let start = k == 0;
        let x = if start { x.max(part.x + 13) } else { x.min(part.right().saturating_sub(13)) };
        if there && part.w >= 30 {
            let act = Act::Corner(start);
            let d = if page.over(act) { 11 } else { 9 };
            page.panel(Rect::new(x - d / 2, r.y, d, d), N::fg(), d as f32 / 2.0);
            page.hit(Rect::new(x - 6, r.y, 12, 12), r, act);
        }
    }
    for (at, act) in ends {
        let wide = if page.over(act) { 6 } else { 4 };
        page.panel(Rect::new(at.saturating_sub(wide / 2), r.y - 1, wide, r.h + 2), N::accent(), 2.0);
        page.hit(Rect::new(at.saturating_sub(6), r.y, 12, r.h), r, act);
    }
}

/// The switch, the name and how loud.
fn head(page: &mut Page, name: &str, voice: &Voice, k: u8, r: Rect) {
    let switch = Rect::new(r.x, r.y, 30 + NAME, r.h);
    let over = page.over(Act::Voice(k));
    let color = if voice.on { N::accent() } else if over { N::dot() } else { N::track() };
    page.panel(Rect::new(r.x, r.y + (r.h - 6) / 2, 22, 6), color, 3.0);
    let color = if voice.on || over { N::fg() } else { N::dim() };
    page.text(Rect::new(r.x + 30, r.y, NAME - 8, r.h), name, color, 12.0, HAlign::Left);
    page.hit(switch, switch, Act::Voice(k));

    let track = Rect::new(switch.right() + 8, r.y, SLIDER, r.h);
    let (x, mid) = (track.x as f32, r.y as f32 + r.h as f32 / 2.0);
    let far = voice.volume as f32 / LOUDEST as f32 * track.w as f32;
    let (fill, knob) = if voice.on { (N::accent(), N::fg()) } else { (N::dot(), N::dim()) };
    page.items.push(Item::Pill { x, y: mid - 2.0, w: track.w as f32, h: 4.0, color: N::track() });
    // As it was recorded.
    page.panel(Rect::new(track.x + track.w / 2, r.y + r.h / 2 - 4, 1, 8), N::dot(), 0.0);
    page.items.push(Item::Pill { x, y: mid - 2.0, w: far.max(4.0), h: 4.0, color: fill });
    let d = if page.over(Act::Volume(k)) { 12.0 } else { 10.0 };
    page.items.push(Item::Pill { x: x + far - d / 2.0, y: mid - d / 2.0, w: d, h: d, color: knob });
    page.hit(Rect::new(track.x - 6, r.y, track.w + 12, r.h), track, Act::Volume(k));

    let level = Rect::new(track.right() + 6, r.y, 38, r.h);
    let color = if page.over(Act::Level(k)) { N::fg() } else { N::dim() };
    page.text(level, &format!("{}%", voice.volume), color, 11.0, HAlign::Right);
    page.hit(level, level, Act::Level(k));
}
