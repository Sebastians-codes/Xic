//! The wallpaper picker: it stands where Settings → Launcher & pickers says (`stand`) and
//! shows the wallpapers as chosen there: a grid (`grid`), cards standing in
//! space (`cards`, and `space` for the large looks), or a row of slim ones — a centre slice of each wallpaper —
//! where the selected one opens up into a full preview. The selection rides a
//! critically damped spring and where every card is follows from it, so moving
//! (or holding an arrow) glides. Below them: the name, then auto-rotate /
//! interval / shuffle and how a wallpaper comes to the screen.
//!
//! It doesn't open until the cards you'll see have their pictures (no grey
//! flashes), and at rest it only repaints what changed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::stand::{Place, Spot, Stand, Walls, Which};
use super::wallpaper::{WallSettings, INTERVALS};
use super::*;
use crate::config::Look;
use crate::services::arrival::Arrival;
use crate::services::wallpaper::{list, Job, THUMB_H, THUMB_W};
use crate::ui::anim::{Anim, Tween};
use crate::ui::scene::{Align, HAlign, Item, Style};

mod cards;
mod glow;
mod grid;
mod space;
use cards::{smooth, Bubbles};
use glow::{Glow, Light};
use grid::Grid;
use space::Lines;

const PAD: u32 = 24;
const TITLE_H: u32 = 18;
const SLIM: f32 = 54.0;
const WIDE: f32 = 480.0;
const GAP: f32 = 10.0;
/// How high the row of slices is that these are the widths for.
const SLICE_H: f32 = 270.0;
const NAME_H: u32 = 22;
const SET_H: u32 = 26;
/// Cards fade out over this many px towards the row's ends.
const EDGE_FADE: u32 = 70;
/// Between two lines of what is set below them.
const SET_GAP: u32 = 8;
/// All of the body that isn't wallpapers, with one such line.
const AROUND_H: u32 = PAD + TITLE_H + 12 + 14 + NAME_H + 14 + SET_H + PAD;
/// How long the picture of a card takes to come up on it.
const LATE_S: f32 = 0.3;
/// How long they take to come in, and the ring to run off the one taken.
const INTRO_S: f32 = 0.75;
const PULSE_S: f32 = 0.55;
/// How wide the picker is at a side of the screen.
const ASIDE_W: u32 = 360;
/// How large the chosen wallpaper is had for the large looks.
const SHARP: (u32, u32) = (1280, 720);
/// How long it may wait for thumbnails before opening anyway.
const READY_WAIT: Duration = Duration::from_millis(250);
/// Cards around the selection that must be ready before it opens.
const READY_SPAN: usize = 6;

/// A wallpaper's thumbnail in the sizes it is drawn from.
pub struct Thumb {
    full: Arc<Vec<u32>>,
    half: Arc<Vec<u32>>,
    light: Light,
    /// When it came, if that was after the picker had opened.
    late: Option<Instant>,
}

impl Thumb {
    fn new(full: Arc<Vec<u32>>, late: Option<Instant>) -> Self {
        let half = crate::ui::render::quad::halved(&full, THUMB_W, THUMB_H);
        Self { light: glow::light(&half), half: Arc::new(half), full, late }
    }

    /// How far it has come up (0 to 1).
    fn come(&self) -> f32 {
        self.late.map_or(1.0, |t| (t.elapsed().as_secs_f32() / LATE_S).min(1.0))
    }

    /// The one to draw it from `across` px wide: `(px, w, h)`.
    fn picture(&self, across: f32) -> (&Arc<Vec<u32>>, u32, u32) {
        if across < THUMB_W as f32 * 0.55 { (&self.half, THUMB_W / 2, THUMB_H / 2) } else { (&self.full, THUMB_W, THUMB_H) }
    }
}

pub struct Carousel {
    pub out: usize,
    pub paths: Vec<PathBuf>,
    pub sel: usize,
    /// The selection, sprung (fractional while gliding).
    pos: Anim,
    /// Unroll from the bottom edge.
    ext: Tween,
    pub thumbs: HashMap<PathBuf, Thumb>,
    /// Accent candidates per wallpaper (from its thumbnail), as needed.
    pals: HashMap<PathBuf, Option<crate::services::wallpaper::Palette>>,
    opened: Instant,
    ready: bool,
    /// How they are shown, and whether at a side of the screen.
    look: Walls,
    aside: bool,
    grid: Option<Grid>,
    bubbles: Option<Bubbles>,
    lines: Option<Lines>,
    /// Where among the bubbles, or on the grid or its line, the chosen one is,
    /// sprung; and how far down the grid is.
    at: (Anim, Anim),
    down: Anim,
    /// The chosen one's light behind them.
    glow: Glow,
    /// When a picture came last, until that is all there.
    late: Option<Instant>,
    /// The chosen one as sharp as a large card asks for, and when it came; and
    /// which was asked for.
    sharp: Option<(PathBuf, Arc<Vec<u32>>, Instant)>,
    asked: Option<PathBuf>,
    /// The cards coming in, and the ring running off the one that was taken.
    intro: Tween,
    pulse: Tween,
}

/// Where what is in the picker lies in its body.
struct Frame {
    x0: u32,
    x1: u32,
    title: u32,
    /// The light, and all that glides.
    glow: Rect,
    cards: Rect,
    name: u32,
    set: u32,
}

impl Carousel {
    /// The picker of `paths` as it is shown on such a screen.
    fn new(out: usize, paths: Vec<PathBuf>, sel: usize, panels: &super::stand::Panels, screen: (u32, u32)) -> Self {
        let (place, look) = (panels.place(Which::Picker), panels.walls);
        let mut c = Carousel {
            out,
            sel,
            pos: Anim::spring(sel as f32, 220.0, 1.0).with_eps(0.002),
            ext: Tween::new(0.0, N::UNROLL_S),
            thumbs: HashMap::new(),
            pals: HashMap::new(),
            opened: Instant::now(),
            ready: false,
            look,
            aside: place.aside(),
            grid: None,
            bubbles: None,
            lines: if place.aside() { None } else { Lines::new(look, paths.len()) },
            at: (Anim::spring(0.0, 170.0, 1.0), Anim::spring(0.0, 170.0, 1.0)),
            down: Anim::spring(0.0, 170.0, 1.0),
            glow: Glow::default(),
            late: None,
            sharp: None,
            asked: None,
            intro: Tween::out_cubic(0.0, INTRO_S),
            pulse: Tween::out_cubic(0.0, PULSE_S),
            paths,
        };
        if look == Walls::Grid {
            let (stand, lines) = (c.stand(panels.spot(Which::Picker), screen), set_lines(body_of(look, place, screen).0));
            let (w, h) = (stand.w - 2 * PAD, stand.h - around(lines));
            let mut grid = match place {
                _ if place.aside() => Grid::filling(1, w, h),
                Place::Full => Grid::filling(6, w, h),
                _ => Grid::new(5, 3),
            };
            grid.reveal(sel);
            let ((x, y), down) = grid.place(sel);
            c.at.0.set(x);
            c.at.1.set(y);
            c.down.set(down);
            c.grid = Some(grid);
        }
        if look == Walls::Bubbles && !place.aside() {
            let area = c.frame(&c.stand(panels.spot(Which::Picker), screen)).cards;
            let b = Bubbles::new(c.paths.len(), (area.w as f32, area.h as f32));
            let (x, y) = b.place(sel);
            c.at.0.set(x);
            c.at.1.set(y);
            c.bubbles = Some(b);
        }
        if let Some(lines) = c.lines {
            let (x, y) = lines.place(sel);
            c.at.0.set(x);
            c.at.1.set(y);
        }
        c
    }

