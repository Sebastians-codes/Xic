//! What xlip looks like: the open clip and its editor above the row of
//! clips, the recorder's settings below. Pure.

use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::edit::{Quality, HEIGHTS, RATES, SPEEDS};
use crate::services::xlip::keep::days_left;
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

pub const F: u32 = 12; // fillets into the screen edge
pub const PAD: u32 = 24;
const TITLE_H: u32 = 18;
const ROW: u32 = 26;
const GAP: u32 = 10;
/// The editor's column beside the player.
const EDIT_W: u32 = 504;
const LABEL_W: u32 = 76;
const CARD_H: u32 = 84;
const SLIM: f32 = 92.0;
const WIDE: f32 = 134.0;
const EDGE_FADE: u32 = 60;
/// File sizes to choose from, in MB: what Discord takes free, and with its
/// plans, and one between.
pub const SIZES: [u32; 3] = [10, 20, 50];
const TOP: u32 = PAD + TITLE_H + GAP;

/// The recorder's settings, as xic tells them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorder {
    pub on: bool,
    pub key: String,
    pub seconds: String,
    pub megabits: String,
}

/// Where everything is, for a screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The body's width.
    pub w: u32,
    /// Its height.
    pub h: u32,
    pub player: Rect,
    pub strip: Rect,
}

impl Shape {
    pub fn new(sw: u32) -> Self {
        let inner = sw.saturating_sub(40 + 2 * PAD).clamp(840, STRIP * STRIP_STILL.0);
        let pw = inner - EDIT_W - 24;
        let player = Rect::new(F + PAD, TOP, pw, (pw * 5 / 8).max(290));
        let strip_h = STRIP_STILL.1 * inner / (STRIP * STRIP_STILL.0);
        let strip = Rect::new(F + PAD, player.bottom() + 14, inner, strip_h);
        let h = strip.bottom() + 8 + ROW + 8 + CARD_H + 16 + ROW + PAD;
        Shape { w: inner + 2 * PAD, h, player, strip }
    }

    /// Where the player is to watch in: above the strip, which goes down.
    fn large(&self) -> Rect {
        let bottom = self.low_strip().y - 14;
        Rect::new(self.strip.x, PAD, self.strip.w, bottom - PAD)
    }

    fn low_strip(&self) -> Rect {
        Rect::new(self.strip.x, self.h - PAD - ROW - 8 - self.strip.h, self.strip.w, self.strip.h)
    }

    /// The clip's picture in the player, in its own shape.
    pub fn picture(&self, of: &Source, large: bool) -> Rect {
        let r = if large { self.large() } else { self.player };
        let (w, h) = fit((of.w, of.h), (r.w, r.h));
        Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
    }
}

/// `size` as large as fits `within`, in its own shape and even.
pub fn fit(size: (u32, u32), within: (u32, u32)) -> (u32, u32) {
    let by = (within.0 as f64 / size.0.max(1) as f64).min(within.1 as f64 / size.1.max(1) as f64);
    let side = |n: u32, most: u32| (((n as f64 * by).round() as u32) & !1).clamp(2, most.max(2));
    (side(size.0, within.0), side(size.1, within.1))
}

pub fn clock(s: f64) -> String {
    let tenths = (s.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

pub fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb >= 1000.0 => format!("{:.1} GB", mb / 1000.0),
        mb if mb >= 10.0 => format!("{mb:.0} MB"),
        mb => format!("{mb:.1} MB"),
    }
}

/// A clip's name without the time xic put behind it, and that time.
pub fn title(path: &Path) -> (String, Option<String>) {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let Some(at) = date_at(&stem) else { return (stem, None) };
    let (name, date) = (stem[..at].trim_end().to_string(), &stem[at..]);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = date[5..7].parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1)));
    let when = month.map(|m| format!("{} {m} {}:{}", date[8..10].trim_start_matches('0'), &date[11..13], &date[14..16]));
    (if name.is_empty() { "Clip".into() } else { name }, when)
}

