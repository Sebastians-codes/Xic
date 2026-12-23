//! The wallpaper picker: a droplet rising from the bottom screen edge (the
//! launcher's shape and roll), holding a row of slim cards — a centre slice
//! of each wallpaper — where the selected one opens up into a full preview.
//! The selection rides a critically damped spring and every card's width is
//! a continuous function of it, so moving (or holding an arrow) glides.
//! Under the row: the name, then auto-rotate / interval / shuffle.
//!
//! It doesn't open until the cards you'll see have their pictures (no grey
//! flashes), and at rest it only repaints what changed.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::wallpaper::{WallSettings, INTERVALS};
use super::*;
use crate::services::wallpaper::{list, Job, THUMB_H, THUMB_W};
use crate::ui::anim::{Anim, Tween};
use crate::ui::scene::{Align, HAlign, Item, Style};

const F: u32 = 12; // fillets into the screen edge
const PAD: u32 = 24;
const TITLE_H: u32 = 18;
const SLIM: f32 = 54.0;
const WIDE: f32 = 480.0;
const GAP: f32 = 10.0;
const IMG_H: u32 = 270;
const NAME_H: u32 = 22;
const SET_H: u32 = 26;
/// Cards fade out over this many px towards the row's ends.
const EDGE_FADE: u32 = 70;
/// Body height (top to the screen edge).
const H: u32 = PAD + TITLE_H + 12 + IMG_H + 14 + NAME_H + 14 + SET_H + PAD;
/// How long it may wait for thumbnails before opening anyway.
const READY_WAIT: Duration = Duration::from_millis(250);
/// Cards around the selection that must be ready before it opens.
const READY_SPAN: usize = 6;

pub struct Carousel {
    pub out: usize,
    pub paths: Vec<PathBuf>,
    pub sel: usize,
    /// The selection, sprung (fractional while gliding).
    pos: Anim,
    /// Unroll from the bottom edge.
    ext: Tween,
    pub thumbs: HashMap<PathBuf, Arc<Vec<u32>>>,
    /// Accent candidates per wallpaper (from its thumbnail), as needed.
    pals: HashMap<PathBuf, Option<crate::services::wallpaper::Palette>>,
    opened: Instant,
    ready: bool,
}

