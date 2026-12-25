//! Outline and drop shadow around a surface's background shape(s) — the
//! bar's notch and droplets, a card, the dock — whatever its silhouette.
//!
//! Both come from one coverage mask of the shapes, rendered at the buffer's
//! pixel size (cached until the shapes, size or settings change):
//! - outline: a ~1 px line just inside the silhouette's edge (the mask minus
//!   its 1 px erosion), drawn over the content. Sides that sit on the
//!   screen edge (`open`) get none: the shape continues off-screen.
//! - shadow: the mask moved down and blurred. It is put under the drawn
//!   frame afterwards ([`Cache::over`]), by as much as each pixel's alpha
//!   says the shapes leave of it, so it ends exactly at their edges. The
//!   surface needs room for it ([`SHADOW_MARGIN`]).

use super::fb::{premul, Buf};
use super::font::FontSet;
use crate::ui::scene::Item;

/// How a surface is decorated: outline colour (straight RGBA) and shadow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deco {
    pub outline: Option<[u8; 4]>,
    pub shadow: bool,
    /// Frosted glass: a soft light rim inside the edge, brightest where the
    /// edge faces up (lit from above).
    pub sheen: bool,
}

impl Deco {
    pub fn is_none(&self) -> bool {
        self.outline.is_none() && !self.shadow && !self.sheen
    }
}

/// The glass rim's brightness (white) at full strength.
const SHEEN_A: f32 = 0.22;

/// Shadow shape (layout px): how far down it falls and how soft it is. xic's
/// window shadows fall 6 and spread 24 to either side of their edge: one
/// light over windows and chrome.
const SHADOW_DY: f32 = 6.0;
const SHADOW_SOFT: f32 = 16.0;
/// Its darkness at full coverage.
const SHADOW_A: f32 = 0.42;
/// Room (layout px) a surface keeps below / beside its shape for the shadow.
pub const SHADOW_MARGIN: u32 = 28;
/// How far (layout px) a shadow can reach from its shape: a redraw around a
/// changed shape covers this much, or old shadow is left behind.
pub const SHADOW_REACH: u32 = 44;

/// Which sides of the surface lie on the screen edge: no outline there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
    /// The open top edge's pixel row (the bar draws its frame lower and
    /// shifts it up while it slides): everything above counts as shape.
    pub top_row: u32,
}

impl Open {
    pub const NONE: Open = Open { top: false, right: false, bottom: false, left: false, top_row: 0 };
    pub const TOP: Open = Open { top: true, right: false, bottom: false, left: false, top_row: 0 };
    pub const BOTTOM: Open = Open { top: false, right: false, bottom: true, left: false, top_row: 0 };
}

/// A surface's cached outline / shadow: the pixels each one touches (index
/// into the buffer, coverage) — a line is a few thousand pixels, so only
/// those are visited, not the whole surface.
#[derive(Default)]
pub struct Cache {
    key: Vec<Item>,
    size: (u32, u32),
    scale: f32,
    deco: Deco,
    open: Open,
    edge: Vec<(u32, u8)>,
    shade: Vec<(u32, u8)>,
    sheen: Vec<(u32, u8)>,
    /// Reused scratch: the shapes' render and their coverage.
    px: Vec<u32>,
    mask: Vec<u8>,
    /// The shapes' coverage as read back from drawn frames, for the outline:
    /// only what a frame redraws is read again.
    cover: Vec<u8>,
    /// The outline still to be traced from the drawn frame (the shapes need
    /// no second render), and their background's alpha.
    edge_pending: bool,
    bg_alpha: u8,
    /// Soft text shadow (applets): the text items it's for, and its pixels.
    text_key: Vec<Item>,
    text_size: (u32, u32, u32),
    text: Vec<(u32, u8)>,
}

/// The shadow is worked out at 1/`Q` resolution (it's soft: nothing is
/// lost) — 1/16 of the rendering and blurring while a shape animates.
const Q: u32 = 4;