/// Where in a clip's name the time begins.
pub fn date_at(stem: &str) -> Option<usize> {
    if !keep::ours(&format!("{stem}.mp4")) {
        return None;
    }
    let bytes = stem.as_bytes();
    let shape = |at: usize| {
        let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
        let dashes = [4, 7, 13, 16];
        bytes.len() >= at + 19 && digits.iter().all(|d| bytes[at + d].is_ascii_digit()) && dashes.iter().all(|d| bytes[at + d] == b'-') && bytes[at + 10] == b' '
    };
    (0..bytes.len()).filter(|&at| at == 0 || bytes[at - 1] == b' ').find(|&at| shape(at))
}

/// The items and targets being gathered.
struct Page<'a> {
    items: Vec<Item>,
    hits: Vec<Hit>,
    hover: Option<Target>,
    fonts: &'a FontSet,
}

impl Page<'_> {
    fn text(&mut self, rect: Rect, text: &str, color: N::Rgba, size: f32, halign: HAlign) {
        let tracking: f32 = if size == 11.0 && halign == HAlign::Left { 1.5 } else { 0.0 };
        // Spaced letters are wider than `elide` counts.
        let room = rect.w.saturating_sub(text.chars().count() as u32 * tracking.ceil() as u32);
        let text = self.fonts.elide(Family::Sans, text, size, room.max(1));
        self.items.push(Item::Text { rect, text, color, size, family: Family::Sans, tracking, halign, valign: Align::Center, clip: false, tag: None });
    }

    fn panel(&mut self, rect: Rect, color: N::Rgba, radius: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.items.push(Item::Panel { rect, style: Style::default().bg(color).radius(radius), tag: None });
        }
    }

    fn hit(&mut self, area: Rect, track: Rect, act: Act) {
        if area.w > 0 {
            self.hits.push(Hit { area, track, target: Target::Clip(act) });
        }
    }

    fn over(&self, act: Act) -> bool {
        self.hover == Some(Target::Clip(act))
    }

    /// Choices side by side; those with no act cannot be had.
    fn choices(&mut self, r: Rect, of: &[(String, Option<Act>)], on: Option<usize>) {
        self.panel(r, N::track(), r.h as f32 / 2.0);
        let each = r.w / of.len().max(1) as u32;
        for (k, (label, act)) in of.iter().enumerate() {
            let cell = Rect::new(r.x + k as u32 * each, r.y, each, r.h);
            if on == Some(k) {
                self.items.push(Item::Pill { x: cell.x as f32 + 2.0, y: cell.y as f32 + 2.0, w: cell.w as f32 - 4.0, h: cell.h as f32 - 4.0, color: N::accent() });
            }
            let over = act.is_some_and(|a| self.over(a));
            let color = match (on == Some(k), over, act) {
                (true, ..) => N::on_accent(),
                (_, true, _) => N::fg_on(&[N::track()]),
                (_, _, Some(_)) => N::dim_on(&[N::track()]),
                _ => N::dot(),
            };
            self.text(cell, label, color, 12.0, HAlign::Center);
            if let Some(act) = *act {
                self.hit(cell, cell, act);
            }
        }
    }

    fn button(&mut self, r: Rect, label: &str, act: Act, strong: bool) {
        let fill = match (strong, self.over(act)) {
            (true, _) => N::accent(),
            (_, true) => N::press_tint(),
            _ => N::track(),
        };
        self.panel(r, fill, r.h as f32 / 2.0);
        let color = if strong { N::on_accent() } else { N::fg_on(&[fill]) };
        self.text(r, label, color, 12.0, HAlign::Center);
        self.hit(r, r, act);
    }

    /// `label  - value +`, `w` wide in all.
    fn stepper(&mut self, r: Rect, label: &str, value: &str, act: impl Fn(bool) -> Act) {
        let label_w = if label.is_empty() { 0 } else { self.fonts.measure(Family::Sans, label, 11.0, 1.5) + 8 };
        self.text(Rect::new(r.x, r.y, label_w + 12, r.h), label, N::dim(), 11.0, HAlign::Left);
        let pill = Rect::new(r.x + label_w, r.y, r.w.saturating_sub(label_w), r.h);
        self.panel(pill, N::track(), r.h as f32 / 2.0);
        for (up, sign, x) in [(false, "\u{2212}", pill.x), (true, "+", pill.right().saturating_sub(24))] {
            let cell = Rect::new(x, r.y, 24, r.h);
            let color = if self.over(act(up)) { N::fg_on(&[N::track()]) } else { N::dim_on(&[N::track()]) };
            self.text(cell, sign, color, 14.0, HAlign::Center);
            self.hit(cell, cell, act(up));
        }
        let middle = Rect::new(pill.x + 22, r.y, pill.w.saturating_sub(44), r.h);
        self.text(middle, value, N::fg_on(&[N::track()]), 12.0, HAlign::Center);
    }
}

