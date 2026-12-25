//! What xlip looks like: the open clip and its editor above the row of
//! clips, the recorder's settings below. Pure.

use super::*;
use crate::model::ClipAct as Act;
use crate::services::xlip::join::{self, Way};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

use crate::app::stand::{Panels, Place, Which};
pub const PAD: u32 = 24;
pub const ROW: u32 = 28;
/// The names of the tabs, and what is on the timeline's tools.
const BAR: u32 = 32;
/// Where what is under the tabs begins.
const TOP: u32 = PAD + BAR + 14;
/// The player to edit with, and the column beside it.
const COLUMN: u32 = 312;
/// The row that says what can be done to what is picked.
const ACTIONS: u32 = 36;
const RULER: u32 = 18;
/// The strip above the lanes, and under the large player.
const THIN: u32 = 40;
/// All lanes together.
const LANES: u32 = 200;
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
    /// The key that records anything, of an xic that can.
    pub record: Option<String>,
    /// Something is being recorded.
    pub recording: bool,
    pub seconds: String,
    pub megabits: String,
    /// Whose sound: "all", "game" or "off".
    pub sound: String,
    pub microphone: bool,
}

/// Where everything is, for a screen and a tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The body's width.
    pub w: u32,
    /// Its height, the same for every tab.
    pub h: u32,
    pub player: Rect,
    /// What the clip is and how it is shared.
    pub column: Rect,
    pub actions: Rect,
    pub ruler: Rect,
    pub strip: Rect,
    /// Under it what comes and goes, where a tab has that; of no height
    /// elsewhere.
    pub lane: Rect,
    /// Which part of the clip that is, to be pulled along.
    pub roll: Rect,
    pub tools: Rect,
    /// The clips, the lanes or the settings.
    pub content: Rect,
    /// What of the clip the strip shows; `None` for all of it.
    pub span: Option<Span>,
}

/// The strip at the size the clips and the editor are usually given.
pub const STRIP: (u32, u32) = (1008, 100);
/// How high the bar under it is that shows which part of the clip that is.
const ROLL: u32 = 6;
/// How high it is with the smallest player to edit with, which is 420.
const LEAST_H: u32 = 420 + 336;

impl Shape {
    /// As it is put on a screen of that size.
    pub fn on((sw, sh): (u32, u32), panels: &Panels, tab: Tab) -> Self {
        let place = panels.place(Which::Xlip);
        let least = sw.saturating_sub(40 + 2 * PAD);
        let inner = match place {
            // (No wider than one can look over.)
            Place::Full => sw.saturating_sub(4 * PAD).clamp(840, 1680),
            _ if place.aside() => 840,
            _ => least.clamp(840, STRIP.0),
        };
        let shape = if place == Place::Full {
            Self::sized(inner, sw, (sh.max(LEAST_H), sh), tab)
        } else {
            Self::sized(inner, inner + 2 * PAD, (LEAST_H, sh.saturating_sub(40)), tab)
        };
        if panels.mirrored { shape.mirrored() } else { shape }
    }

    /// The other way round: the player where the clips are, and they there.
    fn mirrored(mut self) -> Self {
        let ends = self.tools.x + self.tools.right();
        for r in [&mut self.player, &mut self.column, &mut self.content] {
            r.x = ends - r.right();
        }
        self
    }

