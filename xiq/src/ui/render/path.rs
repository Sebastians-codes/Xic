//! Anti-aliased path rasterizer for the notch silhouette.
//!
//! The notch is one closed outline: a rounded bar with a clock bump hanging
//! below center. Where the bump meets the bar the profile is convex corner →
//! straight → **concave 90° fillet** → straight bump side (the "90 straight
//! -90" shoulder), NOT a single smooth S-curve. We build that outline (arcs
//! flattened to segments) and fill it with `ab_glyph_rasterizer`'s coverage,
//! which is the same AA polygon rasterizer `ab_glyph` uses for glyphs.
//!
//! Pure + testable: rasterizes into any [`Buf`].

use ab_glyph_rasterizer::{point, Rasterizer};

use super::fb::{premul, Buf, Rect};
use crate::ui::scene::ScreenEdge;

/// One point of the outline.
type P = (f32, f32);

/// Append a quarter/short arc from `a` to `b` around `center`, sampling `steps`
/// segments, to `out`. Works for both convex (center inside) and concave
/// (center outside) corners — the center location sets the curvature direction.
fn arc(out: &mut Vec<P>, center: P, a: P, b: P, steps: usize) {
    let (cx, cy) = center;
    let a0 = (a.1 - cy).atan2(a.0 - cx);
    let a1 = (b.1 - cy).atan2(b.0 - cx);
    // Take the short way around (<= 180°).
    let mut d = a1 - a0;
    while d > std::f32::consts::PI {
        d -= 2.0 * std::f32::consts::PI;
    }
    while d < -std::f32::consts::PI {
        d += 2.0 * std::f32::consts::PI;
    }
    let r = (a.0 - cx).hypot(a.1 - cy);
    for i in 1..=steps {
        let t = a0 + d * (i as f32 / steps as f32);
        out.push((cx + r * t.cos(), cy + r * t.sin()));
    }
}

/// Build the closed notch outline (bar smooth-shouldered into bump) in surface
/// coordinates. `r` = convex corner radius, `f` = concave fillet radius at the
/// bump shoulders, `s` = concave fillet where the bar's ends flare into the
/// screen top (the top edge extends `s` past the bar on each side).
fn notch_outline(bar: Rect, bump: Rect, r: f32, f: f32, s: f32) -> Vec<P> {
    let (bx, by, bw, bh) = (bar.x as f32, bar.y as f32, bar.w as f32, bar.h as f32);
    let (px, py, pw, ph) = (bump.x as f32, bump.y as f32, bump.w as f32, bump.h as f32);
    let f = f.max(0.0);
    // Bump corners keep their full radius (the bump never shrinks).
    let rp = r.max(0.0).min(pw / 2.0).min(ph / 2.0);
    // The bar keeps its real corner radius too: when only part of it is on
    // screen (sliding up while collapsing), we draw the visible part of the
    // *real* shape hanging below the screen edge (`by`), blended into that
    // edge by `s` fillets tangent to the edge and to the bar's sides — or to
    // its rounded corners once those are all that is left. So it slides away
    // behind the edge with smooth curves, tapering out instead of ending as a
    // hard full-width strip. Fully on screen this is the plain flared bar.
    let r = r.max(0.0).min(bw / 2.0);
    let s = s.max(0.0).min(bx);

    let bl = px; // bump left
    let br = px + pw; // bump right
    let bottom = by + bh; // bar bottom == bump top
    let bump_bottom = py + ph;
    let steps = 8;
    let mut o: Vec<P> = Vec::new();

    // Right: edge fillet, side, bottom-right corner (ends on the bottom).
    hang_side(&mut o, bx + bw, by, bottom, r, s, 1.0, steps);
    o.push((br + f, bottom)); // straight along bar bottom to right shoulder
    arc(&mut o, (br + f, bottom + f), (br + f, bottom), (br, bottom + f), steps); // concave fillet
    o.push((br, bump_bottom - rp)); // down bump right side
    arc(&mut o, (br - rp, bump_bottom - rp), (br, bump_bottom - rp), (br - rp, bump_bottom), steps); // bump BR convex
    o.push((bl + rp, bump_bottom)); // bump bottom
    arc(&mut o, (bl + rp, bump_bottom - rp), (bl + rp, bump_bottom), (bl, bump_bottom - rp), steps); // bump BL convex
    o.push((bl, bottom + f)); // up bump left side
    arc(&mut o, (bl - f, bottom + f), (bl, bottom + f), (bl - f, bottom), steps); // concave fillet
    // Left: bottom-left corner, side, edge fillet (mirrored, walked upward).
    let mut left = Vec::new();
    hang_side(&mut left, bx, by, bottom, r, s, -1.0, steps);
    o.extend(left.into_iter().rev());
    // The polygon closes along the screen edge back to the right fillet.
    o
}

/// Fill the notch silhouette into `buf` with anti-aliasing. `color` is plain
/// RGBA; `alpha` (0..=255) is a global multiplier (for fade animations).
#[allow(clippy::too_many_arguments)]
pub fn fill_notch(
    buf: &mut Buf,
    bar: Rect,
    bump: Rect,
    radius: f32,
    fillet: f32,
    side: f32,
    color: [u8; 4],
    alpha: u8,
) {
    let outline = notch_outline(bar, bump, radius, fillet, side);
    let mut c = color;
    c[3] = (c[3] as u32 * alpha as u32 / 255) as u8;
    fill_outline(buf, &outline, c);
}

/// Fill a droplet pill (Notch.qml `PillShape`): top edge at `y` spanning
/// `x - fil ..= x + w + fil`, concave `fil` fillets curving down into the
/// sides, sides down to `y + ext`, bottom corners rounded by `rad`. While
/// `ext` is shorter than `fil + rad`, both shrink in proportion, so as `ext`
/// grows from 0 the pill "rolls out" of the edge with its curves forming
/// smoothly. (Clamping each to `ext` alone — as Droplet.qml does — makes the
/// side edges run back *up* between the two curves early in the roll: a
/// self-crossing outline that rasterizes as jagged spikes.)
#[allow(clippy::too_many_arguments)]
pub fn fill_droplet(buf: &mut Buf, x: f32, y: f32, w: f32, ext: f32, fil: f32, rad: f32, color: [u8; 4]) {
    if let Some(o) = droplet_outline(x, y, w, ext, fil, rad) {
        fill_outline(buf, &o, color);
    }
}

/// The same droplet attached to a *bottom* edge at `bottom`, growing
/// upward by `ext` (the launcher, which hangs from the screen's bottom).
#[allow(clippy::too_many_arguments)]
pub fn fill_rising(buf: &mut Buf, x: f32, bottom: f32, w: f32, ext: f32, fil: f32, rad: f32, color: [u8; 4]) {
    if let Some(o) = droplet_outline(x, bottom, w, ext, fil, rad) {
        // Mirror vertically about the attach edge.
        let o: Vec<P> = o.into_iter().map(|(px, py)| (px, 2.0 * bottom - py)).collect();
        fill_outline(buf, &o, color);
    }
}

/// A droplet detaching from its edge: with `fil` > 0 it's [`fill_droplet`]
/// at full height; at `fil` = 0 the top corners round by `top_r` (a free
/// card). Animating `fil` down then `top_r` up peels it off the edge.
#[allow(clippy::too_many_arguments)]
pub fn fill_card(buf: &mut Buf, x: f32, y: f32, w: f32, h: f32, fil: f32, top_r: f32, rad: f32, color: [u8; 4]) {
    if fil > 0.01 {
        return fill_droplet(buf, x, y, w, h, fil, rad, color);
    }
    if h < 0.5 || w < 1.0 {
        return;
    }
    let rad = rad.min(w / 2.0).min(h / 2.0).max(0.0);
    let tr = top_r.min(w / 2.0).min(h - rad).max(0.0);
    // With square corners on whole pixels there is no edge to work out (a
    // panel over the whole screen).
    if rad == 0.0 && tr == 0.0 && [x, y, w, h].iter().all(|v| *v >= 0.0 && v.fract() == 0.0) {
        let c = premul(color);
        let r = Rect::intersect(Rect::new(x as u32, y as u32, w as u32, h as u32), Rect::new(buf.x0, buf.y0, buf.w - buf.x0.min(buf.w), buf.h - buf.y0.min(buf.h)));
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                buf.blend_cov(x, y, c, 255);
            }
        }
        return;
    }
    let (l, r, b) = (x, x + w, y + h);
    let steps = 8;
    let mut o: Vec<P> = vec![(l + tr, y), (r - tr, y)];
    arc(&mut o, (r - tr, y + tr), (r - tr, y), (r, y + tr), steps); // top-right
    o.push((r, b - rad));
    arc(&mut o, (r - rad, b - rad), (r, b - rad), (r - rad, b), steps); // bottom-right
    o.push((l + rad, b));
    arc(&mut o, (l + rad, b - rad), (l + rad, b), (l, b - rad), steps); // bottom-left
    o.push((l, y + tr));
    arc(&mut o, (l + tr, y + tr), (l, y + tr), (l + tr, y), steps); // top-left
    fill_outline(buf, &o, color);
}

