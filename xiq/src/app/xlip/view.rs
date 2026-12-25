//! What xlip looks like: the clips with the open one beside them, or that one
//! in the editor, the player and what is picked over the timeline. Pure.

use super::*;
use crate::model::ClipAct as Act;
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

use crate::app::stand::{Panels, Place, Which};
pub const PAD: u32 = 24;
/// The names of the tabs, and what is on the timeline's tools.
const BAR: u32 = 32;
/// Where what is under the tabs begins.
const TOP: u32 = PAD + BAR + 14;
/// Beside the player, for what is picked.
const COLUMN: u32 = 280;
const RULER: u32 = 18;
/// The strip under the large player.
const THIN: u32 = 40;
/// File sizes to choose from, in MB: what Discord takes free, and with its
/// plans, and one between.
pub const SIZES: [u32; 3] = [10, 20, 50];
/// Whose sound can be recorded, as xic calls it and as the user does.
pub const SOUNDS: [(&str, &str); 3] = [("all", "All"), ("game", "Game"), ("off", "Off")];
/// Pictures a second that can be recorded, as xic calls them and as the user
/// does.
pub const SMOOTH: [(&str, &str); 3] = [("30", "30 fps"), ("60", "60 fps"), ("120", "120 fps")];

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
    /// Pictures a second, of an xic that has the choice.
    pub rate: Option<String>,
    /// Whose sound: "all", "game" or "off".
    pub sound: String,
    pub microphone: bool,
    /// How sound alone is kept, by an xic that can.
    pub alone: Option<Alone>,
}

/// The last seconds of all sound, kept whether there is a game or not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alone {
    pub on: bool,
    pub key: String,
    pub microphone: bool,
}

impl Recorder {
    pub fn key_of(&self, which: Keyed) -> Option<&str> {
        match which {
            Keyed::Clip => Some(&self.key),
            Keyed::Record => self.record.as_deref(),
            Keyed::Sound => self.alone.as_ref().map(|a| a.key.as_str()),
        }
    }
}

/// Where everything is, for a screen, a tab and a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The body's width.
    pub w: u32,
    /// Its height, the same for every tab and clip.
    pub h: u32,
    /// The room for the picture.
    pub player: Rect,
    /// What the clip is and how it is shared, or what is picked of it.
    pub column: Rect,
    /// Over the timeline: playing it, and exact places on it.
    pub tools: Rect,
    pub ruler: Rect,
    pub strip: Rect,
    /// Under the strip, on its time: what comes and goes, then what is heard.
    pub lanes: Rect,
    /// How high something on one of the first is, and one of the others.
    row: u32,
    step: u32,
    /// Which part of the clip is shown, to be pulled along.
    pub roll: Rect,
    /// The clips, or the settings.
    pub content: Rect,
    /// What of the clip the strip shows; `None` for all of it.
    pub span: Option<Span>,
}

/// Where the lanes are that have something on them now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stack {
    /// One for each of `Sort::ALL`.
    pub blocks: [Rect; 3],
    /// Where the tracks begin, and from one to the next.
    pub tracks: u32,
    pub step: u32,
}

/// The strip at about the size it is usually given.
pub const STRIP: (u32, u32) = (1072, 116);
/// How high the bar under it is that shows which part of the clip that is.
const ROLL: u32 = 6;
/// What is on the timeline beside the strip and its lanes, and between the
/// strip and those.
const AROUND: u32 = RULER + 4 + 8 + ROLL;
const GAP: u32 = 6;
/// Under each lane of what comes and goes.
pub const APART: u32 = 4;
/// What the player and the timeline do not have.
const REST: u32 = TOP + 12 + BAR + 10 + PAD;
/// Lower than this there is no editing.
const LEAST_H: u32 = 756;

/// How high the strip, a row and a track are, where there is `room` for them
/// and there are so many tracks.
fn shared_out(room: u32, tracks: u32) -> (u32, u32, u32) {
    let need = |(strip, row, step): (u32, u32, u32)| strip + GAP + 3 * (row + APART) + tracks * step;
    let mut now = (68, 22, 26);
    // What gives way first, and how far.
    for least in [(68, 22, 20), (56, 18, 20), (56, 18, 14), (44, 14, 14), (44, 14, 9)] {
        while need(now) > room && (now.0 > least.0 || now.1 > least.1 || now.2 > least.2) {
            now = (now.0.saturating_sub(1).max(least.0), now.1.saturating_sub(1).max(least.1), now.2.saturating_sub(1).max(least.2));
        }
    }
    // What is left over is the strip's, then the tracks', then the strip's again.
    let left = room.saturating_sub(need(now));
    let first = left.min(48);
    let more = ((left - first) / tracks).min(14);
    let rest = left - first - more * tracks;
    (now.0 + first + rest.min(48), now.1, now.2 + more)
}