impl Cache {
    /// Bring the cache up to date for `shapes` on buffer `b` (the whole
    /// surface: its stride × rows) — call after clearing, before the content.
    /// Nothing is drawn until [`Cache::over`].
    pub fn under(&mut self, b: &mut Buf, shapes: &[Item], deco: Deco, open: Open, fonts: &FontSet) {
        if deco.is_none() || shapes.is_empty() {
            // Nothing to decorate (now): forget what was, or `over` would
            // keep painting a stale outline (the hidden bar's edge).
            self.deco = deco; // (remembered: switching it off isn't a change each frame)
            self.key.clear();
            self.edge.clear();
            self.shade.clear();
            self.sheen.clear();
            self.cover.clear();
            self.edge_pending = false;
            return;
        }
        let (w, h) = (b.stride, (b.px.len() as u32) / b.stride.max(1));
        if self.key.as_slice() != shapes || self.size != (w, h) || self.scale != b.s || self.deco != deco || self.open != open {
            self.edge.clear();
            self.shade.clear();
            self.sheen.clear();
            // The outline / glass rim: read the shapes back from the frame
            // once it's drawn (see `over`) — drawing them a second time cost
            // a frame's worth.
            self.edge_pending = deco.outline.is_some() || deco.sheen;
            self.bg_alpha = shape_alpha(shapes);
            if deco.shadow {
                // The shadow needs the shapes alone: a quarter-size render of
                // them.
                let (w4, h4) = (w.div_ceil(Q), h.div_ceil(Q));
                if let Some(bb) = mask(shapes, w4, h4, b.s / Q as f32, fonts, &mut self.px, &mut self.mask) {
                    shade_lowres(&self.mask, w4, h4, b.s, bb, w, h, &mut self.shade);
                }
                // A see-through shape leaves nothing in the frame to say where
                // it is: take it out of the shadow now.
                if self.bg_alpha == 0 && mask(shapes, w, h, b.s, fonts, &mut self.px, &mut self.mask).is_some() {
                    let m = &self.mask;
                    self.shade.retain_mut(|(i, v)| {
                        *v = (*v as u32 * (255 - m[*i as usize] as u32) / 255) as u8;
                        *v > 0
                    });
                }
            }
            self.key = shapes.to_vec();
            self.size = (w, h);
            self.scale = b.s;
            self.deco = deco;
            self.open = open;
        }
    }

    /// The decoration last drawn with (a change needs a full redraw).
    pub fn deco(&self) -> Deco {
        self.deco
    }

    /// Take the cache out to draw with (the surface is borrowed while it
    /// draws), leaving a stand-in that still says how the surface is
    /// decorated — its frame commit needs to know there's a shadow.
    pub fn take_out(&mut self) -> Cache {
        let deco = self.deco;
        std::mem::replace(self, Cache { deco, ..Default::default() })
    }

    /// Put the shadow under the frame and draw the outline over it. After
    /// [`Cache::under`] and the content, on the same clip: an outline still
    /// pending is traced from this frame.
    pub fn over(&mut self, b: &mut Buf, deco: Deco) {
        if self.deco != deco || deco.is_none() || self.key.is_empty() {
            return;
        }
        if self.edge_pending {
            self.edge_pending = false;
            let (w, h) = self.size;
            if let Some(bb) = cover_from_frame(b, w, h, self.bg_alpha, &mut self.cover) {
                let sheen = deco.sheen.then_some(&mut self.sheen);
                edge(&self.cover, w, h, self.open, bb, &mut self.edge, sheen);
            }
        }
        if deco.shadow {
            shade_under(b, &self.shade, self.bg_alpha);
        }
        if deco.sheen {
            paint(b, &self.sheen, premul([255, 255, 255, 255]));
        }
        if let Some(c) = deco.outline {
            paint(b, &self.edge, premul(c));
        }
    }
}