    /// The wallpapers that show with `sel` selected, some more than fit.
    fn near(&self) -> std::ops::Range<usize> {
        match self.grid {
            Some(grid) => grid.shown(self.paths.len()),
            None => self.sel.saturating_sub(READY_SPAN)..(self.sel + READY_SPAN + 1).min(self.paths.len()),
        }
    }

    /// Its body, on such a screen.
    fn stand(&self, spot: Spot, screen: (u32, u32)) -> Stand {
        let (w, tall) = body_of(self.look, spot.place, screen);
        let around = around(set_lines(w));
        let pictures = match self.look {
            Walls::Grid => Grid::new(5, 3).height(w - 2 * PAD),
            look => cards::high(look),
        };
        Stand::new(spot, w, tall.unwrap_or((around + pictures).min(screen.1.saturating_sub(40))))
    }

    fn frame(&self, stand: &Stand) -> Frame {
        let (x0, x1, lines) = (PAD, stand.w - PAD, set_lines(stand.w));
        let most = stand.h - around(lines);
        let high = match (&self.grid, stand.spot.place) {
            (Some(grid), _) => grid.height(x1 - x0).min(most),
            (None, Place::Full) if space::large(self.look) => most.min(1000),
            // (Any larger and the thumbnails are drawn far above their size.)
            (None, Place::Full) => most.min(480),
            _ => most,
        };
        let title = PAD + (most - high) / 2;
        let cards = Rect::new(x0, title + TITLE_H + 12, x1 - x0, high);
        let name = cards.bottom() + 14;
        let set = name + NAME_H + 14;
        let top = title - if stand.spot.place == Place::Full { 120.min(title) } else { 4 };
        Frame { x0, x1, title, glow: Rect::new(x0 - 4, top, x1 - x0 + 8, set - top), cards, name, set }
    }

    /// How far a card has come in that is the `k`th to do so.
    fn came(&self, k: f32) -> f32 {
        let t = (self.intro.value() * 1.7 - k * 0.09).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Card `i` as sharp as it came: `(px, w, h)`.
    fn sharp(&self, i: usize) -> Option<(&Arc<Vec<u32>>, u32, u32)> {
        self.sharp.as_ref().filter(|s| s.0 == self.paths[i]).map(|s| (&s.1, SHARP.0, SHARP.1))
    }

    /// How far that has come up over the other (0 to 1).
    fn sharper(&self) -> f32 {
        self.sharp.as_ref().map_or(0.0, |s| (s.2.elapsed().as_secs_f32() / LATE_S).min(1.0))
    }

    /// The one that is to be had sharper now: the chosen one, once it is about
    /// to come to rest.
    fn wants_sharp(&mut self) -> Option<PathBuf> {
        if !self.ready || !space::large(self.look) || self.aside || (self.pos.value() - self.sel as f32).abs() > 0.1 {
            return None;
        }
        let it = self.paths.get(self.sel)?;
        if self.asked.as_ref() == Some(it) {
            return None;
        }
        self.asked = Some(it.clone());
        self.asked.clone()
    }

    /// How far all of it leans over as it glides, in radians.
    fn lean(&self) -> f32 {
        let speed = if self.lines.is_some() { self.at.0.speed() } else { self.pos.speed() };
        if self.look == Walls::Spiral { 0.0 } else { -0.075 * (speed * 0.07).tanh() }
    }

    /// How much darker card `i` is as another one is taken.
    fn behind(&self, i: usize) -> f32 {
        if i == self.sel { 0.0 } else { 0.4 * (self.pulse.value() * std::f32::consts::PI).sin().max(0.0) }
    }

    /// The ring that runs off `rect` once it was taken.
    fn ring(&self, rect: Rect, radius: f32, items: &mut Vec<Item>) {
        if !self.pulse.is_active() {
            return;
        }
        let t = self.pulse.value();
        let by = 3 + (24.0 * t) as u32;
        let [r, g, b, a] = N::accent();
        let rim = Rect::new(rect.x.saturating_sub(by), rect.y.saturating_sub(by), rect.w + 2 * by, rect.h + 2 * by);
        items.push(Item::Panel { rect: rim, style: Style::default().bg([r, g, b, (a as f32 * (1.0 - t) * 0.7) as u8]).radius(radius + by as f32), tag: None });
    }

    /// Something in it moves.
    fn moves(&self) -> bool {
        self.pos.is_active() || self.at.0.is_active() || self.at.1.is_active() || self.down.is_active() || self.intro.is_active() || self.pulse.is_active() || self.glow.moves() || self.late.is_some()
    }
}

/// How wide its body is there, and how high where that isn't as it needs.
fn body_of(look: Walls, place: Place, (sw, sh): (u32, u32)) -> (u32, Option<u32>) {
    match place {
        Place::Full => (sw, Some(sh)),
        _ if place.aside() => (ASIDE_W.min(sw), Some(place.tall(sh))),
        _ if space::large(look) => (space::wide(look, sw).max(520), None),
        _ => {
            let want = (WIDE + 12.0 * (SLIM + GAP)) as u32 + 2 * PAD;
            (want.min(sw.saturating_sub(120)).max(520), None)
        }
    }
}

/// All of the body that isn't wallpapers.
fn around(lines: u32) -> u32 {
    AROUND_H + (lines - 1) * (SET_H + SET_GAP)
}

impl AppState {
    /// Open the picker on output `out`, or close it.
    pub(super) fn toggle_carousel(&mut self, out: usize) {
        if let Some(c) = self.carousel.as_mut() {
            c.ext.to(0.0);
            self.dirty_carousel();
            return;
        }
        let paths = list(&self.wall.dir);
        if paths.is_empty() || out >= self.outs.len() {
            return;
        }
        let cur = self.wall.current_for(&self.outs[out].name);
        let sel = cur.as_ref().and_then(|c| paths.iter().position(|p| p == c)).unwrap_or(0);
        if let Some(l) = self.wall_loader.as_ref() {
            // Nearest first: the ones you'll see.
            let mut order: Vec<usize> = (0..paths.len()).collect();
            order.sort_by_key(|i| (*i as i64 - sel as i64).abs());
            l.send(Job::Thumbs(order.into_iter().map(|i| paths[i].clone()).collect()));
        }
        let mut c = Carousel::new(out, paths, sel, &self.panels, self.outs[out].screen());
        c.ext.to(1.0);
        c.intro.to(1.0);
        self.carousel = Some(c);
        self.outs[out].carousel_geom = None;
        self.dirty_carousel();
    }