/// xlip's items (the droplet first) and targets, risen `ext_h` px.
pub fn layout(p: &Panel, rules: Rules, rec: Option<&Recorder>, shape: Shape, ext_h: u32, hover: Option<Target>, fonts: &FontSet, now: u64) -> (Vec<Item>, Vec<Hit>) {
    let body = Item::Rise { x: F as f32, bottom: shape.h as f32, w: shape.w as f32, ext: ext_h as f32, fillet: F as f32, radius: 18.0, color: N::bar_bg() };
    let mut page = Page { items: vec![body], hits: Vec::new(), hover, fonts };
    let (x0, x1) = (F + PAD, F + shape.w - PAD);
    if p.large && p.source().is_some() {
        let low = Shape { strip: shape.low_strip(), ..shape };
        player(&mut page, p, &shape);
        strip(&mut page, p, &low);
        line(&mut page, p, Rect::new(x0, shape.h - PAD - ROW, x1 - x0, ROW));
        return (page.items, page.hits);
    }
    page.text(Rect::new(x0, PAD, 200, TITLE_H), "XLIP", N::dim(), 11.0, HAlign::Left);
    let count = match p.clips.len() {
        0 => String::new(),
        n => format!("{} / {n}  \u{b7}  {}", p.sel + 1, size(p.bytes)),
    };
    page.text(Rect::new(x1 - 300, PAD, 300, TITLE_H), &count, N::dim(), 11.0, HAlign::Right);

    player(&mut page, p, &shape);
    if let Some(clip) = p.clips.get(p.sel) {
        let column = Rect::new(x1 - EDIT_W, TOP, EDIT_W, shape.player.h);
        editor(&mut page, p, clip, column, days_left(clip, rules, now));
    } else {
        let key = rec.map_or("its key", |r| r.key.as_str());
        let how = match rec {
            Some(r) if !r.on => "Turn recording on below, then press the key while you play.".to_string(),
            _ => format!("Press {key} while you play: the last seconds are kept."),
        };
        let at = Rect::new(x1 - EDIT_W, TOP + shape.player.h / 2 - 30, EDIT_W, 24);
        page.text(at, "No clips yet", N::fg(), 16.0, HAlign::Left);
        page.text(Rect::new(at.x, at.y + 28, at.w, 20), &how, N::dim(), 13.0, HAlign::Left);
    }
    strip(&mut page, p, &shape);
    let y = shape.strip.bottom() + 8;
    line(&mut page, p, Rect::new(x0, y, x1 - x0, ROW));
    cards(&mut page, p, Rect::new(x0, y + ROW + 8, x1 - x0, CARD_H));
    settings(&mut page, p, rules, rec, Rect::new(x0, y + ROW + 8 + CARD_H + 16, x1 - x0, ROW));
    (page.items, page.hits)
}

