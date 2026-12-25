//! What the soundboard looks like: its sounds side by side, the one that is
//! picked with all that can be set of it, and how loud all of them are. Pure.

use super::*;
use crate::app::page::Page;
use crate::app::stand::{Panels, Place};
use crate::app::standing::PAD;
use crate::services::xsboard::play::Heard;
use crate::ui::render::film::Bars;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

type Sheet<'a> = Page<'a, Act>;

const BAR: u32 = 32;
/// Who hears it, under the title.
const SAID: u32 = 20;
/// Beside the sounds, or under them where there is no room beside.
const COLUMN: (u32, u32) = (300, 390);
const LINE: u32 = 32;

/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub w: u32,
    pub h: u32,
    pub head: Rect,
    pub grid: Rect,
    pub column: Rect,
    /// How loud for others and the user, the keys, the one that stops all.
    pub foot: [Rect; 4],
}

impl Shape {
    pub fn on((sw, sh): (u32, u32), panels: &Panels) -> Self {
        let place = panels.place(Which::Xsboard);
        let narrow = place.aside();
        let inner = match place {
            Place::Full => sw.saturating_sub(4 * PAD).clamp(880, 1600),
            _ if narrow => 560,
            _ => sw.saturating_sub(40 + 2 * PAD).clamp(880, 1080),
        };
        let w = if place == Place::Full { sw.max(inner) } else { inner + 2 * PAD };
        let h = if place == Place::Full || narrow { place.tall(sh) } else { 700.min(sh.saturating_sub(40)) };
        let x = (w - inner) / 2;
        let head = Rect::new(x, PAD, inner, BAR + 4 + SAID);
        let lines = if narrow { 2 } else { 1 };
        let foot = Rect::new(x, h.saturating_sub(PAD + lines * LINE + (lines - 1) * 6), inner, LINE);
        let half = (inner - 24) / 2;
        let foot = if narrow {
            let (a, b) = (Rect { w: half, ..foot }, Rect { x: x + half + 24, w: half, ..foot });
            [a, b, Rect { y: a.y + LINE + 6, ..a }, Rect { y: b.y + LINE + 6, ..b }]
        } else {
            let of = |at: u32, w: u32| Rect { x: x + at, w, ..foot };
            let slides = (inner - 330 - 48) / 2;
            [of(0, slides), of(slides + 24, slides), of(inner - 330, 100), of(inner - 206, 206)]
        };
        let top = head.bottom() + 14;
        let body = Rect::new(x, top, inner, (foot[0].y - 16).saturating_sub(top));
        let (grid, column) = if narrow {
            let high = COLUMN.1.min(body.h);
            (Rect { h: body.h.saturating_sub(high + 16), ..body }, Rect::new(x, body.bottom() - high, inner, high))
        } else {
            (Rect { w: inner - COLUMN.0 - 28, ..body }, Rect::new(body.right() - COLUMN.0, top, COLUMN.0, body.h))
        };
        Shape { w, h, head, grid, column, foot }
    }
}

/// The sounds in rows.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub cols: usize,
    wide: u32,
    rows: u32,
}

impl Grid {
    pub const HIGH: u32 = 96;
    const GAP: u32 = 10;
    /// From one row to the next.
    pub const ROW: u32 = Self::HIGH + Self::GAP;
    const LEAST: u32 = 200;

    pub fn new(w: u32, count: usize) -> Self {
        let cols = ((w + Self::GAP) / (Self::LEAST + Self::GAP)).max(1);
        Grid { cols: cols as usize, wide: (w + Self::GAP) / cols - Self::GAP, rows: count.div_ceil(cols as usize) as u32 }
    }

    /// Where the `k`th is.
    pub fn place(&self, k: usize) -> (u32, u32) {
        ((k % self.cols) as u32 * (self.wide + Self::GAP), (k / self.cols) as u32 * Self::ROW)
    }

    /// How far down one can go where `h` of it is seen.
    pub fn most(&self, h: u32) -> f32 {
        (self.rows * Self::ROW).saturating_sub(Self::GAP + h) as f32
    }
}