    pub(super) fn on_thumb(&mut self, path: PathBuf, px: Option<Arc<Vec<u32>>>) {
        let Some(c) = self.carousel.as_mut() else { return };
        let Some(px) = px else { return };
        let i = c.paths.iter().position(|p| *p == path);
        c.late = c.ready.then(Instant::now);
        c.thumbs.insert(path, Thumb::new(px, c.late));
        // Only a card that's (nearly) on screen is worth a repaint.
        let shows = |i: usize| match c.grid {
            Some(_) => c.near().contains(&i),
            None if c.bubbles.is_some() || c.lines.is_some() => true,
            None => (i as f32 - c.pos.value()).abs() < 20.0,
        };
        if i.is_some_and(shows) {
            self.dirty_carousel();
        }
    }

    /// The chosen one came sharper.
    pub(super) fn on_sharp(&mut self, path: PathBuf, px: Arc<Vec<u32>>) {
        let Some(c) = self.carousel.as_mut().filter(|c| c.asked.as_ref() == Some(&path)) else { return };
        let now = Instant::now();
        (c.sharp, c.late) = (Some((path, px, now)), Some(now));
        self.dirty_carousel();
    }

    pub(super) fn dirty_carousel(&mut self) {
        let out = self.carousel.as_ref().map(|c| c.out);
        if let Some(o) = out.and_then(|out| self.outs.get_mut(out)) {
            o.drop_mut(Kind::Carousel).surf.change = Change::Full;
        }
    }

    /// Per frame; true while it moves.
    pub(super) fn step_carousel(&mut self, dt: f32) -> bool {
        let Some(c) = self.carousel.as_mut() else { return false };
        if !c.ready {
            c.ready = c.near().all(|i| c.thumbs.contains_key(&c.paths[i])) || c.opened.elapsed() >= READY_WAIT;
            if !c.ready {
                return true; // keep waking until it can open
            }
        }
        if let Some(path) = c.wants_sharp() {
            if let Some(l) = self.wall_loader.as_ref() {
                l.send(Job::Sharp { path, w: SHARP.0, h: SHARP.1 });
            }
        }
        let moved = c.pos.step(dt) | c.ext.step(dt) | c.at.0.step(dt) | c.at.1.step(dt) | c.down.step(dt) | c.intro.step(dt) | c.pulse.step(dt);
        let light = c.paths.get(c.sel).and_then(|p| c.thumbs.get(p)).map(|t| &t.light);
        let moved = moved | c.glow.step(light, dt) | c.late.is_some();
        c.late = c.late.filter(|t| t.elapsed().as_secs_f32() < LATE_S);
        let closed = c.ext.target() == 0.0 && !c.ext.is_active();
        let out = c.out;
        if closed {
            self.carousel = None;
            self.trim_due = true;
            self.outs[out].drop_mut(Kind::Carousel).surf.change = Change::Full; // unmap
            return true;
        }
        if moved {
            self.outs[out].drop_mut(Kind::Carousel).surf.change = Change::Full;
        }
        moved
    }

    pub(super) fn carousel_active(&self) -> bool {
        self.carousel.as_ref().is_some_and(|c| !c.ready || c.ext.is_active() || c.moves())
    }

    fn carousel_select(&mut self, i: usize) {
        if let Some(c) = self.carousel.as_mut() {
            c.sel = i.min(c.paths.len().saturating_sub(1));
            c.pos.to(c.sel as f32);
            if let Some(grid) = &mut c.grid {
                grid.reveal(c.sel);
                let ((x, y), down) = grid.place(c.sel);
                c.at.0.to(x);
                c.at.1.to(y);
                c.down.to(down);
            }
            if let Some((x, y)) = c.bubbles.map(|b| b.place(c.sel)).or(c.lines.map(|l| l.place(c.sel))) {
                c.at.0.to(x);
                c.at.1.to(y);
            }
        }
        self.dirty_carousel();
    }

    /// Up or down so many lines; in a row that is along it.
    fn carousel_line(&mut self, lines: i32) {
        match self.carousel.as_ref() {
            Some(Carousel { grid: Some(g), sel, paths, .. }) => self.carousel_select(g.below(*sel, lines, paths.len())),
            Some(Carousel { bubbles: Some(b), sel, .. }) => self.carousel_select(b.below(*sel, lines)),
            Some(Carousel { lines: Some(l), sel, .. }) => self.carousel_select(l.below(*sel, lines)),
            _ => self.carousel_move(lines),
        }
    }

    pub(super) fn carousel_wheel(&mut self, steps: i32) {
        self.carousel_line(steps);
    }

    pub(super) fn carousel_move(&mut self, d: i32) {
        if let Some(c) = self.carousel.as_ref() {
            let n = c.paths.len() as i32;
            let i = (c.sel as i32 + d).clamp(0, n - 1) as usize;
            self.carousel_select(i);
        }
    }

    /// Apply the selected wallpaper (the picker stays open to try more).
    fn carousel_apply(&mut self) {
        if let Some((p, out)) = self.carousel.as_ref().and_then(|c| Some((c.paths.get(c.sel).cloned()?, c.out))) {
            // It comes to the screen out of the card.
            self.wall_from = self.card_on_screen();
            self.set_wallpaper(p, Some(out));
            if let Some(c) = self.carousel.as_mut() {
                c.pulse.set(0.0);
                c.pulse.to(1.0);
            }
            self.dirty_carousel();
        }
    }

    /// Where the middle of the chosen card is, in shares of the screen.
    fn card_on_screen(&self) -> Option<(f32, f32)> {
        let c = self.carousel.as_ref()?;
        let o = self.outs.get(c.out)?;
        let hit = o.drop(Kind::Carousel).hits.iter().find(|h| h.target == Target::WallThumb(c.sel as u16))?;
        let (stand, (sw, sh)) = (o.carousel_geom?, o.screen());
        let at = stand.origin((sw as i32, sh as i32));
        let share = |from: i32, of: u32, long: u32, all: u32| ((from as f32 + of as f32 + long as f32 / 2.0) / all.max(1) as f32).clamp(0.0, 1.0);
        Some((share(at.0, hit.area.x, hit.area.w, sw), share(at.1, hit.area.y, hit.area.h, sh)))
    }