fn player(page: &mut Page, p: &Panel, shape: &Shape) {
    let source = p.source();
    let r = source.map_or(shape.player, |of| shape.picture(&of, p.large));
    let still = p.clips.get(p.sel).and_then(|c| p.found.get(&c.path)).and_then(|f| f.as_ref());
    match (&p.frame, still) {
        (Some((px, (w, h))), _) => page.items.push(Item::Cover { rect: r, radius: 12.0, sw: *w, sh: *h, px: px.clone(), dim: 0.0, fade: None }),
        (None, Some((_, px))) => page.items.push(Item::Cover { rect: r, radius: 12.0, sw: STILL.0, sh: STILL.1, px: px.clone(), dim: 0.0, fade: None }),
        _ => page.panel(r, N::hover_tint(), 12.0),
    }
    if source.is_none() {
        return;
    }
    let over = page.over(Act::Player);
    if !p.playing || over {
        let d = 46;
        let at = Rect::new(r.x + (r.w - d) / 2, r.y + (r.h - d) / 2, d, d);
        page.items.push(Item::Pill { x: at.x as f32, y: at.y as f32, w: d as f32, h: d as f32, color: [0, 0, 0, 130] });
        let icon = if p.playing { Icon::Pause } else { Icon::Play };
        page.items.push(Item::Icon { rect: Rect::new(at.x + 15, at.y + 15, 16, 16), icon, color: [255, 255, 255, 235] });
    }
    page.hit(r, r, Act::Player);
}