/// See `Item::Graph`. Draw into a buffer clipped to `rect`.
#[allow(clippy::too_many_arguments)]
pub fn fill_graph(buf: &mut Buf, rect: Rect, values: &[f32], step: f32, shift: f32, line: [u8; 4], fill: [u8; 4]) {
    if values.len() < 2 || rect.w == 0 || rect.h == 0 {
        return;
    }
    let (top, bottom) = (rect.y as f32 + 1.5, (rect.y + rect.h) as f32);
    let right = (rect.x + rect.w) as f32 + shift;
    let n = values.len();
    let pts: Vec<P> = values
        .iter()
        .enumerate()
        .map(|(i, v)| (right - (n - 1 - i) as f32 * step, bottom - v.clamp(0.0, 1.0) * (bottom - top)))
        .collect();
    let mut area = pts.clone();
    area.push((pts[n - 1].0, bottom + 2.0));
    area.push((pts[0].0, bottom + 2.0));
    fill_outline(buf, &area, fill);
    // The stroke: a ribbon 1.6 px thick along the curve.
    let mut rib: Vec<P> = pts.iter().map(|&(x, y)| (x, y - 0.8)).collect();
    rib.extend(pts.iter().rev().map(|&(x, y)| (x, y + 0.8)));
    fill_outline(buf, &rib, line);
}

/// See `Item::Contour`. Draw into a buffer clipped to `rect`.
pub fn fill_contour(buf: &mut Buf, rect: Rect, values: &[f32], most: f32, width: f32, (line, fill): ([u8; 4], [u8; 4])) {
    if values.len() < 2 || rect.w == 0 || rect.h == 0 || most <= 0.0 {
        return;
    }
    let (left, middle) = (rect.x as f32, rect.y as f32 + rect.h as f32 / 2.0);
    let step = rect.w as f32 / (values.len() - 1) as f32;
    // (A stroke along an edge is there with all its width.)
    let reach = (rect.h as f32 - width) / 2.0;
    let pts: Vec<P> = values.iter().enumerate().map(|(i, v)| (left + i as f32 * step, middle - (v / most).clamp(-1.0, 1.0) * reach)).collect();
    if fill[3] > 0 {
        let mut area = pts.clone();
        area.push((pts[pts.len() - 1].0, middle));
        area.push((left, middle));
        fill_outline(buf, &area, fill);
    }
    // The stroke is as thick where the curve is steep.
    let beside = |i: usize, by: f32| {
        let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(pts.len() - 1)]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-3);
        (pts[i].0 - dy / l * by, pts[i].1 + dx / l * by)
    };
    let mut ribbon: Vec<P> = (0..pts.len()).map(|i| beside(i, -width / 2.0)).collect();
    ribbon.extend((0..pts.len()).rev().map(|i| beside(i, width / 2.0)));
    fill_outline(buf, &ribbon, line);
}

/// See `Item::Line`: a capsule from (x0, y0) to (x1, y1).
pub fn fill_line(buf: &mut Buf, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: [u8; 4]) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (ux, uy) = (dx / len, dy / len); // along
    let (px, py) = (-uy, ux); // across
    let hw = width / 2.0;
    let mut o: Vec<P> = Vec::with_capacity(20);
    for k in 0..=8 {
        let (s, c) = (std::f32::consts::PI * k as f32 / 8.0).sin_cos();
        o.push((x1 + hw * (px * c + ux * s), y1 + hw * (py * c + uy * s)));
    }
    for k in 0..=8 {
        let (s, c) = (std::f32::consts::PI * k as f32 / 8.0).sin_cos();
        o.push((x0 - hw * (px * c + ux * s), y0 - hw * (py * c + uy * s)));
    }
    fill_outline(buf, &o, color);
}

/// See `Item::Rays`.
pub fn fill_rays(buf: &mut Buf, cx: f32, cy: f32, r0: f32, width: f32, lens: &[f32], color: [u8; 4]) {
    let n = lens.len();
    let hw = width / 2.0;
    for (i, &len) in lens.iter().enumerate() {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        let (dx, dy) = (a.sin(), -a.cos()); // outward
        let (px, py) = (-dy, dx); // across
        let (x0, y0) = (cx + dx * r0, cy + dy * r0);
        let len = len.max(0.0);
        let (x1, y1) = (x0 + dx * len, y0 + dy * len);
        // A capsule: side, round cap out, side back, round cap in.
        let mut o: Vec<P> = Vec::with_capacity(20);
        for k in 0..=8 {
            let t = std::f32::consts::PI * k as f32 / 8.0;
            let (s, c) = t.sin_cos();
            o.push((x1 + hw * (px * c + dx * s), y1 + hw * (py * c + dy * s)));
        }
        for k in 0..=8 {
            let t = std::f32::consts::PI * k as f32 / 8.0;
            let (s, c) = t.sin_cos();
            o.push((x0 - hw * (px * c + dx * s), y0 - hw * (py * c + dy * s)));
        }
        fill_outline(buf, &o, color);
    }
}

/// See `Item::Arc`.
#[allow(clippy::too_many_arguments)]
pub fn fill_arc(buf: &mut Buf, cx: f32, cy: f32, r: f32, width: f32, start: f32, sweep: f32, color: [u8; 4]) {
    let sweep = sweep.clamp(0.0, std::f32::consts::TAU);
    if sweep < 0.01 || width <= 0.0 {
        return;
    }
    let (ro, ri, hw) = (r + width / 2.0, r - width / 2.0, width / 2.0);
    let at = |a: f32, rr: f32| (cx + rr * a.sin(), cy - rr * a.cos());
    let n = ((sweep * r / 3.0).ceil() as usize).clamp(8, 160);
    let full = sweep > std::f32::consts::TAU - 0.01;
    let mut o: Vec<P> = (0..=n).map(|k| at(start + sweep * k as f32 / n as f32, ro)).collect();
    if full {
        // A closed ring: outer circle, then the inner one the other way.
        o.extend((0..=n).rev().map(|k| at(start + sweep * k as f32 / n as f32, ri)));
        return fill_outline(buf, &o, color);
    }
    // Round end cap at the far end, inner edge back, cap at the start.
    let end = start + sweep;
    let (ex, ey) = at(end, r);
    for k in 1..8 {
        let a = end + std::f32::consts::PI * k as f32 / 8.0;
        o.push((ex + hw * a.sin(), ey - hw * a.cos()));
    }
    o.extend((0..=n).rev().map(|k| at(start + sweep * k as f32 / n as f32, ri)));
    let (sx, sy) = at(start, r);
    for k in 1..8 {
        let a = start + std::f32::consts::PI + std::f32::consts::PI * k as f32 / 8.0;
        o.push((sx + hw * a.sin(), sy - hw * a.cos()));
    }
    fill_outline(buf, &o, color);
}

/// See `Item::SideDrop`: the droplet outline turned 90° — its attach edge
/// is the vertical line x = `edge`, it grows leftward by `ext`.
#[allow(clippy::too_many_arguments)]
pub fn fill_side_drop(buf: &mut Buf, edge: f32, top: f32, h: f32, ext: f32, fil: f32, rad: f32, color: [u8; 4], left: bool) {
    if let Some(o) = droplet_outline(0.0, 0.0, h, ext, fil, rad) {
        // (u along the edge, v away from it) -> screen.
        let dir = if left { 1.0 } else { -1.0 };
        let o: Vec<P> = o.into_iter().map(|(u, v)| (edge + dir * v, top + u)).collect();
        fill_outline(buf, &o, color);
    }
}

/// See `Item::Curved`: the box `r` (from where, and how large), at each of its
/// ends so much of it beyond the side there, and running on along that so far.
pub fn fill_curved(buf: &mut Buf, [x, y, w, h]: [f32; 4], at: ScreenEdge, ends: [(f32, f32); 2], color: [u8; 4]) {
    let upright = matches!(at, ScreenEdge::Left | ScreenEdge::Right);
    let (long, thick) = if upright { (h, w) } else { (w, h) };
    let [(from, d0), (to, d1)] = ends.map(|(beyond, on)| (beyond, on.clamp(0.0, (long / 2.0).max(0.0))));
    let to = long - to;
    // Along the edge, and away from it.
    let mut o: Vec<P> = vec![(0.0, 0.0), (long, 0.0), (long, thick + d1), (to, thick + d1)];
    if d1 > 0.0 {
        arc(&mut o, (to - d1, thick + d1), (to, thick + d1), (to - d1, thick), 10);
    }
    o.push((from + d0, thick));
    if d0 > 0.0 {
        arc(&mut o, (from + d0, thick + d0), (from + d0, thick), (from, thick + d0), 10);
    }
    o.push((0.0, thick + d0));
    for p in &mut o {
        let (u, v) = *p;
        *p = match at {
            ScreenEdge::Top => (x + u, y + v),
            ScreenEdge::Bottom => (x + u, y + h - v),
            ScreenEdge::Left => (x + v, y + u),
            ScreenEdge::Right => (x + w - v, y + u),
        };
    }
    fill_outline(buf, &o, color);
}