/// "0:03", and shorter than ten seconds "2.4 s".
fn lasts(s: f64) -> String {
    if s < 10.0 { format!("{s:.1} s") } else { format!("{}:{:02}", s as u64 / 60, s as u64 % 60) }
}

/// Who hears it, said in a few words.
fn heard_by(names: &[String]) -> String {
    match names {
        [] => "Nobody listens to your microphone now".into(),
        [one] => format!("{one} hears you"),
        [some @ .., last] => format!("{} and {last} hear you", some.join(", ")),
    }
}

/// What is in it, and its targets.
pub fn layout(board: &Board, p: &Panel, shape: &Shape, hover: Option<Target>, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>) {
    let mut page = Page::new(hover, fonts);
    head(&mut page, p, shape.head);
    match board.pads.is_empty() {
        true => {
            let middle = Rect { y: shape.grid.y + shape.grid.h / 2 - 20.min(shape.grid.h / 2), h: 26, ..shape.grid };
            page.text(middle, "No sounds yet", N::fg(), 18.0, HAlign::Center);
            page.text(Rect { y: middle.bottom() + 6, h: 20, ..middle }, "Add one from your music, downloads or videos", N::dim(), 13.0, HAlign::Center);
        }
        false => grid(&mut page, board, p, shape.grid),
    }
    match (&p.adding, p.picked.and_then(|id| board.pad(id))) {
        (Some(files), _) => {
            let heard = p.listened.as_deref().filter(|_| p.heard.iter().any(|h| h.id == LISTENED));
            files.draw(&mut page, shape.column, ("Add a sound", "Nothing in your music, downloads and videos", ""), heard, adding::act);
        }
        (_, Some(pad)) => column(&mut page, p, pad, shape.column),
        _ => about(&mut page, shape.column),
    }
    foot(&mut page, board, p, shape.foot);
    page.done()
}

fn head(page: &mut Sheet, p: &Panel, r: Rect) {
    let line = Rect { h: BAR, ..r };
    page.text(Rect { w: 200, ..line }, "Soundboard", N::fg(), 20.0, HAlign::Left);
    let add = Rect::new(r.right() - 110, r.y, 110, BAR);
    page.button(add, "Add sound", Act::Add, p.adding.is_none());
    if !p.heard.is_empty() {
        page.button(Rect::new(add.x - 100, r.y, 90, BAR), "Stop all", Act::StopAll, false);
    }
    let said = Rect::new(r.x, r.bottom() - SAID, r.w, SAID);
    if !p.note.is_empty() {
        return page.text(said, &p.note, N::fg(), 13.0, HAlign::Left);
    }
    let Some(names) = &p.hears else { return };
    let color = if names.is_empty() { N::dot() } else { N::accent() };
    page.items.push(Item::Pill { x: said.x as f32, y: said.y as f32 + 6.0, w: 8.0, h: 8.0, color });
    page.text(Rect { x: said.x + 16, w: said.w - 16, ..said }, &heard_by(names), N::dim(), 13.0, HAlign::Left);
}

fn grid(page: &mut Sheet, board: &Board, p: &Panel, r: Rect) {
    let grid = Grid::new(r.w, board.pads.len());
    let down = p.pos.value().clamp(0.0, grid.most(r.h)).round() as u32;
    page.within(r, |page| {
        for (k, pad) in board.pads.iter().enumerate() {
            let (x, y) = grid.place(k);
            let (top, seen) = (r.y + y, r.y + down);
            // (There is no place above the page.)
            if top + Grid::HIGH > seen && top < seen + r.h && top >= down {
                card(page, board, p, pad, Rect::new(r.x + x, top - down, grid.wide, Grid::HIGH));
            }
        }
    });
    let most = grid.most(r.h);
    if most > 0.0 {
        let h = (r.h as f32 * r.h as f32 / (most + r.h as f32)).max(28.0);
        let y = r.y as f32 + (r.h as f32 - h) * down as f32 / most;
        page.panel(Rect::new(r.right() + 8, y as u32, 4, h as u32), N::track(), 2.0);
    }
}