impl Cache {
    /// A soft shadow under `texts` (text items): their glyphs, a pixel
    /// lower, blurred a little, faint black — drawn over the background and
    /// under the content. (A sharp offset copy reads as doubled text.)
    pub fn text_shadow(&mut self, b: &mut Buf, texts: &[Item], fonts: &FontSet) {
        if texts.is_empty() {
            return;
        }
        let (w, h) = (b.stride, (b.px.len() as u32) / b.stride.max(1));
        let key = (w, h, b.s.to_bits());
        if self.text_key.as_slice() != texts || self.text_size != key {
            self.text.clear();
            let white: Vec<Item> = texts
                .iter()
                .cloned()
                .map(|mut it| {
                    if let Item::Text { color, .. } = &mut it {
                        *color = [255, 255, 255, color[3].max(160)];
                    }
                    it
                })
                .collect();
            let mut px = vec![0u32; (w * h) as usize];
            crate::ui::scene::CpuRenderer::new(fonts).render(&white, &mut Buf::new(&mut px, w, h, w).with_scale(b.s));
            let (wu, hu) = (w as usize, h as usize);
            let dy = (1.0 * b.s).round().max(1.0) as usize;
            let mut f = vec![0f32; px.len()];
            for y in dy..hu {
                for x in 0..wu {
                    f[y * wu + x] = (px[(y - dy) * wu + x] >> 24) as f32;
                }
            }
            let r = (1.2 * b.s).round().max(1.0) as usize;
            let mut tmp = vec![0f32; f.len()];
            for _ in 0..2 {
                box_pass(&f, &mut tmp, wu, hu, r, true);
                box_pass(&tmp, &mut f, wu, hu, r, false);
            }
            for (i, v) in f.iter().enumerate() {
                let c = (v * TEXT_SHADOW_A).round().min(255.0) as u8;
                if c > 0 {
                    self.text.push((i as u32, c));
                }
            }
            self.text_key = texts.to_vec();
            self.text_size = key;
        }
        paint(b, &self.text, premul([0, 0, 0, 255]));
    }
}

/// The text shadow's darkness at full glyph coverage (after the blur).
const TEXT_SHADOW_A: f32 = 0.9;

/// `src` at each listed pixel's coverage, inside the buffer's drawable
/// bounds.
fn paint(b: &mut Buf, px: &[(u32, u8)], src: u32) {
    let stride = b.stride.max(1);
    let mut u = b.unscaled();
    for &(i, c) in px {
        let (x, y) = (i % stride, i / stride);
        if x >= u.x0 && x < u.w && y >= u.y0 && y < u.h {
            u.blend_cov(x, y, src, c);
        }
    }
}

