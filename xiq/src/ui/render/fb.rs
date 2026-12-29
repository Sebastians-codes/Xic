//! Premultiplied-ARGB framebuffer primitives.
//!
//! This is the lowest layer of the renderer and is pure: no Wayland, no
//! allocation in the hot path. Pixels are `0xAARRGGBB` premultiplied, which
//! is what `wl_shm` `ARGB8888` requires. Everything here is unit-testable
//! without a compositor.
//!
//! Foundational primitive library — some ops exist for API completeness
//! before callers need them, so dead-code lints are muted.

use crate::ui::scene::ScreenEdge;

/// A premultiplied ARGB pixel: `0xAARRGGBB`.
pub type Premul = u32;

/// An integer rectangle in surface coordinates. Used for layout and damage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }
    pub const fn right(&self) -> u32 {
        self.x + self.w
    }
    pub const fn bottom(&self) -> u32 {
        self.y + self.h
    }
    /// The overlap of two rects (empty -> zero size at `a`'s corner).
    pub fn intersect(a: Rect, b: Rect) -> Rect {
        let x = a.x.max(b.x);
        let y = a.y.max(b.y);
        let r = a.right().min(b.right()).max(x);
        let bo = a.bottom().min(b.bottom()).max(y);
        Rect::new(x, y, r - x, bo - y)
    }

    /// The smallest rect covering both (their union bounding box).
    pub fn union(a: Rect, b: Rect) -> Rect {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        let r = a.right().max(b.right());
        let bo = a.bottom().max(b.bottom());
        Rect::new(x, y, r - x, bo - y)
    }
}

/// Convert plain RGBA to premultiplied ARGB.
pub const fn premul(rgba: [u8; 4]) -> Premul {
    let [r, g, b, a] = rgba;
    (a as Premul) << 24
        | (r as Premul * a as Premul / 255) << 16
        | (g as Premul * a as Premul / 255) << 8
        | (b as Premul * a as Premul / 255)
}

#[cfg(test)]
/// Pack plain RGBA as a *straight* (non-premultiplied) color at full alpha.
/// This is the source form [`Buf::blend_cov`] expects: raw channels with
/// alpha 255, letting a separate coverage byte carry the effective alpha.
pub const fn straight(rgba: [u8; 4]) -> Premul {
    let [r, g, b, _] = rgba;
    0xFF << 24 | (r as Premul) << 16 | (g as Premul) << 8 | b as Premul
}