fn editor(page: &mut Page, p: &Panel, clip: &Kept, r: Rect, days: Option<u64>) {
    let (name, when) = title(&clip.path);
    let mut y = r.y;
    let shown = p.naming.as_ref().map_or(name, |n| format!("{n}\u{2502}"));
    if p.naming.is_some() {
        page.panel(Rect::new(r.x - 8, y - 2, r.w - 24, 26), N::field_tint(), 8.0);
    }
    page.text(Rect::new(r.x, y, r.w - 40, 22), &shown, N::fg(), 16.0, HAlign::Left);
    let star = Rect::new(r.right() - 24, y, 24, 24);
    let color = if clip.starred { N::accent_solid() } else if page.over(Act::Star) { N::fg() } else { N::dot() };
    page.items.push(Item::Icon { rect: Rect::new(star.x + 3, star.y + 2, 18, 18), icon: Icon::Star, color });
    page.hit(star, star, Act::Star);
    y += 24;
    let Some(of) = p.source() else {
        let why = if p.found.contains_key(&clip.path) { "This file cannot be read as a video." } else { "" };
        page.text(Rect::new(r.x, y, r.w, 18), why, N::dim(), 12.0, HAlign::Left);
        page.button(Rect::new(r.x, r.bottom() - 30, 80, 30), "Delete", Act::Delete, false);
        return;
    };
    let mut about: Vec<String> = when.into_iter().collect();
    about.extend([format!("{:.0} s", of.length), format!("{}\u{d7}{}", of.w, of.h), size(of.bytes)]);
    match days {
        Some(0) => about.push("deleted today".into()),
        Some(1) => about.push("deleted in 1 day".into()),
        Some(d) => about.push(format!("deleted in {d} days")),
        None => {}
    }
    page.text(Rect::new(r.x, y, r.w, 18), &about.join("  \u{b7}  "), N::dim(), 12.0, HAlign::Left);
    y += 18 + 14;
    let edit = p.edit(&of);
    let step = ((r.bottom() - 30 - 26 - y) / 5).min(ROW + GAP);
    let mut row = |page: &mut Page, label: &str| {
        page.text(Rect::new(r.x, y, LABEL_W + 10, ROW), label, N::dim(), 11.0, HAlign::Left);
        y += step;
        Rect::new(r.x + LABEL_W, y - step, r.w - LABEL_W, ROW)
    };
    let at = row(page, "SPEED");
    let speeds: Vec<_> = SPEEDS.iter().enumerate().map(|(k, s)| (format!("{s}\u{d7}"), Some(Act::Speed(k as u8)))).collect();
    page.choices(at, &speeds, SPEEDS.iter().position(|s| *s == edit.speed));
    let at = row(page, "SIZE");
    let mut heights = vec![("Original".to_string(), Some(Act::Height(0)))];
    heights.extend(HEIGHTS.iter().enumerate().map(|(k, h)| (format!("{h}p"), (*h < of.h).then_some(Act::Height(k as u8 + 1)))));
    page.choices(at, &heights, Some(edit.height.and_then(|h| HEIGHTS.iter().position(|x| *x == h)).map_or(0, |k| k + 1)));
    let at = row(page, "RATE");
    let rates: Vec<_> = RATES.iter().enumerate().map(|(k, r)| (format!("{r} fps"), Some(Act::Rate(k as u8)))).collect();
    page.choices(at, &rates, RATES.iter().position(|r| *r == edit.rate));
    let at = row(page, "FILE");
    let mut sizes = vec![("Best".to_string(), Some(Act::Size(0)))];
    sizes.extend(SIZES.iter().enumerate().map(|(k, s)| (format!("{s} MB"), Some(Act::Size(k as u8 + 1)))));
    let own = match edit.quality {
        Quality::Megabytes(m) if !SIZES.contains(&m) => Some(m),
        _ => None,
    };
    sizes.push((own.map_or("type MB".into(), |m| format!("{m} MB")), None));
    let on = match edit.quality {
        Quality::Best => Some(0),
        Quality::Megabytes(_) if own.is_some() => Some(4),
        Quality::Megabytes(m) => SIZES.iter().position(|s| *s == m).map(|k| k + 1),
        Quality::Megabits(_) => None,
    };
    page.choices(at, &sizes, on);
    let at = row(page, "BITRATE");
    let bits = match edit.quality {
        Quality::Megabits(m) => format!("{m} Mbit/s"),
        _ => "from the file".into(),
    };
    page.stepper(at, "", &bits, Act::Bits);

    let length = edit.length();
    let height = edit.height.unwrap_or(of.h).min(of.h);
    let width = (of.w as u64 * height as u64 / of.h.max(1) as u64) as u32 & !1;
    let result = format!("{length:.1} s  \u{b7}  {width}\u{d7}{height}  \u{b7}  about {}", size(edit.bytes(&of)));
    page.text(Rect::new(r.x, r.bottom() - 30 - 24, r.w, 18), &result, N::fg(), 13.0, HAlign::Left);
    let mut x = r.x;
    let buttons = [("Copy", Act::Copy, 84), ("Save copy", Act::Make, 96), ("Reset", Act::Reset, 76), ("Rename", Act::Rename, 84), ("Delete", Act::Delete, 76)];
    for (label, act, w) in buttons {
        page.button(Rect::new(x, r.bottom() - 30, w, 30), label, act, act == Act::Copy);
        x += w + 8;
    }
}

