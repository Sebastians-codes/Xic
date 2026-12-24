//! What is under the strip, one thing at a time: the clips, how fast, how it
//! sounds, how good, and what is recorded. Pure.

use super::view::{clock, fine_clock, size, title, Page, Recorder, Shape, ROW, SIZES, SOUNDS};
use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::edit::Cut;
use crate::services::xlip::join::{self, Way};
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Clips,
    Edit,
    Sound,
    Quality,
    Recorder,
}

pub const TABS: [Tab; 5] = [Tab::Clips, Tab::Edit, Tab::Sound, Tab::Quality, Tab::Recorder];

impl Tab {
    /// The one `by` further, round and round.
    pub fn next(self, by: isize) -> Tab {
        let at = TABS.iter().position(|t| *t == self).unwrap_or(0) as isize;
        TABS[(at + by).rem_euclid(TABS.len() as isize) as usize]
    }

    /// Its name, with what is set there if that is not how the clip was.
    fn label(self, p: &Panel, rec: Option<&Recorder>) -> String {
        let of = p.source();
        let edit = of.as_ref().map(|of| p.edit(of));
        match (self, edit, of) {
            (Tab::Clips, ..) if p.clips.len() > 1 => format!("Clips  {}", p.clips.len()),
            (Tab::Clips, ..) => "Clips".into(),
            (Tab::Edit, Some(e), _) if e.speed != 1.0 => format!("Edit  {}\u{d7}", e.speed),
            (Tab::Edit, Some(e), _) if !e.paces.is_empty() || !e.cuts.is_empty() => format!("Edit  {:.1} s", e.length()),
            (Tab::Edit, ..) => "Edit".into(),
            (Tab::Sound, Some(e), Some(of)) if of.tracks.len() > 1 => match mixer::chosen(&e) {
                0 => "Sound  game".into(),
                1 => "Sound  all".into(),
                _ => "Sound  mix".into(),
            },
            (Tab::Sound, ..) => "Sound".into(),
            (Tab::Quality, Some(e), _) if e.height.is_some() => format!("Quality  {}p", e.height.unwrap_or(0)),
            (Tab::Quality, ..) => "Quality".into(),
            (Tab::Recorder, ..) if rec.is_some_and(|r| r.on) => "Recorder  on".into(),
            (Tab::Recorder, ..) => "Recorder".into(),
        }
    }
}

/// The names side by side; beside them the time, or what a mark is for.
pub fn bar(page: &mut Page, p: &Panel, rec: Option<&Recorder>, r: Rect) {
    let mut x = r.x;
    for (k, tab) in TABS.into_iter().enumerate() {
        let label = tab.label(p, rec);
        let w = page.fonts.measure(Family::Sans, &label, 13.0, 0.0) + 30;
        let at = Rect::new(x, r.y, w, r.h);
        x += w + 6;
        let act = Act::Tab(k as u8);
        let on = tab == p.tab;
        if on || page.over(act) {
            page.panel(at, if on { N::press_tint() } else { N::hover_tint() }, r.h as f32 / 2.0);
        }
        page.text(at, &label, if on || page.over(act) { N::fg() } else { N::dim() }, 13.0, HAlign::Center);
        page.hit(at, at, act);
    }
    if (p.mark.is_none() || p.tab == Tab::Edit) && p.source().is_some_and(|of| !p.edit(&of).is_none(&of)) {
        page.button(Rect::new(r.right() - 230, r.y + 2, 112, r.h - 4), "Undo changes", Act::Reset, false);
    }
    time(page, p, Rect::new(x + 8, r.y, r.right().saturating_sub(x + 8), r.h));
}

pub fn time(page: &mut Page, p: &Panel, r: Rect) {
    let Some(of) = p.source() else { return };
    if let Some((a, b)) = p.mark.filter(|_| p.tab != Tab::Edit) {
        let w = 136;
        return page.button(Rect::new(r.right() - w, r.y, w, r.h), &format!("Cut out {:.1} s", (b - a).abs()), Act::CutOut, true);
    }
    page.text(r, &format!("{} / {}", if p.span.is_some() { fine_clock(p.at) } else { clock(p.at) }, clock(of.length)), N::dim(), 13.0, HAlign::Right);
}