    /// A key while the picker has the keyboard.
    pub(super) fn carousel_key(&mut self, k: crate::launcher::Key) {
        use crate::launcher::Key;
        let grid = self.carousel.as_ref().is_some_and(|c| c.grid.is_some());
        match k {
            Key::Left | Key::BackTab => self.carousel_move(-1),
            Key::Right | Key::Tab => self.carousel_move(1),
            Key::Up => self.carousel_line(-1),
            Key::Down => self.carousel_line(1),
            Key::PageUp if grid => self.carousel_line(-3),
            Key::PageDown if grid => self.carousel_line(3),
            Key::PageUp => self.carousel_move(-5),
            Key::PageDown => self.carousel_move(5),
            Key::Home => self.carousel_select(0),
            Key::End => self.carousel_select(usize::MAX),
            Key::Enter => self.carousel_apply(),
            Key::Text(t) if t == " " => self.carousel_apply(),
            Key::Escape => self.toggle_carousel(0),
            _ => {}
        }
    }

    /// A press on the picker.
    pub(super) fn carousel_press(&mut self, t: Target) {
        match t {
            Target::WallThumb(i) => {
                let i = i as usize;
                if self.carousel.as_ref().is_some_and(|c| c.sel == i) {
                    self.carousel_apply();
                } else {
                    self.carousel_select(i);
                }
            }
            Target::WallAuto => {
                self.wall.auto = !self.wall.auto;
                self.restart_wall_timer();
            }
            Target::WallInterval(k) => {
                self.wall.minutes = INTERVALS[k as usize % INTERVALS.len()];
                self.wall.auto = true;
                self.restart_wall_timer();
            }
            Target::WallArrival => {
                let all = Arrival::ALL;
                let next = all.iter().position(|a| *a == self.panels.arrival).map_or(0, |k| (k + 1) % all.len());
                self.panels.arrival = all[next];
                self.panels.save();
            }
            Target::WallShuffle => {
                self.wall.shuffle = !self.wall.shuffle;
                self.wall.save();
            }
            Target::WallAccent(k) => {
                // This wallpaper's accent: kept for whenever it's shown.
                if let Some(p) = self.carousel.as_ref().and_then(|c| c.paths.get(c.sel).cloned()) {
                    self.wall.accent_picks.insert(p.to_string_lossy().to_string(), k);
                    self.wall.save();
                    self.redraw_all();
                }
            }
            Target::WallColours => {
                self.wall.match_colours = !self.wall.match_colours;
                if self.wall.match_colours {
                    // Matching again: the secondary follows the wallpaper too.
                    N::set_secondary_manual(false);
                    crate::app::picker::save_theme();
                }
                self.wall.save();
                self.redraw_all();
            }
            Target::WallPerMonitor => {
                self.wall.per_monitor = !self.wall.per_monitor;
                if self.wall.per_monitor {
                    // Start from what each monitor shows now.
                    for o in &self.outs {
                        if let (false, Some(p)) = (o.name.is_empty(), self.wall.current.clone()) {
                            self.wall.monitors.entry(o.name.clone()).or_insert(p);
                        }
                    }
                } else if let Some(p) = self.carousel.as_ref().and_then(|c| self.wall.current_for(&self.outs[c.out].name)) {
                    // Back to one for all: the picker's monitor's.
                    self.wall.save();
                    self.set_wallpaper(p, None);
                }
                self.wall.save();
            }
            _ => {}
        }
        self.dirty_carousel();
    }

    pub(super) fn render_carousel(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let here = self.carousel.as_ref().is_some_and(|c| c.out == i && c.ready);
        if !here {
            let o = &mut self.outs[i];
            let d = o.drop_mut(Kind::Carousel);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
            }
            o.carousel_geom = None;
            o.drop_mut(Kind::Carousel).surf.change = Change::Nothing;
            return;
        }
        if self.outs[i].screen_w == 0 {
            return;
        }
        let Some(stand) = self.carousel.as_ref().map(|c| c.stand(self.panels.spot(Which::Picker), self.outs[i].screen())) else { return };
        let body = stand.body();
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        {
            let o = &mut self.outs[i];
            let d = &mut o.drops[Kind::Carousel.drop_idx()];
            if d.surf.surface.is_none() {
                let id = sid(i, Kind::Carousel);
                let surface = comp.create_surface(qh, id);
                let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-carousel".into(), qh, id);
                surface.set_buffer_scale(1);
                d.surf.surface = Some(surface);
                d.surf.layer = Some(layer);
            }
            if o.carousel_geom != Some(stand) {
                if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                    stand.put(layer, d.surf.sc());
                    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                    if d.drawn_h.is_none() {
                        surface.commit();
                    }
                }
                o.carousel_geom = Some(stand);
                d.surf.change = Change::Full;
            }
        }
        // The selected wallpaper's accent candidates (once per wallpaper).
        if self.wall.match_colours {
            if let Some(c) = self.carousel.as_mut() {
                if let Some(p) = c.paths.get(c.sel).cloned() {
                    if !c.pals.contains_key(&p) {
                        if let Some(t) = c.thumbs.get(&p) {
                            let pal = crate::services::wallpaper::palette(&t.full);
                            c.pals.insert(p, pal);
                        }
                    }
                }
            }
        }
        // (The picker shows its own monitor's wallpaper as current.)
        let mut wall = self.wall.clone();
        wall.current = self.carousel.as_ref().and_then(|c| self.outs.get(c.out)).and_then(|o| self.wall.current_for(&o.name));
        let blur = self.blur();
        let frost_theme = AppState::frost_theme();
        let AppState { fonts, outs, shm, carousel, drop_hover_target, panels, fade_mgr, .. } = self;
        let (Some(fonts), Some(shm), Some(c)) = (fonts.as_ref(), shm.as_ref(), carousel.as_ref()) else { return };
        let d = outs[i].drop_mut(Kind::Carousel);
        if d.surf.request_map() {
            return;
        }
        let (ext, shows) = stand.comes(c.ext.value(), fade_mgr.is_some());
        let veiled = d.surf.veil(fade_mgr.as_ref(), qh, shows);
        let (rolls, drawn) = (c.ext.is_active() && shows == 1.0, d.drawn_h.is_some());
        let (content, hits) = layout(c, &wall, panels.arrival, &stand, *drop_hover_target, fonts);
        let mut items = vec![stand.shape(stand.h, ext)];
        items.extend(content);
        let (dx, dy) = (body.x, body.y);
        crate::ui::scene::translate_items(&mut items[1..], dx, dy);
        let shift = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        d.hits = if c.ext.value() > 0.95 { hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect() } else { Vec::new() };
        let seen = stand.seen(stand.h, ext);
        let input = stand.input(stand.h, ext);
        // At rest only what changed is repainted (hover, a thumbnail); while
        // it rolls or glides, whole frames.
        // Gliding while fully open: only the row band (counter, cards, name)
        // changes — repaint just that, over a flat fill instead of
        // re-rasterizing the whole droplet each frame.
        let frame = c.frame(&stand);
        let band = Rect::new(body.x, body.y + frame.glow.y, body.w, frame.glow.h);
        let glide_only = drawn && !rolls && ext > 0.999 && c.moves() && !d.surf.prev_items.is_empty();
        let changed = if rolls || !drawn {
            None
        } else if glide_only {
            Some(band)
        } else {
            match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if d.surf.input.as_ref() == Some(&input) => {
                    match veiled {
                        true => d.surf.recommit(qh, sid(i, Kind::Carousel)),
                        false => d.surf.change = Change::Nothing,
                    }
                    return;
                }
                None => None,
            }
        };
        let frost = d.surf.frost(frost_theme, &items[..1], fonts);
        d.surf.set_blur(blur.as_ref(), &comp, qh, frost);
        let inner = Rect::new(body.x + PAD - 4, body.y, body.w - 2 * PAD + 8, body.h);
        let bg = crate::ui::render::fb::premul(N::bar_bg());
        // Outline / shadow (Settings → Theme).
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Carousel), input, changed, |b, clip| {
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            if glide_only && band.x <= clip.x && clip.right() <= band.right() && band.y <= clip.y && clip.bottom() <= band.bottom() {
                // Inside the body: the background is flat there.
                b.clipped(clip).fill(bg);
            } else {
                b.clipped(clip).fill(0);
                dc.under(&mut b.clipped(clip), &items[..1], deco, stand.open(), fonts);
                r.render(&items[..1], &mut b.clipped(clip));
            }
            // Content: cut where the droplet hasn't come yet, and at the
            // body's inner edges (cards slide under them).
            let vis = Rect::intersect(Rect::intersect(clip, seen), inner);
            if vis.w > 0 && vis.h > 0 {
                r.render(&items[1..], &mut b.clipped(vis));
            }
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(seen.w.min(seen.h));
            d.surf.prev_items = items;
        }
    }
}

