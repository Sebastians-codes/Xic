//! What xlip looks like: the open clip and its editor above the row of
//! clips, the recorder's settings below. Pure.

use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::join::{self, Way};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

pub const F: u32 = 12; // fillets into the screen edge
pub const PAD: u32 = 24;
pub const ROW: u32 = 28;
/// The column beside the player.
const COLUMN: u32 = 312;
const BAR: u32 = 32;
/// What is under the tabs.
const CONTENT: u32 = 184;
/// File sizes to choose from, in MB: what Discord takes free, and with its
/// plans, and one between.
pub const SIZES: [u32; 3] = [10, 20, 50];
/// Whose sound can be recorded, as xic calls it and as the user does.
pub const SOUNDS: [(&str, &str); 3] = [("all", "All"), ("game", "Game"), ("off", "Off")];

/// The recorder's settings, as xic tells them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorder {
    pub on: bool,
    pub key: String,
    pub seconds: String,
    pub megabits: String,
    /// Whose sound: "all", "game" or "off".
    pub sound: String,
    pub microphone: bool,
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
    /// What of the clip the strip shows; `None` for all of it.
    pub span: Option<Span>,
}

impl Shape {
    pub fn new(sw: u32) -> Self {
        let inner = sw.saturating_sub(40 + 2 * PAD).clamp(840, STRIP * STRIP_STILL.0);
        let pw = inner - COLUMN - 24;
        let player = Rect::new(F + PAD, PAD, pw, (pw * 5 / 8).max(360));
        let strip_h = STRIP_STILL.1 * inner / (STRIP * STRIP_STILL.0);
        let strip = Rect::new(F + PAD, player.bottom() + 16, inner, strip_h);
        let h = strip.bottom() + 14 + BAR + 12 + CONTENT + PAD;
        Shape { w: inner + 2 * PAD, h, player, strip, span: None }
    }

    /// Where the player is to watch in: above the strip, which goes down.
    fn large(&self) -> Rect {
        let bottom = self.low_strip().y - 14;
        Rect::new(self.strip.x, PAD, self.strip.w, bottom - PAD)
    }

    fn low_strip(&self) -> Rect {
        Rect::new(self.strip.x, self.h - PAD - ROW - 8 - self.strip.h, self.strip.w, self.strip.h)
    }

    /// With what is before the lanes left of the strip, which is as much
    /// smaller all around, so that it shows the same.
    pub fn mixing(&self) -> Self {
        let w = self.strip.w - mixer::HEAD;
        let strip = Rect::new(self.strip.x + mixer::HEAD, self.strip.y, w, self.strip.h * w / self.strip.w);
        Shape { strip, ..*self }
    }

    pub fn span(&self, of: &Source) -> Span {
        self.span.unwrap_or(Span::all(of))
    }

    /// Where on the strip the seconds `a` to `b` are.
    pub fn part(&self, of: &Source, a: f64, b: f64) -> Rect {
        let r = self.strip;
        let span = self.span(of);
        let x = |t: f64| r.x + (span.along(t) * r.w as f64).round().clamp(0.0, r.w as f64) as u32;
        Rect::new(x(a), r.y, x(b).saturating_sub(x(a)), r.h)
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

/// With hundredths, for when single pictures are picked.
pub fn fine_clock(s: f64) -> String {
    let all = (s.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}.{:02}", all / 6000, all / 100 % 60, all % 100)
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
pub struct Page<'a> {
    pub items: Vec<Item>,
    hits: Vec<Hit>,
    hover: Option<Target>,
    pub fonts: &'a FontSet,
}

impl Page<'_> {
    pub fn text(&mut self, rect: Rect, text: &str, color: N::Rgba, size: f32, halign: HAlign) {
        let tracking: f32 = if size == 11.0 && halign == HAlign::Left { 1.5 } else { 0.0 };
        // Spaced letters are wider than `elide` counts.
        let room = rect.w.saturating_sub(text.chars().count() as u32 * tracking.ceil() as u32);
        let text = self.fonts.elide(Family::Sans, text, size, room.max(1));
        self.items.push(Item::Text { rect, text, color, size, family: Family::Sans, tracking, halign, valign: Align::Center, clip: false, tag: None });
    }

    pub fn panel(&mut self, rect: Rect, color: N::Rgba, radius: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.items.push(Item::Panel { rect, style: Style::default().bg(color).radius(radius), tag: None });
        }
    }