/// The clip from start to end, with what is left out darkened.
fn strip(page: &mut Page, p: &Panel, shape: &Shape) {
    let r = shape.strip;
    let Some(of) = p.source() else { return page.panel(r, N::hover_tint(), 8.0) };
    let path = &p.clips[p.sel].path;
    match p.strip.as_ref().filter(|s| s.0 == *path) {
        Some((_, px)) => page.items.push(Item::Cover { rect: r, radius: 8.0, sw: STRIP * STRIP_STILL.0, sh: STRIP_STILL.1, px: px.clone(), dim: 0.0, fade: None }),
        None => page.panel(r, N::hover_tint(), 8.0),
    }
    let edit = p.edit(&of);
    let x = |t: f64| r.x + (t / of.length * r.w as f64).round().clamp(0.0, r.w as f64) as u32;
    let part = |a: f64, b: f64| Rect::new(x(a), r.y, x(b).saturating_sub(x(a)), r.h);
    let out = [0, 0, 0, 175];
    page.panel(part(0.0, edit.start), out, 0.0);
    page.panel(part(edit.end, of.length), out, 0.0);
    let grip = |at: u32| Rect::new(at.saturating_sub(7), r.y - 4, 14, r.h + 8);
    page.hit(grip(x(edit.start)), r, Act::Start);
    page.hit(grip(x(edit.end)), r, Act::End);
    for (k, &(a, b)) in edit.cuts.iter().enumerate().take(255) {
        let at = Rect::intersect(part(a, b), part(edit.start, edit.end));
        page.panel(at, if page.over(Act::PutBack(k as u8)) { [0, 0, 0, 90] } else { out }, 0.0);
        page.hit(at, r, Act::PutBack(k as u8));
    }
    if let Some((a, b)) = p.mark {
        let mut tint = N::accent_solid();
        tint[3] = 110;
        page.panel(part(a.min(b), a.max(b)), tint, 0.0);
    }
    for at in [edit.start, edit.end] {
        page.panel(Rect::new(x(at) - 3, r.y - 4, 6, r.h + 8), N::accent_solid(), 3.0);
    }
    page.panel(Rect::new(x(p.at) - 1, r.y - 2, 2, r.h + 4), [255, 255, 255, 240], 1.0);
    page.hit(r, r, Act::Strip);
}

/// The line under the strip: the time, then what is asked, made or said.
fn line(page: &mut Page, p: &Panel, r: Rect) {
    let Some(of) = p.source() else { return said(page, p, r) };
    page.text(Rect::new(r.x, r.y, 150, r.h), &format!("{} / {}", clock(p.at), clock(of.length)), N::dim(), 12.0, HAlign::Left);
    if let Some((a, b)) = p.mark.filter(|_| p.ask.is_none()) {
        page.button(Rect::new(r.right() - 130, r.y, 130, r.h), &format!("Cut out {:.1} s", (b - a).abs()), Act::CutOut, true);
    }
    said(page, p, Rect::new(r.x + 150, r.y, r.w - 300, r.h));
}

fn said(page: &mut Page, p: &Panel, r: Rect) {
    if let Some(ask) = &p.ask {
        let (what, yes) = match ask {
            Ask::Delete(_) => ("Delete this clip for good?".to_string(), "Delete"),
            Ask::Rules(_, 1) => ("That deletes 1 clip now.".to_string(), "Delete it"),
            Ask::Rules(_, n) => (format!("That deletes {n} clips now."), "Delete them"),
        };
        let w = page.fonts.measure(Family::Sans, &what, 13.0, 0.0) + 8;
        let x = r.x + r.w.saturating_sub(w + 12 + 96 + 8 + 70) / 2;
        page.text(Rect::new(x, r.y, w, r.h), &what, N::fg(), 13.0, HAlign::Left);
        page.button(Rect::new(x + w + 12, r.y, 96, r.h), yes, Act::Yes, true);
        page.button(Rect::new(x + w + 116, r.y, 70, r.h), "Keep", Act::No, false);
    } else if let Some(far) = p.making {
        let track = Rect::new(r.x + r.w / 2 - 150, r.y + r.h / 2 - 3, 220, 6);
        page.panel(track, N::track(), 3.0);
        let w = (track.w as f32 * far).max(6.0);
        page.items.push(Item::Pill { x: track.x as f32, y: track.y as f32, w, h: 6.0, color: N::accent_solid() });
        page.button(Rect::new(track.right() + 14, r.y, 66, r.h), "Stop", Act::Stop, false);
    } else if !p.note.is_empty() {
        page.text(r, &p.note, N::fg(), 13.0, HAlign::Center);
    }
}

fn card_w(i: usize, p: f32) -> f32 {
    SLIM + (WIDE - SLIM) * (1.0 - (i as f32 - p).abs()).clamp(0.0, 1.0)
}