/// Card widths for selection position `p`: wide at the selection, slim
/// everywhere else, blending *linearly* in between. (The spring already
/// eases the motion. Easing the width too made the two trading cards
/// change size fastest mid-way, faster than the row drifts — so the row
/// briefly ran backwards: the jolt as a card grew.)
fn card_w((slim, wide): (f32, f32), i: usize, p: f32) -> f32 {
    let t = (1.0 - (i as f32 - p).abs()).clamp(0.0, 1.0);
    slim + (wide - slim) * t
}

fn text(fonts: &FontSet, rect: Rect, t: &str, color: N::Rgba, size: f32, tracking: f32, halign: HAlign) -> Item {
    Item::Text { rect, text: fonts.elide(Family::Sans, t, size, rect.w), color, size, family: Family::Sans, tracking, halign, valign: Align::Center, clip: false, tag: None }
}

/// What is in the picker, and its targets, from its body's corner on.
fn layout(c: &Carousel, wall: &WallSettings, arrival: Arrival, stand: &Stand, hover: Option<Target>, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>) {
    let mut items = Vec::new();
    let mut hits = Vec::new();
    let f = c.frame(stand);
    let (x0, x1, y) = (f.x0, f.x1, f.title);
    if !c.glow.px.is_empty() {
        let soft = ((f.glow.w as f32 * 0.16).min(220.0), (f.glow.h as f32 * 0.26).min(130.0));
        items.push(Item::Glow { rect: f.glow, px: c.glow.px.clone(), size: glow::SIZE, most: 0.5 * c.intro.value(), soft });
    }
    items.push(text(fonts, Rect::new(x0, y, 200, TITLE_H), "WALLPAPERS", N::dim(), 11.0, 1.5, HAlign::Left));
    items.push(text(fonts, Rect::new(x1 - 100, y, 100, TITLE_H), &format!("{} / {}", c.sel + 1, c.paths.len()), N::dim(), 11.0, 0.0, HAlign::Right));

    match (&c.grid, c.look) {
        (Some(grid), _) => grid.draw(c, wall, f.cards, hover, &mut items, &mut hits),
        (None, Walls::Billboard) if !c.aside => space::billboard(c, wall, f.cards, hover, &mut items, &mut hits),
        (None, Walls::Slices) if !c.aside => row(c, wall, f.cards, hover, &mut items, &mut hits),
        _ => cards::draw(c, wall, f.cards, hover, &mut items, &mut hits),
    }
    let y = f.name;
    // (At a side it makes room for the accents.)
    let halign = if c.aside { HAlign::Left } else { HAlign::Center };
    let room = x1 - x0 - if c.aside { 90 } else { 0 };
    // The names go along with the cards, one passing into the next.
    let (p, first) = (c.pos.value(), c.pos.value().max(0.0) as usize);
    for i in first..(first + 2).min(c.paths.len()) {
        let off = i as f32 - p;
        let there = 1.0 - smooth(0.0, 0.62, off.abs());
        if there > 0.01 {
            let name = c.paths[i].file_stem().map(|s| s.to_string_lossy().replace(['-', '_'], " ")).unwrap_or_default();
            let x = (x0 as f32 + off * 46.0).max(0.0) as u32;
            items.push(text(fonts, Rect::new(x, y, room, NAME_H), &name, cards::faded(N::fg(), there), 14.0, 0.0, halign));
        }
    }
    // Matching colours: this wallpaper's accent candidates, to choose from.
    if wall.match_colours {
        accents(c, wall, (x1, y), hover, fonts, &mut items, &mut hits);
    }
    settings(wall, arrival, f.set, stand.w, hover, fonts, &mut items, &mut hits);
    (items, hits)
}