fn droplet_outline(x: f32, y: f32, w: f32, ext: f32, fil: f32, rad: f32) -> Option<Vec<P>> {
    if ext < 0.5 || w < 1.0 {
        return None;
    }
    let mut fil = fil.max(0.0);
    let mut rad = rad.min(w / 2.0).max(0.0);
    if fil + rad > ext {
        let k = ext / (fil + rad);
        fil *= k;
        rad *= k;
    }
    let (l, r, b) = (x, x + w, y + ext);
    let steps = 8;
    let mut o: Vec<P> = vec![(l - fil, y), (r + fil, y)];
    arc(&mut o, (r + fil, y + fil), (r + fil, y), (r, y + fil), steps); // right concave
    o.push((r, b - rad));
    arc(&mut o, (r - rad, b - rad), (r, b - rad), (r - rad, b), steps); // bottom-right
    o.push((l + rad, b));
    arc(&mut o, (l + rad, b - rad), (l + rad, b), (l, b - rad), steps); // bottom-left
    o.push((l, y + fil));
    arc(&mut o, (l - fil, y + fil), (l, y + fil), (l - fil, y), steps); // left concave
    Some(o)
}

/// Fill a closed polygon with AA coverage. Rasterizes only its bounding box,
/// so small shapes stay cheap.
///
/// The box gets a 2px margin and is deliberately *not* clipped to the
/// buffer: `ab_glyph_rasterizer` accumulates coverage along its flat array,
/// so an edge lying exactly on the last column spills into the next row and
/// leaves the interior partly transparent. Pixels outside the buffer are
/// simply skipped when blending.
/// One side of a hanging pill: the concave fillet from the edge line into
/// the pill's side, then down the side and around the bottom corner to the
/// bottom point. `dir` = +1 for the right side, -1 for the left (mirrored).
///
/// The fillet is a circle of radius `f` tangent to the edge line `y = e`
/// (from below) and to the pill's boundary: to the straight side while that
/// still reaches below the edge, otherwise externally tangent to the corner
/// circle (center distance `r + f`). The two cases meet continuously, so the
/// blend stays smooth however far the pill has slid in.
fn hang_side(o: &mut Vec<P>, side_x: f32, e: f32, bottom: f32, r: f32, f: f32, dir: f32, steps: usize) {
    let (xc, yc) = (side_x - dir * r, bottom - r); // corner circle center
    let bottom_pt = (xc, bottom);
    if e + f <= yc {
        // Straight side reaches below the edge: plain quarter fillet.
        let cf = (side_x + dir * f, e + f);
        o.push((cf.0, e));
        arc(o, cf, (cf.0, e), (side_x, e + f), steps);
        o.push((side_x, yc));
        arc(o, (xc, yc), (side_x, yc), bottom_pt, steps);
    } else {
        let dy = e + f - yc;
        let d2 = (r + f) * (r + f) - dy * dy;
        let cx = xc + dir * d2.max(0.0).sqrt();
        let cf = (cx, e + f);
        // Tangent point: on the corner circle toward the fillet center.
        let k = r / (r + f);
        let t = (xc + (cf.0 - xc) * k, yc + (cf.1 - yc) * k);
        o.push((cx, e));
        arc(o, cf, (cx, e), t, steps);
        arc(o, (xc, yc), t, bottom_pt, steps);
    }
}

/// Fill the visible part of a pill (`w` × `pill_h`, bottom corners `r`)
/// that hangs `h` px below a horizontal edge at `y = e` and is hidden
/// behind it above — e.g. the now-playing droplet sliding into the bar or
/// out of the screen edge. Concave fillets of radius `f` blend it into the
/// edge. `h` is fractional on purpose: the last sliver fades out through
/// anti-aliasing instead of popping from a hard 1px strip to nothing.
#[allow(clippy::too_many_arguments)]
pub fn fill_hanging_pill(buf: &mut Buf, x: f32, e: f32, w: f32, h: f32, pill_h: f32, r: f32, f: f32, color: [u8; 4]) {
    if h <= 0.0 || w < 1.0 {
        return;
    }
    let h = h.min(pill_h);
    let r = r.max(0.0).min(w / 2.0).min(pill_h / 2.0);
    let f = f.max(0.0);
    let bottom = e + h;
    let steps = 10;
    let mut right = Vec::new();
    hang_side(&mut right, x + w, e, bottom, r, f, 1.0, steps);
    let mut left = Vec::new();
    hang_side(&mut left, x, e, bottom, r, f, -1.0, steps);
    // Outline: right side top->bottom, then the left side bottom->top.
    let mut o = right;
    o.extend(left.into_iter().rev());
    fill_outline(buf, &o, color);
}

fn fill_outline(buf: &mut Buf, outline: &[P], color: [u8; 4]) {
    if outline.len() < 3 {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in outline {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    // Skip shapes entirely outside the drawable area (buffer or clip).
    if x1 < buf.x0 as f32 || y1 < buf.y0 as f32 || x0 > buf.w as f32 || y0 > buf.h as f32 {
        return;
    }
    const M: f32 = 2.0;
    // Only the rows to be drawn: most redraws are a small part of a shape
    // (the card behind a turning record). The columns left of them count.
    let ox = (x0 - M).floor();
    let oy = (y0 - M).floor().max(buf.y0 as f32);
    let w = ((x1 + M).ceil() - ox) as usize;
    let h = ((y1 + M).ceil().min(buf.h as f32) - oy).max(0.0) as usize;
    COVERAGE.with_borrow_mut(|rz| {
        rz.reset(w, h);
        for i in 0..outline.len() {
            let (ax, ay) = outline[i];
            let (bx, by) = outline[(i + 1) % outline.len()];
            rz.draw_line(point(ax - ox, ay - oy), point(bx - ox, by - oy));
        }
        cover(buf, rz, w, (ox as i64, oy as u32), premul(color));
        if w * h > KEPT {
            *rz = Rasterizer::new(0, 0);
        }
    });
}

/// How large a shape's coverage may be to have its memory kept for the next.
const KEPT: usize = 256 * 1024;

thread_local! {
    /// Where shapes' coverage is worked out: memory of its own for each cost
    /// more, in page faults, than drawing it.
    static COVERAGE: std::cell::RefCell<Rasterizer> = std::cell::RefCell::new(Rasterizer::new(0, 0));
}

/// Blend `src` by the coverage in `rz`, `w` wide, whose first pixel is at
/// (`ox`, `oy`) of the frame.
fn cover(buf: &mut Buf, rz: &Rasterizer, w: usize, (ox, oy): (i64, u32), src: u32) {
    let (left, right) = (buf.x0 as i64, buf.w as i64);
    let (mut col, mut y) = (0, oy);
    rz.for_each_pixel(|_, v| {
        let x = ox + col as i64;
        col += 1;
        // (To the nearest: summed up in floats, whole comes out a hair under
        // one, by how much hangs on the rows before.)
        let cov = (v * 255.0 + 0.5) as u8;
        if cov > 0 && x >= left && x < right {
            buf.blend_cov(x as u32, y, src, cov);
        }
        if col == w {
            (col, y) = (0, y + 1);
        }
    });
}

/// Fill a stadium (fully rounded pill), lying or upright, at float coordinates, so
/// it can move and stretch by sub-pixel amounts without stepping.
pub fn fill_pill(buf: &mut Buf, x: f32, y: f32, w: f32, h: f32, color: [u8; 4]) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    // Lying, from (0, 0); one that stands is that with its sides swapped.
    let (long, thick) = (w.max(h), w.min(h));
    let r = thick / 2.0;
    let steps = 10;
    let cap = |cx: f32, from: f32| {
        (0..=steps).map(move |i| {
            let t = from + std::f32::consts::PI * i as f32 / steps as f32;
            (cx + r * t.cos(), r + r * t.sin())
        })
    };
    // The right one from its top to its foot, the left one back up.
    let half = std::f32::consts::FRAC_PI_2;
    let o: Vec<P> = cap(long - r, -half).chain(cap(r, half)).map(|(a, b)| if h > w { (x + b, y + a) } else { (x + a, y + b) }).collect();
    fill_outline(buf, &o, color);
}

/// Small vector icons for the media controls (no icon font needed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Prev,
    Next,
    /// Two beamed eighth notes (the "no album art" placeholder, ♫).
    Notes,
    /// A checkmark (menus; fonts may lack ✓).
    Check,
    /// A bell (a notification without an icon).
    Bell,
    /// A speaker with sound waves (volume), and struck through (muted).
    Speaker,
    SpeakerMuted,
    /// A sun (screen brightness).
    Sun,
    /// Wi-Fi (arcs over a dot), and a wired network (the port its plug goes into).
    Wifi,
    Ethernet,
    /// Bluetooth's rune.
    Bluetooth,
    /// Two rows of dots to hold something by (dragging it).
    Grip,
    /// A lightning bolt (charging).
    Bolt,
    /// A five-pointed star (a clip that is kept).
    Star,
    /// A toothed wheel (settings).
    Gear,
    /// A picture of a hill under the sun (wallpapers).
    Picture,
    /// A strip of film that plays (xlip).
    Film,
    /// Four squares (workspaces).
    Grid,
    /// A screen with a bar at its foot (the dock).
    Dock,
    /// A card with two others on it (a backdrop).
    Backdrop,
    /// A crescent (the night light).
    Moon,
    /// A magnifying glass (looking for something), and a cross (closing it).
    Search,
    Cross,
    /// A drop of paint (colours and the like).
    Drop,
    /// A screen with a bar at its top (the bar), and one on its foot.
    Bar,
    Screen,
    /// A padlock.
    Lock,
    /// A door with an arrow out of it (logging out), an arrow that goes round
    /// (starting anew), and the sign of a switch (turning it off).
    LogOut,
    Restart,
    Power,
    /// Windows beside each other, and one over another.
    Columns,
    Floating,
    /// What games are played with.
    Pad,
    /// A keyboard, and a mouse.
    Keys,
    Mouse,
    /// xic's mark, an x of two columns: the one in front, and what shows of
    /// the one it leans over.
    Mark,
    MarkBehind,
    /// A heart that a beat goes through (pulse).
    Heart,
    /// A board with a clip and some lines on it (what was copied).
    Clipboard,
}