pub fn content(page: &mut Page, p: &Panel, rules: Rules, rec: Option<&Recorder>, shape: &Shape, r: Rect) {
    let of = p.source();
    match (p.tab, of) {
        (Tab::Clips, _) => cards(page, p, rec, r),
        (Tab::Recorder, _) => recorder(page, p, rules, rec, r),
        (_, None) => page.text(Rect { h: 40, ..r }, "Pick a clip first", N::dim(), 13.0, HAlign::Left),
        (Tab::Edit, Some(of)) => editor(page, p, &of, r),
        (Tab::Quality, Some(of)) => quality(page, p, &of, r),
        (Tab::Sound, Some(of)) if of.tracks.is_empty() => {
            page.text(Rect { h: 40, ..r }, "No sound was recorded in this clip", N::dim(), 13.0, HAlign::Left);
        }
        (Tab::Sound, Some(of)) => {
            let top = Rect { h: ROW, ..r };
            match p.part {
                Some(part) => mixer::controls(page, p, &of, part, top),
                None => page.text(top, "Drag over a lane to mute, raise or fade just that part", N::dim(), 12.0, HAlign::Left),
            }
            mixer::lanes(page, p, &of, &shape.mixing(), (r.y + ROW + 8, r.bottom() + 4));
        }
    }
}

const SLIM: f32 = 150.0;
const WIDE: f32 = 212.0;
const EDGE_FADE: u32 = 60;

fn card_w(i: usize, p: f32) -> f32 {
    SLIM + (WIDE - SLIM) * (1.0 - (i as f32 - p).abs()).clamp(0.0, 1.0)
}

fn cards(page: &mut Page, p: &Panel, rec: Option<&Recorder>, r: Rect) {
    let n = p.clips.len();
    if n == 0 {
        let how = match rec {
            Some(rec) if rec.on => format!("Press {} while you play: the last {} seconds are kept.", rec.key, rec.seconds),
            _ => "Turn recording on under Recorder, then press its key while you play.".into(),
        };
        page.text(Rect::new(r.x, r.y + 40, r.w, 26), "No clips yet", N::fg(), 18.0, HAlign::Center);
        return page.text(Rect::new(r.x, r.y + 70, r.w, 20), &how, N::dim(), 13.0, HAlign::Center);
    }
    let pos = p.pos.value().clamp(0.0, n.saturating_sub(1) as f32);
    // Every card but the (at most two) at the selection is slim: where one is
    // follows without going over those before it.
    let i0 = pos.floor() as usize;
    let gap = 10.0;
    let left = |i: usize| {
        let wide = [i0, i0 + 1].iter().filter(|&&k| k < i).map(|&k| card_w(k, pos) - SLIM).sum::<f32>();
        i as f32 * (SLIM + gap) + wide
    };
    let centre = |i: usize| left(i) + card_w(i, pos) / 2.0;
    let focus = centre(i0) + (centre(i0 + 1) - centre(i0)) * (pos - i0 as f32);
    // The selection in the middle, but no gap before the first nor after the last.
    let all = n as f32 * (SLIM + gap) - gap + WIDE - SLIM;
    let start = ((r.x + r.w / 2) as f32 - focus).max(r.right() as f32 - 3.0 - all).min(r.x as f32 + 3.0);
    let beyond = (start < r.x as f32, start + all > r.right() as f32);
    let reach = (r.w as f32 / (SLIM + gap)).ceil() as usize + 2;
    let h = r.h - 34;
    for i in i0.saturating_sub(reach)..(i0 + reach + 1).min(n) {
        let (l, w) = ((start + left(i)).round(), card_w(i, pos).round());
        if l + w <= r.x as f32 || l >= r.right() as f32 || l < 4.0 {
            continue;
        }
        card(page, p, i, Rect::new(l as u32, r.y + 4, w as u32, h), r, beyond);
    }
}