/// The accents wallpaper `sel` offers, up to `x1`.
fn accents(c: &Carousel, wall: &WallSettings, (x1, y): (u32, u32), hover: Option<Target>, fonts: &FontSet, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let sel = c.paths.get(c.sel);
    let Some(pal) = sel.and_then(|p| c.pals.get(p)).and_then(|p| p.as_ref()) else { return };
    let pick = sel.and_then(|p| wall.accent_picks.get(&p.to_string_lossy().to_string())).copied().unwrap_or(0) as usize;
    let pick = pick.min(pal.accents.len().saturating_sub(1));
    let bg = N::bg();
    let (d, gap) = (18u32, 10u32);
    let n = pal.accents.len() as u32;
    // (In from the edge: the ring is drawn outside the swatch.)
    let mut x = x1 - 5 - n * d - (n - 1) * gap;
    if !c.aside {
        let label_w = fonts.measure(Family::Sans, "ACCENT", 11.0, 1.5) + 12;
        items.push(text(fonts, Rect::new(x - label_w, y, label_w, NAME_H), "ACCENT", N::dim(), 11.0, 1.5, HAlign::Left));
    }
    let cy = y + (NAME_H - d) / 2;
    for (k, a) in pal.accents.iter().enumerate() {
        let (col, _) = crate::services::wallpaper::tones(*a, pal.secondary, [bg[0], bg[1], bg[2]]);
        let t = Target::WallAccent(k as u8);
        if k == pick || hover == Some(t) {
            // A ring around the chosen one (and the hovered).
            let ring = if k == pick { N::fg() } else { N::dim() };
            let (sx, sy) = (x as f32 + d as f32 / 2.0, cy as f32 + d as f32 / 2.0);
            items.push(Item::Arc { cx: sx, cy: sy, r: d as f32 / 2.0 + 3.0, width: 1.5, start: 0.0, sweep: std::f32::consts::TAU, color: ring });
        }
        items.push(Item::Pill { x: x as f32, y: cy as f32, w: d as f32, h: d as f32, color: [col[0], col[1], col[2], 255] });
        let r = Rect::new(x - 4, y, d + 8, NAME_H);
        hits.push(Hit { area: r, track: r, target: t });
        x += d + gap;
    }
}

/// What can be set below the wallpapers, and how much room each has.
const SETS: [(&str, u32); 6] = [("AUTO", 72), ("", 250), ("SHUFFLE", 102), ("EACH SCREEN", 136), ("MATCH COLOURS", 154), ("ARRIVES", 176)];
const SET_APART: u32 = 24;

/// Which line of a body `w` wide each of them is on.
fn set_line(w: u32) -> [u32; SETS.len()] {
    let (mut x, mut line) = (0, 0);
    SETS.map(|(_, wide)| {
        if x > 0 && x + wide > w - 2 * PAD {
            (x, line) = (0, line + 1);
        }
        x += wide + SET_APART;
        line
    })
}

fn set_lines(w: u32) -> u32 {
    set_line(w)[SETS.len() - 1] + 1
}

/// AUTO (toggle) · 1m 3m 5m 15m 30m · SHUFFLE and other toggles · how one
/// arrives, on as many lines as that takes, each centred.
#[allow(clippy::too_many_arguments)]
fn settings(wall: &WallSettings, arrival: Arrival, top: u32, bw: u32, hover: Option<Target>, fonts: &FontSet, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let lines = set_line(bw);
    let mut toggle = |items: &mut Vec<Item>, r: Rect, label: &str, on: bool, t: Target| {
        items.push(text(fonts, r, label, N::dim(), 11.0, 1.5, HAlign::Left));
        let col = if on { N::accent() } else if hover == Some(t) { N::dot() } else { N::track() };
        items.push(Item::Panel { rect: Rect::new(r.right() - 22, r.y + (SET_H - 6) / 2, 22, 6), style: Style::default().bg(col).radius(3.0), tag: None });
        hits.push(Hit { area: r, track: r, target: t });
    };
    let mut rects = Vec::new();
    for line in 0..=lines[SETS.len() - 1] {
        let on: Vec<u32> = (0..SETS.len()).filter(|&k| lines[k] == line).map(|k| SETS[k].1).collect();
        let wide = on.iter().sum::<u32>() + SET_APART * (on.len() as u32 - 1);
        let mut x = bw.saturating_sub(wide) / 2;
        for w in on {
            rects.push(Rect::new(x, top + line * (SET_H + SET_GAP), w, SET_H));
            x += w + SET_APART;
        }
    }
    let toggles = [(0, wall.auto, Target::WallAuto), (2, wall.shuffle, Target::WallShuffle), (3, wall.per_monitor, Target::WallPerMonitor), (4, wall.match_colours, Target::WallColours)];
    for (k, on, t) in toggles {
        toggle(items, rects[k], SETS[k].0, on, t);
    }
    let seg = rects[1];
    items.push(Item::Panel { rect: seg, style: Style::default().bg(N::track()).radius((SET_H / 2) as f32), tag: None });
    let each = seg.w / INTERVALS.len() as u32;
    for (k, m) in INTERVALS.iter().enumerate() {
        let r = Rect::new(seg.x + k as u32 * each, seg.y, each, SET_H);
        let t = Target::WallInterval(k as u8);
        let on = wall.auto && wall.minutes == *m;
        if on {
            items.push(Item::Pill { x: r.x as f32 + 2.0, y: r.y as f32 + 2.0, w: r.w as f32 - 4.0, h: r.h as f32 - 4.0, color: N::accent() });
        }
        let col = if on { N::on_accent() } else if hover == Some(t) { N::fg_on(&[N::track()]) } else { N::dim_on(&[N::track()]) };
        items.push(text(fonts, r, &format!("{m}m"), col, 12.0, 0.0, HAlign::Center));
        hits.push(Hit { area: r, track: r, target: t });
    }
    // How a wallpaper comes to the screen: the next one with a press.
    let r = rects[5];
    items.push(text(fonts, r, SETS[5].0, N::dim(), 11.0, 1.5, HAlign::Left));
    let pill = Rect::new(r.x + 74, r.y, r.w - 74, r.h);
    let bg = if hover == Some(Target::WallArrival) { N::press_tint() } else { N::track() };
    items.push(Item::Panel { rect: pill, style: Style::default().bg(bg).radius((SET_H / 2) as f32), tag: None });
    items.push(text(fonts, pill, arrival.name(), N::fg_on(&[bg]), 12.0, 0.0, HAlign::Center));
    hits.push(Hit { area: r, track: r, target: Target::WallArrival });
}