fn cap(page: &mut Sheet, right: u32, y: u32, key: &str) {
    let w = page.fonts.measure(Family::Sans, key, 12.0, 0.0) + 14;
    let at = Rect::new(right - w, y, w, 20);
    page.panel(at, N::press_tint(), 6.0);
    page.text(at, key, N::fg(), 12.0, HAlign::Center);
}

fn card(page: &mut Sheet, board: &Board, p: &Panel, pad: &Pad, r: Rect) {
    let (play, pick) = (Act::Play(pad.id), Act::Pick(pad.id));
    let on = p.picked == Some(pad.id) && p.adding.is_none();
    page.panel(r, if page.over(pick) || on { N::press_tint() } else { N::hover_tint() }, 14.0);
    if on {
        page.panel(Rect::new(r.x + 16, r.bottom() - 4, r.w - 32, 3), N::accent(), 1.5);
    }
    let heard = p.heard.iter().find(|h| h.id == pad.id);
    let button = Rect::new(r.x + 12, r.y + 12, 34, 34);
    let (fill, ink) = match (heard.is_some(), page.over(play)) {
        (true, _) => (N::accent(), N::on_accent()),
        (_, true) => (N::fg(), N::bg()),
        _ => (N::track(), N::fg_on(&[N::track()])),
    };
    page.items.push(Item::Pill { x: button.x as f32, y: button.y as f32, w: 34.0, h: 34.0, color: fill });
    match heard {
        // (It does not wait there: it ends.)
        Some(_) => page.panel(Rect::new(button.x + 12, button.y + 12, 10, 10), ink, 2.0),
        None => page.items.push(Item::Icon { rect: Rect::new(button.x + 11, button.y + 11, 12, 12), icon: Icon::Play, color: ink }),
    }
    page.hit(Rect::new(r.x, r.y, 54, 54), button, play);
    let x = button.right() + 12;
    page.text(Rect::new(x, r.y + 10, r.right() - 10 - x, 20), &pad.name, N::fg(), 14.0, HAlign::Left);
    page.text(Rect::new(x, r.y + 30, 56, 18), &lasts(pad.lasts()), N::dim(), 12.0, HAlign::Left);
    match &pad.key {
        Some(key) if board.on => cap(page, r.right() - 12, r.y + 30, key),
        // (Switched off they do nothing.)
        key => page.text(Rect::new(r.right() - 92, r.y + 30, 80, 20), key.as_deref().unwrap_or("No key"), N::dot(), 12.0, HAlign::Right),
    }
    wave(page, p, pad, Rect::new(r.x + 12, r.y + 58, r.w - 24, 28), (pad.from, pad.to), heard);
    page.hit(r, r, pick);
}

/// What `pad` sounds like between two places in it; how far it is heard has
/// another colour, and what is left out is faint.
fn wave(page: &mut Sheet, p: &Panel, pad: &Pad, r: Rect, (from, to): (f64, f64), heard: Option<&Heard>) {
    const WIDE: u32 = 3;
    let Some(bars) = p.waves.get(&pad.id).filter(|b| !b.is_empty()) else { return };
    let count = r.w / WIDE;
    let time = |n: u32| from + (to - from) * n as f64 / count.max(1) as f64;
    let place = |t: f64| ((t / pad.length * bars.len() as f64).max(0.0) as usize).min(bars.len() - 1);
    let now = heard.map_or(pad.from, |h| pad.to - h.lasts + h.at);
    let ink = N::fg();
    let each = (0..count).map(|n| {
        let (a, b) = (time(n), time(n + 1));
        let color = match a {
            t if t < pad.from - 1e-6 || t >= pad.to => [ink[0], ink[1], ink[2], 40],
            t if heard.is_some() && t < now => N::accent(),
            _ => [ink[0], ink[1], ink[2], 130],
        };
        (bars[place(a)..=place(b).max(place(a))].iter().fold(0.0f32, |x, y| x.max(*y)), color)
    });
    let bars = Bars { from: 0.0, wide: WIDE as f32, each: each.collect() };
    page.items.push(Item::Bars { rect: r, bars });
}