/// The clip `i` at `rect`, in the row `r`, which fades where there is more.
fn card(page: &mut Page, p: &Panel, i: usize, rect: Rect, r: Rect, (before, after): (bool, bool)) {
    let clip = &p.clips[i];
    if i == p.sel {
        page.panel(Rect::new(rect.x - 3, rect.y - 3, rect.w + 6, rect.h + 6), N::accent(), 13.0);
    }
    let act = Act::Card(i as u16);
    let dim = if page.over(act) { 0.0 } else { (i as f32 - p.pos.value()).abs().min(1.0) * 0.35 };
    let edges = (r.x - if before { 0 } else { r.x.min(EDGE_FADE) }, r.right() + if after { 0 } else { EDGE_FADE });
    let fade = (before || after).then_some((edges.0, edges.1, EDGE_FADE));
    let found = p.found.get(&clip.path).and_then(|f| f.as_ref());
    match found {
        Some((_, px)) => page.items.push(Item::Cover { rect, radius: 10.0, sw: STILL.0, sh: STILL.1, px: px.clone(), dim, fade }),
        None => {
            // Not see-through to the rim behind it.
            page.panel(rect, N::solid(N::bg()), 10.0);
            page.panel(rect, N::hover_tint(), 10.0);
        }
    }
    let area = Rect::intersect(rect, r);
    if area == rect {
        if clip.starred {
            page.items.push(Item::Icon { rect: Rect::new(rect.right() - 22, rect.y + 8, 14, 14), icon: Icon::Star, color: [255, 255, 255, 235] });
        }
        if let Some((of, _)) = found {
            let at = Rect::new(rect.right() - 46, rect.bottom() - 26, 38, 18);
            page.panel(at, [0, 0, 0, 150], 6.0);
            let s = of.length.round() as u64;
            page.text(at, &format!("{}:{:02}", s / 60, s % 60), [255, 255, 255, 235], 11.0, HAlign::Center);
        }
        let (name, when) = title(&clip.path);
        let color = if i == p.sel { N::fg() } else { N::dim() };
        page.text(Rect::new(rect.x, rect.bottom() + 8, rect.w, 18), &when.unwrap_or(name), color, 12.0, HAlign::Center);
    }
    page.hit(area, area, act);
}

/// `label` in front of what is set, `w` wide in all; returns where that goes.
fn labelled(page: &mut Page, r: Rect, label: &str, control: u32) -> Rect {
    page.text(Rect::new(r.x, r.y, r.w.saturating_sub(control + 8), r.h), label, N::fg(), 13.0, HAlign::Left);
    Rect::new(r.right().saturating_sub(control), r.y + (r.h - 28) / 2, control, 28)
}