    pub fn hit(&mut self, area: Rect, track: Rect, act: Act) {
        if area.w > 0 {
            self.hits.push(Hit { area, track, target: Target::Clip(act) });
        }
    }

    pub fn over(&self, act: Act) -> bool {
        self.hover == Some(Target::Clip(act))
    }

    /// Choices side by side; those with no act cannot be had.
    pub fn choices(&mut self, r: Rect, of: &[(String, Option<Act>)], on: Option<usize>) {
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

    pub fn button(&mut self, r: Rect, label: &str, act: Act, strong: bool) {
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

    pub fn switch(&mut self, r: Rect, on: bool, act: Act) {
        let at = Rect::new(r.right() - 38, r.y + (r.h - 20) / 2, 38, 20);
        let fill = if on { N::accent() } else if self.over(act) { N::dot() } else { N::track() };
        self.panel(at, fill, 10.0);
        let x = if on { at.right() as f32 - 17.0 } else { at.x as f32 + 3.0 };
        self.items.push(Item::Pill { x, y: at.y as f32 + 3.0, w: 14.0, h: 14.0, color: if on { N::on_accent() } else { N::fg() } });
        self.hit(at, at, act);
    }

    /// `label  - value +`, `w` wide in all.
    pub fn stepper(&mut self, r: Rect, label: &str, value: &str, act: impl Fn(bool) -> Act) {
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
    let shape = Shape { span: p.span, ..shape };
    let mut page = Page { items: vec![body], hits: Vec::new(), hover, fonts };
    let (x0, x1) = (F + PAD, F + shape.w - PAD);
    if p.large && p.source().is_some() {
        let low = Shape { strip: shape.low_strip(), ..shape };
        player(&mut page, p, &shape);
        strip(&mut page, p, &low);
        tabs::time(&mut page, p, Rect::new(x0, shape.h - PAD - ROW, x1 - x0, ROW));
        return (page.items, page.hits);
    }
    player(&mut page, p, &shape);
    share::column(&mut page, p, rules, Rect::new(x1 - COLUMN, PAD, COLUMN, shape.player.h), now);
    let y = shape.strip.bottom() + 14;
    let sound = p.source().filter(|of| p.tab == Tab::Sound && !of.tracks.is_empty());
    if let Some(of) = &sound {
        // Beside what it is of, and the strip on the lanes' time.
        let all: Vec<_> = mixer::quick(of.tracks.len()).iter().enumerate().map(|(k, l)| (l.to_string(), Some(Act::Quick(k as u8)))).collect();
        let at = Rect::new(x0, shape.strip.y + 3, mixer::HEAD - 28, ROW);
        page.choices(at, &all, Some(mixer::chosen(&p.edit(of))).filter(|&k| k < 2));
        strip(&mut page, p, &shape.mixing());
    } else {
        strip(&mut page, p, &shape);
    }
    tabs::bar(&mut page, p, rec, Rect::new(x0, y, x1 - x0, BAR));
    tabs::content(&mut page, p, rules, rec, &shape, Rect::new(x0, y + BAR + 12, x1 - x0, CONTENT));
    (page.items, page.hits)
}

fn player(page: &mut Page, p: &Panel, shape: &Shape) {
    let source = p.source();
    let r = source.as_ref().map_or(shape.player, |of| shape.picture(of, p.large));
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

/// The clip from start to end, with what is left out darkened.
fn strip(page: &mut Page, p: &Panel, shape: &Shape) {
    let r = shape.strip;
    let Some(of) = p.source() else { return page.panel(r, N::hover_tint(), 8.0) };
    let path = &p.clips[p.sel].path;
    let span = shape.span(&of);
    match p.strip.as_ref().filter(|s| s.0 == *path) {
        Some((_, px, was)) => page.items.push(Item::Cover { rect: r, radius: 8.0, sw: STRIP * STRIP_STILL.0, sh: STRIP_STILL.1, px: stretched(px, *was, span), dim: 0.0, fade: None }),
        None => page.panel(r, N::hover_tint(), 8.0),
    }
    let edit = p.edit(&of);
    let part = |a: f64, b: f64| shape.part(&of, a, b);
    let x = |t: f64| part(t, t).x;
    let out = [0, 0, 0, 175];
    page.panel(part(0.0, edit.start), out, 0.0);
    page.panel(part(edit.end, of.length), out, 0.0);
    let grip = |at: u32| Rect::new(at.saturating_sub(7), r.y - 4, 14, r.h + 8);
    for (at, act) in [(edit.start, Act::Start), (edit.end, Act::End)] {
        if span.holds(at) {
            page.hit(grip(x(at)), r, act);
        }
    }
    for (k, cut) in edit.cuts.iter().enumerate().take(255) {
        let at = Rect::intersect(part(cut.from, cut.to), part(edit.start, edit.end));
        if at.w == 0 {
            continue;
        }
        let act = Act::PickCut(k as u8);
        let picked = p.cut == Some(k) && p.tab == Tab::Edit;
        page.panel(at, if page.over(act) && !picked { [0, 0, 0, 120] } else { out }, 0.0);
        if picked {
            for x in [at.x, at.right().saturating_sub(2)] {
                page.panel(Rect::new(x, r.y - 3, 2, r.h + 6), N::accent_solid(), 1.0);
            }
        }
        if cut.way != Way::Cut && at.w > 48 {
            let name = join::WAYS.iter().find(|w| w.0 == cut.way).map_or("", |w| w.1);
            page.text(at, name, [255, 255, 255, 235], 11.0, HAlign::Center);
        }
        // One of a few pictures can still be hit.
        page.hit(Rect::new(at.x.saturating_sub(4), at.y, at.w + 8, at.h), r, act);
    }
    for pace in &edit.paces {
        let at = Rect::intersect(part(pace.from, pace.to), part(edit.start, edit.end));
        page.panel(Rect::new(at.x, r.bottom() - 5, at.w, 5), N::accent_solid(), 0.0);
        if at.w > 44 {
            let tag = Rect::new(at.x + (at.w - 40) / 2, r.y + (r.h - 18) / 2, 40, 18);
            page.panel(tag, [0, 0, 0, 170], 9.0);
            page.text(tag, &format!("{}\u{d7}", pace.speed), [255, 255, 255, 235], 11.0, HAlign::Center);
        }
    }
    if let Some((a, b)) = p.mark {
        let mut tint = N::accent_solid();
        tint[3] = 110;
        page.panel(part(a.min(b), a.max(b)), tint, 0.0);
    }
    for at in [edit.start, edit.end].into_iter().filter(|at| span.holds(*at)) {
        page.panel(Rect::new(x(at) - 3, r.y - 4, 6, r.h + 8), N::accent_solid(), 3.0);
    }
    if span.holds(p.at) {
        page.panel(Rect::new(x(p.at) - 1, r.y - 2, 2, r.h + 4), [255, 255, 255, 240], 1.0);
    }
    if shape.span.is_some() {
        // Where in the clip that is.
        let far = |t: f64| (t / of.length * r.w as f64).round() as u32;
        let y = r.bottom() + 7;
        page.panel(Rect::new(r.x, y, r.w, 3), N::track(), 1.5);
        page.panel(Rect::new(r.x + far(span.0), y, (far(span.1) - far(span.0)).max(6), 3), N::accent_solid(), 1.5);
    }
    page.hit(r, r, Act::Strip);
}