/// A mutable view into one rectangular region of a framebuffer.
///
/// Obtained either from an owned [`Framebuf`] (tests, offscreen) or by
/// wrapping a `wl_shm` mapping (production). `stride` is in pixels.
/// `r` (layout coordinates) at scale `s`, rounded outward to whole pixels.
pub fn scale_rect_out(r: Rect, s: f32) -> Rect {
    if (s - 1.0).abs() < 1e-4 {
        return r;
    }
    let x0 = (r.x as f32 * s).floor() as u32;
    let y0 = (r.y as f32 * s).floor() as u32;
    let x1 = (r.right() as f32 * s).ceil() as u32;
    let y1 = (r.bottom() as f32 * s).ceil() as u32;
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// `r` (pixels) back in layout coordinates at scale `s`, rounded outward.
pub fn unscale_rect_out(r: Rect, s: f32) -> Rect {
    if (s - 1.0).abs() < 1e-4 {
        return r;
    }
    let x0 = (r.x as f32 / s).floor() as u32;
    let y0 = (r.y as f32 / s).floor() as u32;
    let x1 = (r.right() as f32 / s).ceil() as u32;
    let y1 = (r.bottom() as f32 / s).ceil() as u32;
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

pub struct Buf<'a> {
    pub px: &'a mut [u32],
    /// Exclusive right/bottom bound of what may be drawn (the surface size,
    /// or a clip rect's right/bottom).
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    /// Inclusive left/top bound of what may be drawn (0, or a clip's origin).
    pub x0: u32,
    pub y0: u32,
    /// The row `px` begins with: 0, but for one of several strips.
    top: u32,
    /// UI scale: the pixels are this many times the layout's coordinates.
    /// `clipped` / `shift_up` take layout coordinates and the scene
    /// renderer scales what it draws; primitives work in pixels (the
    /// renderer hands them an unscaled view).
    pub s: f32,
}

impl<'a> Buf<'a> {
    #[inline]
    /// A view over the whole of `px` (`w`×`h`, row stride `stride`).
    pub fn new(px: &'a mut [u32], w: u32, h: u32, stride: u32) -> Self {
        Self { px, w, h, stride, x0: 0, y0: 0, top: 0, s: 1.0 }
    }

    /// A view over the rows `from..to` of a surface `w` wide, which are `px`.
    pub fn rows(px: &'a mut [u32], w: u32, from: u32, to: u32) -> Self {
        Self { px, w, h: to, stride: w, x0: 0, y0: from, top: from, s: 1.0 }
    }

    /// The same view at UI scale `s`.
    pub fn with_scale(mut self, s: f32) -> Self {
        self.s = if s > 0.0 { s } else { 1.0 };
        self
    }

    /// The same view, unscaled (pixel coordinates).
    pub fn unscaled(&mut self) -> Buf<'_> {
        Buf { px: &mut *self.px, w: self.w, h: self.h, stride: self.stride, x0: self.x0, y0: self.y0, top: self.top, s: 1.0 }
    }

    /// Where in `px` row `y` begins.
    #[inline]
    pub fn row(&self, y: u32) -> usize {
        ((y - self.top) * self.stride) as usize
    }

    /// Has all that may be drawn on drawn by `draw`, on several threads if
    /// `pixels` are many: each time it is given some whole rows of it.
    pub fn in_strips(&mut self, pixels: u64, draw: impl Fn(&mut Buf) + Sync) {
        use super::shared;
        let threads = shared::threads(pixels);
        if threads < 2 || self.h <= self.y0 {
            return draw(self);
        }
        let (w, h, stride, x0, y0, s) = (self.w, self.h, self.stride, self.x0, self.y0, self.s);
        let high = shared::strip(h - y0, threads);
        let first = self.row(y0);
        let strips = self.px[first..].chunks_mut((high * stride) as usize).take((h - y0).div_ceil(high) as usize);
        let strips = (y0..).step_by(high as usize).zip(strips).map(|(y, px)| Buf { px, w, h: (y + high).min(h), stride, x0, y0: y, top: y, s });
        shared::share(threads, strips, |mut strip| draw(&mut strip));
    }

    /// A view of the same pixels where drawing is confined to `r` (within
    /// the current bounds). Coordinates stay surface-absolute.
    pub fn clipped(&mut self, r: Rect) -> Buf<'_> {
        let r = scale_rect_out(r, self.s);
        Buf {
            px: &mut *self.px,
            w: r.right().min(self.w),
            h: r.bottom().min(self.h),
            stride: self.stride,
            x0: r.x.max(self.x0),
            y0: r.y.max(self.y0),
            top: self.top,
            s: self.s,
        }
    }

    fn idx(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.x0 && y >= self.y0 && x < self.w && y < self.h {
            Some(self.row(y) + x as usize)
        } else {
            None
        }
    }

    #[cfg(test)]
    #[inline]
    pub fn get(&self, x: u32, y: u32) -> Option<Premul> {
        self.idx(x, y).map(|i| self.px[i])
    }

    pub fn fill(&mut self, c: Premul) {
        self.fill_rect(0, 0, self.w, self.h, c);
    }



    /// Source-over fill of an anti-aliased rounded rectangle. `c` is
    /// premultiplied and may be translucent — it is *blended* onto what is
    /// already there (unlike [`fill_round_rect`], which overwrites).
    pub fn blend_round_rect(&mut self, r: Rect, radius: f32, c: Premul) {
        self.round_rect_with(r, radius, |b, x, y, cov| b.blend_cov(r.x + x, r.y + y, c, cov));
    }

    /// Blit premultiplied pixels (`r.w`×`r.h`, row-major) into `r` with
    /// rounded corners (anti-aliased mask), source-over.
    /// Draw square image `px` (`size`², premultiplied) as a disc of radius
    /// `r` centred at (cx, cy), turned by `angle` radians: bilinear
    /// sampling, anti-aliased rim.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_disc(&mut self, cx: f32, cy: f32, r: f32, angle: f32, px: &[u32], size: u32, alpha: f32) {
        if px.len() < (size * size) as usize || r <= 0.0 || alpha <= 0.0 {
            return;
        }
        let (sin, cos) = angle.sin_cos();
        let k = size as f32 / (2.0 * r); // source px per screen px
        let half = size as f32 / 2.0;
        let y0 = ((cy - r - 1.0).floor().max(self.y0 as f32)) as u32;
        let y1 = ((cy + r + 1.0).ceil() as u32).min(self.h);
        let last = size as i32 - 1;
        // Packed fixed-point lerp of two premultiplied pixels (two channels
        // per 32-bit multiply), weight 0..=256.
        let lerp = |a: u32, b: u32, w: u32| -> u32 {
            let rb = ((a & 0x00ff00ff) * (256 - w) + (b & 0x00ff00ff) * w) >> 8 & 0x00ff00ff;
            let ag = (((a >> 8) & 0x00ff00ff) * (256 - w) + ((b >> 8) & 0x00ff00ff) * w) & 0xff00ff00;
            rb | ag
        };
        // Drawn thirty times a second as a record turns: along a row the
        // place in the image moves by the same step (16.16 fixed point), and
        // only the rim's pixels need their distance.
        const ONE: f32 = 65536.0;
        let (step_x, step_y) = ((cos * k * ONE) as i32, (-sin * k * ONE) as i32);
        let whole = (alpha.min(1.0) * 255.0) as u8;
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            // How far the disc reaches on this row, and its inside, where it
            // covers pixels whole.
            let across = |rad: f32| (rad * rad - dy * dy).max(0.0).sqrt();
            let (reach, inside) = (across(r + 0.5), across((r - 0.5).max(0.0)));
            let xa = (cx - reach - 0.5).max(self.x0 as f32) as u32;
            let xb = ((cx + reach + 0.5).max(0.0) as u32).min(self.w);
            let dx = xa as f32 + 0.5 - cx;
            let mut sx = (((cos * dx + sin * dy) * k + half - 0.5) * ONE) as i32;
            let mut sy = (((-sin * dx + cos * dy) * k + half - 0.5) * ONE) as i32;
            for x in xa..xb {
                let dx = x as f32 + 0.5 - cx;
                let cov = if dx.abs() < inside {
                    whole
                } else {
                    // A 1 px ramp at the rim.
                    ((r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * alpha.min(1.0) * 255.0) as u8
                };
                if cov > 0 {
                    let (wx, wy) = ((sx >> 8 & 0xff) as u32, (sy >> 8 & 0xff) as u32);
                    let (ix, iy) = (sx >> 16, sy >> 16);
                    let (x0i, x1i) = (ix.clamp(0, last) as usize, (ix + 1).clamp(0, last) as usize);
                    let (y0i, y1i) = (iy.clamp(0, last) as usize * size as usize, (iy + 1).clamp(0, last) as usize * size as usize);
                    let top = lerp(px[y0i + x0i], px[y0i + x1i], wx);
                    let bot = lerp(px[y1i + x0i], px[y1i + x1i], wx);
                    self.blend_cov(x, y, lerp(top, bot, wy), cov);
                }
                sx = sx.wrapping_add(step_x);
                sy = sy.wrapping_add(step_y);
            }
        }
    }

    /// `px` (`sw`×`sh`) cover-cropped into `r` with rounded corners
    /// (bilinear, so slices and enlargements stay smooth).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_cover(&mut self, r: Rect, radius: f32, px: &[u32], sw: u32, sh: u32, dim: f32, there: f32, fade: Option<(u32, u32, u32)>) {
        if r.w == 0 || r.h == 0 || sw == 0 || sh == 0 || px.len() < (sw * sh) as usize {
            return;
        }
        let k = (sw as f32 / r.w as f32).min(sh as f32 / r.h as f32); // source px per dest px
        let (ox, oy) = ((sw as f32 - r.w as f32 * k) / 2.0, (sh as f32 - r.h as f32 * k) / 2.0);
        // Source positions and weights are the same down a column / along a
        // row: work them out once, not per pixel.
        let taps = |n: u32, o: f32, last: u32| -> Vec<(u32, u32, u32)> {
            (0..n)
                .map(|i| {
                    let s = (o + (i as f32 + 0.5) * k - 0.5).max(0.0);
                    let f = s.floor();
                    let a = (f as u32).min(last);
                    (a, (a + 1).min(last), ((s - f) * 256.0) as u32)
                })
                .collect()
        };
        let cols = taps(r.w, ox, sw - 1);
        let rows = taps(r.h, oy, sh - 1);
        // Per-column opacity (edge fade, smoothstepped) — also worked out once.
        let there = there.clamp(0.0, 1.0) * 256.0;
        let alpha: Vec<u32> = (0..r.w)
            .map(|x| match fade {
                Some((l, rr, w)) if w > 0 => {
                    let ax = (r.x + x) as f32 + 0.5;
                    let d = (ax - l as f32).min(rr as f32 - ax) / w as f32;
                    let t = d.clamp(0.0, 1.0);
                    (t * t * (3.0 - 2.0 * t) * there) as u32
                }
                _ => there as u32,
            })
            .collect();
        let keep = ((1.0 - dim.clamp(0.0, 1.0)) * 256.0) as u32;
        let lerp = |a: u32, b: u32, w: u32| -> u32 {
            let rb = ((a & 0x00ff00ff) * (256 - w) + (b & 0x00ff00ff) * w) >> 8 & 0x00ff00ff;
            let ag = (((a >> 8) & 0x00ff00ff) * (256 - w) + ((b >> 8) & 0x00ff00ff) * w) & 0xff00ff00;
            rb | ag
        };
        self.round_rect_with(r, radius, |b, x, y, cov| {
            let a = alpha[x as usize];
            if a == 0 {
                return;
            }
            let (x0, x1, wx) = cols[x as usize];
            let (y0, y1, wy) = rows[y as usize];
            let (r0, r1) = ((y0 * sw) as usize, (y1 * sw) as usize);
            let top = lerp(px[r0 + x0 as usize], px[r0 + x1 as usize], wx);
            let bot = lerp(px[r1 + x0 as usize], px[r1 + x1 as usize], wx);
            let mut c = lerp(top, bot, wy);
            if keep < 256 {
                // Darken the colour, keep the alpha.
                let rb = (((c & 0x00ff00ff) * keep) >> 8) & 0x00ff00ff;
                let g = ((((c >> 8) & 0xff) * keep) >> 8) & 0xff;
                c = (c & 0xff00_0000) | rb | g << 8;
            }
            b.blend_cov(r.x + x, r.y + y, c, ((cov as u32 * a) >> 8) as u8);
        });
    }

    /// A colour wheel (see `Item::Wheel`), anti-aliased at the rim.
    pub fn wheel(&mut self, cx: f32, cy: f32, r: f32, value: f32) {
        let x0 = ((cx - r - 1.0).floor().max(self.x0 as f32)) as u32;
        let y0 = ((cy - r - 1.0).floor().max(self.y0 as f32)) as u32;
        let x1 = ((cx + r + 1.0).ceil() as u32).min(self.w);
        let y1 = ((cy + r + 1.0).ceil() as u32).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let hue = dx.atan2(-dy) / std::f32::consts::TAU;
                let [cr, cg, cb, _] = crate::config::hsv(hue, (d / r).min(1.0), value);
                let p = 0xFF00_0000 | (cr as u32) << 16 | (cg as u32) << 8 | cb as u32;
                self.blend_cov(x, y, p, (cov * 255.0) as u8);
            }
        }
    }

    /// Draw `px` into `r` with rounded corners. Exactly `r`-sized pixels
    /// are copied; a square image of another size (a scaled widget's art)
    /// is resampled to fit.
    pub fn blit_rounded(&mut self, r: Rect, radius: f32, px: &[u32]) {
        if px.len() == (r.w * r.h) as usize {
            self.round_rect_with(r, radius, |b, x, y, cov| b.blend_cov(r.x + x, r.y + y, px[(y * r.w + x) as usize], cov));
            return;
        }
        if r.w == 0 || r.h == 0 || px.is_empty() {
            return;
        }
        // Square sources (icons, art) are known by their pixel count — the
        // rect may round a pixel off square at some scales. Otherwise the
        // source has the rect's aspect: its width follows from the count.
        let n = (px.len() as f64).sqrt().round() as u32;
        let (sw, sh) = if (n * n) as usize == px.len() {
            (n, n)
        } else {
            let sw = ((px.len() as f64 * r.w as f64 / r.h as f64).sqrt()).round() as u32;
            if sw == 0 || !px.len().is_multiple_of(sw as usize) {
                return;
            }
            (sw, (px.len() / sw as usize) as u32)
        };
        let (kx, ky) = (sw as f32 / r.w as f32, sh as f32 / r.h as f32);
        // Bilinear (smooth at any size; nearest pixel looked jagged).
        let lerp = |a: u32, b: u32, t: u32| -> u32 {
            let rb = ((a & 0x00ff00ff) * (256 - t) + (b & 0x00ff00ff) * t) >> 8 & 0x00ff00ff;
            let ag = (((a >> 8) & 0x00ff00ff) * (256 - t) + ((b >> 8) & 0x00ff00ff) * t) & 0xff00ff00;
            rb | ag
        };
        let at = |x: u32, y: u32| px[(y.min(sh - 1) * sw + x.min(sw - 1)) as usize];
        self.round_rect_with(r, radius, |b, x, y, cov| {
            let fx = ((x as f32 + 0.5) * kx - 0.5).max(0.0);
            let fy = ((y as f32 + 0.5) * ky - 0.5).max(0.0);
            let (x0, y0) = (fx as u32, fy as u32);
            let (tx, ty) = (((fx - x0 as f32) * 256.0) as u32, ((fy - y0 as f32) * 256.0) as u32);
            let top = lerp(at(x0, y0), at(x0 + 1, y0), tx);
            let bot = lerp(at(x0, y0 + 1), at(x0 + 1, y0 + 1), tx);
            b.blend_cov(r.x + x, r.y + y, lerp(top, bot, ty), cov);
        });
    }

    /// Visit every covered pixel of a rounded rect with its AA coverage.
    /// The distance field is only evaluated inside the four corner squares;
    /// everything else is fully covered. Rows outside the buffer are skipped
    /// up front, so drawing into a height-clipped view costs only what shows.
    pub(super) fn round_rect_with(&mut self, r: Rect, radius: f32, mut f: impl FnMut(&mut Self, u32, u32, u8)) {
        if r.w == 0 || r.h == 0 {
            return;
        }
        let (hw, hh) = (r.w as f32 / 2.0, r.h as f32 / 2.0);
        let rad = radius.max(0.0).min(hw).min(hh);
        let rc = rad.ceil() as u32;
        // Only rows inside the drawable area (clip) are visited.
        let y_start = self.y0.saturating_sub(r.y).min(r.h);
        let y_end = r.h.min(self.h.saturating_sub(r.y));
        for y in y_start..y_end {
            let corner_row = y < rc || y >= r.h - rc;
            for x in 0..r.w {
                let cov = if corner_row && (x < rc || x >= r.w - rc) {
                    // Signed distance from the pixel center to the rounded box.
                    let qx = (x as f32 + 0.5 - hw).abs() - (hw - rad);
                    let qy = (y as f32 + 0.5 - hh).abs() - (hh - rad);
                    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                    ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8
                } else {
                    255
                };
                if cov > 0 {
                    f(self, x, y, cov);
                }
            }
        }
    }


    /// Overwrite a rectangle with an opaque premultiplied color (clipped).
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, c: Premul) {
        let x1 = x.max(self.x0).min(self.w);
        let y1 = y.max(self.y0).min(self.h);
        let x2 = (x + w).min(self.w).max(x1);
        let y2 = (y + h).min(self.h).max(y1);
        for row in y1..y2 {
            let s = self.row(row);
            self.px[s + x1 as usize..s + x2 as usize].fill(c);
        }
    }

    #[cfg(test)]
    /// Source-over blend of a plain RGBA color onto one pixel.
    #[inline]
    pub fn blend(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        self.blend_cov(x, y, straight(rgba), rgba[3]);
    }


    /// Slide the whole image up by `rows` lines: rows pushed past the top are
    /// dropped, vacated rows at the bottom become transparent. Used for the
    /// notch reveal slide, because negative layer-shell margins are not
    /// portable (niri clamps them to zero).
    pub fn shift_up(&mut self, rows: u32) {
        let rows = ((rows as f32 * self.s).round() as u32).min(self.h);
        if rows == 0 {
            return;
        }
        let keep = self.h - rows;
        for y in 0..keep {
            let d = (y * self.stride) as usize;
            let s = ((y + rows) * self.stride) as usize;
            let w = self.w as usize;
            self.px.copy_within(s..s + w, d);
        }
        for y in keep..self.h {
            let d = (y * self.stride) as usize;
            let w = self.w as usize;
            self.px[d..d + w].fill(0);
        }
    }

    /// Slide the whole image `by` towards that edge, as `shift_up` does it.
    pub fn slide(&mut self, at: ScreenEdge, by: u32) {
        let px = (by as f32 * self.s).round() as u32;
        let (w, h, stride) = (self.w as usize, self.h as usize, self.stride as usize);
        match at {
            ScreenEdge::Top => self.shift_up(by),
            ScreenEdge::Bottom => {
                let rows = (px as usize).min(h);
                for y in (rows..h).rev() {
                    let from = (y - rows) * stride;
                    self.px.copy_within(from..from + w, y * stride);
                }
                (0..rows).for_each(|y| self.px[y * stride..y * stride + w].fill(0));
            }
            ScreenEdge::Left | ScreenEdge::Right => {
                let by = (px as usize).min(w);
                for row in (0..h).map(|y| y * stride) {
                    if at == ScreenEdge::Left {
                        self.px.copy_within(row + by..row + w, row);
                        self.px[row + w - by..row + w].fill(0);
                    } else {
                        self.px.copy_within(row..row + w - by, row + by);
                        self.px[row..row + by].fill(0);
                    }
                }
            }
        }
    }

    /// Source-over with an extra coverage multiplier (anti-aliased glyph
    /// pixels). `src` is a premultiplied color at full alpha; `cov` scales it.
    #[inline]
    pub fn blend_cov(&mut self, x: u32, y: u32, src: Premul, cov: u8) {
        let a = src >> 24;
        // Fast path: fully covered opaque source simply replaces the pixel.
        if cov == 255 && a == 255 {
            if let Some(i) = self.idx(x, y) {
                self.px[i] = src;
            }
            return;
        }
        let sa = a * cov as u32 / 255;
        if sa == 0 {
            return;
        }
        let Some(i) = self.idx(x, y) else { return };
        let d = self.px[i];
        // (A see-through card on a cleared frame: most of what is drawn.)
        if d == 0 && cov == 255 {
            self.px[i] = src;
            return;
        }
        let inv = 255 - sa;
        let da = d >> 24;
        let oa = sa + da * inv / 255;
        let or_ = (src >> 16 & 0xFF) * cov as u32 / 255 + (d >> 16 & 0xFF) * inv / 255;
        let og = (src >> 8 & 0xFF) * cov as u32 / 255 + (d >> 8 & 0xFF) * inv / 255;
        let ob = (src & 0xFF) * cov as u32 / 255 + (d & 0xFF) * inv / 255;
        self.px[i] = oa << 24 | or_ << 16 | og << 8 | ob;
    }
}