/// The row of cards in `area`: positions from the sprung selection, centred on
/// it.
fn row(c: &Carousel, wall: &WallSettings, area: Rect, hover: Option<Target>, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let (x0, x1, y) = (area.x, area.right(), area.y);
    let p = c.pos.value();
    let n = c.paths.len();
    let k = area.h as f32 / SLICE_H;
    let (of, radius) = ((SLIM * k, WIDE * k), 14.0);
    let widths: Vec<f32> = (0..n).map(|i| card_w(of, i, p)).collect();
    let mut left = vec![0.0f32; n];
    for i in 1..n {
        left[i] = left[i - 1] + widths[i - 1] + GAP;
    }
    let centre = |i: usize| left[i] + widths[i] / 2.0;
    let i0 = (p.floor() as usize).min(n - 1);
    let i1 = (i0 + 1).min(n - 1);
    let focus = centre(i0) + (centre(i1) - centre(i0)) * (p - i0 as f32);
    let cx = (x0 + x1) as f32 / 2.0;
    for i in 0..n {
        let lx = cx - focus + left[i];
        // Width rounded once (not each edge): a card never wobbles by a px.
        let (l, wd) = (lx.round(), widths[i].round());
        // Cards slide in and out under the edges (the content is clipped
        // there) instead of popping in whole.
        if l + wd <= x0 as f32 || l >= x1 as f32 || l < 4.0 {
            continue;
        }
        let d = (i as f32 - p).abs();
        // They come up one after the other, from the middle on.
        let there = c.came(d);
        let up = ((1.0 - there) * area.h as f32 * 0.45) as u32;
        let rect = Rect::new(l as u32, y + up, wd as u32, area.h);
        let sel = i == c.sel;
        if sel {
            if there >= 1.0 {
                c.ring(rect, radius, items);
            }
            // An accent rim around the selection.
            let rim = Rect::new(rect.x - 3, rect.y - 3, rect.w + 6, rect.h + 6);
            items.push(Item::Panel { rect: rim, style: Style::default().bg(cards::faded(N::accent(), there)).radius(radius + 3.0), tag: None });
        }
        // Slim cards sit back a little (darker), unless hovered; all fade
        // out smoothly towards the row's ends.
        let dim = if hover == Some(Target::WallThumb(i as u16)) { 0.0 } else { d.min(1.0) * 0.45 } + c.behind(i);
        let fade = Some((x0, x1, EDGE_FADE));
        let thumb = c.thumbs.get(&c.paths[i]);
        let come = thumb.map_or(0.0, Thumb::come);
        if come < 1.0 {
            items.push(Item::Panel { rect, style: Style::default().bg(cards::faded(N::hover_tint(), there)).radius(radius), tag: None });
        }
        if let Some(t) = thumb {
            items.push(Item::Cover { rect, radius, sw: THUMB_W, sh: THUMB_H, px: t.full.clone(), dim, there: there * come, fade });
        }
        if Some(&c.paths[i]) == wall.current.as_ref() {
            // The one in use: a dot under its card.
            items.push(Item::Pill { x: (rect.x + rect.w / 2) as f32 - 3.0, y: (rect.bottom() + 5) as f32, w: 6.0, h: 6.0, color: N::mark() });
        }
        let area = Rect::intersect(rect, area);
        if area.w > 0 {
            hits.push(Hit { area, track: area, target: Target::WallThumb(i as u16) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::stand::Panels;

    const SCREEN: (u32, u32) = (1920, 1080);

    pub(super) fn chosen(place: Place, walls: Walls) -> Panels {
        let mut p = Panels { walls, ..Default::default() };
        p.spots[Which::Picker as usize] = place.into();
        p
    }

    /// All of it out and at rest.
    pub(super) fn carousel(n: usize, sel: usize, panels: &Panels, screen: (u32, u32)) -> Carousel {
        let paths = (0..n).map(|i| PathBuf::from(format!("/w/{i}.jpg"))).collect();
        let mut c = Carousel::new(0, paths, sel, panels, screen);
        (c.ready, c.ext, c.intro) = (true, Tween::new(1.0, 0.3), Tween::new(1.0, 0.3));
        c
    }

    #[test]
    fn the_row_never_runs_backwards() {
        // Where the selected card's centre lands (relative to the first
        // card) as the selection glides 5 -> 6: it must only ever advance.
        let n = 12;
        let focus = |p: f32| {
            let w: Vec<f32> = (0..n).map(|i| card_w((SLIM, WIDE), i, p)).collect();
            let mut left = vec![0.0f32; n];
            for i in 1..n {
                left[i] = left[i - 1] + w[i - 1] + GAP;
            }
            let c = |i: usize| left[i] + w[i] / 2.0;
            let i0 = p.floor() as usize;
            c(i0) + (c(i0 + 1) - c(i0)) * (p - i0 as f32)
        };
        let mut last = focus(5.0);
        for k in 1..=100 {
            let f = focus(5.0 + k as f32 / 100.0);
            assert!(f >= last - 1e-3, "row moved backwards at {k}%");
            last = f;
        }
    }

    #[test]
    fn widths_blend_continuously() {
        let card_w = |i, p| card_w((SLIM, WIDE), i, p);
        assert_eq!(card_w(5, 5.0), WIDE);
        assert_eq!(card_w(3, 5.0), SLIM);
        let half = card_w(5, 5.5);
        assert!(half > SLIM && half < WIDE);
        assert!((card_w(5, 5.5) - card_w(6, 5.5)).abs() < 0.01, "symmetric mid-glide");
    }

    #[test]
    fn layout_fits_and_has_every_control() {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        let fonts = FontSet::new(p(), p());
        let wall = WallSettings { dir: "/w".into(), current: Some("/w/4.jpg".into()), auto: true, minutes: 3, shuffle: true, ..Default::default() };
        for (n, sel) in [(33, 6), (3, 0), (40, 39), (1, 0)] {
            for screen in [(1024, 640), (1366, 768), SCREEN, (2560, 1440)] {
                for place in Place::ALL {
                    for &look in Walls::ALL {
                        let panels = chosen(place, look);
                        let c = carousel(n, sel, &panels, screen);
                        let stand = c.stand(place.into(), screen);
                        assert!(stand.w <= screen.0 && stand.h <= screen.1, "{screen:?} {place:?} {look:?}");
                        let (_, hits) = layout(&c, &wall, Arrival::Ripple, &stand, None, &fonts);
                        let at = format!("{n} {screen:?} {place:?} {look:?}");
                        assert!(hits.iter().all(|t| t.area.x >= PAD - 8 && t.area.right() <= stand.w - PAD + 8 && t.area.bottom() <= stand.h - PAD), "inside the body: {at}");
                        assert!(hits.iter().any(|h| h.target == Target::WallThumb(sel as u16)), "the selection is shown: {at}");
                        let controls = [Target::WallAuto, Target::WallShuffle, Target::WallInterval(4), Target::WallPerMonitor, Target::WallColours, Target::WallArrival];
                        let areas: Vec<Rect> = controls.iter().map(|t| hits.iter().find(|h| h.target == *t).unwrap_or_else(|| panic!("{t:?}: {at}")).area).collect();
                        for (k, a) in areas.iter().enumerate() {
                            assert!(areas[..k].iter().all(|b| Rect::intersect(*a, *b).w == 0 || Rect::intersect(*a, *b).h == 0), "{at}");
                        }
                    }
                }
            }
        }
    }

    /// Whatever the look, the arrows get from the first to the last and back.
    #[test]
    fn every_wallpaper_can_be_reached() {
        for &look in Walls::ALL {
            let mut app = AppState { runner: None, panels: chosen(Place::Middle, look), ..Default::default() };
            app.carousel = Some(carousel(23, 0, &app.panels, SCREEN));
            let sel = |app: &AppState| app.carousel.as_ref().unwrap().sel;
            for k in 1..23 {
                app.carousel_key(crate::launcher::Key::Right);
                assert_eq!(sel(&app), k, "{look:?}");
            }
            for _ in 0..23 {
                app.carousel_key(crate::launcher::Key::Up);
            }
            assert!(sel(&app) < 9, "{look:?}: the first line");
            app.carousel_key(crate::launcher::Key::End);
            app.carousel_key(crate::launcher::Key::Down);
            assert_eq!(sel(&app), 22, "{look:?}");
        }
    }

    /// The large looks ask for the chosen one as sharp as they show it: once
    /// for each, and not while it glides by.
    #[test]
    fn the_chosen_one_is_had_sharper_once_it_is_there() {
        let mut c = carousel(9, 2, &chosen(Place::Middle, Walls::Tunnel), SCREEN);
        assert_eq!(c.wants_sharp(), Some(c.paths[2].clone()));
        assert_eq!(c.wants_sharp(), None);
        c.sel = 5;
        assert_eq!(c.wants_sharp(), None, "on its way");
        c.pos.set(5.0);
        assert_eq!(c.wants_sharp(), Some(c.paths[5].clone()));
        c.sharp = Some((c.paths[5].clone(), Arc::default(), Instant::now() - Duration::from_secs(1)));
        assert!(c.sharp(5).is_some() && c.sharp(2).is_none() && c.sharper() == 1.0);
        for (place, look) in [(Place::Middle, Walls::Ring), (Place::Left, Walls::Tunnel)] {
            assert_eq!(carousel(9, 2, &chosen(place, look), SCREEN).wants_sharp(), None, "{place:?} {look:?}");
        }
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test --release carousel_preview -- --ignored`
    #[test]
    #[ignore]
    fn carousel_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        crate::config::accents::of_preview();
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let wall = WallSettings::load();
        let paths = list(&wall.dir);
        let sel = 16.min(paths.len().saturating_sub(1));
        let loader = crate::services::wallpaper::Loader::spawn().unwrap();
        loader.send(Job::Thumbs(paths.clone()));
        let mut thumbs = HashMap::new();
        while thumbs.len() < paths.len() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for d in loader.take() {
                if let crate::services::wallpaper::Done::Thumb { path, px: Some(px) } = d {
                    thumbs.insert(path, Thumb::new(px, None));
                }
            }
        }
        // XIQ_LOOK and XIQ_PLACE: numbers of `Walls` and `Place`.
        let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let place = Place::ALL[number("XIQ_PLACE") % Place::ALL.len()];
        let panels = chosen(place, Walls::ALL[number("XIQ_LOOK") % Walls::ALL.len()]);
        let mut c = carousel(paths.len(), sel, &panels, SCREEN);
        c.paths = paths;
        c.thumbs = thumbs;
        c.glow.step(c.paths.get(sel).and_then(|p| c.thumbs.get(p)).map(|t| &t.light), 0.01);
        let mut wall = wall;
        wall.match_colours = true;
        if let Some(p) = c.paths.get(sel).cloned() {
            let pal = c.thumbs.get(&p).and_then(|t| crate::services::wallpaper::palette(&t.full));
            c.pals.insert(p, pal);
        }
        if std::env::var_os("XIQ_SHARP").is_some() {
            loader.send(Job::Sharp { path: c.paths[sel].clone(), w: SHARP.0, h: SHARP.1 });
            while c.sharp.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(20));
                for d in loader.take() {
                    if let crate::services::wallpaper::Done::Sharp { path, px } = d {
                        c.sharp = Some((path, px, Instant::now() - Duration::from_secs(1)));
                    }
                }
            }
        }
        let pos = std::env::var("XIQ_POS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(sel as f32);
        c.pos = Anim::spring(pos, 220.0, 1.0);
        if c.lines.is_some() {
            c.at.0.set(c.at.0.value() + pos - sel as f32);
        }
        if let Some(came) = std::env::var("XIQ_INTRO").ok().and_then(|v| v.parse().ok()) {
            c.intro = Tween::new(came, 1.0);
        }
        let stand = c.stand(place.into(), SCREEN);
        let (w, h) = stand.surface();
        let (content, _) = layout(&c, &wall, Arrival::Ripple, &stand, None, &fonts);
        let mut items = vec![stand.shape(stand.h, 1.0)];
        items.extend(content);
        crate::ui::scene::translate_items(&mut items[1..], stand.body().x, stand.body().y);
        // XIQ_SCALE: drawn at a UI scale (checks scaled rendering).
        let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let (lw, lh) = (w, h);
        let (w, h) = (crate::app::up(w, sc), crate::app::up(h, sc));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view().with_scale(sc);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut b.clipped(Rect::new(0, 0, lw, lh)));
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for y in 0..h {
            for x in 0..w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `cargo test --release bench_glide -- --ignored --nocapture`
    /// (XIQ_LARGE=1: over a whole screen of 2560 by 1600.)
    #[test]
    #[ignore]
    fn bench_glide() {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let wall = WallSettings { dir: "/w".into(), current: None, auto: true, minutes: 3, shuffle: true, per_monitor: false, monitors: Default::default(), next_at: None, match_colours: false, accent_picks: Default::default() };
        let px = Arc::new(vec![0xff336699u32; (THUMB_W * THUMB_H) as usize]);
        let (place, screen) = if std::env::var_os("XIQ_LARGE").is_some() { (Place::Full, (2560, 1600)) } else { (Place::Bottom, (1920, 1080)) };
        for &look in Walls::ALL {
        let panels = tests::chosen(place, look);
        let mut c = tests::carousel(33, 8, &panels, screen);
        for p in c.paths.clone() {
            c.thumbs.insert(p, Thumb::new(px.clone(), None));
        }
        c.glow.step(Some(&c.thumbs[&c.paths[8]].light), 0.01);
        let stand = c.stand(place.into(), screen);
        let (w, h) = stand.surface();
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        let band = Rect::new(0, PAD - 4, stand.w, c.frame(&stand).set);
        let (mut full, mut part) = (Duration::ZERO, Duration::ZERO);
        for k in 0..60 {
            c.pos = Anim::spring(8.0 + k as f32 / 60.0, 220.0, 1.0);
            if let Some(lines) = c.lines {
                c.at.0.set(lines.place(8).0 + k as f32 / 60.0);
            }
            let (items, _) = layout(&c, &wall, Arrival::Ripple, &stand, None, &fonts);
            let t = Instant::now();
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
            full += t.elapsed();
            let t = Instant::now();
            let mut v = fb.view();
            v.clipped(band).fill(0xff1c1c24);
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items[1..], &mut v.clipped(band));
            part += t.elapsed();
        }
        eprintln!("{}: a glide frame: full {:?}, band-only {:?}", look.name(), full / 60, part / 60);
        }
    }
}