    /// With all in it `inner` wide, on a body `w` wide and as high as that
    /// takes, within those two.
    fn sized(inner: u32, w: u32, (least, most): (u32, u32), tab: Tab) -> Self {
        let x = w.saturating_sub(inner) / 2;
        let wide = |w: u32| (w * 5 / 8).max(1);
        let edit_w = inner - COLUMN - 24;
        // As high as the editor needs with its player as large as it goes.
        let h = (wide(edit_w) + LEAST_H - 420).min(most).max(least);
        let tools = Rect::new(x, h - PAD - BAR, inner, BAR);
        let lanes = Rect::new(x, tools.y - 12 - LANES, inner, LANES);
        let strip = match tab {
            // On the lanes' time, beside what is before them.
            Tab::Sound => Rect::new(x + mixer::HEAD, lanes.y - 14 - THIN, inner - mixer::HEAD, THIN),
            _ => {
                let h = STRIP.1 * inner / STRIP.0;
                let lane = tab.sort().map_or(0, |s| s.high() + 6);
                Rect::new(x, tools.y - 22 - h, inner, h - lane)
            }
        };
        let lane = match tab.sort() {
            // (Under the tracks, once it is known how many there are.)
            Some(sort) if tab == Tab::Sound => Rect::new(strip.x, lanes.bottom() - sort.high(), strip.w, sort.high()),
            Some(sort) => Rect::new(x, strip.bottom() + 6, inner, sort.high()),
            None => Rect::new(x, strip.bottom(), inner, 0),
        };
        let ruler = Rect::new(strip.x, strip.y - 4 - RULER, strip.w, RULER);
        let actions = Rect::new(x, ruler.y - 10 - ACTIONS, inner, ACTIONS);
        let body = Rect::new(x, TOP, inner, h - PAD - TOP);
        let (player, column) = match tab {
            Tab::Clips | Tab::Recorder => {
                let w = inner / 3;
                let player = Rect::new(body.right() - w, TOP, w, wide(w));
                (player, Rect::new(player.x, player.bottom() + 16, w, body.bottom() - player.bottom() - 16))
            }
            Tab::Edit | Tab::Picture | Tab::Text | Tab::Sound => {
                let high = (actions.y - 14 - TOP).min(wide(edit_w));
                let w = (high * 8 / 5).min(edit_w);
                (Rect::new(x, TOP, w, high), Rect::new(x + w + 24, TOP, inner - w - 24, high))
            }
        };
        let content = match tab {
            Tab::Clips => Rect::new(x, TOP, player.x - 24 - x, body.h),
            Tab::Sound => Rect { h: LANES - music::HIGH, ..lanes },
            _ => body,
        };
        let below = if tab == Tab::Sound { lanes.y } else { tools.y };
        let last = if lane.h > 0 && tab != Tab::Sound { lane } else { strip };
        Shape { w, h, player, column, actions, ruler, strip, lane, roll: under(last, below), tools, content, span: None }
    }

    /// Where the player is to watch in: above the strip, which goes down.
    fn large(&self) -> Rect {
        let bottom = self.large_strip().0.y - 14;
        Rect::new(self.tools.x, PAD, self.tools.w, bottom - PAD)
    }