/// The four sides of a frame `t` thick, which do not lie over each other.
fn frame(x: f32, y: f32, w: f32, h: f32, t: f32) -> Vec<Vec<P>> {
    vec![
        rect_poly(x, y, w, t),
        rect_poly(x, y + h - t, w, t),
        rect_poly(x, y + t, t, h - 2.0 * t),
        rect_poly(x + w - t, y + t, t, h - 2.0 * t),
    ]
}

/// A band of a ring (radii `r0`..`r1`) between angles `a0`..`a1` (radians,
/// y down: -π/2 points up), as one polygon.
fn arc_band(cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32) -> Vec<P> {
    const N: usize = 14;
    let at = |r: f32, t: f32| (cx + r * t.cos(), cy + r * t.sin());
    let mut v: Vec<P> = (0..=N).map(|i| at(r1, a0 + (a1 - a0) * i as f32 / N as f32)).collect();
    v.extend((0..=N).rev().map(|i| at(r0, a0 + (a1 - a0) * i as f32 / N as f32)));
    v
}

/// A bar of width `t` from `a` to `b`, as one polygon.
fn stroke(a: P, b: P, t: f32) -> Vec<P> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (nx, ny) = (-dy / l * t / 2.0, dx / l * t / 2.0);
    vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]
}

/// A heart's upper and lower edge at `a`, 0 to 1 across its box: two circles,
/// and under them a tip with a right angle.
fn heart(a: f32) -> (f32, f32) {
    // The circles' radius, and how far out and down their middles are.
    const R: f32 = 0.255;
    const OUT: f32 = 0.225;
    const DOWN: f32 = 0.355;
    let out = (a - 0.5).abs();
    let round = (R * R - (out - OUT).powi(2)).max(0.0).sqrt();
    let touch = R * std::f32::consts::FRAC_1_SQRT_2;
    (DOWN - round, if out < OUT + touch { DOWN + OUT + 2.0 * touch - out } else { DOWN + round })
}

/// Where a line through these points, each right of the last, is at `a`.
fn height_at(line: &[P], a: f32) -> f32 {
    let ends = line.windows(2).find(|ends| a <= ends[1].0).unwrap_or(&line[line.len() - 2..]);
    let (from, to) = (ends[0], ends[1]);
    from.1 + (to.1 - from.1) * (a - from.0) / (to.0 - from.0)
}

/// A full circle polygon.
fn circle(cx: f32, cy: f32, r: f32) -> Vec<P> {
    (0..24)
        .map(|i| {
            let t = i as f32 / 24.0 * std::f32::consts::TAU;
            (cx + r * t.cos(), cy + r * t.sin())
        })
        .collect()
}

fn rect_poly(x: f32, y: f32, w: f32, h: f32) -> Vec<P> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// A shape with its corners rounded, `r` along each side.
fn rounded(points: &[P], r: f32) -> Vec<P> {
    let toward = |a: P, b: P| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-3);
        let k = (r / l).min(0.5);
        (a.0 + dx * k, a.1 + dy * k)
    };
    let n = points.len();
    (0..n)
        .flat_map(|i| {
            let p = points[i];
            let (from, to) = (toward(p, points[(i + n - 1) % n]), toward(p, points[(i + 1) % n]));
            (0..=6).map(move |k| {
                let t = k as f32 / 6.0;
                let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                (a * from.0 + b * p.0 + c * to.0, a * from.1 + b * p.1 + c * to.1)
            })
        })
        .collect()
}