/// The button of a key; with one, another beside it takes it away.
fn key(page: &mut Sheet, r: Rect, key: Option<&str>, waits: bool, (choose, none): (Act, Act)) {
    let gone = key.is_some() && !waits;
    let at = Rect { w: if gone { r.w - 28 } else { r.w }, ..r };
    match (waits, key) {
        (true, _) => page.button(at, "Press a key\u{2026}", choose, true),
        (_, Some(key)) => page.button(at, key, choose, false),
        _ => page.button(at, "Choose a key", choose, false),
    }
    if gone {
        let cross = Rect::new(r.right() - 24, r.y, 24, r.h);
        let color = if page.over(none) { N::fg() } else { N::dim() };
        page.items.push(Item::Icon { rect: Rect::new(cross.x + 7, cross.y + (r.h - 10) / 2, 10, 10), icon: Icon::Cross, color });
        page.hit(cross, cross, none);
    }
}

/// `label`, a slider and how loud that is.
fn loud(page: &mut Sheet, r: Rect, (label, w): (&str, u32), percent: u32, act: Act) {
    page.text(Rect { w, ..r }, label, N::dim(), 13.0, HAlign::Left);
    let track = Rect::new(r.x + w + 8, r.y, r.w.saturating_sub(w + 8 + 54), r.h);
    page.slider(track, percent as f32 / LOUDEST as f32, act);
    page.text(Rect::new(r.right() - 44, r.y, 44, r.h), &format!("{percent} %"), N::fg(), 13.0, HAlign::Right);
}