#[cfg(test)]
#[derive(Clone, PartialEq)]
/// An owned, CPU-only framebuffer — used by tests and any offscreen pass.
/// Wrapping `wl_shm` memory in a [`Buf`] is how production renders; this type
/// lets the exact same drawing code run headless.
pub struct Framebuf {
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    data: Vec<u32>,
}
#[cfg(test)]
impl Framebuf {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, stride: w, data: vec![0; (w * h) as usize] }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    pub fn view(&mut self) -> Buf<'_> {
        Buf::new(&mut self.data, self.w, self.h, self.stride)
    }

    pub fn pixels(&self) -> &[Premul] {
        &self.data
    }

    pub fn pixel(&self, x: u32, y: u32) -> Premul {
        self.data[(y * self.stride + x) as usize]
    }

    /// Writes it as a picture, to look at what a test drew.
    #[cfg(test)]
    pub fn save_ppm(&self, path: &str) {
        let rgb = |x, y| self.pixel(x, y).to_be_bytes().into_iter().skip(1);
        let mut out = format!("P6 {} {} 255\n", self.w, self.h).into_bytes();
        out.extend((0..self.h).flat_map(|y| (0..self.w).map(move |x| (x, y))).flat_map(|(x, y)| rgb(x, y)));
        std::fs::write(path, out).unwrap();
    }

    /// Count pixels matching a predicate — handy for "did anything draw here".
    pub fn count_where(&self, f: impl Fn(Premul) -> bool) -> u32 {
        self.data.iter().copied().filter(|p| f(*p)).count() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The disc as it is defined, every pixel worked out on its own: what
    /// `blit_disc` must look like.
    #[allow(clippy::too_many_arguments)]
    fn plain_disc(b: &mut Buf, cx: f32, cy: f32, r: f32, angle: f32, px: &[u32], size: u32, alpha: f32) {
        let (sin, cos) = angle.sin_cos();
        let k = size as f32 / (2.0 * r); // source px per screen px
        let half = size as f32 / 2.0;
        let x0 = ((cx - r - 1.0).floor().max(b.x0 as f32)) as u32;
        let y0 = ((cy - r - 1.0).floor().max(b.y0 as f32)) as u32;
        let x1 = ((cx + r + 1.0).ceil() as u32).min(b.w);
        let y1 = ((cy + r + 1.0).ceil() as u32).min(b.h);
        let last = size as i32 - 1;
        // Packed fixed-point lerp of two premultiplied pixels (two channels
        // per 32-bit multiply), weight 0..=256.
        let lerp = |a: u32, b: u32, w: u32| -> u32 {
            let rb = ((a & 0x00ff00ff) * (256 - w) + (b & 0x00ff00ff) * w) >> 8 & 0x00ff00ff;
            let ag = (((a >> 8) & 0x00ff00ff) * (256 - w) + ((b >> 8) & 0x00ff00ff) * w) & 0xff00ff00;
            rb | ag
        };
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy * dy;
                let rr = r + 0.5;
                if d2 >= rr * rr {
                    continue;
                }
                // Coverage: full inside, a 1 px ramp at the rim.
                let cov = if d2 <= (r - 0.5).max(0.0).powi(2) { 1.0 } else { (rr - d2.sqrt()).clamp(0.0, 1.0) };
                // Rotate back into the image, then sample bilinearly.
                let sx = (cos * dx + sin * dy) * k + half - 0.5;
                let sy = (-sin * dx + cos * dy) * k + half - 0.5;
                let (fx, fy) = (sx.floor(), sy.floor());
                let (wx, wy) = (((sx - fx) * 256.0) as u32, ((sy - fy) * 256.0) as u32);
                let (ix, iy) = (fx as i32, fy as i32);
                let (x0i, x1i) = (ix.clamp(0, last) as usize, (ix + 1).clamp(0, last) as usize);
                let (y0i, y1i) = (iy.clamp(0, last) as usize * size as usize, (iy + 1).clamp(0, last) as usize * size as usize);
                let top = lerp(px[y0i + x0i], px[y0i + x1i], wx);
                let bot = lerp(px[y1i + x0i], px[y1i + x1i], wx);
                b.blend_cov(x, y, lerp(top, bot, wy), (cov * alpha.min(1.0) * 255.0) as u8);
            }
        }
    }

    /// A picture of coloured stripes, its alpha uneven if `clear`.
    fn stripes(size: u32, clear: bool) -> Vec<u32> {
        let at = |x: u32, y: u32| premul([(x * 5) as u8, (y * 3) as u8, ((x + y) * 2) as u8, if clear { 90 + (x % 120) as u8 } else { 255 }]);
        (0..size * size).map(|i| at(i % size, i / size)).collect()
    }

    #[test]
    fn a_turned_disc_is_what_its_definition_draws() {
        for (r, angle, alpha, clear, cx) in [(30.0, 0.0, 1.0, false, 40.0), (31.3, 0.7, 1.0, false, 40.4), (33.0, 2.9, 0.4, true, 38.7), (30.0, 5.1, 1.0, true, 8.0)] {
            let px = stripes(128, clear);
            let (mut a, mut b) = (Framebuf::new(80, 80), Framebuf::new(80, 80));
            a.view().fill(0xFF_20_40_60);
            b.view().fill(0xFF_20_40_60);
            a.view().blit_disc(cx, 40.5, r, angle, &px, 128, alpha);
            plain_disc(&mut b.view(), cx, 40.5, r, angle, &px, 128, alpha);
            for i in 0..80 * 80 {
                let (p, q) = (a.pixel(i % 80, i / 80), b.pixel(i % 80, i / 80));
                let off = (0..4).map(|c| (p >> (8 * c) & 0xff).abs_diff(q >> (8 * c) & 0xff)).max().unwrap();
                assert!(off <= 3, "r {r} angle {angle} at {},{}: {p:08x} for {q:08x}", i % 80, i / 80);
            }
        }
    }

    #[test]
    fn premul_scales_channels_by_alpha() {
        // Fully opaque: channels unchanged.
        assert_eq!(premul([10, 20, 30, 255]), 0xFF0A141E);
        // Fully transparent: everything zero.
        assert_eq!(premul([10, 20, 30, 0]), 0);
        // Half alpha: channels halved, alpha preserved.
        let p = premul([200, 100, 50, 128]);
        assert_eq!(p >> 24, 128);
        assert_eq!((p >> 16) & 0xFF, 200 * 128 / 255);
    }

    #[test]
    fn fill_rect_is_clipped_to_bounds() {
        let mut fb = Framebuf::new(4, 4);
        fb.view().fill_rect(2, 2, 10, 10, 0xFF_FF_00_00);
        // Inside the rect.
        assert_eq!(fb.pixel(2, 2), 0xFF_FF_00_00);
        assert_eq!(fb.pixel(3, 3), 0xFF_FF_00_00);
        // Outside stays zero (no panic, clipped).
        assert_eq!(fb.pixel(1, 1), 0);
    }

    #[test]
    fn blend_opaque_overwrites() {
        let mut fb = Framebuf::new(2, 2);
        fb.view().fill(0xFF_00_00_00); // opaque black
        fb.view().blend(0, 0, [255, 0, 0, 255]); // opaque red
        assert_eq!(fb.pixel(0, 0), 0xFF_FF_00_00);
    }

    #[test]
    fn blend_50pct_grays_toward_source() {
        let mut fb = Framebuf::new(1, 1);
        fb.view().fill(0xFF_00_00_00); // opaque black dest
        fb.view().blend(0, 0, [255, 255, 255, 128]); // half-white source
        let p = fb.pixel(0, 0);
        let r = (p >> 16) & 0xFF;
        // 255 premul by 128/255 ≈ 128, plus dest contribution ≈ 128.
        assert!((120..=135).contains(&r), "got {r}");
        assert_eq!(p >> 24, 255); // stays opaque
    }

    #[test]
    fn blend_cov_zero_is_noop() {
        let mut fb = Framebuf::new(1, 1);
        fb.view().fill(0xAA_11_22_33);
        fb.view().blend_cov(0, 0, 0xFF_FF_FF_FF, 0);
        assert_eq!(fb.pixel(0, 0), 0xAA_11_22_33);
    }

    #[test]
    fn shift_up_moves_content_and_clears_bottom() {
        let mut fb = Framebuf::new(2, 4);
        fb.view().fill_rect(0, 2, 2, 2, 0xFF_AA_BB_CC); // bottom half colored
        fb.view().shift_up(2); // rows 2..4 -> 0..2
        assert_eq!(fb.pixel(1, 0), 0xFF_AA_BB_CC, "content slid up");
        assert_eq!(fb.pixel(0, 1), 0xFF_AA_BB_CC);
        assert_eq!(fb.pixel(0, 2), 0, "vacated rows are clear");
        assert_eq!(fb.pixel(0, 3), 0);
        // Overshifting clears everything without panicking.
        fb.view().shift_up(99);
        assert_eq!(fb.count_where(|p| p != 0), 0);
    }

    #[test]
    fn sliding_moves_all_of_it_to_that_edge_and_clears_behind_it() {
        for (at, kept, cleared) in [
            (ScreenEdge::Top, (1, 1), (1, 3)),
            (ScreenEdge::Bottom, (1, 3), (1, 1)),
            (ScreenEdge::Left, (0, 2), (3, 2)),
            (ScreenEdge::Right, (2, 2), (0, 2)),
        ] {
            let mut fb = Framebuf::new(4, 4);
            fb.view().fill_rect(1, 2, 1, 1, 0xFF_AA_BB_CC);
            fb.view().slide(at, 1);
            assert_eq!((fb.pixel(kept.0, kept.1), fb.pixel(cleared.0, cleared.1)), (0xFF_AA_BB_CC, 0), "{at:?}");
            assert_eq!(fb.count_where(|p| p != 0), 1, "{at:?}");
            fb.view().slide(at, 99);
            assert_eq!(fb.count_where(|p| p != 0), 0, "{at:?}: all of it is out of sight");
        }
    }

    #[test]
    fn translucent_round_rect_blends_over_opaque() {
        let mut fb = Framebuf::new(10, 10);
        fb.view().fill(0xFF_10_10_10); // opaque background
        fb.view().blend_round_rect(Rect::new(0, 0, 10, 10), 3.0, premul([255, 255, 255, 0x38]));
        let p = fb.pixel(5, 5);
        assert_eq!(p >> 24, 0xFF, "must stay opaque, not punch a hole");
        assert!((p >> 16 & 0xFF) > 0x10, "must lighten toward white");
    }

    #[test]
    fn out_of_bounds_get_is_none() {
        let fb = Framebuf::new(2, 2);
        // Build a read-only view via a fresh mutable one.
        let mut fb2 = Framebuf::new(2, 2);
        let b = fb2.view();
        assert!(b.get(5, 0).is_none());
        assert!(b.get(0, 0).is_some());
        let _ = fb;
    }
}