fn cards(page: &mut Page, p: &Panel, r: Rect) {
    let n = p.clips.len();
    let pos = p.pos.value().clamp(0.0, n.saturating_sub(1) as f32);
    // Every card but the (at most two) at the selection is slim: where one is
    // follows without going over those before it.
    let i0 = pos.floor() as usize;
    let gap = 8.0;
    let left = |i: usize| {
        let wide = [i0, i0 + 1].iter().filter(|&&k| k < i).map(|&k| card_w(k, pos) - SLIM).sum::<f32>();
        i as f32 * (SLIM + gap) + wide
    };
    let centre = |i: usize| left(i) + card_w(i, pos) / 2.0;
    let focus = centre(i0) + (centre(i0 + 1) - centre(i0)) * (pos - i0 as f32);
    let mid = (r.x + r.w / 2) as f32;
    let reach = (r.w as f32 / 2.0 / (SLIM + gap)).ceil() as usize + 2;
    for i in i0.saturating_sub(reach)..(i0 + reach + 1).min(n) {
        let (l, w) = ((mid - focus + left(i)).round(), card_w(i, pos).round());
        if l + w <= r.x as f32 || l >= r.right() as f32 || l < 4.0 {
            continue;
        }
        let rect = Rect::new(l as u32, r.y, w as u32, r.h);
        let clip = &p.clips[i];
        if i == p.sel {
            page.panel(Rect::new(rect.x - 3, rect.y - 3, rect.w + 6, rect.h + 6), N::accent(), 13.0);
        }
        let act = Act::Card(i as u16);
        let dim = if page.over(act) { 0.0 } else { (i as f32 - pos).abs().min(1.0) * 0.35 };
        let fade = Some((r.x, r.right(), EDGE_FADE));
        match p.found.get(&clip.path).and_then(|f| f.as_ref()) {
            Some((_, px)) => page.items.push(Item::Cover { rect, radius: 10.0, sw: STILL.0, sh: STILL.1, px: px.clone(), dim, fade }),
            None => {
                // Not see-through to the rim behind it.
                page.panel(rect, N::solid(N::bg()), 10.0);
                page.panel(rect, N::hover_tint(), 10.0);
            }
        }
        let area = Rect::intersect(rect, r);
        if clip.starred && area == rect {
            page.items.push(Item::Icon { rect: Rect::new(rect.right() - 20, rect.y + 6, 14, 14), icon: Icon::Star, color: [255, 255, 255, 235] });
        }
        page.hit(area, area, act);
    }
}

fn settings(page: &mut Page, p: &Panel, rules: Rules, rec: Option<&Recorder>, r: Rect) {
    let rules = match p.ask {
        Some(Ask::Rules(wanted, _)) => wanted,
        _ => rules,
    };
    let mut x = r.x;
    let mut place = |w: u32| {
        x += w + 16;
        Rect::new(x - w - 16, r.y, w, r.h)
    };
    if let Some(rec) = rec {
        let at = place(82);
        page.text(at, "RECORD", N::dim(), 11.0, HAlign::Left);
        let color = if rec.on { N::accent() } else if page.over(Act::Record) { N::dot() } else { N::track() };
        page.panel(Rect::new(at.right() - 22, at.y + (at.h - 6) / 2, 22, 6), color, 3.0);
        page.hit(at, at, Act::Record);
        let at = place(118);
        let key = if p.keying { "press a key" } else { &rec.key };
        page.button(at, key, Act::Key, p.keying);
        page.stepper(place(144), "LAST", &format!("{} s", rec.seconds), Act::Seconds);
        page.stepper(place(168), "AT", &format!("{} Mbit/s", rec.megabits), Act::Quality);
    }
    let days = rules.days.map_or("never".into(), |d| if d == 1 { "1 day".to_string() } else { format!("{d} days") });
    page.stepper(place(200), "DELETE AFTER", &days, Act::Days);
    let most = rules.gigabytes.map_or("any size".into(), |g| format!("{g} GB"));
    page.stepper(place(176), "KEEP", &most, Act::Gigabytes);
}