    /// The strip there, and the bar under it.
    pub fn large_strip(&self) -> (Rect, Rect) {
        let strip = Rect::new(self.tools.x, self.tools.y - 14 - THIN, self.tools.w, THIN);
        (strip, under(strip, self.tools.y))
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

    /// A picture of that size in the player, in its own shape.
    pub fn picture(&self, size: (u32, u32), large: bool) -> Rect {
        let r = if large { self.large() } else { self.player };
        let (w, h) = fit(size, (r.w, r.h));
        Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
    }
}

/// The bar between the strip and what begins at `below`.
fn under(strip: Rect, below: u32) -> Rect {
    Rect::new(strip.x, strip.bottom() + (below - strip.bottom() - ROLL).div_ceil(2) + 1, strip.w, ROLL)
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

    /// Small text that `rect` cuts off at its other end.
    fn cut_off(&mut self, rect: Rect, text: &str, halign: HAlign) {
        if rect.w > 0 {
            self.items.push(Item::Text { rect, text: text.into(), color: N::dim(), size: 10.0, family: Family::Sans, tracking: 0.0, halign, valign: Align::Center, clip: true, tag: None });
        }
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
    /// A stepper whose value is typed after a press on it, `typing` now.
    pub fn number(&mut self, r: Rect, value: &str, typing: bool, press: Act, act: impl Fn(bool) -> Act) {
        self.stepper(r, "", value, act);
        let middle = Rect::new(r.x + 24, r.y, r.w.saturating_sub(48), r.h);
        if typing || self.over(press) {
            let fill = if typing { N::field_tint() } else { N::press_tint() };
            self.panel(middle, fill, 8.0);
            self.text(middle, value, N::fg(), 12.0, HAlign::Center);
        }
        self.hit(middle, middle, press);
    }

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

/// What is in xlip, and its targets.
pub fn layout(p: &Panel, rules: Rules, rec: Option<&Recorder>, shape: Shape, hover: Option<Target>, fonts: &FontSet, now: u64) -> (Vec<Item>, Vec<Hit>) {
    let mut shape = Shape { span: p.roll.part(), ..shape };
    if let (Tab::Sound, Some(of)) = (p.tab, p.source()) {
        shape.lane.y = mixer::end(&of, (shape.content.y, shape.content.bottom())) + 2;
        shape.lane.h = blocks::Sort::Songs.high_with(&p.edit(&of));
    }
    let mut page = Page { items: Vec::new(), hits: Vec::new(), hover, fonts };
    if p.large && p.source().is_some() {
        player(&mut page, p, &shape);
        let (strip_at, roll) = shape.large_strip();
        strip(&mut page, p, &Shape { strip: strip_at, roll, lane: Rect { h: 0, ..shape.lane }, ..shape });
        tabs::tools(&mut page, p, shape.tools);
        return (page.items, page.hits);
    }
    tabs::bar(&mut page, p, Rect::new(shape.tools.x, PAD, shape.tools.w, BAR));
    match p.tab {
        Tab::Clips => gallery::draw(&mut page, p, rec, shape.content),
        Tab::Recorder => {
            recorder::draw(&mut page, p, rules, rec, shape.content);
            return (page.items, page.hits);
        }
        Tab::Edit | Tab::Picture | Tab::Text | Tab::Sound => {}
    }
    if p.clips.is_empty() {
        if p.tab != Tab::Clips {
            page.text(Rect { h: 40, ..shape.player }, "There is no clip to edit yet", N::dim(), 13.0, HAlign::Left);
        }
        return (page.items, page.hits);
    }
    player(&mut page, p, &shape);
    match p.adding.as_ref().filter(|_| p.tab == Tab::Clips) {
        Some(adding) => joining::column(&mut page, p, adding, shape.column),
        None => match &p.choosing {
            Some(choosing) => music::column(&mut page, choosing, &p.note, shape.column),
            None => share::column(&mut page, p, rules, shape.column, now),
        },
    }
    if p.tab == Tab::Clips {
        return (page.items, page.hits);
    }
    strip(&mut page, p, &shape);
    tabs::tools(&mut page, p, shape.tools);
    let Some(of) = p.source() else { return (page.items, page.hits) };
    actions::draw(&mut page, p, &of, &shape);
    if shape.lane.h > 0 {
        blocks::draw(&mut page, p, &of, &shape);
    }
    if p.tab == Tab::Sound {
        let r = shape.content;
        music::head(&mut page, Rect::new(r.x, shape.lane.y, mixer::HEAD, shape.lane.h));
        if of.tracks.is_empty() {
            page.text(Rect { h: 40, ..r }, "No sound was recorded in this clip", N::dim(), 13.0, HAlign::Left);
            return (page.items, page.hits);
        }
        // Beside what it is of.
        let all: Vec<_> = mixer::quick(&of).iter().enumerate().map(|(k, l)| (l.to_string(), Some(Act::Quick(k as u8)))).collect();
        let at = Rect::new(r.x, shape.strip.y + (THIN - ROW) / 2, mixer::HEAD - 28, ROW);
        page.choices(at, &all, Some(mixer::chosen(&p.edit(&of))).filter(|&k| k < 2));
        mixer::lanes(&mut page, p, &of, &shape, (r.y, r.bottom()));
    }
    let bottom = shape.strip.bottom().max(shape.lane.bottom()) + 4;
    if let Some(at) = p.skim.at().filter(|at| shape.span(&of).holds(*at)) {
        skimmed(&mut page, at, &of, &shape, bottom);
    }
    if let Some(at) = p.snap.filter(|at| shape.span(&of).holds(*at)) {
        // What the pointer keeps to.
        let x = shape.part(&of, at, at).x;
        page.panel(Rect::new(x.max(1) - 1, shape.ruler.y, 2, bottom - shape.ruler.y), N::accent(), 0.0);
    }
    (page.items, page.hits)
}

/// Seconds between two of the ruler's times, at least `least` px apart.
fn apart(length: f64, w: u32, least: f64) -> f64 {
    const STEPS: [f64; 13] = [0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0];
    STEPS.into_iter().find(|s| s / length * w as f64 >= least).unwrap_or(300.0)
}

/// What a time on the ruler is called, where they are `step` apart.
fn named(t: f64, step: f64) -> String {
    match step {
        s if s >= 1.0 => format!("{}:{:02}", t.round() as u64 / 60, t.round() as u64 % 60),
        s if s >= 0.1 => clock(t),
        _ => fine_clock(t),
    }
}

/// The times above the strip; a press there goes to one and picks nothing.
fn ruler(page: &mut Page, of: &Source, shape: &Shape) {
    let r = shape.ruler;
    let span = shape.span(of);
    let step = apart(span.length(), r.w, 76.0);
    let fine = step / 5.0;
    let first = (span.0 / fine).ceil() as u64;
    for n in first.. {
        let t = n as f64 * fine;
        if t > span.1 + 1e-9 {
            break;
        }
        let x = r.x + (span.along(t) * r.w as f64).round() as u32;
        let whole = n % 5 == 0;
        let h = if whole { 7 } else { 4 };
        page.panel(Rect::new(x, r.bottom() - h, 1, h), N::dot(), 0.0);
        if whole && x + 8 < r.right() {
            let at = named(t, step);
            page.cut_off(Rect::new(x + 4, r.y, 60.min(r.right() - x - 4), 13), &at, HAlign::Left);
        }
    }
    // The time before that, as it goes out of sight.
    if let Some(t) = Some((span.0 / step).floor() * step).filter(|t| *t < span.0 - 1e-9) {
        let out = ((span.0 - t) / span.length() * r.w as f64).round() as u32;
        let at = named(t, step);
        let wide = (4 + page.fonts.measure(Family::Sans, &at, 10.0, 0.0)).saturating_sub(out);
        page.cut_off(Rect::new(r.x, r.y, wide, 13), &at, HAlign::Right);
    }
    // Down to the strip, so that there is no gap to miss it in.
    page.hit(Rect::new(r.x, r.y, r.w, shape.strip.y - r.y), r, Act::Ruler);
}

fn player(page: &mut Page, p: &Panel, shape: &Shape) {
    let source = p.source();
    let r = source.as_ref().map_or(shape.player, |of| shape.picture(p.pictured(of), p.large));
    let still = p.clips.get(p.sel).and_then(|c| p.found.get(&c.path)).and_then(|f| f.as_ref());
    match (p.picture(), still) {
        (Some((px, (w, h))), _) => page.items.push(Item::Cover { rect: r, radius: 12.0, sw: w, sh: h, px, dim: 0.0, there: 1.0, fade: None }),
        (None, Some((_, px))) => page.items.push(Item::Cover { rect: r, radius: 12.0, sw: STILL.0, sh: STILL.1, px: px.clone(), dim: 0.0, there: 1.0, fade: None }),
        _ => page.panel(r, N::hover_tint(), 12.0),
    }
    let Some(of) = source else { return };
    if p.frames() {
        return framing::draw(page, p, &of, r);
    }
    let writes = p.tab == Tab::Text && !p.large;
    if writes {
        titling::draw(page, p, r);
    }
    let over = page.over(Act::Player);
    if (!p.playing && !writes) || over {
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
    if !p.large {
        ruler(page, &of, shape);
    }
    let span = shape.span(&of);
    page.panel(r, N::hover_tint(), 8.0);
    let seen = p.seen_of(span, r.w);
    for s in &seen {
        if let Some(film) = p.reels.film(s, r.h) {
            let radius = if seen.len() == 1 { 8.0 } else { 0.0 };
            page.items.push(Item::Film { rect: Rect::new(r.x + s.x, r.y, s.w, r.h), radius, film });
        }
    }
    let edit = p.edit(&of);
    let part = |a: f64, b: f64| shape.part(&of, a, b);
    joining::names(page, &edit, part);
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
        if cut.is_split() {
            if (edit.start..edit.end).contains(&cut.from) && span.holds(cut.from) {
                split(page, p, (k as u8, cut), x(cut.from), r);
            }
            continue;
        }
        let at = Rect::intersect(part(cut.from, cut.to), part(edit.start, edit.end));
        if at.w == 0 {
            continue;
        }
        let act = Act::PickCut(k as u8);
        let picked = p.cut == Some(k) && p.tab == Tab::Edit;
        page.panel(at, if page.over(act) && !picked { [0, 0, 0, 120] } else { out }, 0.0);
        if picked {
            for x in [at.x, at.right().saturating_sub(2)] {
                page.panel(Rect::new(x, r.y - 3, 2, r.h + 6), N::accent(), 1.0);
            }
        }
        // How its sides meet, by name where there is room.
        let name = join::WAYS.iter().find(|w| w.0 == cut.way).map_or("", |w| w.1);
        let set = cut.way != Way::Cut;
        let tag = if set && at.w >= 64 { (56, 20) } else { (14, 14) };
        let tag = Rect::new((at.x + at.w / 2).saturating_sub(tag.0 / 2), r.y + (r.h - tag.1) / 2, tag.0, tag.1);
        page.panel(tag, if set || page.over(act) { N::accent() } else { [255, 255, 255, 110] }, tag.h as f32 / 2.0);
        if tag.w > 14 {
            page.text(tag, name, N::on_accent(), 11.0, HAlign::Center);
        }
        // One of a few pictures can still be hit.
        page.hit(Rect::new(at.x.saturating_sub(4), at.y, at.w + 8, at.h), r, act);
    }
    for pace in &edit.paces {
        let at = Rect::intersect(part(pace.from, pace.to), part(edit.start, edit.end));
        page.panel(Rect::new(at.x, r.bottom() - 5, at.w, 5), N::accent(), 0.0);
        if at.w > 44 {
            let tag = Rect::new(at.x + (at.w - 40) / 2, r.y + (r.h - 18) / 2, 40, 18);
            page.panel(tag, [0, 0, 0, 170], 9.0);
            page.text(tag, &format!("{}\u{d7}", pace.speed), [255, 255, 255, 235], 11.0, HAlign::Center);
        }
    }
    if let Some((a, b)) = p.mark {
        let mut tint = N::accent();
        tint[3] = 110;
        page.panel(part(a.min(b), a.max(b)), tint, 0.0);
    }
    for at in [edit.start, edit.end].into_iter().filter(|at| span.holds(*at)) {
        page.panel(Rect::new(x(at) - 3, r.y - 4, 6, r.h + 8), N::accent(), 3.0);
    }
    let now = p.place();
    if span.holds(now) {
        let x = x(now);
        page.panel(Rect::new(x - 1, r.y - 2, 2, r.h + 4), [255, 255, 255, 240], 1.0);
        if !p.large {
            // It can be taken hold of, among the times.
            page.panel(Rect::new(x - 1, r.y - 8, 2, 6), N::accent(), 0.0);
            page.items.push(Item::Pill { x: x as f32 - 5.0, y: r.y as f32 - 16.0, w: 10.0, h: 10.0, color: N::accent() });
        }
    }
    page.hit(r, r, Act::Strip);
    roll(page, &of, shape, now);
}

/// Where two parts meet with nothing missing, at `x`; how, if not at once.
fn split(page: &mut Page, p: &Panel, (k, cut): (u8, &edit::Cut), x: u32, r: Rect) {
    let act = Act::PickCut(k);
    let picked = p.cut == Some(k as usize) && p.tab == Tab::Edit;
    page.panel(Rect::new(x - 1, r.y, 3, r.h), if picked { N::accent() } else { [0, 0, 0, 200] }, 0.0);
    let set = cut.way != Way::Cut;
    let d = if set { 16 } else { 12 };
    // Up there it is clear of a speed's label.
    let tag = Rect::new(x - d / 2, r.y + 13 - d / 2, d, d);
    page.panel(tag, if set || picked || page.over(act) { N::accent() } else { [255, 255, 255, 230] }, d as f32 / 2.0);
    page.hit(Rect::new(x - 7, tag.y.saturating_sub(4), 14, d + 8), r, act);
}

/// The place under the pointer, with its time, down to `bottom`.
fn skimmed(page: &mut Page, at: f64, of: &Source, shape: &Shape, bottom: u32) {
    let (r, x) = (shape.ruler, shape.part(of, at, at).x);
    page.panel(Rect::new(x.max(1) - 1, r.bottom(), 1, bottom - r.bottom()), [255, 255, 255, 170], 0.0);
    let said = fine_clock(at);
    let w = page.fonts.measure(Family::Sans, &said, 11.0, 0.0) + 14;
    let tag = Rect::new((x.saturating_sub(w / 2)).clamp(r.x, r.right() - w), r.y - 2, w, 17);
    page.panel(tag, N::fg(), 8.0);
    page.text(tag, &said, N::on_accent(), 11.0, HAlign::Center);
}

/// Which part of the clip the strip shows: pulled along, or by an end to show
/// more or less of it.
fn roll(page: &mut Page, of: &Source, shape: &Shape, now: f64) {
    let (r, span) = (shape.roll, shape.span(of));
    let far = |t: f64| r.x + (t / of.length * r.w as f64).round() as u32;
    // All the room there is: a bar so thin is hard to hit. (Clear of what is
    // pulled on the strip.)
    let above = if shape.lane.y < r.y { shape.strip.bottom().max(shape.lane.bottom()) } else { shape.strip.bottom() };
    let room = r.y - above - 4;
    let area = |x: u32, w: u32| Rect::new(x, r.y - room, w, r.h + 2 * room);
    page.panel(r, N::track(), r.h as f32 / 2.0);
    // Never too small to be taken hold of.
    let wide = (far(span.1) - far(span.0)).max(24);
    let part = Rect::new(far(span.0).min(r.right() - wide), r.y, wide, r.h);
    let over = [Act::Roll, Act::RollEnd(true), Act::RollEnd(false)].into_iter().any(|a| page.over(a));
    let fill = if shape.span.is_some() || over { N::accent() } else { N::dot() };
    page.panel(part, fill, r.h as f32 / 2.0);
    for (start, x) in [(true, part.x), (false, part.right() - 8)] {
        let act = Act::RollEnd(start);
        let d = if page.over(act) { 12 } else { 8 };
        if over {
            let (cx, cy) = (x + 4, r.y + r.h / 2);
            page.panel(Rect::new(cx - d / 2, cy - d / 2, d, d), N::fg(), d as f32 / 2.0);
        }
        page.hit(area(x, 8), r, act);
    }
    page.panel(Rect::new(far(now).clamp(r.x + 1, r.right() - 1) - 1, r.y, 2, r.h), [255, 255, 255, 240], 0.0);
    for (a, b) in [(r.x, part.x), (part.x + 8, part.right() - 8), (part.right(), r.right())] {
        page.hit(area(a, b.saturating_sub(a)), r, Act::Roll);
    }
}
