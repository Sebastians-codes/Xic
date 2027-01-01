//! Scene graph facade: build a tree with the DSL, lay it out to a display
//! list, and render that list with a backend.
//!
//! Today the only backend is [`CpuRenderer`] (draws into a `render::fb::Buf`).
//! When the wgpu `GpuRenderer` lands, it will consume the *same* [`Item`] list,
//! so the DSL and layout are unaffected — only the draw step changes.

pub mod node;
pub mod style;

pub use node::{Column, Ctx, Item, Node, Notch, Pad, Panel, Row, ScreenEdge, Stack, Text};
pub use style::{Align, HAlign, Style};

use crate::ui::render::fb::{premul, Buf, Rect};
use crate::ui::render::font::{Family, FontSet};

/// Lay out `root` into a display list sized to `w`x`h`.
pub fn layout(root: &Node, w: u32, h: u32, fonts: &FontSet) -> Vec<Item> {
    let ctx = Ctx { fonts };
    let mut items = Vec::new();
    root.layout(Rect::new(0, 0, w, h), &ctx, &mut items);
    items
}

/// Anti-aliasing / rounding slack added around every item's bounds.
const AA_PAD: u32 = 2;

/// Float extent -> covering integer rect (clamped at 0).
fn rect_f(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    let (x0, y0) = (x0.floor().max(0.0) as u32, y0.floor().max(0.0) as u32);
    let (x1, y1) = (x1.ceil().max(0.0) as u32, y1.ceil().max(0.0) as u32);
    Rect::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

fn pad(r: Rect, p: u32) -> Rect {
    Rect::new(r.x.saturating_sub(p), r.y.saturating_sub(p), r.w + 2 * p, r.h + 2 * p)
}

/// Every pixel `item` can touch, padded for anti-aliasing. Text is
/// measured and placed exactly as the renderer does (a run can be wider
/// than its layout rect).
pub fn item_bounds(item: &Item, fonts: &FontSet) -> Rect {
    let r = match item {
        Item::Panel { rect, .. } | Item::Image { rect, .. } | Item::Icon { rect, .. } | Item::Swelling { rect, .. } => *rect,
        Item::Notch { bar, bump, fillet, side, .. } => {
            let s = side.ceil() as u32;
            let f = fillet.ceil() as u32;
            let bar = Rect::new(bar.x.saturating_sub(s), bar.y, bar.w + 2 * s, bar.h);
            let bump = Rect::new(bump.x.saturating_sub(f), bump.y, bump.w + 2 * f, bump.h);
            Rect::union(bar, bump)
        }
        Item::Droplet { x, y, w, ext, fillet, .. } => rect_f(x - fillet, *y, x + w + fillet, y + ext),
        Item::Card { x, y, w, h, fillet, .. } => rect_f(x - fillet, *y, x + w + fillet, y + h),
        Item::Curved { x, y, w, h, at, ends, .. } => {
            // (They run on away from the edge.)
            let on = |edge| if *at == edge { ends[0].1.max(ends[1].1) } else { 0.0 };
            rect_f(x - on(ScreenEdge::Right), y - on(ScreenEdge::Bottom), x + w + on(ScreenEdge::Left), y + h + on(ScreenEdge::Top))
        }
        Item::Quad { at, within, .. } => {
            let ends = |of: fn(&(f32, f32)) -> f32| at.iter().map(of).fold((f32::MAX, f32::MIN), |(l, m), v| (l.min(v), m.max(v)));
            let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
            let (from, to) = (within.from, within.to);
            rect_f(x0.max(from.0), y0.max(from.1), x1.min(to.0).max(from.0), y1.min(to.1).max(from.1))
        }
        Item::Graph { rect, .. } | Item::Contour { rect, .. } => *rect,
        Item::Cover { rect, .. } | Item::Film { rect, .. } | Item::Bars { rect, .. } | Item::Glow { rect, .. } => *rect,
        Item::SideDrop { edge, top, h, ext, fillet, left, .. } => {
            if *left {
                rect_f(*edge, top - fillet, edge + ext, top + h + fillet)
            } else {
                rect_f(edge - ext, top - fillet, *edge, top + h + fillet)
            }
        }
        Item::Wheel { cx, cy, r, .. } => rect_f(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0),
        Item::Line { x0, y0, x1, y1, width, .. } => {
            let e = width / 2.0 + 1.0;
            rect_f(x0.min(*x1) - e, y0.min(*y1) - e, x0.max(*x1) + e, y0.max(*y1) + e)
        }
        Item::Rays { cx, cy, r0, width, lens, .. } => {
            // The tips' actual extent (bars are often far shorter than the
            // longest possible, and what's beyond them needn't repaint).
            let n = lens.len().max(1) as f32;
            let e = width / 2.0 + 1.0;
            let (mut x0, mut y0, mut x1, mut y1) = (cx - r0, cy - r0, cx + r0, cy + r0);
            for (i, l) in lens.iter().enumerate() {
                let a = std::f32::consts::TAU * i as f32 / n;
                let (x, y) = (cx + (r0 + l) * a.sin(), cy - (r0 + l) * a.cos());
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
            rect_f(x0 - e, y0 - e, x1 + e, y1 + e)
        }
        Item::Disc { cx, cy, r, .. } => rect_f(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0),
        Item::Arc { cx, cy, r, width, start, sweep, .. } => {
            // Only the drawn segment (a big shallow arc's circle can be far
            // larger than the surface): sample it, pad by the stroke.
            let e = width / 2.0 + 1.0;
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for k in 0..=32 {
                let a = start + sweep.clamp(0.0, std::f32::consts::TAU) * k as f32 / 32.0;
                let (x, y) = (cx + r * a.sin(), cy - r * a.cos());
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
            rect_f(x0 - e, y0 - e, x1 + e, y1 + e)
        }
        Item::Rise { x, bottom, w, ext, fillet, .. } => rect_f(x - fillet, bottom - ext, x + w + fillet, *bottom),
        Item::Hang { x, edge, w, h, fillet, .. } => rect_f(x - fillet, *edge, x + w + fillet, edge + h),
        Item::Pill { x, y, w, h, .. } => rect_f(*x, *y, x + w, y + h),
        Item::Text { rect, text, size, family, tracking, halign, valign, clip, .. } => {
            if *clip {
                *rect
            } else {
                let (_, line) = fonts.metrics(*family, *size);
                let tw = fonts.measure(*family, text, *size, *tracking);
                let x = match halign {
                    HAlign::Left => rect.x,
                    HAlign::Center => rect.x + rect.w.saturating_sub(tw) / 2,
                    HAlign::Right => rect.x + rect.w.saturating_sub(tw),
                };
                let top = match valign {
                    Align::Start => rect.y,
                    Align::Center => rect.y + rect.h.saturating_sub(line) / 2,
                };
                Rect::union(*rect, Rect::new(x, top, tw, line))
            }
        }
    };
    pad(r, AA_PAD)
}

/// The region that differs between two display lists of the same surface:
/// the union of the bounds of every item that changed, appeared or
/// disappeared (old and new positions both). `None` = identical frames.
///
/// Items are compared by position in the list; layout emits them in a
/// stable order, so an unchanged item lines up with itself.
pub fn damage(prev: &[Item], cur: &[Item], fonts: &FontSet) -> Option<Rect> {
    let mut acc: Option<Rect> = None;
    let mut add = |r: Rect| acc = Some(acc.map_or(r, |a| Rect::union(a, r)));
    let common = prev.len().min(cur.len());
    for i in 0..common {
        if prev[i] != cur[i] {
            add(item_bounds(&prev[i], fonts));
            add(item_bounds(&cur[i], fonts));
        }
    }
    for it in prev[common..].iter().chain(&cur[common..]) {
        add(item_bounds(it, fonts));
    }
    acc
}

/// What may be as large as the screen and needs nothing that is one thread's:
/// pictures, and the shapes of panels.
fn is_large(it: &Item) -> bool {
    matches!(it, Item::Quad { .. } | Item::Cover { .. } | Item::Film { .. } | Item::Bars { .. } | Item::Glow { .. } | Item::Card { .. } | Item::Droplet { .. } | Item::Rise { .. } | Item::SideDrop { .. })
}

/// Draws one of those: each row by itself, so that it doesn't matter how many
/// of them `buf` has.
fn draw_large(buf: &mut Buf, item: &Item) {
    use crate::ui::render::path;
    match item {
        // Fully transparent shapes (a clear widget's card) cost a whole
        // rasterization for nothing.
        Item::Card { color, .. } | Item::Droplet { color, .. } if color[3] == 0 => {}
        Item::Card { x, y, w, h, fillet, top_radius, radius, color } => path::fill_card(buf, *x, *y, *w, *h, *fillet, *top_radius, *radius, *color),
        Item::Droplet { x, y, w, ext, fillet, radius, color } => path::fill_droplet(buf, *x, *y, *w, *ext, *fillet, *radius, *color),
        Item::Rise { x, bottom, w, ext, fillet, radius, color } => path::fill_rising(buf, *x, *bottom, *w, *ext, *fillet, *radius, *color),
        Item::SideDrop { edge, top, h, ext, fillet, radius, color, left } => path::fill_side_drop(buf, *edge, *top, *h, *ext, *fillet, *radius, *color, *left),
        Item::Quad { at, radius, paint, rim, within, over } => crate::ui::render::quad::fill_quad(buf, *at, *radius, paint, *rim, within, over.as_ref()),
        Item::Cover { rect, radius, sw, sh, px, dim, there, fade } => buf.blit_cover(*rect, *radius, px, *sw, *sh, *dim, *there, *fade),
        Item::Film { rect, radius, film } => crate::ui::render::film::fill_film(buf, *rect, *radius, film),
        Item::Bars { rect, bars } => crate::ui::render::film::fill_bars(buf, *rect, bars),
        Item::Glow { rect, px, size, most, soft } => crate::ui::render::glow::fill_glow(buf, *rect, px, *size, *most, *soft),
        _ => {}
    }
}

/// The CPU backend: walks an [`Item`] list and rasterizes into a framebuffer.
pub struct CpuRenderer<'a> {
    fonts: &'a FontSet,
}

impl<'a> CpuRenderer<'a> {
    pub fn new(fonts: &'a FontSet) -> Self {
        Self { fonts }
    }

    pub fn render(&self, items: &[Item], buf: &mut Buf) {
        if (buf.s - 1.0).abs() > 1e-4 {
            // UI scale: draw the layout's items larger — vectors and text
            // at the real size, nothing stretched.
            let mut scaled = items.to_vec();
            scale_items(&mut scaled, buf.s);
            return self.render(&scaled, &mut buf.unscaled());
        }
        let mut rest = items;
        while let [item, after @ ..] = rest {
            // Those on end are drawn by several threads, if they are large.
            // (Text is not: its glyphs are kept for one.)
            let n = rest.iter().take_while(|it| is_large(it)).count();
            if n > 0 {
                let (large, after) = rest.split_at(n);
                let clip = Rect::new(buf.x0, buf.y0, buf.w.saturating_sub(buf.x0), buf.h.saturating_sub(buf.y0));
                let pixels = |it: &Item| {
                    let r = Rect::intersect(clip, item_bounds(it, self.fonts));
                    u64::from(r.w) * u64::from(r.h)
                };
                buf.in_strips(large.iter().map(pixels).sum(), |b| large.iter().for_each(|it| draw_large(b, it)));
                rest = after;
                continue;
            }
            rest = after;
            // (Nor do these cost anything when they are fully transparent.)
            let invisible = matches!(item, Item::Arc { color, .. } | Item::Rays { color, .. } if color[3] == 0);
            if invisible {
                continue;
            }
            match item {
                Item::Panel { rect, style, .. } => self.panel(buf, *rect, style),
                Item::Notch { bar, bump, radius, fillet, side, color } => {
                    crate::ui::render::path::fill_notch(buf, *bar, *bump, *radius, *fillet, *side, *color, 255)
                }
                Item::Text { rect, text, color, size, family, tracking, halign, valign, clip, .. } => {
                    let clip = clip.then_some(*rect);
                    self.text(buf, *rect, text, *color, *size, *family, *tracking, *halign, *valign, clip)
                }
                Item::Curved { x, y, w, h, at, ends, color } => crate::ui::render::path::fill_curved(buf, [*x, *y, *w, *h], *at, *ends, *color),
                Item::Disc { cx, cy, r, angle, size, px, alpha } => buf.blit_disc(*cx, *cy, *r, *angle, px, *size, *alpha),
                Item::Rays { cx, cy, r0, width, lens, color } => {
                    crate::ui::render::path::fill_rays(buf, *cx, *cy, *r0, *width, lens, *color)
                }
                Item::Wheel { cx, cy, r, value } => buf.wheel(*cx, *cy, *r, *value),
                Item::Line { x0, y0, x1, y1, width, color } => {
                    crate::ui::render::path::fill_line(buf, *x0, *y0, *x1, *y1, *width, *color)
                }
                Item::Graph { rect, values, step, shift, line, fill } => {
                    crate::ui::render::path::fill_graph(&mut buf.clipped(*rect), *rect, values, *step, *shift, *line, *fill)
                }
                Item::Contour { rect, values, most, width, line, fill } => {
                    crate::ui::render::path::fill_contour(&mut buf.clipped(*rect), *rect, values, *most, *width, (*line, *fill))
                }
                Item::Arc { cx, cy, r, width, start, sweep, color } => {
                    crate::ui::render::path::fill_arc(buf, *cx, *cy, *r, *width, *start, *sweep, *color)
                }
                Item::Image { rect, radius, px } => buf.blit_rounded(*rect, *radius, px),
                Item::Hang { x, edge, w, h, pill_h, radius, fillet, color } => {
                    crate::ui::render::path::fill_hanging_pill(buf, *x, *edge, *w, *h, *pill_h, *radius, *fillet, *color)
                }
                // (Drawn above.)
                Item::Quad { .. } | Item::Cover { .. } | Item::Film { .. } | Item::Bars { .. } | Item::Glow { .. } | Item::Card { .. } | Item::Droplet { .. } | Item::Rise { .. } | Item::SideDrop { .. } => {}
                Item::Pill { x, y, w, h, color } => crate::ui::render::path::fill_pill(buf, *x, *y, *w, *h, *color),
                Item::Swelling { rect, icon, size, color } => {
                    let [x, y] = [(rect.x, rect.w), (rect.y, rect.h)].map(|(from, wide)| from as f32 + (wide as f32 - size) / 2.0);
                    crate::ui::render::path::fill_icon(buf, *icon, x, y, *size, *color)
                }
                Item::Icon { rect, icon, color } => crate::ui::render::path::fill_icon(
                    buf,
                    *icon,
                    rect.x as f32,
                    rect.y as f32,
                    rect.w.min(rect.h) as f32,
                    *color,
                ),
            }
        }
    }

    fn panel(&self, b: &mut Buf, r: Rect, s: &Style) {
        if let Some(bg) = s.bg {
            // Blend (source-over), never overwrite: translucent fills like the
            // workspace dots / level tracks must tint the opaque notch below,
            // not replace it with a see-through pixel.
            b.blend_round_rect(r, s.radius, premul(bg));
        }
    }

    fn text(
        &self,
        b: &mut Buf,
        r: Rect,
        text: &str,
        color: [u8; 4],
        size: f32,
        family: Family,
        tracking: f32,
        halign: HAlign,
        valign: Align,
        clip: Option<Rect>,
    ) {
        let (ascent, line) = self.fonts.metrics(family, size);
        let tw = self.fonts.measure(family, text, size, tracking);
        let x = match halign {
            HAlign::Left => r.x,
            HAlign::Center => r.x + r.w.saturating_sub(tw) / 2,
            HAlign::Right => r.x + r.w.saturating_sub(tw),
        };
        // Baseline within the rect, honoring vertical alignment.
        let extra = r.h.saturating_sub(line);
        let top = match valign {
            Align::Start => r.y,
            Align::Center => r.y + extra / 2,
        };
        let baseline = top as i32 + ascent;
        self.fonts.text(b, family, x as i32, baseline, text, color, size, tracking, clip);
    }
}

#[cfg(test)]
pub use tests::fonts as test_fonts;

/// Re-colour a display list's marks (text, strokes, fills, icons — not the
/// background shapes) through `f`.
pub fn map_colors(items: &mut [Item], f: impl Fn([u8; 4]) -> [u8; 4]) {
    for it in items {
        match it {
            Item::Text { color, .. }
            | Item::Arc { color, .. }
            | Item::Rays { color, .. }
            | Item::Line { color, .. }
            | Item::Pill { color, .. }
            | Item::Icon { color, .. }
            | Item::Swelling { color, .. } => *color = f(*color),
            Item::Graph { line, fill, .. } | Item::Contour { line, fill, .. } => {
                *line = f(*line);
                *fill = f(*fill);
            }
            Item::Panel { style, .. } => style.bg = style.bg.map(&f),
            _ => {}
        }
    }
}

/// Move a display list by (`dx`, `dy`) px — to leave room around a surface's
/// shapes (a drop shadow) without laying it out again.
pub fn translate_items(items: &mut [Item], dx: u32, dy: u32) {
    if dx == 0 && dy == 0 {
        return;
    }
    let (fx, fy) = (dx as f32, dy as f32);
    let r = |rc: &mut Rect| {
        rc.x += dx;
        rc.y += dy;
    };
    for it in items {
        match it {
            Item::Panel { rect, .. } | Item::Text { rect, .. } | Item::Graph { rect, .. } | Item::Contour { rect, .. } | Item::Image { rect, .. } | Item::Icon { rect, .. } | Item::Swelling { rect, .. } => r(rect),
            Item::Notch { bar, bump, .. } => {
                r(bar);
                r(bump);
            }
            Item::Droplet { x, y, .. } | Item::Card { x, y, .. } | Item::Curved { x, y, .. } | Item::Pill { x, y, .. } => {
                *x += fx;
                *y += fy;
            }
            Item::Disc { cx, cy, .. } | Item::Rays { cx, cy, .. } | Item::Arc { cx, cy, .. } | Item::Wheel { cx, cy, .. } => {
                *cx += fx;
                *cy += fy;
            }
            Item::Line { x0, y0, x1, y1, .. } => {
                *x0 += fx;
                *x1 += fx;
                *y0 += fy;
                *y1 += fy;
            }
            Item::Quad { at, within, over, .. } => {
                for (x, y) in at.iter_mut().chain(over.iter_mut().flat_map(|o| &mut o.at)).chain([&mut within.from, &mut within.to]) {
                    *x += fx;
                    *y += fy;
                }
            }
            Item::Hang { x, edge, .. } => {
                *x += fx;
                *edge += fy;
            }
            Item::Rise { x, bottom, .. } => {
                *x += fx;
                *bottom += fy;
            }
            Item::SideDrop { edge, top, .. } => {
                *edge += fx;
                *top += fy;
            }
            Item::Glow { rect, .. } | Item::Film { rect, .. } | Item::Bars { rect, .. } => r(rect),
            Item::Cover { rect, fade, .. } => {
                r(rect);
                if let Some((l, rr, _)) = fade {
                    *l += dx;
                    *rr += dx;
                }
            }
        }
    }
}

/// Scale a display list by `s` about the origin: positions, sizes, radii,
/// strokes, text sizes (a widget's free size). Images keep their pixels;
/// the renderer resamples them to their scaled rects.
pub fn scale_items(items: &mut [Item], s: f32) {
    if (s - 1.0).abs() < 1e-4 {
        return;
    }
    let r = |rc: &mut Rect| {
        let (x, y) = ((rc.x as f32 * s).round(), (rc.y as f32 * s).round());
        let (x1, y1) = (((rc.x + rc.w) as f32 * s).round(), ((rc.y + rc.h) as f32 * s).round());
        *rc = Rect::new(x as u32, y as u32, (x1 - x) as u32, (y1 - y) as u32);
    };
    for it in items {
        match it {
            Item::Panel { rect, style, .. } => {
                r(rect);
                style.radius *= s;
            }
            Item::Notch { bar, bump, radius, fillet, side, .. } => {
                r(bar);
                r(bump);
                for v in [radius, fillet, side] {
                    *v *= s;
                }
            }
            Item::Text { rect, size, tracking, .. } => {
                r(rect);
                *size *= s;
                *tracking *= s;
            }
            Item::Droplet { x, y, w, ext, fillet, radius, .. } => {
                for v in [x, y, w, ext, fillet, radius] {
                    *v *= s;
                }
            }
            Item::Card { x, y, w, h, fillet, top_radius, radius, .. } => {
                for v in [x, y, w, h, fillet, top_radius, radius] {
                    *v *= s;
                }
            }
            Item::Quad { at, radius, rim, within, over, .. } => {
                if let Some(o) = over {
                    o.radius *= s;
                }
                for (x, y) in at.iter_mut().chain(over.iter_mut().flat_map(|o| &mut o.at)).chain([&mut within.from, &mut within.to, &mut within.soft]) {
                    *x *= s;
                    *y *= s;
                }
                *radius *= s;
                rim.0 *= s;
            }
            Item::Curved { x, y, w, h, ends, .. } => {
                for v in [x, y, w, h].into_iter().chain(ends.iter_mut().flat_map(|(beyond, on)| [beyond, on])) {
                    *v *= s;
                }
            }
            Item::Contour { rect, width, .. } => {
                r(rect);
                *width *= s;
            }
            Item::Graph { rect, step, shift, .. } => {
                r(rect);
                *step *= s;
                *shift *= s;
            }
            Item::Disc { cx, cy, r: rad, .. } => {
                for v in [cx, cy, rad] {
                    *v *= s;
                }
            }
            Item::Rays { cx, cy, r0, width, lens, .. } => {
                for v in [cx, cy, r0, width] {
                    *v *= s;
                }
                *lens = std::sync::Arc::new(lens.iter().map(|l| l * s).collect());
            }
            Item::Line { x0, y0, x1, y1, width, .. } => {
                for v in [x0, y0, x1, y1, width] {
                    *v *= s;
                }
            }
            Item::Arc { cx, cy, r: rad, width, .. } => {
                for v in [cx, cy, rad, width] {
                    *v *= s;
                }
            }
            Item::Image { rect, radius, .. } => {
                r(rect);
                *radius *= s;
            }
            Item::Hang { x, edge, w, h, pill_h, radius, fillet, .. } => {
                for v in [x, edge, w, h, pill_h, radius, fillet] {
                    *v *= s;
                }
            }
            Item::Rise { x, bottom, w, ext, fillet, radius, .. } => {
                for v in [x, bottom, w, ext, fillet, radius] {
                    *v *= s;
                }
            }
            Item::Pill { x, y, w, h, .. } => {
                for v in [x, y, w, h] {
                    *v *= s;
                }
            }
            Item::Icon { rect, .. } => r(rect),
            Item::Swelling { rect, size, .. } => {
                r(rect);
                *size *= s;
            }
            Item::Glow { rect, soft, .. } => {
                r(rect);
                *soft = (soft.0 * s, soft.1 * s);
            }
            Item::Bars { rect, bars } => {
                r(rect);
                bars.from *= s;
                bars.wide *= s;
            }
            Item::Film { rect, radius, film } => {
                r(rect);
                for v in [radius, &mut film.from, &mut film.wide] {
                    *v *= s;
                }
            }
            Item::Cover { rect, radius, fade, .. } => {
                r(rect);
                *radius *= s;
                // The fade's edges are positions too.
                if let Some((l, rr, w)) = fade {
                    let sc = |v: u32| (v as f32 * s).round() as u32;
                    *fade = Some((sc(*l), sc(*rr), sc(*w)));
                }
            }
            Item::SideDrop { edge, top, h, ext, fillet, radius, .. } => {
                for v in [edge, top, h, ext, fillet, radius] {
                    *v *= s;
                }
            }
            Item::Wheel { cx, cy, r: rad, .. } => {
                for v in [cx, cy, rad] {
                    *v *= s;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::fb::Framebuf;
    use crate::ui::render::font::Painter;

    pub fn fonts() -> FontSet {
        let mk = || {
            for p in crate::config::MONO_FONTS {
                if let Ok(f) = Painter::new(p) {
                    return f;
                }
            }
            panic!("no font");
        };
        FontSet::new(mk(), mk())
    }

    /// Draw `prev` fully, then update to `cur` with a partial redraw of
    /// `damage(prev, cur)`; it must equal drawing `cur` from scratch.
    fn assert_partial_matches_full(prev: &[Item], cur: &[Item], f: &FontSet, w: u32, h: u32) {
        let render_full = |items: &[Item]| {
            let mut fb = Framebuf::new(w, h);
            CpuRenderer::new(f).render(items, &mut fb.view());
            fb
        };
        let expected = render_full(cur);
        let mut fb = render_full(prev);
        if let Some(clip) = damage(prev, cur, f) {
            let mut v = fb.view();
            v.clipped(clip).fill(0);
            CpuRenderer::new(f).render(cur, &mut v.clipped(clip));
        }
        let mut diff = 0;
        for y in 0..h {
            for x in 0..w {
                diff += (fb.pixel(x, y) != expected.pixel(x, y)) as u32;
            }
        }
        assert_eq!(diff, 0, "{diff} pixels differ after the partial redraw");
    }

    #[test]
    fn translate_moves_every_kind() {
        let mut v = vec![
            Item::Panel { rect: Rect::new(1, 2, 3, 4), style: Style::default(), tag: None },
            Item::Pill { x: 1.0, y: 2.0, w: 3.0, h: 4.0, color: [0; 4] },
            Item::Rise { x: 1.0, bottom: 10.0, w: 3.0, ext: 4.0, fillet: 1.0, radius: 1.0, color: [0; 4] },
        ];
        v.push(Item::Contour { rect: Rect::new(1, 2, 3, 4), values: Default::default(), most: 1.0, width: 2.0, line: [0; 4], fill: [0; 4] });
        translate_items(&mut v, 5, 7);
        assert!(matches!(v[3], Item::Contour { rect, .. } if rect == Rect::new(6, 9, 3, 4)));
        assert!(matches!(v[0], Item::Panel { rect, .. } if rect == Rect::new(6, 9, 3, 4)));
        assert!(matches!(v[1], Item::Pill { x, y, .. } if x == 6.0 && y == 9.0));
        assert!(matches!(v[2], Item::Rise { x, bottom, .. } if x == 6.0 && bottom == 17.0));
    }

    #[test]
    fn partial_redraw_equals_full_redraw() {
        let f = fonts();
        // Calendar: hover moves between days, then the month changes.
        let g = crate::bar::calendar::geom(1920, 103).unwrap();
        let m = crate::bar::calendar::Month::new((2026, 11, 24), 0);
        let a = crate::bar::calendar::items(&g, &m, g.h, None, &f);
        let b = crate::bar::calendar::items(&g, &m, g.h, Some(crate::model::Target::CalDay(10)), &f);
        let c = crate::bar::calendar::items(&g, &m, g.h, Some(crate::model::Target::CalDay(30)), &f);
        let n = crate::bar::calendar::items(&g, &crate::bar::calendar::Month::new((2026, 11, 24), 1), g.h, None, &f);
        assert_partial_matches_full(&a, &b, &f, g.w, g.h);
        assert_partial_matches_full(&b, &c, &f, g.w, g.h);
        assert_partial_matches_full(&c, &n, &f, g.w, g.h);

        // Bar-like: an opaque base, a sliding indicator pill, text that
        // changes (incl. a left-aligned run wider than its rect), and an item
        // that appears/disappears.
        let base = Item::Panel { rect: Rect::new(0, 0, 400, 44), style: Style::default().bg([28, 28, 36, 255]), tag: None };
        let pill = |x| Item::Pill { x, y: 19.0, w: 22.0, h: 6.0, color: [205, 205, 205, 255] };
        let text = |s: &str| Item::Text {
            rect: Rect::new(200, 10, 40, 24),
            text: s.into(),
            color: [205, 205, 205, 255],
            size: 13.0,
            family: crate::ui::render::font::Family::Mono,
            tracking: 0.0,
            halign: HAlign::Left,
            valign: Align::Center,
            clip: false,
            tag: None,
        };
        let one = vec![base.clone(), pill(10.0), text("18:41")];
        let two = vec![base.clone(), pill(37.6), text("a much longer run of text")];
        let three = vec![base.clone(), pill(37.6)];
        assert_partial_matches_full(&one, &two, &f, 400, 44);
        assert_partial_matches_full(&two, &three, &f, 400, 44);
        assert_partial_matches_full(&three, &one, &f, 400, 44);
        assert_eq!(damage(&one, &one, &f), None, "identical frames need no redraw");
    }

    #[test]
    fn spacers_center_the_middle_child() {
        let f = fonts();
        let root: Node = Row::new()
            .child(Panel::new().size(10, 10).bg([1, 1, 1, 255]))
            .spacer()
            .child(Panel::new().size(20, 10).bg([2, 2, 2, 255]))
            .spacer()
            .child(Panel::new().size(10, 10).bg([3, 3, 3, 255]))
            .into();
        let items = layout(&root, 100, 10, &f);
        let rects: Vec<_> = items
            .iter()
            .filter_map(|it| match it {
                Item::Panel { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 3);
        // leftover 100-40=60 split across 2 spacers -> middle starts at 40.
        assert_eq!(rects[1].x, 40);
        assert_eq!(rects[1].w, 20);
    }

    #[test]
    fn rounded_panel_leaves_corners_clear() {
        let f = fonts();
        let root: Node = Panel::new().size(20, 20).bg([255, 255, 255, 255]).radius(10.0).into();
        let items = layout(&root, 20, 20, &f);
        let mut fb = Framebuf::new(20, 20);
        CpuRenderer::new(&f).render(&items, &mut fb.view());
        assert_ne!(fb.pixel(10, 10), 0, "center of a radius-10 disc must be filled");
        assert_eq!(fb.pixel(0, 0), 0, "corner must stay clear");
    }

    #[test]
    fn text_item_paints_ink_in_its_rect() {
        let f = fonts();
        let root: Node = Text::new("xiq").size(14.0).color([255, 255, 255, 255]).into();
        let items = layout(&root, 60, 24, &f);
        let mut fb = Framebuf::new(60, 24);
        CpuRenderer::new(&f).render(&items, &mut fb.view());
        let lit = fb.count_where(|px| px != 0);
        assert!(lit > 20, "text should produce ink, got {lit}");
    }

    /// So large they are drawn by several threads, some rows each.
    #[test]
    fn pictures_and_shapes_are_the_same_however_many_draw_them() {
        use crate::ui::render::quad::{Paint, Within};
        let f = fonts();
        let (w, h) = (900u32, 700u32);
        let px = std::sync::Arc::new((0..320 * 200).map(|i: u32| 0xFF00_0000 | i.wrapping_mul(7919) & 0xFF_FFFF).collect::<Vec<u32>>());
        let within = Within { from: (0.0, 0.0), to: (w as f32, h as f32), soft: (60.0, 40.0) };
        let quad = |x: f32, radius, paint| Item::Quad { at: [(x, 90.0), (x + 420.0, 130.5), (x + 400.0, 560.0), (x + 12.5, 610.0)], radius, paint, rim: (2.0, [255, 200, 0, 180]), within, over: None };
        let text = Item::Text { rect: Rect::new(300, 300, 300, 40), text: "between them".into(), color: [255; 4], size: 22.0, family: Family::Sans, tracking: 0.0, halign: HAlign::Center, valign: Align::Center, clip: false, tag: None };
        let items = [
            Item::Card { x: 0.0, y: 0.0, w: w as f32, h: h as f32, fillet: 0.0, top_radius: 0.0, radius: 0.0, color: [30, 20, 40, 200] },
            Item::Rise { x: 40.0, bottom: 690.0, w: 800.0, ext: 611.3, fillet: 18.0, radius: 24.0, color: [90, 90, 120, 150] },
            Item::SideDrop { edge: 0.0, top: 50.0, h: 500.0, ext: 333.3, fillet: 18.0, radius: 24.0, color: [20, 90, 20, 150], left: true },
            Item::Droplet { x: 300.5, y: 0.0, w: 420.0, ext: 390.5, fillet: 18.0, radius: 24.0, color: [90, 20, 20, 150] },
            Item::Glow { rect: Rect::new(20, 30, 860, 600), px: px.clone(), size: (24, 14), most: 0.5, soft: (90.0, 70.0) },
            quad(60.0, 14.0, Paint::Picture { px: px.clone(), sw: 320, sh: 200, part: ((0.1, 0.0), (0.9, 1.0)), dim: 0.3, seen: (1.0, 0.2) }),
            text,
            Item::Cover { rect: Rect::new(350, 60, 500, 580), radius: 20.0, sw: 320, sh: 200, px, dim: 0.1, there: 0.9, fade: Some((340, 860, 90)) },
            quad(430.0, 30.0, Paint::Flat([10, 200, 90, 120])),
        ];
        for clip in [Rect::new(0, 0, w, h), Rect::new(33, 41, 800, 600)] {
            let (mut fb, mut one) = (Framebuf::new(w, h), Framebuf::new(w, h));
            CpuRenderer::new(&f).render(&items, &mut fb.view().clipped(clip));
            // A strip as high as one row is never shared out.
            for y in clip.y..clip.bottom() {
                CpuRenderer::new(&f).render(&items, &mut one.view().clipped(Rect::new(clip.x, y, clip.w, 1)));
            }
            // (The last of a half covered pixel's 255 steps hangs on the rows
            // that were summed up before it.)
            let off = |a: u32, b: u32| (0..4).map(|c| (a >> (8 * c) & 0xff).abs_diff(b >> (8 * c) & 0xff)).max();
            let most = fb.pixels().iter().zip(one.pixels()).filter_map(|(a, b)| off(*a, *b)).max();
            assert!(most <= Some(1), "{clip:?}: {most:?}");
        }
    }
}