/// Exact places on the clip, and what is done to the part marked, or to all
/// of it.
fn editor(page: &mut Page, p: &Panel, of: &Source, r: Rect) {
    let edit = p.edit(of);
    let mut x = r.x;
    let mut place = |w: u32| {
        x += w + 8;
        Rect::new(x - w - 8, r.y, w, 32)
    };
    page.button(place(44), "\u{2039}", Act::Step(false), false);
    page.button(place(84), if p.playing { "Pause" } else { "Play" }, Act::Player, false);
    page.button(place(44), "\u{203a}", Act::Step(true), false);
    let _ = place(8);
    page.button(place(110), "Start here", Act::StartHere, false);
    page.button(place(110), "End here", Act::EndHere, false);
    let mut at = Rect::new(r.right() - 40, r.y, 40, 32);
    page.button(at, "+", Act::Zoom(true), false);
    at.x -= 48;
    page.button(at, "\u{2212}", Act::Zoom(false), false);
    page.text(Rect::new(at.x - 88, at.y, 76, at.h), "Zoom", N::dim(), 13.0, HAlign::Right);

    let y = r.y + 32 + 26;
    if let Some((k, cut)) = p.cut.and_then(|k| Some((k, *edit.cuts.get(k)?))) {
        return transition(page, &edit, (k, cut), Rect::new(r.x, y, r.w, r.bottom() - y));
    }
    let (what, speed) = match p.mark {
        Some((a, b)) => (format!("{:.2} s picked", b - a), edit.speed_at((a + b) / 2.0)),
        None => ("The whole clip".into(), edit.speed),
    };
    page.text(Rect::new(r.x, y, r.w / 2, 20), &what, N::fg(), 14.0, HAlign::Left);
    let lasts = format!("the clip lasts {:.1} s", edit.length());
    page.text(Rect::new(r.x + r.w / 2, y, r.w / 2, 20), &lasts, N::dim(), 13.0, HAlign::Right);
    let y = y + 20 + 10;
    let beside = if p.mark.is_some() { 236 } else { 0 };
    let speeds: Vec<_> = SPEEDS.iter().enumerate().map(|(k, s)| (format!("{s}\u{d7}"), Some(Act::Speed(k as u8)))).collect();
    page.choices(Rect::new(r.x, y, r.w - beside, 36), &speeds, SPEEDS.iter().position(|s| *s == speed));
    let y = y + 36 + 12;
    if p.mark.is_some() {
        page.button(Rect::new(r.right() - 228, y - 48, 104, 36), "Cut out", Act::CutOut, true);
        page.button(Rect::new(r.right() - 116, y - 48, 116, 36), "Keep only this", Act::KeepOnly, false);
        return page.text(Rect::new(r.x, y, r.w, 20), "The speed is for the part that is picked. Click the timeline to let go of it.", N::dim(), 12.0, HAlign::Left);
    }
    let long = |tenths: u32| if tenths == 0 { "off".to_string() } else { format!("{} s", tenths as f64 / 10.0) };
    let half = Rect::new(r.x, y - 4, 210, 28);
    page.stepper(half, "FADE IN", &long(edit.opens), Act::Opens);
    page.stepper(Rect { x: half.right() + 20, ..half }, "FADE OUT", &long(edit.closes), Act::Closes);
    let hint = Rect::new(half.right() + 250, y, r.right() - half.right() - 250, 20);
    page.text(hint, "Drag over the timeline to pick a part, scroll there to zoom", N::dim(), 12.0, HAlign::Right);
}

/// How the two sides of a cut meet, seen and heard.
fn transition(page: &mut Page, edit: &Edit, (k, cut): (usize, Cut), r: Rect) {
    page.text(Rect::new(r.x, r.y, r.w / 2, 20), &format!("{:.2} s cut out", cut.to - cut.from), N::fg(), 14.0, HAlign::Left);
    let lasts = format!("the clip lasts {:.1} s", edit.length());
    page.text(Rect::new(r.x + r.w / 2, r.y, r.w / 2, 20), &lasts, N::dim(), 13.0, HAlign::Right);
    let y = r.y + 30;
    let ways: Vec<_> = join::WAYS.iter().enumerate().map(|(k, w)| (w.1.to_string(), Some(Act::Way(k as u8)))).collect();
    page.choices(Rect::new(r.x, y, r.w - 272, 36), &ways, join::WAYS.iter().position(|w| w.0 == cut.way));
    let takes = if cut.way == Way::Cut { "\u{2013}".into() } else { format!("{} s", cut.takes as f64 / 10.0) };
    page.stepper(Rect::new(r.right() - 260, y, 140, 36), "", &takes, Act::Takes);
    page.button(Rect::new(r.right() - 108, y, 108, 36), "Put back", Act::PutBack(k as u8), false);
    let how = match cut.way {
        Way::Cut => "What is before the cut goes straight on to what is after it.",
        _ => "The sound fades over with the picture.",
    };
    page.text(Rect::new(r.x, y + 48, r.w, 20), how, N::dim(), 12.0, HAlign::Left);
}