/// Body width for a screen.
fn body_w(sw: u32) -> u32 {
    let want = (WIDE + 12.0 * (SLIM + GAP)) as u32 + 2 * PAD;
    want.min(sw.saturating_sub(120)).max(520)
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
        let mut ext = Tween::new(0.0, N::UNROLL_S);
        ext.to(1.0);
        self.carousel = Some(Carousel {
            out,
            paths,
            sel,
            pos: Anim::spring(sel as f32, 220.0, 1.0).with_eps(0.002),
            ext,
            thumbs: HashMap::new(),
            pals: HashMap::new(),
            opened: Instant::now(),
            ready: false,
        });
        self.outs[out].carousel_geom = None;
        self.dirty_carousel();
    }

    pub(super) fn on_thumb(&mut self, path: PathBuf, px: Option<Arc<Vec<u32>>>) {
        let Some(c) = self.carousel.as_mut() else { return };
        let Some(px) = px else { return };
        let i = c.paths.iter().position(|p| *p == path);
        c.thumbs.insert(path, px);
        // Only a card that's (nearly) on screen is worth a repaint.
        if i.is_some_and(|i| (i as f32 - c.pos.value()).abs() < 14.0) {
            self.dirty_carousel();
        }
    }

    pub(super) fn dirty_carousel(&mut self) {
        if let Some(c) = self.carousel.as_ref() {
            let out = c.out;
            self.outs[out].drop_mut(Kind::Carousel).surf.change = Change::Full;
        }
    }

    /// Per frame; true while it moves.
    pub(super) fn step_carousel(&mut self, dt: f32) -> bool {
        let Some(c) = self.carousel.as_mut() else { return false };
        if !c.ready {
            let lo = c.sel.saturating_sub(READY_SPAN);
            let hi = (c.sel + READY_SPAN).min(c.paths.len() - 1);
            c.ready = (lo..=hi).all(|i| c.thumbs.contains_key(&c.paths[i])) || c.opened.elapsed() >= READY_WAIT;
            if !c.ready {
                return true; // keep waking until it can open
            }
        }
        let moved = c.pos.step(dt) | c.ext.step(dt);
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
        self.carousel.as_ref().is_some_and(|c| !c.ready || c.pos.is_active() || c.ext.is_active())
    }

    fn carousel_select(&mut self, i: usize) {
        if let Some(c) = self.carousel.as_mut() {
            c.sel = i.min(c.paths.len().saturating_sub(1));
            c.pos.to(c.sel as f32);
        }
        self.dirty_carousel();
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
            self.set_wallpaper(p, Some(out));
            self.dirty_carousel();
        }
    }

    /// A key while the picker has the keyboard.
    pub(super) fn carousel_key(&mut self, k: crate::launcher::Key) {
        use crate::launcher::Key;
        match k {
            Key::Left | Key::Up | Key::BackTab => self.carousel_move(-1),
            Key::Right | Key::Down | Key::Tab => self.carousel_move(1),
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
        let sw = self.outs[i].screen_w;
        if sw == 0 {
            return;
        }
        let bw = body_w(sw);
        // Shadows on: room above and beside the picker for its shadow (it
        // rises from the bottom edge, centred: the surface grows evenly).
        let m = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 };
        let (w, h) = (bw + 2 * F + 2 * m, H + m);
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
            if o.carousel_geom != Some((w, h)) {
                if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                    // The launcher's placement: bottom edge, centred.
                    layer.set_layer(Layer::Overlay);
                    layer.set_anchor(Anchor::Bottom);
                    layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
                    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                    layer.set_size(crate::app::up(w, d.surf.sc()), crate::app::up(h, d.surf.sc()));
                    if d.drawn_h.is_none() {
                        surface.commit();
                    }
                }
                o.carousel_geom = Some((w, h));
                d.surf.change = Change::Full;
            }
        }
        // The selected wallpaper's accent candidates (once per wallpaper).
        if self.wall.match_colours {
            if let Some(c) = self.carousel.as_mut() {
                if let Some(p) = c.paths.get(c.sel).cloned() {
                    if !c.pals.contains_key(&p) {
                        if let Some(t) = c.thumbs.get(&p) {
                            let pal = crate::services::wallpaper::palette(t);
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
        let AppState { fonts, outs, shm, carousel, drop_hover_target, .. } = self;
        let (Some(fonts), Some(shm), Some(c)) = (fonts.as_ref(), shm.as_ref(), carousel.as_ref()) else { return };
        let d = outs[i].drop_mut(Kind::Carousel);
        if d.surf.request_map() {
            return;
        }
        let ext_h = (H as f32 * c.ext.value()).round() as u32;
        let (mut items, hits) = layout(c, &wall, bw, ext_h, *drop_hover_target, fonts);
        crate::ui::scene::translate_items(&mut items, m, m);
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        d.hits = if c.ext.value() > 0.95 { hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect() } else { Vec::new() };
        let top = H - ext_h + m;
        let input = vec![[(F + m) as i32, top as i32, bw as i32, ext_h as i32]];
        // At rest only what changed is repainted (hover, a thumbnail); while
        // it rolls or glides, whole frames.
        // Gliding while fully open: only the row band (counter, cards, name)
        // changes — repaint just that, over a flat fill instead of
        // re-rasterizing the whole droplet each frame.
        let band = Rect::new(F + m, PAD - 4 + m, bw, TITLE_H + 12 + IMG_H + 14 + NAME_H + 8);
        let glide_only = !c.ext.is_active() && c.ext.value() > 0.999 && c.pos.is_active();
        let changed = if c.ext.is_active() {
            None
        } else if glide_only {
            Some(band)
        } else {
            match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                    d.surf.change = Change::Nothing;
                    return;
                }
                None => None,
            }
        };
        let frost = d.surf.frost(frost_theme, &items[..1], w, h, fonts);
        d.surf.set_blur(blur.as_ref(), &comp, qh, frost);
        let inner = Rect::new(F + PAD + m, m, bw - 2 * PAD, H);
        let bg = crate::ui::render::fb::premul(N::bar_bg());
        // Outline / shadow (Settings → Theme); it rises from the screen's
        // bottom edge (no line there).
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Carousel), input, changed, |b, clip| {
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            if glide_only && band.x <= clip.x && clip.right() <= band.right() && band.y <= clip.y && clip.bottom() <= band.bottom() {
                // Inside the body: the background is flat there.
                b.clipped(clip).fill(bg);
            } else {
                b.clipped(clip).fill(0);
                dc.under(&mut b.clipped(clip), &items[..1], deco, crate::ui::render::deco::Open::BOTTOM, fonts);
                r.render(&items[..1], &mut b.clipped(clip));
            }
            // Content: cut where the droplet hasn't risen yet, and at the
            // body's inner edges (cards slide under them).
            let vis = Rect::intersect(Rect::intersect(clip, Rect::new(0, top, w, ext_h)), inner);
            if vis.w > 0 && vis.h > 0 {
                r.render(&items[1..], &mut b.clipped(vis));
            }
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(ext_h);
            d.surf.prev_items = items;
        }
    }
}

