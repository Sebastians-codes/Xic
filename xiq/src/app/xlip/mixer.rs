//! The clip's sound to be mixed: a lane for each program under the strip and
//! on its time, with a switch and how loud it is before it. Pure.

use super::view::{Page, Shape};
use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::voice::{Part, Voice, LOUDEST};
use crate::services::xlip::sound::MOST;
use crate::ui::scene::{HAlign, Item};

/// What is before the lanes.
pub const HEAD: u32 = 276;
const NAME: u32 = 106;
const SLIDER: u32 = 78;
/// No lane is higher.
const LANE: u32 = 34;
/// This close to as it was recorded, a slider is there.
const NEAR: u32 = 6;

/// The choices that need no lanes, for a clip of `tracks`.
pub fn quick(tracks: usize) -> [&'static str; 2] {
    if tracks > 1 { ["Game only", "Everything"] } else { ["On", "Off"] }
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

/// How high a bar is of what is `wave` high and played `gain` as loud.
fn height(wave: f32, gain: f64) -> f32 {
    (wave * (gain as f32).powf(0.3)).min(1.0)
}

/// What can be done to the part picked out, beside the time under the strip.
pub fn controls(page: &mut Page, p: &Panel, of: &Source, picked: Picked, r: Rect) {
    let edit = p.edit(of);
    let part = picked.part(&edit, p.fade);
    let name = of.tracks.get(picked.track).map_or("", |n| n);
    let mut x = r.right() + 8;
    let mut place = |w: u32| {
        x -= w + 8;
        Rect::new(x, r.y, w, r.h)
    };
    if edit.voices.len() > 1 {
        page.button(place(96), "Only this", Act::Alone, picked.alone(&edit));
    }
    page.stepper(place(150), "FADE", &format!("{} s", part.fade as f64 / 10.0), Act::PartFade);
    page.stepper(place(124), "", &format!("{}%", part.percent), Act::PartLevel);
    page.button(place(70), "Mute", Act::Mute, part.percent == 0);
    let left = Rect::new(r.x, r.y, x.saturating_sub(r.x + 12), r.h);
    page.text(left, &format!("{:.1} s of {name}", part.to - part.from), N::fg(), 13.0, HAlign::Left);
}

/// The lanes, from `top` to `bottom`; the strip above them is `strip`.
pub fn lanes(page: &mut Page, p: &Panel, of: &Source, shape: &Shape, (top, bottom): (u32, u32)) {
    let edit = p.edit(of);
    let strip = shape.strip;
    let count = of.tracks.len().min(MOST) as u32;
    let step = ((bottom - top) / count.max(1)).min(LANE);
    let waves = p.waves.as_ref().filter(|w| Some(&w.0) == p.path()).map(|w| w.1.clone());
    for (k, (name, voice)) in of.tracks.iter().zip(&edit.voices).take(MOST).enumerate() {
        let r = Rect::new(strip.x, top + k as u32 * step, strip.w, step - 4);
        if k == p.lane {
            page.panel(Rect::new(strip.x - HEAD - 6, r.y, HEAD, r.h), N::hover_tint(), 6.0);
        }
        head(page, name, voice, k as u8, Rect::new(strip.x - HEAD, r.y, HEAD, r.h));
        page.panel(r, N::hover_tint(), 6.0);
        let bars = waves.as_ref().and_then(|w| w.get(k)).map_or(&[][..], |w| w.as_slice());
        let each = r.w as f32 / bars.len().max(1) as f32;
        let color = if voice.on { N::accent_solid() } else { N::dot() };
        for (n, wave) in bars.iter().enumerate() {
            let at = (n as f64 + 0.5) / bars.len() as f64 * of.length;
            let gain = voice.level(at, of.length);
            let h = height(*wave, gain) * (r.h - 4) as f32 / 2.0;
            let half = (h.round() as u32).max(1);
            let color = if gain < 0.01 { N::dot() } else { color };
            let bar = Rect::new(r.x + (n as f32 * each) as u32 + 1, r.y + r.h / 2 - half, (each as u32).saturating_sub(1).max(1), half * 2);
            page.panel(bar, color, 1.0);
        }
        for other in voice.parts.iter().filter(|o| p.part.is_none_or(|q| (q.track, q.from) != (k, o.from))) {
            let part = shape.part(of, other.from, other.to);
            page.panel(Rect::new(part.x, r.y, part.w, r.h), N::press_tint(), 4.0);
        }
        if let Some(q) = p.part.filter(|q| q.track == k) {
            picked(page, shape.part(of, q.from, q.to), r);
        }
        page.hit(r, r, Act::Lane(k as u8));
    }
    let end = top + count * step - 4;
    // What is not in the copy is not heard in it either.
    let out = [0, 0, 0, 150];
    let gone = [(0.0, edit.start), (edit.end, of.length)];
    for &(a, b) in gone.iter().chain(&edit.cuts) {
        let part = shape.part(of, a, b);
        page.panel(Rect::new(part.x, top, part.w, end - top), out, 0.0);
    }
    let at = shape.part(of, 0.0, p.at).right();
    page.panel(Rect::new(at.max(1) - 1, top - 2, 2, end - top + 4), [255, 255, 255, 240], 1.0);
}

/// The part picked out in the lane `r`, with an edge to pull at each end.
fn picked(page: &mut Page, part: Rect, r: Rect) {
    let mut tint = N::accent_solid();
    tint[3] = 60;
    page.panel(Rect::new(part.x, r.y, part.w, r.h), tint, 4.0);
    for (at, act) in [(part.x, Act::PartStart), (part.right(), Act::PartEnd)] {
        let wide = if page.over(act) { 6 } else { 4 };
        page.panel(Rect::new(at.saturating_sub(wide / 2), r.y - 1, wide, r.h + 2), N::accent_solid(), 2.0);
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
    let (fill, knob) = if voice.on { (N::accent_solid(), N::fg()) } else { (N::dot(), N::dim()) };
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