fn quality(page: &mut Page, p: &Panel, of: &Source, r: Rect) {
    let edit = p.edit(of);
    let step = r.h / 4;
    let wide = r.w * 7 / 10;
    let row = |page: &mut Page, k: u32, label: &str| labelled(page, Rect::new(r.x, r.y + k * step, r.w, step), label, wide);
    let at = row(page, 0, "Picture size");
    let mut heights = vec![("As recorded".to_string(), Some(Act::Height(0)))];
    heights.extend(HEIGHTS.iter().enumerate().map(|(k, h)| (format!("{h}p"), (*h < of.h).then_some(Act::Height(k as u8 + 1)))));
    page.choices(at, &heights, Some(edit.height.and_then(|h| HEIGHTS.iter().position(|x| *x == h)).map_or(0, |k| k + 1)));
    let at = row(page, 1, "Pictures a second");
    let rates: Vec<_> = RATES.iter().enumerate().map(|(k, r)| (format!("{r} fps"), Some(Act::Rate(k as u8)))).collect();
    page.choices(at, &rates, RATES.iter().position(|r| *r == edit.rate));
    let at = row(page, 2, "File no larger than");
    let mut sizes = vec![("Any size".to_string(), Some(Act::Size(0)))];
    sizes.extend(SIZES.iter().enumerate().map(|(k, s)| (format!("{s} MB"), Some(Act::Size(k as u8 + 1)))));
    let own = match edit.quality {
        Quality::Megabytes(m) if !SIZES.contains(&m) => Some(m),
        _ => None,
    };
    sizes.push((own.map_or("type a number".into(), |m| format!("{m} MB")), None));
    let on = match edit.quality {
        Quality::Best => Some(0),
        Quality::Megabytes(_) if own.is_some() => Some(4),
        Quality::Megabytes(m) => SIZES.iter().position(|s| *s == m).map(|k| k + 1),
        Quality::Megabits(_) => None,
    };
    page.choices(at, &sizes, on);
    let at = row(page, 3, "Or a bitrate");
    let bits = match edit.quality {
        Quality::Megabits(m) => format!("{m} Mbit/s"),
        _ => format!("chosen for you, about {}", size(edit.bytes(of))),
    };
    page.stepper(at, "", &bits, Act::Bits);
}

fn recorder(page: &mut Page, p: &Panel, rules: Rules, rec: Option<&Recorder>, r: Rect) {
    let rules = match p.ask {
        Some(Ask::Rules(wanted, _)) => wanted,
        _ => rules,
    };
    let (step, half) = (r.h / 4, (r.w - 48) / 2);
    let place = |k: u32| Rect::new(r.x + k / 4 * (half + 48), r.y + k % 4 * step, half, step);
    if let Some(rec) = rec {
        let at = labelled(page, place(0), "Keep the last seconds of games", 40);
        page.switch(at, rec.on, Act::Record);
        let at = labelled(page, place(1), "Key that saves them", 150);
        page.button(at, if p.keying { "press a key" } else { &rec.key }, Act::Key, p.keying);
        let at = labelled(page, place(2), "How long a clip is", 150);
        page.stepper(at, "", &format!("{} s", rec.seconds), Act::Seconds);
        let at = labelled(page, place(3), "Recording quality", 150);
        page.stepper(at, "", &format!("{} Mbit/s", rec.megabits), Act::Quality);
        let at = labelled(page, place(4), "Sound of", 220);
        let whose: Vec<_> = SOUNDS.iter().enumerate().map(|(k, s)| (s.1.to_string(), Some(Act::Whose(k as u8)))).collect();
        page.choices(at, &whose, SOUNDS.iter().position(|s| s.0 == rec.sound));
        let at = labelled(page, place(5), "Record my microphone too", 40);
        page.switch(at, rec.microphone, Act::Microphone);
    } else {
        page.text(place(0), "Only xic can record", N::dim(), 13.0, HAlign::Left);
    }
    let days = rules.days.map_or("never".into(), |d| if d == 1 { "1 day".to_string() } else { format!("{d} days") });
    let at = labelled(page, place(6), "Delete clips after", 150);
    page.stepper(at, "", &days, Act::Days);
    let most = rules.gigabytes.map_or("any size".into(), |g| format!("{g} GB"));
    let at = labelled(page, place(7), &format!("Keep at most  ({} now)", size(p.bytes)), 150);
    page.stepper(at, "", &most, Act::Gigabytes);
}