/// Pixel bounds (inclusive) of what the shapes cover.
#[derive(Clone, Copy, Debug)]
struct BBox {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

/// How far something `height` tall at the screen edge slides out to be gone,
/// its shadow with it.
pub fn tucked_away(height: u32, shadow: bool) -> u32 {
    height + if shadow { SHADOW_REACH } else { 0 }
}

/// The background shapes' alpha (what full coverage reads as in a frame).
fn shape_alpha(shapes: &[Item]) -> u8 {
    shapes
        .iter()
        .filter_map(|it| match it {
            Item::Notch { color, .. }
            | Item::Droplet { color, .. }
            | Item::Card { color, .. }
            | Item::Rise { color, .. }
            | Item::Hang { color, .. }
            | Item::SideDrop { color, .. }
            | Item::Curved { color, .. } => Some(color[3]),
            Item::Panel { style, .. } => style.bg.map(|c| c[3]),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// How much of a pixel the shapes cover, by its alpha against their
/// background's (content on them only adds to it). Within a few levels of it
/// is fully inside: the fill's rounding wobbles a little.
fn coverage(px: u32, bg_a: u32) -> u32 {
    let a = px >> 24;
    if a + 3 >= bg_a { 255 } else { a * 255 / bg_a }
}

/// The shadow (black, at each listed pixel's alpha) under what is drawn,
/// inside the buffer's drawable bounds: where the shapes leave room.
fn shade_under(b: &mut Buf, shade: &[(u32, u8)], bg_a: u8) {
    let stride = b.stride.max(1);
    let u = b.unscaled();
    for &(i, v) in shade {
        let (x, y) = (i % stride, i / stride);
        if x < u.x0 || x >= u.w || y < u.y0 || y >= u.h {
            continue;
        }
        let px = &mut u.px[i as usize];
        // (A see-through shape was taken out of `shade` already.)
        let free = 255 - if bg_a == 0 { *px >> 24 } else { coverage(*px, bg_a as u32) };
        let a = ((*px >> 24) + v as u32 * free / 255).min(255);
        *px = (*px & 0x00FF_FFFF) | a << 24;
    }
}

/// The shapes' coverage read back from the part of a drawn frame that was
/// just redrawn into `m` (`w`×`h`, the rest as earlier frames left it), and
/// the box it covers. Call before anything is put around the shapes. Nothing
/// for a see-through background.
fn cover_from_frame(b: &mut Buf, w: u32, h: u32, bg_a: u8, m: &mut Vec<u8>) -> Option<BBox> {
    let u = b.unscaled();
    if bg_a == 0 || u.px.len() < (w * h) as usize {
        return None;
    }
    m.resize((w * h) as usize, 0);
    let (x0, x1) = (u.x0.min(w) as usize, u.w.min(w) as usize);
    for y in u.y0..u.h.min(h) {
        let at = (y * w) as usize;
        let (from, to) = (&u.px[at + x0..at + x1.max(x0)], &mut m[at + x0..at + x1.max(x0)]);
        for (c, &px) in to.iter_mut().zip(from) {
            *c = coverage(px, bg_a as u32) as u8;
        }
    }
    bbox_of(m, w, h)
}

fn bbox_of(m: &[u8], w: u32, h: u32) -> Option<BBox> {
    let mut bb: Option<BBox> = None;
    for y in 0..h {
        let row = &m[(y * w) as usize..((y + 1) * w) as usize];
        let (Some(a), Some(z)) = (row.iter().position(|&c| c > 0), row.iter().rposition(|&c| c > 0)) else { continue };
        let (a, z) = (a as u32, z as u32);
        bb = Some(match bb {
            None => BBox { x0: a, y0: y, x1: z, y1: y },
            Some(b) => BBox { x0: b.x0.min(a), y0: b.y0, x1: b.x1.max(z), y1: y },
        });
    }
    bb
}

/// The shapes' coverage (0..255) into `m`, `w`×`h` pixels at scale `s`
/// (`px`: scratch); the box it covers, if any.
fn mask(shapes: &[Item], w: u32, h: u32, s: f32, fonts: &FontSet, px: &mut Vec<u32>, m: &mut Vec<u8>) -> Option<BBox> {
    let opaque: Vec<Item> = shapes
        .iter()
        .cloned()
        .map(|mut it| {
            match &mut it {
                Item::Notch { color, .. }
                | Item::Droplet { color, .. }
                | Item::Card { color, .. }
                | Item::Rise { color, .. }
                | Item::Hang { color, .. }
                | Item::SideDrop { color, .. }
                | Item::Curved { color, .. } => *color = [255, 255, 255, 255],
                Item::Panel { style, .. } => style.bg = Some([255, 255, 255, 255]),
                _ => {}
            }
            it
        })
        .collect();
    let n = (w * h) as usize;
    px.clear();
    px.resize(n, 0);
    crate::ui::scene::CpuRenderer::new(fonts).render(&opaque, &mut Buf::new(px, w, h, w).with_scale(s));
    m.clear();
    m.extend(px.iter().map(|p| (p >> 24) as u8));
    bbox_of(m, w, h)
}

/// The inner edge, an even ~1 px line: how steeply coverage changes across
/// each pixel (its gradient), kept inside the shape. Unlike "minus its
/// erosion", it's as thick on curves and diagonals as on straight sides.
/// Off the surface counts as outside, except on `open` sides (the shape
/// goes on there) and above an open top's `top_row`.
/// With `sheen`, also the glass rim: the same line, a little brighter where
/// the edge faces up.
fn edge(m: &[u8], w: u32, h: u32, open: Open, bb: BBox, out: &mut Vec<(u32, u8)>, mut sheen: Option<&mut Vec<(u32, u8)>>) {
    let (wi, hi) = (w as i64, h as i64);
    let top_row = (open.top_row as i64).min(hi - 1).max(0);
    // Off an open side the shape carries on as it meets that edge (its
    // row / column there extended outward); off a closed side, nothing. So
    // a gap that narrows to the screen edge — between two droplets — is
    // outlined right up to it, while a solid edge row gets no line.
    let at = |x: i64, y: i64| -> f32 {
        let (mut x, mut y) = (x, y);
        if open.top && y < top_row {
            y = top_row;
        }
        if y < 0 {
            if !open.top {
                return 0.0;
            }
            y = 0;
        }
        if y >= hi {
            if !open.bottom {
                return 0.0;
            }
            y = hi - 1;
        }
        if x < 0 {
            if !open.left {
                return 0.0;
            }
            x = 0;
        }
        if x >= wi {
            if !open.right {
                return 0.0;
            }
            x = wi - 1;
        }
        m[(y * wi + x) as usize] as f32
    };
    let wu = w as usize;
    let full8 = |row: &[u8], x: usize| row.len() >= x + 8 && u64::from_ne_bytes(row[x..x + 8].try_into().unwrap()) == u64::MAX;
    for y in bb.y0..=bb.y1 {
        let mut x = bb.x0;
        while x <= bb.x1 {
            // Solid interior: this pixel and the 7 after it, and the rows
            // above and below them, all full — no edge here.
            if y > 0 && y + 1 < h && x > 0 && x + 9 < w {
                let (r, xs) = (y as usize * wu, x as usize);
                if full8(&m[r..r + wu], xs - 1) && full8(&m[r..r + wu], xs + 1) && full8(&m[r - wu..r], xs) && full8(&m[r + wu..r + 2 * wu], xs) {
                    x += 8;
                    continue;
                }
            }
            let i = y as usize * wu + x as usize;
            let c = m[i];
            // Deep inside (all four neighbours full, on the surface): no
            // gradient.
            let inside = c == 255 && x > 0 && y > 0 && x + 1 < w && y + 1 < h && m[i - 1] == 255 && m[i + 1] == 255 && m[i - wu] == 255 && m[i + wu] == 255;
            if c > 0 && !inside {
                let (xi, yi) = (x as i64, y as i64);
                let gx = (at(xi + 1, yi) - at(xi - 1, yi)) / 2.0;
                let gy = (at(xi, yi + 1) - at(xi, yi - 1)) / 2.0;
                let g = (gx * gx + gy * gy).sqrt();
                let e = (2.0 * g * c as f32 / 255.0).min(255.0) as u8;
                if e > 0 {
                    out.push((i as u32, e));
                    if let Some(sh) = sheen.as_deref_mut() {
                        // Up-facing (the shape below, nothing above): gy > 0.
                        let up = if g > 0.0 { (gy / g).max(0.0) } else { 0.0 };
                        let v = (e as f32 * SHEEN_A * (0.35 + 0.65 * up)).round() as u8;
                        if v > 0 {
                            sh.push((i as u32, v));
                        }
                    }
                }
            }
            x += 1;
        }
    }
}

/// The drop shadow from a 1/`Q` mask (`m`, `w4`×`h4`): moved down, blurred
/// (three box passes ≈ a Gaussian) at that size, then sampled back up to the
/// `w`×`h` buffer — only in the band around the shape where it shows — at
/// `SHADOW_A`. It reaches in under the shape's edge, which is drawn over it.
#[allow(clippy::too_many_arguments)]
fn shade_lowres(m: &[u8], w4: u32, h4: u32, s: f32, bb: BBox, w: u32, h: u32, out: &mut Vec<(u32, u8)>) {
    let q = Q as f32;
    // (Down by a fraction of a low-res row too: two rows mixed.)
    let fall = SHADOW_DY * s / q;
    let (dy, part) = (fall as i64, fall.fract());
    let r = ((SHADOW_SOFT * s) / 2.0 / q).round().max(1.0) as usize;
    let reach = 3 * r as i64 + 2;
    // The low-res region: the box, shifted down, grown by the blur's reach.
    let x0 = (bb.x0 as i64 - reach).max(0);
    let y0 = (bb.y0 as i64 + dy - reach).max(0);
    let x1 = (bb.x1 as i64 + reach).min(w4 as i64 - 1);
    let y1 = (bb.y1 as i64 + dy + 1 + reach).min(h4 as i64 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let (rw, rh) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let mut f = vec![0f32; rw * rh];
    for ry in 0..rh {
        for (up, weight) in [(dy, 1.0 - part), (dy + 1, part)] {
            let sy = y0 + ry as i64 - up;
            if sy < 0 || sy >= h4 as i64 {
                continue;
            }
            for rx in 0..rw {
                f[ry * rw + rx] += m[sy as usize * w4 as usize + x0 as usize + rx] as f32 * weight;
            }
        }
    }
    let mut tmp = vec![0f32; f.len()];
    for _ in 0..3 {
        box_pass(&f, &mut tmp, rw, rh, r, true);
        box_pass(&tmp, &mut f, rw, rh, r, false);
    }
    // Back up to full size, separably: each low-res row stretched across
    // (linear), then pairs of those rows blended down — for the shadow field
    // and for the shape (nothing to keep deep under it).
    let q4 = Q as usize;
    let (fx0, fx1) = (x0 as usize * q4, ((x1 as usize + 1) * q4).min(w as usize));
    let (fy0, fy1) = (y0 as usize * q4, ((y1 as usize + 1) * q4).min(h as usize));
    let fw = fx1 - fx0;
    // Each full-res column's two low-res source columns and weight.
    let cols: Vec<(usize, usize, f32)> = (fx0..fx1)
        .map(|x| {
            let fx = ((x as f32 + 0.5) / q - 0.5 - x0 as f32).clamp(0.0, (rw - 1) as f32);
            let i = fx as usize;
            (i, (i + 1).min(rw - 1), fx - i as f32)
        })
        .collect();
    fn stretch<T: Copy + Into<f32>>(row: &[T], cols: &[(usize, usize, f32)], out: &mut Vec<f32>) {
        out.clear();
        out.extend(cols.iter().map(|&(a, b, t)| row[a].into() * (1.0 - t) + row[b].into() * t));
    }
    let (mut fa, mut fb, mut ma, mut mb) = (Vec::with_capacity(fw), Vec::with_capacity(fw), Vec::with_capacity(fw), Vec::with_capacity(fw));
    let mut have: Option<usize> = None;
    for y in fy0..fy1 {
        let fy = ((y as f32 + 0.5) / q - 0.5 - y0 as f32).clamp(0.0, (rh - 1) as f32);
        let (r0, t) = (fy as usize, fy - (fy as usize) as f32);
        let r1 = (r0 + 1).min(rh - 1);
        if have != Some(r0) {
            let mrow = |r: usize| (y0 as usize + r).min(h4 as usize - 1) * w4 as usize + x0 as usize;
            stretch(&f[r0 * rw..(r0 + 1) * rw], &cols, &mut fa);
            stretch(&f[r1 * rw..(r1 + 1) * rw], &cols, &mut fb);
            let (m0, m1) = (mrow(r0), mrow(r1));
            stretch(&m[m0..m0 + rw.min(w4 as usize - x0 as usize)], &cols, &mut ma);
            stretch(&m[m1..m1 + rw.min(w4 as usize - x0 as usize)], &cols, &mut mb);
            have = Some(r0);
        }
        for i in 0..fw {
            if ma[i] >= 255.0 && mb[i] >= 255.0 {
                continue; // deep under the shape: never seen
            }
            let field = fa[i] * (1.0 - t) + fb[i] * t;
            if field < 0.5 {
                continue;
            }
            let v = (field * SHADOW_A).round().clamp(0.0, 255.0) as u8;
            if v > 0 {
                out.push((y as u32 * w + (fx0 + i) as u32, v));
            }
        }
    }
}

/// One box blur pass of radius `r`, along rows (`horiz`) or columns.
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horiz: bool) {
    let (n, lines) = if horiz { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horiz { line * w + i } else { i * w + line };
    let k = (2 * r + 1) as f32;
    for line in 0..lines {
        let mut acc = 0f32;
        // Window [i - r, i + r], edges clamped to zero.
        for i in 0..=r.min(n.saturating_sub(1)) {
            acc += src[idx(line, i)];
        }
        for i in 0..n {
            dst[idx(line, i)] = acc / k;
            if i + r + 1 < n {
                acc += src[idx(line, i + r + 1)];
            }
            if i >= r {
                acc -= src[idx(line, i - r)];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::fb::Rect;

    /// The sparse list as a full w×h coverage map.
    fn dense(px: &[(u32, u8)], n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        for &(i, c) in px {
            v[i as usize] = c;
        }
        v
    }

    fn bbox(m: &[u8], w: u32) -> BBox {
        let lit: Vec<usize> = (0..m.len()).filter(|&i| m[i] > 0).collect();
        let xs = lit.iter().map(|i| (*i as u32) % w);
        let ys = lit.iter().map(|i| (*i as u32) / w);
        BBox { x0: xs.clone().min().unwrap(), x1: xs.max().unwrap(), y0: ys.clone().min().unwrap(), y1: ys.max().unwrap() }
    }

    #[test]
    fn edge_rings_a_square_but_not_open_sides() {
        let (w, h) = (8u32, 8u32);
        let mut m = vec![0u8; 64];
        for y in 0..8 {
            for x in 2..6 {
                m[y * 8 + x] = 255; // a column touching top and bottom
            }
        }
        let mut out = Vec::new();
        edge(&m, w, h, Open::TOP, bbox(&m, w), &mut out, None);
        let e = dense(&out, 64);
        assert_eq!(e[2], 255, "left side outlined");
        assert_eq!(e[3], 0, "no line along the open top");
        assert_eq!(e[7 * 8 + 3], 255, "closed bottom outlined");
        assert_eq!(e[4 * 8 + 3], 0, "inside stays clear");
    }

    #[test]
    fn shadow_only_outside_and_below() {
        let (w, h) = (40u32, 40u32);
        let mut m = vec![0u8; 1600];
        for y in 10..20 {
            for x in 10..30 {
                m[y * 40 + x] = 255;
            }
        }
        // (Given as the quarter-size mask it's worked from.)
        let (w4, h4) = (10u32, 10u32);
        let mut m4 = vec![0u8; 100];
        for y in 0..h4 {
            for x in 0..w4 {
                m4[(y * w4 + x) as usize] = m[(y * 4 * w + x * 4) as usize];
            }
        }
        let mut out = Vec::new();
        shade_lowres(&m4, w4, h4, 1.0, bbox(&m4, w4), w, h, &mut out);
        let s = dense(&out, 1600);
        assert_eq!(s[15 * 40 + 20], 0, "none under the shape");
        assert!(s[22 * 40 + 20] > s[8 * 40 + 20], "falls below more than above");
    }

    /// A card drawn as a surface draws it, on a 200×110 buffer, redrawing
    /// only `clip`.
    fn draw_card(c: &mut Cache, px: &mut [u32], alpha: u8, deco: Deco, clip: Rect) {
        let fonts = fonts();
        let card = [Item::Card { x: 50.0, y: 20.0, w: 100.0, h: 40.0, fillet: 0.0, top_radius: 12.0, radius: 12.0, color: [200, 200, 200, alpha] }];
        let mut b = Buf::new(px, 200, 110, 200);
        b.clipped(clip).fill(0);
        c.under(&mut b.clipped(clip), &card, deco, Open::NONE, &fonts);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&card, &mut b.clipped(clip));
        c.over(&mut b.clipped(clip), deco);
    }

    /// The alpha down the column through the card's middle.
    fn column(alpha: u8, deco: Deco) -> Vec<u8> {
        let mut px = vec![0u32; 200 * 110];
        draw_card(&mut Cache::default(), &mut px, alpha, deco, Rect::new(0, 0, 200, 110));
        (0..110).map(|y| (px[y * 200 + 100] >> 24) as u8).collect()
    }

    const SHADOW: Deco = Deco { outline: None, shadow: true, sheen: false };

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).unwrap();
        FontSet::new(p(), p())
    }

    #[test]
    fn the_shadow_is_darkest_at_the_shapes_edge_and_none_is_inside() {
        // (Fainter than the shadow itself too: no second render to fall back
        // on.)
        for alpha in [179, 80, 20, 0] {
            let a = column(alpha, SHADOW);
            assert_eq!((a[40], a[59]), (alpha, alpha), "the shape keeps its own alpha up to its edge");
            assert!(a[60] >= 64, "shadow right at the edge, alpha {alpha}: {}", a[60]);
            assert!(a[60..].windows(2).all(|w| w[1] <= w[0]), "darker further off than at the edge: {:?}", &a[60..]);
            assert_eq!(*a.last().unwrap(), 0, "and gone before the surface ends");
            let room = a[59 + SHADOW_MARGIN as usize];
            assert!(room <= 4, "next to nothing where a surface with the usual room ends: {room}");
        }
    }

    #[test]
    fn redrawing_part_of_a_decorated_frame_gives_the_same_frame() {
        let deco = Deco { outline: Some([255, 255, 255, 80]), shadow: true, sheen: true };
        for alpha in [179, 80] {
            let (mut c, mut px) = (Cache::default(), vec![0u32; 200 * 110]);
            draw_card(&mut c, &mut px, alpha, deco, Rect::new(0, 0, 200, 110));
            let whole = px.clone();
            draw_card(&mut c, &mut px, alpha, deco, Rect::new(90, 30, 60, 60));
            assert!(px == whole, "alpha {alpha}");
        }
    }

    #[test]
    fn what_has_tucked_away_leaves_no_shadow_behind() {
        let left = |away: u32| {
            let mut px = vec![0u32; 200 * 110];
            draw_card(&mut Cache::default(), &mut px, 200, SHADOW, Rect::new(0, 0, 200, 110));
            Buf::new(&mut px, 200, 110, 200).shift_up(away);
            px.iter().filter(|&&p| p >> 24 != 0).count()
        };
        // The card ends 60 down from the edge.
        assert!(left(60) > 0, "its shadow still hangs below the edge");
        assert_eq!(left(tucked_away(60, true)), 0);
    }

    #[test]
    fn what_has_rolled_all_the_way_in_casts_no_shadow() {
        let fonts = fonts();
        let color = [30, 30, 30, 200];
        // A hidden dock stays mapped, its shape rolled into its edge.
        let at = |ext: f32| {
            [
                Item::Rise { x: 14.0, bottom: 56.0, w: 200.0, ext, fillet: 14.0, radius: 18.0, color },
                Item::Droplet { x: 14.0, y: 0.0, w: 200.0, ext, fillet: 14.0, radius: 18.0, color },
                Item::SideDrop { edge: 0.0, top: 14.0, h: 100.0, ext, fillet: 14.0, radius: 18.0, color, left: true },
                Item::SideDrop { edge: 228.0, top: 14.0, h: 100.0, ext, fillet: 14.0, radius: 18.0, color, left: false },
            ]
        };
        let painted = |shape: &Item| {
            let mut px = vec![0u32; 260 * 140];
            let mut cache = Cache::default();
            let mut b = Buf::new(&mut px, 260, 140, 260);
            cache.under(&mut b, std::slice::from_ref(shape), SHADOW, Open::TOP, &fonts);
            cache.over(&mut b, SHADOW);
            px.iter().any(|&p| p >> 24 != 0)
        };
        assert!(at(16.0).iter().all(painted), "out, each casts one");
        assert!(!at(0.0).iter().any(painted));
    }
}