impl Shape {
    /// As it is put on a screen of that size, for a clip with so many tracks.
    pub fn on((sw, sh): (u32, u32), panels: &Panels, tab: Tab, tracks: usize) -> Self {
        let place = panels.place(Which::Xlip);
        let least = sw.saturating_sub(40 + 2 * PAD);
        let tracks = tracks.clamp(1, crate::services::xlip::sound::MOST) as u32;
        let shape = match place {
            // (No wider than one can look over.)
            Place::Full => Self::sized(sw.saturating_sub(4 * PAD).clamp(840, 2100), sw, (sh.max(LEAST_H), sh), (tab, tracks)),
            _ if place.aside() => Self::sized(840, 840 + 2 * PAD, (LEAST_H, sh.saturating_sub(40)), (tab, tracks)),
            // Some of what is behind it is still seen.
            _ => {
                let inner = least.clamp(840, 1280);
                Self::sized(inner, inner + 2 * PAD, (LEAST_H, sh * 7 / 8), (tab, tracks))
            }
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
    fn sized(inner: u32, w: u32, (least, most): (u32, u32), (tab, tracks): (Tab, u32)) -> Self {
        let x = w.saturating_sub(inner) / 2;
        let wide = |w: u32| (w * 5 / 8).max(1);
        let beside = inner - COLUMN - 24;
        let wanted = |tracks: u32| AROUND + 68 + GAP + 3 * (22 + APART) + tracks * 26;
        // As high as the player at its largest and four tracks need.
        let h = (REST + wide(beside) + wanted(4)).min(most).max(least);
        let room = h - REST;
        // Few have more tracks: then the player gives way.
        let timeline = wanted(tracks).min(room * 38 / 100 + 12 * tracks.saturating_sub(4)).max(room.saturating_sub(wide(beside)));
        let high = room - timeline;
        let tools = Rect::new(x, TOP + high + 12, inner, BAR);
        let lane_x = x + timeline::HEAD;
        let ruler = Rect::new(lane_x, tools.bottom() + 10, inner - timeline::HEAD, RULER);
        let (strip_h, row, step) = shared_out(timeline - AROUND, tracks);
        let strip = Rect::new(lane_x, ruler.bottom() + 4, ruler.w, strip_h);
        let roll = Rect::new(lane_x, h - PAD - ROLL, ruler.w, ROLL);
        let top = strip.bottom() + GAP;
        let lanes = Rect::new(lane_x, top, ruler.w, roll.y - 8 - top);
        let body = Rect::new(x, TOP, inner, h - PAD - TOP);
        let (player, column) = if tab.edits() {
            (Rect::new(x, TOP, beside, high), Rect::new(x + beside + 24, TOP, COLUMN, high))
        } else {
            let w = inner / 3;
            let player = Rect::new(body.right() - w, TOP, w, wide(w));
            (player, Rect::new(player.x, player.bottom() + 16, w, body.bottom() - player.bottom() - 16))
        };
        let content = if tab == Tab::Clips { Rect::new(x, TOP, player.x - 24 - x, body.h) } else { body };
        Shape { w, h, player, column, tools, ruler, strip, lanes, row, step, roll, content, span: None }
    }

    /// To watch in: the player over all of it, the strip and the tools at the
    /// foot.
    pub fn large(&self) -> Shape {
        let tools = Rect { y: self.h - PAD - BAR, ..self.tools };
        let strip = Rect::new(tools.x, tools.y - 14 - THIN, tools.w, THIN);
        let roll = Rect::new(strip.x, strip.bottom() + 4, strip.w, ROLL);
        let player = Rect::new(tools.x, PAD, tools.w, strip.y - 14 - PAD);
        let lanes = Rect::new(strip.x, strip.bottom(), strip.w, 0);
        Shape { player, tools, strip, roll, lanes, ruler: Rect { h: 0, ..strip }, ..*self }
    }

    /// Where the lanes are, with so many rows on those of what comes and goes.
    pub fn stack(&self, rows: [u32; 3], tracks: usize) -> Stack {
        let (count, tracks) = (rows.iter().sum::<u32>(), tracks.clamp(1, crate::services::xlip::sound::MOST) as u32);
        let (mut row, mut step) = (self.row, self.step);
        let fits = |row: u32, step: u32| count * row + 3 * APART + tracks * step <= self.lanes.h;
        while !fits(row, step) && (step > 12 || row > 9) {
            if step > 12 { step -= 1 } else { row -= 1 }
        }
        let mut y = self.lanes.y;
        let blocks = rows.map(|n| {
            let at = Rect { y, h: n * row, ..self.lanes };
            y = at.bottom() + APART;
            at
        });
        Stack { blocks, tracks: y, step: step.min((self.lanes.bottom().saturating_sub(y) / tracks).max(5)) }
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
    pub fn picture(&self, size: (u32, u32)) -> Rect {
        let r = self.player;
        let (w, h) = fit(size, (r.w, r.h));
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

    /// Small text that `rect` cuts off at its other end.
    pub fn cut_off(&mut self, rect: Rect, text: &str, halign: HAlign) {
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
    let shape = Shape { span: p.roll.part(), ..shape };
    let mut page = Page { items: Vec::new(), hits: Vec::new(), hover, fonts };
    if let (true, false, Some(of)) = (p.large, p.keys, p.source()) {
        let shape = shape.large();
        player(&mut page, p, &shape);
        timeline::strip(&mut page, p, &of, &shape);
        tabs::tools(&mut page, p, shape.tools);
        return (page.items, page.hits);
    }
    tabs::bar(&mut page, p, Rect::new(shape.tools.x, PAD, shape.tools.w, BAR));
    if p.keys {
        keys::draw(&mut page, Rect::new(shape.tools.x, TOP, shape.tools.w, shape.roll.bottom() - TOP));
        return (page.items, page.hits);
    }
    match p.tab {
        Tab::Recorder => {
            recorder::draw(&mut page, p, rules, rec, shape.content);
            return (page.items, page.hits);
        }
        Tab::Clips => gallery::draw(&mut page, p, rec, shape.content),
        Tab::Edit if p.clips.is_empty() => page.text(Rect { h: 40, ..shape.player }, "There is no clip to edit yet", N::dim(), 13.0, HAlign::Left),
        Tab::Edit => {}
    }
    if p.clips.is_empty() {
        return (page.items, page.hits);
    }
    player(&mut page, p, &shape);
    match (&p.adding, &p.choosing) {
        _ if p.tab == Tab::Edit && p.choosing.is_none() => inspect::column(&mut page, p, shape.column),
        (_, Some(choosing)) => music::column(&mut page, choosing, (&p.note, p.turn), shape.column),
        (Some(adding), _) => joining::column(&mut page, p, adding, shape.column),
        _ => share::column(&mut page, p, rules, shape.column, now),
    }
    if let (Tab::Edit, Some(of)) = (p.tab, p.source()) {
        tabs::tools(&mut page, p, shape.tools);
        timeline::draw(&mut page, p, &of, &shape);
    }
    (page.items, page.hits)
}

fn player(page: &mut Page, p: &Panel, shape: &Shape) {
    let source = p.source();
    let r = source.as_ref().map_or(shape.player, |of| shape.picture(p.pictured(of)));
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
    let edits = p.tab == Tab::Edit && !p.large;
    if edits {
        titling::draw(page, p, r);
    }
    // (One who edits looks at the picture, and has a button to play it.)
    if !edits && (!p.playing || page.over(Act::Player)) {
        let d = 46;
        let at = Rect::new(r.x + (r.w - d) / 2, r.y + (r.h - d) / 2, d, d);
        page.items.push(Item::Pill { x: at.x as f32, y: at.y as f32, w: d as f32, h: d as f32, color: [0, 0, 0, 130] });
        let icon = if p.playing { Icon::Pause } else { Icon::Play };
        page.items.push(Item::Icon { rect: Rect::new(at.x + 15, at.y + 15, 16, 16), icon, color: [255, 255, 255, 235] });
    }
    page.hit(r, r, Act::Player);
}