/// Card widths for selection position `p`: wide at the selection, slim
/// everywhere else, blending *linearly* in between. (The spring already
/// eases the motion. Easing the width too made the two trading cards
/// change size fastest mid-way, faster than the row drifts — so the row
/// briefly ran backwards: the jolt as a card grew.)
fn card_w(i: usize, p: f32) -> f32 {
    let t = (1.0 - (i as f32 - p).abs()).clamp(0.0, 1.0);
    SLIM + (WIDE - SLIM) * t
}

/// The picker's items (the droplet first) and targets, for a body `bw`
/// wide unrolled `ext_h` px from the bottom edge.
fn layout(c: &Carousel, wall: &WallSettings, bw: u32, ext_h: u32, hover: Option<Target>, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>) {
    let mut items = vec![Item::Rise { x: F as f32, bottom: H as f32, w: bw as f32, ext: ext_h as f32, fillet: F as f32, radius: 18.0, color: N::bar_bg() }];
    let mut hits = Vec::new();
    let text = |r: Rect, t: &str, col, size, tracking, halign| Item::Text {
        rect: r,
        text: fonts.elide(Family::Sans, t, size, r.w),
        color: col,
        size,
        family: Family::Sans,
        tracking,
        halign,
        valign: Align::Center,
        clip: false,
        tag: None,
    };
    let (x0, x1) = (F + PAD, F + bw - PAD);
    let mut y = PAD;
    items.push(text(Rect::new(x0, y, 200, TITLE_H), "WALLPAPERS", N::dim(), 11.0, 1.5, HAlign::Left));
    items.push(text(Rect::new(x1 - 200, y, 200, TITLE_H), &format!("{} / {}", c.sel + 1, c.paths.len()), N::dim(), 11.0, 0.0, HAlign::Right));
    y += TITLE_H + 12;

    // The row: positions from the sprung selection, centred on it.
    let p = c.pos.value();
    let n = c.paths.len();
    let widths: Vec<f32> = (0..n).map(|i| card_w(i, p)).collect();
    let mut left = vec![0.0f32; n];
    for i in 1..n {
        left[i] = left[i - 1] + widths[i - 1] + GAP;
    }
    let centre = |i: usize| left[i] + widths[i] / 2.0;
    let i0 = (p.floor() as usize).min(n - 1);
    let i1 = (i0 + 1).min(n - 1);
    let focus = centre(i0) + (centre(i1) - centre(i0)) * (p - i0 as f32);
    let cx = (F + bw / 2) as f32;
    for i in 0..n {
        let lx = cx - focus + left[i];
        // Width rounded once (not each edge): a card never wobbles by a px.
        let (l, wd) = (lx.round(), widths[i].round());
        // Cards slide in and out under the edges (the content is clipped
        // there) instead of popping in whole.
        if l + wd <= x0 as f32 || l >= x1 as f32 || l < 4.0 {
            continue;
        }
        let rect = Rect::new(l as u32, y, wd as u32, IMG_H);
        let d = (i as f32 - p).abs();
        let sel = i == c.sel;
        if sel {
            // An accent rim around the selection.
            let rim = Rect::new(rect.x - 3, rect.y - 3, rect.w + 6, rect.h + 6);
            items.push(Item::Panel { rect: rim, style: Style::default().bg(N::accent()).radius(17.0), tag: None });
        }
        // Slim cards sit back a little (darker), unless hovered; all fade
        // out smoothly towards the row's ends.
        let dim = if hover == Some(Target::WallThumb(i as u16)) { 0.0 } else { d.min(1.0) * 0.45 };
        let fade = Some((x0, x1, EDGE_FADE));
        match c.thumbs.get(&c.paths[i]) {
            Some(px) => items.push(Item::Cover { rect, radius: 14.0, sw: THUMB_W, sh: THUMB_H, px: px.clone(), dim, fade }),
            None => items.push(Item::Panel { rect, style: Style::default().bg(N::hover_tint()).radius(14.0), tag: None }),
        }
        if Some(&c.paths[i]) == wall.current.as_ref() {
            // The one in use: a dot under its card.
            items.push(Item::Pill { x: (rect.x + rect.w / 2) as f32 - 3.0, y: (rect.bottom() + 5) as f32, w: 6.0, h: 6.0, color: N::accent() });
        }
        let area = Rect::intersect(rect, Rect::new(x0, y, x1 - x0, IMG_H));
        if area.w > 0 {
            hits.push(Hit { area, track: area, target: Target::WallThumb(i as u16) });
        }
    }
    y += IMG_H + 14;

    let name = c.paths.get(c.sel).and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().replace(['-', '_'], " ")).unwrap_or_default();
    items.push(text(Rect::new(x0, y, x1 - x0, NAME_H), &name, N::fg(), 14.0, 0.0, HAlign::Center));
    // Matching colours: this wallpaper's accent candidates, to choose from.
    if wall.match_colours {
        let sel = c.paths.get(c.sel);
        if let Some(pal) = sel.and_then(|p| c.pals.get(p)).and_then(|p| p.as_ref()) {
            let pick = sel.and_then(|p| wall.accent_picks.get(&p.to_string_lossy().to_string())).copied().unwrap_or(0) as usize;
            let pick = pick.min(pal.accents.len().saturating_sub(1));
            let bg = N::bg();
            let (d, gap) = (18u32, 10u32);
            let n = pal.accents.len() as u32;
            let label_w = fonts.measure(Family::Sans, "ACCENT", 11.0, 1.5) + 12;
            // (In from the edge: the ring is drawn outside the swatch.)
            let mut x = x1 - 5 - n * d - (n - 1) * gap;
            items.push(text(Rect::new(x - label_w, y, label_w, NAME_H), "ACCENT", N::dim(), 11.0, 1.5, HAlign::Left));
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
    }
    y += NAME_H + 14;

    // AUTO (toggle) · 1m 3m 5m 15m 30m · SHUFFLE (toggle), centred.
    let seg_w = 50u32;
    let seg_total = seg_w * INTERVALS.len() as u32;
    let auto_w = fonts.measure(Family::Sans, "AUTO", 11.0, 1.5) + 10 + 22;
    let shuf_w = fonts.measure(Family::Sans, "SHUFFLE", 11.0, 1.5) + 10 + 22;
    let each_w = fonts.measure(Family::Sans, "EACH SCREEN", 11.0, 1.5) + 10 + 22;
    let col_w = fonts.measure(Family::Sans, "MATCH COLOURS", 11.0, 1.5) + 10 + 22;
    let total = auto_w + 24 + seg_total + 24 + shuf_w + 24 + each_w + 24 + col_w;
    let mut x = F + (bw - total) / 2;
    let toggle = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, x: u32, w: u32, label: &str, on: bool, t: Target| {
        items.push(text(Rect::new(x, y, w, SET_H), label, N::dim(), 11.0, 1.5, HAlign::Left));
        let px = x + w - 22;
        let col = if on { N::accent() } else if hover == Some(t) { N::dot() } else { N::track() };
        items.push(Item::Panel { rect: Rect::new(px, y + (SET_H - 6) / 2, 22, 6), style: Style::default().bg(col).radius(3.0), tag: None });
        let area = Rect::new(x, y, w, SET_H);
        hits.push(Hit { area, track: area, target: t });
    };
    toggle(&mut items, &mut hits, x, auto_w, "AUTO", wall.auto, Target::WallAuto);
    x += auto_w + 24;
    items.push(Item::Panel { rect: Rect::new(x, y, seg_total, SET_H), style: Style::default().bg(N::track()).radius((SET_H / 2) as f32), tag: None });
    for (k, m) in INTERVALS.iter().enumerate() {
        let r = Rect::new(x + k as u32 * seg_w, y, seg_w, SET_H);
        let t = Target::WallInterval(k as u8);
        let on = wall.auto && wall.minutes == *m;
        if on {
            items.push(Item::Pill { x: r.x as f32 + 2.0, y: r.y as f32 + 2.0, w: r.w as f32 - 4.0, h: r.h as f32 - 4.0, color: N::accent() });
        }
        let col = if on { N::on_accent() } else if hover == Some(t) { N::fg_on(&[N::track()]) } else { N::dim_on(&[N::track()]) };
        items.push(text(r, &format!("{m}m"), col, 12.0, 0.0, HAlign::Center));
        hits.push(Hit { area: r, track: r, target: t });
    }
    x += seg_total + 24;
    toggle(&mut items, &mut hits, x, shuf_w, "SHUFFLE", wall.shuffle, Target::WallShuffle);
    x += shuf_w + 24;
    toggle(&mut items, &mut hits, x, each_w, "EACH SCREEN", wall.per_monitor, Target::WallPerMonitor);
    x += each_w + 24;
    toggle(&mut items, &mut hits, x, col_w, "MATCH COLOURS", wall.match_colours, Target::WallColours);
    (items, hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carousel(n: usize, sel: usize) -> Carousel {
        Carousel {
            out: 0,
            paths: (0..n).map(|i| PathBuf::from(format!("/w/{i}.jpg"))).collect(),
            sel,
            pos: Anim::spring(sel as f32, 220.0, 1.0),
            ext: Tween::new(1.0, 0.3),
            thumbs: HashMap::new(),
            pals: HashMap::new(),
            opened: Instant::now(),
            ready: true,
        }
    }

    #[test]
    fn the_row_never_runs_backwards() {
        // Where the selected card's centre lands (relative to the first
        // card) as the selection glides 5 -> 6: it must only ever advance.
        let n = 12;
        let focus = |p: f32| {
            let w: Vec<f32> = (0..n).map(|i| card_w(i, p)).collect();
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
        let wall = WallSettings { dir: "/w".into(), current: Some("/w/4.jpg".into()), auto: true, minutes: 3, shuffle: true, per_monitor: false, monitors: Default::default(), next_at: None, match_colours: false, accent_picks: Default::default() };
        for (n, sel) in [(33, 6), (3, 0), (40, 39)] {
            let c = carousel(n, sel);
            let bw = body_w(1920);
            let (_, hits) = layout(&c, &wall, bw, H, None, &fonts);
            assert!(hits.iter().all(|h| h.area.x >= F + PAD && h.area.right() <= F + bw - PAD && h.area.bottom() <= H), "inside the body");
            assert!(hits.iter().any(|h| h.target == Target::WallThumb(sel as u16)), "the selection is shown");
            for t in [Target::WallAuto, Target::WallShuffle, Target::WallInterval(4)] {
                assert!(hits.iter().any(|h| h.target == t), "{t:?} present");
            }
        }
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test --release carousel_preview -- --ignored`
    #[test]
    #[ignore]
    fn carousel_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let wall = WallSettings::load();
        let paths = list(&wall.dir);
        let sel = 8.min(paths.len().saturating_sub(1));
        let loader = crate::services::wallpaper::Loader::spawn().unwrap();
        loader.send(Job::Thumbs(paths.clone()));
        let mut thumbs = HashMap::new();
        while thumbs.len() < paths.len() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for d in loader.take() {
                if let crate::services::wallpaper::Done::Thumb { path, px: Some(px) } = d {
                    thumbs.insert(path, px);
                }
            }
        }
        let mut c = carousel(paths.len(), sel);
        c.paths = paths;
        c.thumbs = thumbs;
        let mut wall = wall;
        wall.match_colours = true;
        if let Some(p) = c.paths.get(sel).cloned() {
            let pal = c.thumbs.get(&p).and_then(|t| crate::services::wallpaper::palette(t));
            c.pals.insert(p, pal);
        }
        let pos = std::env::var("XIQ_POS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(sel as f32);
        c.pos = Anim::spring(pos, 220.0, 1.0);
        let bw = body_w(1920);
        let (w, h) = (bw + 2 * F, H);
        let (items, _) = layout(&c, &wall, bw, H, None, &fonts);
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
    #[test]
    #[ignore]
    fn bench_glide() {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let wall = WallSettings { dir: "/w".into(), current: None, auto: true, minutes: 3, shuffle: true, per_monitor: false, monitors: Default::default(), next_at: None, match_colours: false, accent_picks: Default::default() };
        let thumb = Arc::new(vec![0xff336699u32; (THUMB_W * THUMB_H) as usize]);
        let mut c = tests_carousel(33, 8);
        for p in c.paths.clone() {
            c.thumbs.insert(p, thumb.clone());
        }
        let bw = body_w(1920);
        let (w, h) = (bw + 2 * F, H);
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        let band = Rect::new(F, PAD - 4, bw, TITLE_H + 12 + IMG_H + 14 + NAME_H + 8);
        let (mut full, mut part) = (Duration::ZERO, Duration::ZERO);
        for k in 0..60 {
            c.pos = Anim::spring(8.0 + k as f32 / 60.0, 220.0, 1.0);
            let (items, _) = layout(&c, &wall, bw, H, None, &fonts);
            let t = Instant::now();
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
            full += t.elapsed();
            let t = Instant::now();
            let mut v = fb.view();
            v.clipped(band).fill(0xff1c1c24);
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items[1..], &mut v.clipped(band));
            part += t.elapsed();
        }
        eprintln!("glide frame: full {:?}, band-only {:?}", full / 60, part / 60);
    }

    fn tests_carousel(n: usize, sel: usize) -> Carousel {
        Carousel {
            out: 0,
            paths: (0..n).map(|i| PathBuf::from(format!("/w/{i}.jpg"))).collect(),
            sel,
            pos: Anim::spring(sel as f32, 220.0, 1.0),
            ext: Tween::new(1.0, 0.3),
            thumbs: HashMap::new(),
            pals: HashMap::new(),
            opened: Instant::now(),
            ready: true,
        }
    }
}