/// Draw `icon` fitted into the square box at (`x`,`y`) of side `s`.
pub fn fill_icon(buf: &mut Buf, icon: Icon, x: f32, y: f32, s: f32, color: [u8; 4]) {
    let polys: Vec<Vec<P>> = match icon {
        Icon::Play => vec![vec![(x + s * 0.18, y), (x + s * 0.18, y + s), (x + s * 0.95, y + s * 0.5)]],
        Icon::Bell => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            vec![
                vec![
                    p(0.12, 0.76),
                    p(0.22, 0.62),
                    p(0.24, 0.40),
                    p(0.30, 0.24),
                    p(0.42, 0.14),
                    p(0.50, 0.12),
                    p(0.58, 0.14),
                    p(0.70, 0.24),
                    p(0.76, 0.40),
                    p(0.78, 0.62),
                    p(0.88, 0.76),
                ],
                circle(x + s * 0.5, y + s * 0.86, s * 0.09),
            ]
        }
        Icon::Speaker | Icon::SpeakerMuted => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            let mut v = vec![vec![p(0.04, 0.36), p(0.24, 0.36), p(0.5, 0.12), p(0.5, 0.88), p(0.24, 0.64), p(0.04, 0.64)]];
            if icon == Icon::Speaker {
                let q = std::f32::consts::FRAC_PI_4;
                v.push(arc_band(x + s * 0.5, y + s * 0.5, s * 0.17, s * 0.26, -q, q));
                v.push(arc_band(x + s * 0.5, y + s * 0.5, s * 0.34, s * 0.43, -q, q));
            } else {
                // An × right of the cone: one cross-shaped polygon (no
                // overlap, so a translucent colour stays even).
                let (cx, cy, r, t) = (x + s * 0.78, y + s * 0.5, s * 0.17, s * 0.06);
                let rot = |dx: f32, dy: f32| {
                    let k = std::f32::consts::FRAC_1_SQRT_2;
                    (cx + (dx - dy) * k, cy + (dx + dy) * k)
                };
                v.push(
                    [(t, -r), (t, -t), (r, -t), (r, t), (t, t), (t, r), (-t, r), (-t, t), (-r, t), (-r, -t), (-t, -t), (-t, -r)]
                        .iter()
                        .map(|&(a, b)| rot(a, b))
                        .collect(),
                );
            }
            v
        }
        Icon::Sun => {
            let (cx, cy) = (x + s * 0.5, y + s * 0.5);
            let mut v = vec![circle(cx, cy, s * 0.2)];
            for k in 0..8 {
                let t = k as f32 * std::f32::consts::FRAC_PI_4;
                let (c, sn) = (t.cos(), t.sin());
                v.push(stroke((cx + c * s * 0.32, cy + sn * s * 0.32), (cx + c * s * 0.47, cy + sn * s * 0.47), s * 0.1));
            }
            v
        }
        Icon::Wifi => {
            let (cx, cy) = (x + s * 0.5, y + s * 0.86);
            let (a0, a1) = (-3.0 * std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4);
            vec![
                circle(cx, cy - s * 0.02, s * 0.09),
                arc_band(cx, cy, s * 0.24, s * 0.34, a0, a1),
                arc_band(cx, cy, s * 0.46, s * 0.56, a0, a1),
                arc_band(cx, cy, s * 0.68, s * 0.78, a0, a1),
            ]
        }
        Icon::Ethernet => {
            // A round frame, as one line out around it and back inside, and in
            // it the hole for the plug with the step for its latch.
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            let square = |at: f32, r: f32| rounded(&[p(at, at), p(1.0 - at, at), p(1.0 - at, 1.0 - at), p(at, 1.0 - at)], s * r);
            let (mut frame, mut inside) = (square(0.05, 0.2), square(0.15, 0.12));
            frame.push(frame[0]);
            inside.push(inside[0]);
            frame.extend(inside.into_iter().rev());
            let hole = [(0.25, 0.45), (0.37, 0.45), (0.37, 0.32), (0.63, 0.32), (0.63, 0.45), (0.75, 0.45), (0.75, 0.74), (0.25, 0.74)];
            vec![frame, rounded(&hole.map(|(a, b)| p(a, b)), s * 0.03)]
        }
        Icon::Bluetooth => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            // The stave, then the line that goes from one arm over the top,
            // the middle and the foot to the other.
            let line = [p(0.24, 0.28), p(0.72, 0.70), p(0.49, 0.95), p(0.49, 0.05), p(0.72, 0.30), p(0.24, 0.72)];
            line.windows(2).map(|ends| stroke(ends[0], ends[1], s * 0.095)).collect()
        }
        Icon::Grip => {
            let dot = |i: usize| circle(x + s * (0.34 + 0.32 * (i % 2) as f32), y + s * (0.2 + 0.3 * (i / 2) as f32), s * 0.09);
            (0..6).map(dot).collect()
        }
        Icon::Bolt => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            vec![vec![p(0.62, 0.0), p(0.14, 0.58), p(0.46, 0.58), p(0.36, 1.0), p(0.86, 0.4), p(0.54, 0.4)]]
        }
        Icon::Star => {
            let point = |k: usize| {
                let r = if k.is_multiple_of(2) { 0.5 } else { 0.21 };
                let a = k as f32 * std::f32::consts::PI / 5.0;
                (x + s * (0.5 + r * a.sin()), y + s * (0.53 - r * a.cos()))
            };
            vec![(0..10).map(point).collect()]
        }
        Icon::Gear => {
            let (cx, cy) = (x + s * 0.5, y + s * 0.5);
            let tooth = |k: usize| {
                let a = k as f32 * std::f32::consts::PI / 4.0;
                let at = |r: f32| (cx + s * r * a.cos(), cy + s * r * a.sin());
                stroke(at(0.33), at(0.5), s * 0.17)
            };
            let half = std::f32::consts::PI;
            let mut parts: Vec<Vec<P>> = (0..8).map(tooth).collect();
            parts.extend([arc_band(cx, cy, s * 0.17, s * 0.37, 0.0, half), arc_band(cx, cy, s * 0.17, s * 0.37, half, 2.0 * half)]);
            parts
        }
        Icon::Picture => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            let mut v = frame(x, y + s * 0.08, s, s * 0.84, s * 0.1);
            v.push(circle(x + s * 0.32, y + s * 0.36, s * 0.1));
            v.push(vec![p(0.1, 0.82), p(0.1, 0.72), p(0.3, 0.54), p(0.44, 0.66), p(0.66, 0.4), p(0.9, 0.64), p(0.9, 0.82)]);
            v
        }
        Icon::Film => {
            let mut v = Vec::new();
            for side in [0.0, 0.8] {
                // The holes are what is left between these.
                let bar = x + s * side;
                v.push(rect_poly(bar, y + s * 0.04, s * 0.06, s * 0.92));
                v.push(rect_poly(bar + s * 0.14, y + s * 0.04, s * 0.06, s * 0.92));
                v.extend((0..5).map(|k| rect_poly(bar + s * 0.06, y + s * (0.04 + 0.205 * k as f32), s * 0.08, s * 0.1)));
            }
            v.push(rect_poly(x + s * 0.2, y + s * 0.04, s * 0.6, s * 0.08));
            v.push(rect_poly(x + s * 0.2, y + s * 0.88, s * 0.6, s * 0.08));
            v.push(vec![(x + s * 0.36, y + s * 0.26), (x + s * 0.36, y + s * 0.74), (x + s * 0.72, y + s * 0.5)]);
            v
        }
        Icon::Grid => [(0.04, 0.04), (0.54, 0.04), (0.04, 0.54), (0.54, 0.54)].map(|(a, b)| rect_poly(x + s * a, y + s * b, s * 0.42, s * 0.42)).to_vec(),
        Icon::Dock => {
            let mut v = frame(x, y + s * 0.08, s, s * 0.84, s * 0.1);
            v.push(rect_poly(x + s * 0.22, y + s * 0.6, s * 0.56, s * 0.16));
            v
        }
        Icon::Clipboard => {
            let (w, top) = (s * 0.8, y + s * 0.1);
            let mut v = frame(x + s * 0.1, top, w, s * 0.9, s * 0.1);
            v.push(rect_poly(x + s * 0.3, y, s * 0.4, s * 0.26));
            v.push(rect_poly(x + s * 0.3, y + s * 0.43, s * 0.4, s * 0.09));
            v.push(rect_poly(x + s * 0.3, y + s * 0.63, s * 0.28, s * 0.09));
            v
        }
        Icon::Backdrop => {
            let mut v = frame(x, y + s * 0.08, s, s * 0.84, s * 0.1);
            v.push(rect_poly(x + s * 0.2, y + s * 0.28, s * 0.26, s * 0.44));
            v.push(rect_poly(x + s * 0.54, y + s * 0.28, s * 0.26, s * 0.26));
            v
        }
        Icon::Moon => {
            // Round the disc from tip to tip, and back along the one over it.
            let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
                (0..=18).map(move |i| {
                    let t = from + (to - from) * i as f32 / 18.0;
                    (x + s * (cx + r * t.cos()), y + s * (cy + r * t.sin()))
                })
            };
            vec![arc(0.48, 0.52, 0.46, 0.12, 4.59).chain(arc(0.66, 0.34, 0.363, 4.01, 0.70)).collect()]
        }
        Icon::Search => {
            let (cx, cy, half) = (x + s * 0.42, y + s * 0.42, std::f32::consts::PI);
            let ring = |from: f32| arc_band(cx, cy, s * 0.28, s * 0.4, from, from + half);
            vec![ring(0.0), ring(half), stroke((x + s * 0.7, y + s * 0.7), (x + s * 0.96, y + s * 0.96), s * 0.14)]
        }
        Icon::Cross => {
            // (One polygon: two strokes over each other would be darker there.)
            let t = 0.075;
            let arms = [(t, -0.62), (t, -t), (0.62, -t), (0.62, t), (t, t), (t, 0.62), (-t, 0.62), (-t, t), (-0.62, t), (-0.62, -t), (-t, -t), (-t, -0.62)];
            let k = std::f32::consts::FRAC_1_SQRT_2;
            vec![arms.map(|(a, b)| (x + s * (0.5 + (a - b) * k), y + s * (0.5 + (a + b) * k))).to_vec()]
        }
        Icon::Drop => {
            // Its tip, then round below from one side to the other.
            let (cx, cy, r) = (0.5, 0.62, 0.36);
            let round = (0..=20).map(|i| {
                let a = -0.45 + (std::f32::consts::PI + 0.9) * i as f32 / 20.0;
                (x + s * (cx + r * a.cos()), y + s * (cy + r * a.sin()))
            });
            vec![std::iter::once((x + s * cx, y)).chain(round).collect()]
        }
        Icon::Bar => {
            let mut v = frame(x, y + s * 0.08, s, s * 0.84, s * 0.1);
            v.push(rect_poly(x + s * 0.1, y + s * 0.18, s * 0.8, s * 0.16));
            v
        }
        Icon::Screen => {
            let mut v = frame(x, y + s * 0.06, s, s * 0.66, s * 0.1);
            v.push(rect_poly(x + s * 0.43, y + s * 0.72, s * 0.14, s * 0.12));
            v.push(rect_poly(x + s * 0.26, y + s * 0.84, s * 0.48, s * 0.1));
            v
        }
        Icon::Lock => {
            let half = std::f32::consts::PI;
            vec![
                rect_poly(x + s * 0.14, y + s * 0.44, s * 0.72, s * 0.52),
                arc_band(x + s * 0.5, y + s * 0.3, s * 0.17, s * 0.28, half, 2.0 * half),
                rect_poly(x + s * 0.22, y + s * 0.3, s * 0.11, s * 0.14),
                rect_poly(x + s * 0.67, y + s * 0.3, s * 0.11, s * 0.14),
            ]
        }
        Icon::LogOut => {
            let p = |a: f32, b: f32| (x + s * a, y + s * b);
            vec![
                // The frame, open where the arrow goes out.
                vec![p(0.56, 0.06), p(0.56, 0.19), p(0.19, 0.19), p(0.19, 0.81), p(0.56, 0.81), p(0.56, 0.94), p(0.06, 0.94), p(0.06, 0.06)],
                vec![p(0.34, 0.435), p(0.68, 0.435), p(0.68, 0.24), p(0.97, 0.5), p(0.68, 0.76), p(0.68, 0.565), p(0.34, 0.565)],
            ]
        }
        Icon::Restart => {
            // Nearly round, from the head on, which points on along it.
            let (cx, cy, r, half) = (x + s * 0.5, y + s * 0.53, 0.35, 0.065);
            let (from, to) = (-0.62, 4.1);
            let middle = (from + to) / 2.0;
            let band = |a: f32, b: f32| arc_band(cx, cy, s * (r - half), s * (r + half), a, b);
            let at = |r: f32, a: f32| (cx + s * r * a.cos(), cy + s * r * a.sin());
            let ahead = |(px, py): P, a: f32, by: f32| (px - s * by * a.sin(), py + s * by * a.cos());
            vec![band(from, middle), band(middle, to), vec![at(r - 0.19, to), ahead(at(r, to), to, 0.3), at(r + 0.19, to)]]
        }
        Icon::Power => {
            // A ring open at its top, and the stroke that stands in there.
            let (cx, cy) = (x + s * 0.5, y + s * 0.55);
            let (open, half) = (0.62, std::f32::consts::FRAC_PI_2);
            let ring = |a: f32, b: f32| arc_band(cx, cy, s * 0.295, s * 0.425, a, b);
            vec![ring(open - half, half), ring(half, 3.0 * half - open), rounded(&rect_poly(cx - s * 0.065, y + s * 0.03, s * 0.13, s * 0.48), s * 0.05)]
        }
        Icon::Columns => vec![
            rect_poly(x, y + s * 0.1, s * 0.27, s * 0.8),
            rect_poly(x + s * 0.36, y + s * 0.1, s * 0.27, s * 0.8),
            rect_poly(x + s * 0.72, y + s * 0.1, s * 0.27, s * 0.36),
            rect_poly(x + s * 0.72, y + s * 0.54, s * 0.27, s * 0.36),
        ],
        Icon::Floating => {
            // The one behind shows where the other does not cover it.
            let (t, back) = (s * 0.1, [(0.0, 0.08, 0.72, 0.1), (0.0, 0.18, 0.1, 0.46), (0.62, 0.18, 0.1, 0.1), (0.1, 0.54, 0.14, 0.1)]);
            let mut v: Vec<Vec<P>> = back.iter().map(|(a, b, w, h)| rect_poly(x + s * a, y + s * b, s * w, s * h)).collect();
            v.extend(frame(x + s * 0.32, y + s * 0.36, s * 0.68, s * 0.56, t));
            v.push(rect_poly(x + s * 0.42, y + s * 0.46, s * 0.48, s * 0.08));
            v
        }
        Icon::Pad => {
            // Its outline with the cross cut out of the one half, and the
            // buttons between the two others.
            let mut v = frame(x, y + s * 0.2, s, s * 0.6, s * 0.1);
            v.push(rect_poly(x + s * 0.2, y + s * 0.455, s * 0.27, s * 0.09));
            v.push(rect_poly(x + s * 0.29, y + s * 0.365, s * 0.09, s * 0.09));
            v.push(rect_poly(x + s * 0.29, y + s * 0.545, s * 0.09, s * 0.09));
            v.push(circle(x + s * 0.65, y + s * 0.58, s * 0.07));
            v.push(circle(x + s * 0.78, y + s * 0.42, s * 0.07));
            v
        }
        Icon::Keys => {
            let mut v = frame(x, y + s * 0.18, s, s * 0.64, s * 0.09);
            let key = |k: usize| rect_poly(x + s * (0.19 + 0.18 * (k % 4) as f32), y + s * (0.35 + 0.14 * (k / 4) as f32), s * 0.09, s * 0.08);
            v.extend((0..4).map(key));
            v.push(rect_poly(x + s * 0.26, y + s * 0.56, s * 0.48, s * 0.09));
            v
        }
        Icon::Mouse => {
            let (cx, half) = (x + s * 0.5, std::f32::consts::PI);
            let (top, foot) = (y + s * 0.32, y + s * 0.68);
            vec![
                arc_band(cx, top, s * 0.22, s * 0.31, half, 2.0 * half),
                arc_band(cx, foot, s * 0.22, s * 0.31, 0.0, half),
                rect_poly(x + s * 0.19, top, s * 0.09, foot - top),
                rect_poly(x + s * 0.72, top, s * 0.09, foot - top),
                rect_poly(x + s * 0.46, y + s * 0.2, s * 0.08, s * 0.2),
            ]
        }
        Icon::Mark | Icon::MarkBehind => {
            // Each column is so wide, and leans over that far on its way down;
            // the one behind stops short of the other by a gap.
            const WIDE: f32 = 0.28;
            const LEAN: f32 = 0.96 - WIDE;
            const GAP: f32 = 0.09;
            let shape = |points: [P; 4]| rounded(&points.map(|(a, down)| (x + s * a, y + s * (0.04 + 0.92 * down))), s * 0.07);
            if icon == Icon::Mark {
                vec![shape([(0.98 - WIDE, 0.0), (0.98, 0.0), (0.02 + WIDE, 1.0), (0.02, 1.0)])]
            } else {
                let (upper, lower) = ((LEAN - GAP - WIDE) / (2.0 * LEAN), (LEAN - GAP) / (2.0 * LEAN));
                let piece = [(0.02, 0.0), (0.02 + WIDE, 0.0), (0.02 + WIDE + LEAN * upper, upper), (0.02 + LEAN * lower, lower)];
                vec![shape(piece), shape(piece.map(|(a, down)| (1.0 - a, 1.0 - down)))]
            }
        }
        Icon::Heart => {
            // The beat is the gap between its two pieces: these are its edges.
            const ABOVE: [P; 6] = [(0.0, 0.453), (0.263, 0.453), (0.407, 0.203), (0.555, 0.559), (0.611, 0.453), (1.0, 0.453)];
            const BELOW: [P; 6] = [(0.0, 0.547), (0.317, 0.547), (0.393, 0.417), (0.545, 0.781), (0.669, 0.547), (1.0, 0.547)];
            let across = || (0..=48).map(|i| 0.02 + 0.96 * i as f32 / 48.0);
            let piece = |edge: &[P], of: fn(f32, f32) -> (f32, f32)| {
                let cut = across().map(|a| (a, of(a, height_at(edge, a)))).filter(|(_, (from, to))| from < to);
                let (upper, lower): (Vec<P>, Vec<P>) = cut.map(|(a, (from, to))| ((x + s * a, y + s * from), (x + s * a, y + s * to))).unzip();
                upper.into_iter().chain(lower.into_iter().rev()).collect::<Vec<P>>()
            };
            vec![piece(&ABOVE, |a, edge| (heart(a).0, heart(a).1.min(edge))), piece(&BELOW, |a, edge| (heart(a).0.max(edge), heart(a).1))]
        }
        Icon::Check => {
            // Two strokes of width t: short down-right, long up-right.
            let t = s * 0.15;
            let (a, b, c) = ((x + s * 0.08, y + s * 0.52), (x + s * 0.38, y + s * 0.82), (x + s * 0.94, y + s * 0.2));
            let d = t / std::f32::consts::SQRT_2;
            vec![vec![
                (a.0 - d, a.1 + d),
                (a.0 + d, a.1 - d),
                (b.0, b.1 - 2.0 * d),
                (c.0 - d, c.1 - d),
                (c.0 + d, c.1 + d),
                (b.0, b.1 + 2.0 * d),
            ]]
        }
        Icon::Pause => vec![
            rect_poly(x + s * 0.15, y, s * 0.26, s),
            rect_poly(x + s * 0.59, y, s * 0.26, s),
        ],
        Icon::Next => vec![
            vec![(x, y), (x, y + s), (x + s * 0.78, y + s * 0.5)],
            rect_poly(x + s * 0.8, y, s * 0.18, s),
        ],
        Icon::Prev => vec![
            vec![(x + s, y), (x + s, y + s), (x + s * 0.22, y + s * 0.5)],
            rect_poly(x + s * 0.02, y, s * 0.18, s),
        ],
        Icon::Notes => {
            let r = s * 0.13;
            let st = s * 0.07; // stem width
            let (lx, rx) = (x + s * 0.2, x + s * 0.72);
            let (ly, ry) = (y + s * 0.8, y + s * 0.7);
            vec![
                circle(lx, ly, r),
                circle(rx, ry, r),
                rect_poly(lx + r - st, y + s * 0.22, st, ly - (y + s * 0.22)),
                rect_poly(rx + r - st, y + s * 0.12, st, ry - (y + s * 0.12)),
                // beam
                vec![
                    (lx + r - st, y + s * 0.22),
                    (rx + r, y + s * 0.12),
                    (rx + r, y + s * 0.24),
                    (lx + r - st, y + s * 0.34),
                ],
            ]
        }
    };
    for p in polys {
        fill_outline(buf, &p, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card and a ring around it, in the part of a frame `clip` leaves.
    fn card_and_ring(fb: &mut crate::ui::render::fb::Framebuf, clip: Rect) {
        let mut whole = fb.view();
        let mut b = whole.clipped(clip);
        fill_card(&mut b, 4.3, 6.6, 90.0, 80.0, 0.0, 14.0, 14.0, [40, 80, 120, 115]);
        fill_arc(&mut b, 50.2, 45.7, 30.0, 2.5, 0.4, 4.8, [255, 200, 90, 230]);
    }

    /// An upright pill is a lying one on its side, and full between its ends.
    #[test]
    fn a_pill_is_the_same_standing_and_lying() {
        use crate::ui::render::fb::Framebuf;
        let (mut lying, mut standing) = (Framebuf::new(40, 40), Framebuf::new(40, 40));
        fill_pill(&mut lying.view(), 4.5, 10.25, 30.0, 5.0, [255; 4]);
        fill_pill(&mut standing.view(), 10.25, 4.5, 5.0, 30.0, [255; 4]);
        for (x, y) in (0..40).flat_map(|y| (0..40).map(move |x| (x, y))) {
            let far = (lying.pixel(x, y) >> 24).abs_diff(standing.pixel(y, x) >> 24);
            assert!(far <= 24, "{x} {y}: {far}");
        }
        assert!((9..30).all(|y| standing.pixel(12, y) >> 24 == 255), "a bar all along");
    }

    /// One with square corners is filled straight away: as if by its outline.
    #[test]
    fn a_plain_card_is_as_one_drawn_by_its_outline() {
        use crate::ui::render::fb::Framebuf;
        for clip in [Rect::new(0, 0, 60, 40), Rect::new(7, 9, 20, 50), Rect::new(50, 0, 10, 3)] {
            let (mut plain, mut outline) = (Framebuf::new(60, 40), Framebuf::new(60, 40));
            for (k, fb) in [&mut plain, &mut outline].into_iter().enumerate() {
                fb.view().fill_rect(10, 0, 20, 40, 0xFF20_4060);
                let (mut all, color) = (fb.view(), [200, 100, 50, 140]);
                let b = &mut all.clipped(clip);
                match k {
                    0 => fill_card(b, 4.0, 6.0, 48.0, 30.0, 0.0, 0.0, 0.0, color),
                    _ => fill_outline(b, &[(4.0, 6.0), (52.0, 6.0), (52.0, 36.0), (4.0, 36.0)], color),
                }
            }
            assert_eq!(plain.pixels(), outline.pixels(), "{clip:?}");
        }
    }

    #[test]
    fn a_shape_drawn_in_part_is_the_same_there_as_whole() {
        let mut whole = crate::ui::render::fb::Framebuf::new(100, 100);
        card_and_ring(&mut whole, Rect::new(0, 0, 100, 100));
        assert!(whole.count_where(|p| p != 0) > 6000);
        for clip in [Rect::new(20, 15, 60, 61), Rect::new(0, 80, 100, 20), Rect::new(70, 0, 9, 100), Rect::new(0, 0, 5, 8)] {
            let mut part = crate::ui::render::fb::Framebuf::new(100, 100);
            card_and_ring(&mut part, clip);
            for i in 0..100 * 100 {
                let (x, y) = (i % 100, i / 100);
                let inside = x >= clip.x && x < clip.right() && y >= clip.y && y < clip.bottom();
                let want = if inside { whole.pixel(x, y) } else { 0 };
                let off = (0..4).map(|c| (part.pixel(x, y) >> (8 * c) & 0xff).abs_diff(want >> (8 * c) & 0xff)).max().unwrap();
                assert!(off <= 1, "{clip:?} at {x},{y}: {:08x} for {want:08x}", part.pixel(x, y));
            }
        }
    }
    use crate::ui::render::fb::Framebuf;

    // The rasterizer samples pixel centers, so a fully-interior pixel lands at
    // coverage ~254, not exactly 255. "Filled" means high alpha + bright.
    fn filled(p: u32) -> bool {
        p >> 24 > 250 && (p & 0x00FF_FFFF) > 0x00FA_FAFA
    }

    fn notch_fb(w: u32, h: u32) -> Framebuf {
        let mut fb = Framebuf::new(w, h);
        let bar = Rect::new(0, 0, w, 40);
        let bump = Rect::new(w / 2 - 15, 40, 30, 20);
        fill_notch(&mut fb.view(), bar, bump, 10.0, 6.0, 0.0, [255, 255, 255, 255], 255);
        fb
    }

    #[test]
    fn bar_and_bump_are_filled() {
        let fb = notch_fb(120, 60);
        assert!(filled(fb.pixel(60, 20)), "bar center filled");
        assert!(filled(fb.pixel(60, 50)), "bump center filled");
    }

    #[test]
    fn outside_is_clear() {
        let fb = notch_fb(120, 60);
        assert_eq!(fb.pixel(0, 59), 0, "beside the bump is clear");
    }

    #[test]
    fn top_is_square_bottom_is_rounded() {
        let fb = notch_fb(120, 60);
        // Top-left corner is flush/square -> filled at the very corner.
        assert!(filled(fb.pixel(0, 0)), "top-left is square (attached to edge)");
        // Bar bottom-left corner is rounded -> the exact corner pixel is clear.
        assert_eq!(fb.pixel(0, 39), 0, "bar bottom-left corner rounded away");
    }

    #[test]
    fn side_fillets_flare_into_the_top_edge() {
        // Bar inset by 10px; 8px concave fillets flare its top corners outward.
        let mut fb = Framebuf::new(140, 60);
        let bar = Rect::new(10, 0, 120, 40);
        let bump = Rect::new(55, 40, 30, 20);
        fill_notch(&mut fb.view(), bar, bump, 10.0, 6.0, 8.0, [255, 255, 255, 255], 255);
        assert!(filled(fb.pixel(8, 0)), "top edge extends past the bar end");
        assert_eq!(fb.pixel(3, 6), 0, "concave: below the flare is clear");
        assert_eq!(fb.pixel(0, 0), 0, "nothing beyond the fillet");
        assert!(filled(fb.pixel(131, 0)), "right flare mirrors the left");
    }

    #[test]
    fn droplet_hangs_with_flared_top() {
        let mut fb = Framebuf::new(100, 40);
        fill_droplet(&mut fb.view(), 30.0, 0.0, 40.0, 32.0, 12.0, 18.0, [255, 255, 255, 255]);
        assert!(filled(fb.pixel(50, 16)), "body filled");
        assert!(filled(fb.pixel(24, 0)), "top flares past the left side");
        assert_eq!(fb.pixel(20, 10), 0, "concave: under the flare is clear");
        assert_eq!(fb.pixel(30, 31), 0, "bottom-left corner rounded away");
        assert_eq!(fb.pixel(50, 35), 0, "nothing below the extension");
    }

    #[test]
    fn a_contour_is_filled_from_the_middle_to_its_line() {
        let mut fb = Framebuf::new(100, 100);
        let r = Rect::new(10, 10, 80, 80);
        // Up on the left, down on the right, and further than there is room.
        let values: Vec<f32> = (0..81).map(|i| if i < 40 { 5.0 } else { -30.0 }).collect();
        let (line, fill) = ([255, 255, 255, 255], [255, 0, 0, 255]);
        fill_contour(&mut fb.view().clipped(r), r, &values, 10.0, 2.0, (line, fill));
        let (white, red) = (0xFF_FF_FF_FF, 0xFF_FF_00_00);
        assert_eq!([(20, 30), (20, 40), (20, 60), (70, 40), (70, 60), (70, 89)].map(|(x, y)| fb.pixel(x, y)), [white, red, 0, 0, red, white]);
        assert_eq!([(5, 40), (95, 60), (70, 91)].map(|(x, y)| fb.pixel(x, y)), [0; 3], "nothing beside it");
        // What cannot be drawn is not.
        for (values, most) in [(&values[..1], 10.0), (&values[..], 0.0)] {
            let mut fb = Framebuf::new(100, 100);
            fill_contour(&mut fb.view(), r, values, most, 2.0, (line, fill));
            assert_eq!(fb.count_where(|p| p != 0), 0);
        }
    }

    #[test]
    fn icons_draw_inside_their_box() {
        for icon in [Icon::Play, Icon::Pause, Icon::Prev, Icon::Next, Icon::Notes, Icon::Check, Icon::Bell, Icon::Bluetooth, Icon::Ethernet, Icon::Grip, Icon::Mark, Icon::MarkBehind, Icon::Heart, Icon::Lock, Icon::Moon, Icon::LogOut, Icon::Restart, Icon::Power] {
            let mut fb = Framebuf::new(40, 40);
            fill_icon(&mut fb.view(), icon, 10.0, 10.0, 20.0, [255, 255, 255, 255]);
            assert!(fb.count_where(|p| p != 0) > 40, "{icon:?} has ink");
            for (x, y) in [(5, 5), (35, 35), (5, 35), (35, 5)] {
                assert_eq!(fb.pixel(x, y), 0, "{icon:?} stays in its box");
            }
        }
    }

    #[test]
    fn droplet_filling_its_whole_surface_is_solid() {
        // The panel case: flares reach x = 0 and x = width exactly.
        let (w, h) = (434u32, 300u32);
        let mut fb = Framebuf::new(w, h);
        fill_droplet(&mut fb.view(), 12.0, 0.0, (w - 24) as f32, h as f32, 12.0, 18.0, [255, 255, 255, 255]);
        for (x, y) in [(w / 2, 5), (w / 2, h / 2), (20, h / 2), (w - 20, h / 2), (w / 2, h - 3)] {
            assert!(filled(fb.pixel(x, y)), "hole at ({x},{y}): {:08x}", fb.pixel(x, y));
        }
    }

    #[test]
    fn early_rollout_has_no_spikes() {
        // Every row of a partly unrolled droplet must be one contiguous run
        // of ink: a self-crossing outline leaves holes or stray spans.
        for ext in [1.0f32, 3.0, 6.0, 10.0, 17.0, 25.0, 31.0] {
            let mut fb = Framebuf::new(120, 40);
            fill_droplet(&mut fb.view(), 20.0, 0.0, 80.0, ext, 12.0, 18.0, [255, 255, 255, 255]);
            for y in 0..ext.ceil() as u32 {
                let ink: Vec<u32> = (0..120).filter(|&x| fb.pixel(x, y) >> 24 > 8).collect();
                if let (Some(&a), Some(&b)) = (ink.first(), ink.last()) {
                    assert_eq!(ink.len() as u32, b - a + 1, "gap in row {y} at ext {ext}");
                }
            }
            for y in ext.ceil() as u32 + 1..40 {
                assert!((0..120).all(|x| fb.pixel(x, y) == 0), "ink below the edge at ext {ext}, row {y}");
            }
        }
    }

    #[test]
    fn pill_is_round_and_subpixel() {
        let mut fb = Framebuf::new(40, 10);
        fill_pill(&mut fb.view(), 5.0, 2.0, 22.0, 6.0, [255, 255, 255, 255]);
        assert!(filled(fb.pixel(16, 5)), "body filled");
        assert!(fb.pixel(5, 2) >> 24 < 16, "rounded cap: corner (nearly) clear");
        // Half-pixel shift changes edge coverage (sub-pixel motion).
        let mut fb2 = Framebuf::new(40, 10);
        fill_pill(&mut fb2.view(), 5.5, 2.0, 22.0, 6.0, [255, 255, 255, 255]);
        assert_ne!(fb.pixel(27, 5) >> 24, fb2.pixel(27, 5) >> 24);
    }

    /// Sum of alpha over the buffer.
    fn ink(fb: &Framebuf) -> u64 {
        let mut s = 0;
        for y in 0..fb.h {
            for x in 0..fb.w {
                s += (fb.pixel(x, y) >> 24) as u64;
            }
        }
        s
    }

    fn hang(h: f32) -> Framebuf {
        let mut fb = Framebuf::new(360, 40);
        fill_hanging_pill(&mut fb.view(), 30.0, 0.0, 300.0, h, 32.0, 18.0, 12.0, [255, 255, 255, 255]);
        fb
    }

    #[test]
    fn hanging_pill_matches_the_droplet_when_fully_out() {
        let fb = hang(32.0);
        assert!(filled(fb.pixel(180, 16)), "body");
        assert!(fb.pixel(25, 0) >> 24 > 128, "left flare on the edge");
        assert!(fb.pixel(334, 0) >> 24 > 128, "right flare on the edge");
        assert_eq!(fb.pixel(20, 8), 0, "concave under the flare");
        assert_eq!(fb.pixel(31, 31), 0, "rounded bottom corner");
    }

    #[test]
    fn sliding_in_shrinks_smoothly_to_nothing() {
        // No hard frame: the visible amount falls steadily with h and the
        // last sliver is faint, never a full-strength full-width line.
        let full_row = 300 * 255;
        let mut prev = ink(&hang(32.0));
        let mut h = 32.0f32;
        while h > 0.0 {
            h -= 0.25;
            let now = ink(&hang(h.max(0.0)));
            assert!(now <= prev, "grew while sliding in at h={h}");
            assert!(prev - now < full_row as u64 / 2, "jump of {} at h={h}", prev - now);
            prev = now;
        }
        assert_eq!(prev, 0, "gone at h=0");
        let sliver = ink(&hang(0.5));
        assert!(sliver < full_row as u64 / 2, "half-pixel sliver is faint: {sliver}");
        // Every row is one contiguous run at every depth (no spikes).
        for h in [0.5f32, 1.0, 2.5, 5.0, 9.0, 14.0, 18.0, 23.0, 29.0] {
            let fb = hang(h);
            for y in 0..h.ceil() as u32 {
                let row: Vec<u32> = (0..360).filter(|&x| fb.pixel(x, y) >> 24 > 8).collect();
                if let (Some(&a), Some(&b)) = (row.first(), row.last()) {
                    assert_eq!(row.len() as u32, b - a + 1, "gap in row {y} at h {h}");
                }
            }
        }
    }

    #[test]
    fn rising_droplet_mirrors_the_hanging_one() {
        let mut down = Framebuf::new(100, 40);
        fill_droplet(&mut down.view(), 30.0, 0.0, 40.0, 32.0, 12.0, 18.0, [255, 255, 255, 255]);
        let mut up = Framebuf::new(100, 40);
        fill_rising(&mut up.view(), 30.0, 40.0, 40.0, 32.0, 12.0, 18.0, [255, 255, 255, 255]);
        for y in 0..40 {
            for x in 0..100 {
                // Same coverage up to AA rounding (mirroring reverses the
                // outline's winding, so accumulation order differs).
                let (a, b) = (up.pixel(x, 39 - y), down.pixel(x, y));
                for sh in [0, 8, 16, 24] {
                    let d = ((a >> sh) & 0xff) as i32 - ((b >> sh) & 0xff) as i32;
                    assert!(d.abs() <= 2, "({x},{y}) not mirrored: {a:08x} vs {b:08x}");
                }
            }
        }
    }

    #[test]
    fn droplet_with_zero_extension_draws_nothing() {
        let mut fb = Framebuf::new(100, 40);
        fill_droplet(&mut fb.view(), 30.0, 0.0, 40.0, 0.0, 12.0, 18.0, [255, 255, 255, 255]);
        assert_eq!(fb.count_where(|p| p != 0), 0);
    }

    #[test]
    fn bar_slides_behind_the_edge_smoothly() {
        // The bar (12..128, bottom at 44) slides up: only `vis` rows remain
        // below the screen edge. Its part above the bump only shrinks, rows
        // stay gap-free, and the bump below is untouched.
        let render = |vis: u32| {
            let mut fb = Framebuf::new(140, 80);
            let bar = Rect::new(12, 44 - vis, 116, vis);
            let bump = Rect::new(50, 44, 40, 30);
            fill_notch(&mut fb.view(), bar, bump, 18.0, 12.0, 12.0, [255, 255, 255, 255], 255);
            fb
        };
        let bar_ink = |fb: &Framebuf| -> u64 {
            (0..44).flat_map(|y| (0..140).map(move |x| (x, y))).map(|(x, y)| (fb.pixel(x, y) >> 24) as u64).sum()
        };
        let full = render(44);
        assert!(full.pixel(5, 0) >> 24 > 128, "fully shown: flare on the top edge");
        assert!(filled(full.pixel(70, 22)), "bar body");
        let mut prev = bar_ink(&full);
        for vis in (0..44).rev() {
            let fb = render(vis);
            let now = bar_ink(&fb);
            assert!(now <= prev, "bar grew while sliding away at vis {vis}");
            prev = now;
            for y in 44 - vis..44 {
                let row: Vec<u32> = (0..140).filter(|&x| fb.pixel(x, y) >> 24 > 8).collect();
                if let (Some(&a), Some(&b)) = (row.first(), row.last()) {
                    assert_eq!(row.len() as u32, b - a + 1, "gap in row {y} at vis {vis}");
                }
            }
            assert!(filled(fb.pixel(70, 60)), "bump intact at vis {vis}");
            assert_eq!(fb.pixel(50, 73), 0, "bump keeps its corner radius at vis {vis}");
        }
    }

    #[test]
    fn shoulder_is_filled_not_gapped() {
        // The concave fillet region between bar bottom and bump side must be
        // covered (no transparent notch cut into the bar at the join).
        let fb = notch_fb(120, 60);
        assert_ne!(fb.pixel(45, 41), 0, "shoulder region filled");
    }
}