/// All that can be set of the one that is picked.
fn column(page: &mut Sheet, p: &Panel, pad: &Pad, r: Rect) {
    let line = |y: u32, h: u32| Rect::new(r.x, y, r.w, h);
    let name = line(r.y, 30);
    let field = Rect::new(name.x.saturating_sub(8), name.y, name.w + 8, name.h);
    if p.naming.is_some() || page.over(Act::Name) {
        page.panel(field, if p.naming.is_some() { N::field_tint() } else { N::hover_tint() }, 8.0);
    }
    let typed = p.naming.as_ref().map(|n| format!("{n}\u{2502}"));
    page.text(name, typed.as_deref().unwrap_or(&pad.name), N::fg(), 18.0, HAlign::Left);
    page.hit(field, field, Act::Name);
    // Its ends are pulled at what stands out at both sides.
    const GRIP: u32 = 12;
    let shows = line(name.bottom() + 10, 70);
    page.panel(shows, N::hover_tint(), 10.0);
    let track = Rect::new(shows.x + GRIP, shows.y, (shows.w - 2 * GRIP) / 3 * 3, shows.h);
    wave(page, p, pad, Rect::new(track.x, track.y + 8, track.w, track.h - 16), (0.0, pad.length), p.heard.iter().find(|h| h.id == pad.id));
    let x = |t: f64| track.x + (t / pad.length * track.w as f64).round() as u32;
    for (act, at) in [(Act::Start, x(pad.from)), (Act::End, x(pad.to))] {
        let area = if act == Act::Start { Rect::new(at - GRIP, shows.y, GRIP + 2, shows.h) } else { Rect::new(at - 2, shows.y, GRIP + 2, shows.h) };
        let held = p.hold.is_some_and(|h| h.act == act) || page.over(act);
        page.panel(Rect::new(at - 1, shows.y + 4, 3, shows.h - 8), if held { N::fg() } else { N::accent() }, 1.5);
        page.hit(area, track, act);
    }
    page.hit(Rect { y: shows.y, h: shows.h, ..track }, track, Act::Wave);
    let under = line(shows.bottom() + 4, 18);
    let ends = if pad.lasts() + 0.01 < pad.length { format!("{} of {}", lasts(pad.lasts()), lasts(pad.length)) } else { format!("All {} of it", lasts(pad.length)) };
    page.text(under, &ends, N::dim(), 12.0, HAlign::Left);
    page.text(under, "Pull the ends to cut it", N::dim(), 12.0, HAlign::Right);

    let keyed = line(under.bottom() + 12, LINE);
    page.text(Rect { w: 100, ..keyed }, "Key", N::dim(), 13.0, HAlign::Left);
    let button = Rect::new(keyed.right() - 170, keyed.y, 170, LINE);
    key(page, button, pad.key.as_deref(), p.keying == Some(For::Pad(pad.id)), (Act::Key, Act::NoKey));
    let volume = line(keyed.bottom() + 8, LINE);
    loud(page, volume, ("Volume", 60), pad.volume, Act::Volume);
    let again = line(volume.bottom() + 8, 18);
    page.text(again, "Pressed while it plays, the key", N::dim(), 13.0, HAlign::Left);
    let choices: Vec<_> = Again::ALL.iter().enumerate().map(|(k, a)| (a.name().to_string(), Some(Act::Again(k as u8)))).collect();
    let choices_at = line(again.bottom() + 6, 30);
    page.choices(choices_at, &choices, Again::ALL.iter().position(|a| *a == pad.again));

    let play = line(choices_at.bottom() + 16, 34);
    let half = (r.w - 8) / 2;
    let heard = p.heard.iter().any(|h| h.id == pad.id);
    page.button(Rect { w: half, ..play }, if heard { "Stop" } else { "Play for everyone" }, Act::Play(pad.id), true);
    page.button(Rect { x: r.right() - half, w: half, ..play }, "Only for me", Act::Alone, false);
    let foot = Rect::new(r.x, (r.bottom() - 28).max(play.bottom() + 8), r.w, 28);
    if p.asks {
        page.text(Rect { w: r.w - 168, ..foot }, "Delete this sound?", N::fg(), 13.0, HAlign::Left);
        page.button(Rect::new(r.right() - 164, foot.y, 78, 28), "Delete", Act::Yes, true);
        page.button(Rect::new(r.right() - 78, foot.y, 78, 28), "Keep", Act::No, false);
    } else {
        page.button(Rect::new(r.right() - 78, foot.y, 78, 28), "Delete", Act::Delete, false);
    }
}

/// How it works, where nothing is picked.
fn about(page: &mut Sheet, r: Rect) {
    let mut y = r.y;
    let all = [
        ("How it works", "Give each sound a key. Press it at any time, and everyone who hears your microphone hears the sound, in Discord or in a game. There is nothing to change there, and you can go on talking."),
        ("If they hear only pieces of it", "Discord takes the sound for noise: switch noise suppression off in its voice settings."),
        ("When they hear nothing", "Muted in Discord, your sounds are muted too. With push to talk, hold that key as well."),
    ];
    for (head, text) in all {
        page.text(Rect::new(r.x, y, r.w, 24), head, N::fg(), 15.0, HAlign::Left);
        y = page.wrapped(Rect::new(r.x, y + 26, r.w, 0), text, N::dim(), 13.0, 8) + 14;
    }
}

fn foot(page: &mut Sheet, board: &Board, p: &Panel, [others, own, keys, stop]: [Rect; 4]) {
    loud(page, others, ("Others hear", 78), board.others, Act::Others);
    loud(page, own, ("You hear", 78), board.own, Act::Own);
    page.text(Rect { w: 50, ..keys }, "Keys", N::dim(), 13.0, HAlign::Left);
    page.switch(Rect { w: 88, ..keys }, board.on, Act::Keys);
    page.text(Rect { w: 60, ..stop }, "Stop key", N::dim(), 13.0, HAlign::Left);
    key(page, Rect::new(stop.x + 62, stop.y, stop.w - 62, stop.h), board.stop.as_deref(), p.keying == Some(For::Stop), (Act::StopKey, Act::NoStopKey));
}
