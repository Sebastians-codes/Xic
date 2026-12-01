//! Pure canvas geometry for the Monitors page: fitting an arrangement of
//! logical monitor rects into the panel's canvas box (one proportional
//! scale), and snapping a dragged monitor to its neighbours' edges,
//! centres and existing gaps. No compositor, no IO — unit-tested.

use crate::services::niri_cfg::Transform;
use crate::ui::render::fb::Rect;

/// A monitor in logical (compositor) coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl MonRect {
    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }
    pub fn cx(&self) -> i32 {
        self.x + self.w as i32 / 2
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h as i32 / 2
    }
}

/// The logical size of a `w`×`h` mode at `scale` and `transform`: a quarter
/// turn swaps the axes, scale divides (niri rounds to whole logical px).
pub fn logical_size(w: u32, h: u32, scale: f64, t: Transform) -> (u32, u32) {
    let (w, h) = match t {
        Transform::Rot90 | Transform::Rot270 | Transform::Flipped90 | Transform::Flipped270 => (h, w),
        _ => (w, h),
    };
    let s = if scale > 0.0 { scale } else { 1.0 };
    (((w as f64) / s).round() as u32, ((h as f64) / s).round() as u32)
}

/// A fitted canvas: each monitor's draw rect and the draw-px-per-logical-px
/// scale (dragging divides pointer travel by it).
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub rects: Vec<Rect>,
    pub scale: f32,
    pub offset: (f32, f32),
}

/// Fit `mons` into `box` proportionally (one scale for all), centred, with
/// `pad` around. Empty input: an empty fit at scale 1.
pub fn fit(mons: &[MonRect], box_: Rect, pad: u32) -> Fit {
    if mons.is_empty() {
        return Fit { rects: Vec::new(), scale: 1.0, offset: (0.0, 0.0) };
    }
    let x0 = mons.iter().map(|m| m.x).min().unwrap();
    let y0 = mons.iter().map(|m| m.y).min().unwrap();
    let x1 = mons.iter().map(|m| m.right()).max().unwrap();
    let y1 = mons.iter().map(|m| m.bottom()).max().unwrap();
    let (bw, bh) = ((x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32);
    let (aw, ah) = (box_.w.saturating_sub(2 * pad) as f32, box_.h.saturating_sub(2 * pad) as f32);
    let scale = (aw / bw).min(ah / bh).max(0.0001);
    let ox = box_.x as f32 + pad as f32 + (aw - bw * scale) / 2.0 - x0 as f32 * scale;
    let oy = box_.y as f32 + pad as f32 + (ah - bh * scale) / 2.0 - y0 as f32 * scale;
    let rects = mons
        .iter()
        .map(|m| {
            // Round the shared boundaries (not x and w independently) so
            // adjacent monitors stay exactly adjacent in draw space.
            let l = (ox + m.x as f32 * scale).round();
            let r = (ox + m.right() as f32 * scale).round();
            let t = (oy + m.y as f32 * scale).round();
            let b = (oy + m.bottom() as f32 * scale).round();
            Rect::new(l as u32, t as u32, (r - l).max(1.0) as u32, (b - t).max(1.0) as u32)
        })
        .collect();
    Fit { rects, scale, offset: (ox, oy) }
}

/// The gaps already present between adjacent monitors (edge-to-edge along
/// one axis with overlap on the other), so a dragged monitor can keep the
/// arrangement's spacing consistent. Always includes 0 (flush).
pub fn gaps(mons: &[MonRect]) -> Vec<i32> {
    let mut g = vec![0];
    for a in mons {
        for b in mons {
            if a == b {
                continue;
            }
            if b.x >= a.right() && a.y < b.bottom() && b.y < a.bottom() {
                let d = b.x - a.right();
                if d > 0 && !g.contains(&d) {
                    g.push(d);
                }
            }
            if b.y >= a.bottom() && a.x < b.right() && b.x < a.right() {
                let d = b.y - a.bottom();
                if d > 0 && !g.contains(&d) {
                    g.push(d);
                }
            }
        }
    }
    g
}

/// Snap the dragged rect `r` against `others`: its edges and centre align
/// to theirs, and its gap to a neighbour matches an existing gap. Each axis
/// snaps independently to the closest candidate within `tol` logical px.
pub fn snap(r: MonRect, others: &[MonRect], tol: i32) -> (i32, i32) {
    let gs = gaps(others);
    let mut xs: Vec<i32> = Vec::new();
    let mut ys: Vec<i32> = Vec::new();
    for o in others {
        xs.push(o.x); // left-left
        xs.push(o.right() - r.w as i32); // right-right
        xs.push(o.cx() - r.w as i32 / 2); // centre-centre
        ys.push(o.y);
        ys.push(o.bottom() - r.h as i32);
        ys.push(o.cy() - r.h as i32 / 2);
        for &g in &gs {
            xs.push(o.right() + g); // left at gap g right of o
            xs.push(o.x - g - r.w as i32); // right at gap g left of o
            ys.push(o.bottom() + g);
            ys.push(o.y - g - r.h as i32);
        }
    }
    let pick = |cur: i32, cands: &[i32]| -> i32 {
        cands
            .iter()
            .filter(|&&c| (c - cur).abs() <= tol)
            .min_by_key(|&&c| (c - cur).abs())
            .copied()
            .unwrap_or(cur)
    };
    (pick(r.x, &xs), pick(r.y, &ys))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: u32, h: u32) -> MonRect {
        MonRect { x, y, w, h }
    }

    #[test]
    fn logical_size_swaps_on_quarter_turns_and_divides_by_scale() {
        assert_eq!(logical_size(2560, 1600, 1.0, Transform::Normal), (2560, 1600));
        assert_eq!(logical_size(2560, 1600, 1.0, Transform::Rot90), (1600, 2560));
        assert_eq!(logical_size(2560, 1600, 1.0, Transform::Flipped270), (1600, 2560));
        assert_eq!(logical_size(2560, 1600, 2.0, Transform::Normal), (1280, 800));
        assert_eq!(logical_size(1920, 1080, 1.5, Transform::Rot180), (1280, 720));
    }

    #[test]
    fn fit_is_proportional_centred_and_inside_the_box() {
        let mons = [rect(0, 0, 2560, 1600), rect(2560, 0, 1920, 1080)];
        let box_ = Rect::new(234, 72, 592, 200);
        let f = fit(&mons, box_, 12);
        assert_eq!(f.rects.len(), 2);
        // Proportional: the two draws keep the logical width ratio.
        let ratio = f.rects[0].w as f32 / f.rects[1].w as f32;
        assert!((ratio - 2560.0 / 1920.0).abs() < 0.02, "ratio {ratio}");
        for r in &f.rects {
            assert!(r.x >= box_.x && r.right() <= box_.right(), "{r:?} outside box");
            assert!(r.y >= box_.y && r.bottom() <= box_.bottom(), "{r:?} outside box");
        }
        // Adjacent in logic stay adjacent in draw (no gap introduced).
        assert_eq!(f.rects[0].right(), f.rects[1].x);
    }

    #[test]
    fn fit_handles_negative_origins_and_empty() {
        let mons = [rect(-1920, -200, 1920, 1080), rect(0, 0, 2560, 1600)];
        let f = fit(&mons, Rect::new(0, 0, 400, 200), 8);
        assert!(f.rects[0].x < f.rects[1].x, "left monitor stays left");
        assert!(fit(&[], Rect::new(0, 0, 100, 100), 8).rects.is_empty());
    }

    #[test]
    fn snap_aligns_edges_and_centres_within_tolerance() {
        let other = rect(0, 0, 1920, 1080);
        // Left edge near the other's left: snaps flush.
        assert_eq!(snap(rect(6, 300, 1280, 800), &[other], 10), (0, 300));
        // Right edge near the other's right: snaps right-right.
        assert_eq!(snap(rect(644, 300, 1280, 800), &[other], 10).0, 1920 - 1280);
        // Centre near the other's centre: snaps centre-centre.
        let c = snap(rect(322, 142, 1280, 800), &[other], 10);
        assert_eq!(c, (other.cx() - 640, other.cy() - 400));
        // Beyond tolerance: unchanged.
        assert_eq!(snap(rect(60, 300, 1280, 800), &[other], 10), (60, 300));
    }

    #[test]
    fn snap_keeps_an_existing_gap_consistent() {
        // Two monitors flush-gap 100 apart; a third dragged near the same
        // gap to the right of the second snaps to gap 100, not flush.
        let a = rect(0, 0, 1920, 1080);
        let b = rect(2020, 0, 1920, 1080);
        assert!(gaps(&[a, b]).contains(&100));
        let r = rect(4045, 0, 1280, 800); // ~5 past b.right()+100
        let (x, _) = snap(r, &[a, b], 10);
        assert_eq!(x, b.right() + 100);
        // Flush (gap 0) is always a candidate too.
        let r2 = rect(3938, 0, 1280, 800); // ~2 short of b.right()
        assert_eq!(snap(r2, &[a, b], 10).0, b.right());
    }
}
