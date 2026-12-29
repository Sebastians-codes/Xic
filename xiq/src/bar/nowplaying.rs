//! The now-playing droplet panel (Droplet.qml + NpContent.qml), as pure
//! geometry + display list. `app` owns the surface; this module only says
//! where it goes, how big it is, and what to draw at a given unroll.
//!
//! Droplet.qml: a separate window parked at the bar's bottom edge. Opening
//! "unrolls" it downward — a straight leading edge descends (`extH =
//! round(panelH * ext)`) while the top fillets (bending into the bar) and the
//! bottom rounding form as it reaches full extension. Content is revealed
//! top-first because it is clipped to the unrolled height.
//!
//! NpContent.qml: square album art (placeholder ♫ when none), title, artist,
//! a seek bar, and prev / play-pause / next.

use crate::model::Target;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::config as N;
use crate::ui::scene::{Align, HAlign, Item, ScreenEdge, Style};
use crate::services::NowPlaying;

/// Top fillet bending into the bar (Droplet.qml `f`).
pub const F: u32 = 12;
/// Bottom corner rounding (Droplet.qml `br`).
const BR: f32 = 18.0;
/// Vertical padding (Droplet.qml `padV`).
const PAD_V: u32 = 14;
/// Content inset from the body edges (`x: f + 16`, `width: bodyW - 32`).
const PAD_X: u32 = 16;
/// Column spacing (NpContent.qml `spacing`).
const GAP: u32 = 10;
const TEXT_SIZE: f32 = 13.0;
const SEEK_H: u32 = 14;
const TRANSPORT_H: u32 = 24;
const ICON_SMALL: u32 = 16;
const ICON_BIG: u32 = 20;
const ICON_GAP: u32 = 26;

use crate::config::TRACK;

/// Where the panel sits and how big it is, for one output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geom {
    /// Layer-surface left margin (screen-absolute body left minus `F`): where
    /// it is along a bar at the top or the bottom.
    pub margin_left: i32,
    /// How far down the screen it begins, where it comes out of a bar at the
    /// screen's side.
    pub top: i32,
    /// How far past where the bar's panels begin it does: beyond a dock that is
    /// between.
    pub past: u32,
    /// Surface size: body plus a fillet on each side; full panel height.
    pub w: u32,
    pub h: u32,
    pub body_w: u32,
}

impl Geom {
    /// Notch.qml npPanel: body from just inside the bar's left padding to
    /// `2 * filletR` left of the bump.
    pub fn new(screen_w: u32, bar_w: u32, bump_w: u32, line_h: u32) -> Option<Self> {
        let sw = screen_w as i32;
        let left = sw / 2 - bar_w as i32 / 2 + N::PAD_H as i32 + N::FILLET as i32 + 8;
        let right = sw / 2 - bump_w as i32 / 2 - 2 * N::FILLET as i32;
        Self::span(left, right, line_h)
    }

    /// The panel with its body from screen x `left` to `right` (the classic
    /// bars hang it under the song).
    pub fn span(left: i32, right: i32, line_h: u32) -> Option<Self> {
        let body_w = right - left;
        if body_w < 120 {
            return None; // too narrow to be useful
        }
        let body_w = body_w as u32;
        let cw = body_w - 2 * PAD_X;
        let h = PAD_V + cw + GAP + line_h + GAP + line_h + GAP + SEEK_H + GAP + TRANSPORT_H + PAD_V;
        Some(Self { margin_left: left - F as i32, top: 0, past: 0, w: body_w + 2 * F, h, body_w })
    }

    /// Which part of its surface shows, `ext` of the way out of a bar at `at`,
    /// of a panel that is `high` when it is all out: whole pixels, for a crisp
    /// edge.
    pub fn shown(&self, at: ScreenEdge, high: u32, ext: f32) -> Rect {
        let (ext, high) = (ext.clamp(0.0, 1.0), high.min(self.h));
        let out = |whole: u32| (whole as f32 * ext).round() as u32;
        let (w, h) = if at.upright() { (out(self.body_w), high) } else { (self.body_w, out(high)) };
        match at {
            ScreenEdge::Top | ScreenEdge::Left => Rect::new(F, 0, w, h),
            ScreenEdge::Bottom => Rect::new(F, self.h - h, w, h),
            ScreenEdge::Right => Rect::new(F + self.body_w - w, 0, w, h),
        }
    }

    /// Where the panel's top is on its surface: one that comes up from a bar at
    /// the bottom ends with it.
    pub fn sunk(&self, at: ScreenEdge, high: u32) -> u32 {
        if at == ScreenEdge::Bottom { self.h.saturating_sub(high) } else { 0 }
    }
}

/// Fixed content positions inside the panel surface.
struct Layout {
    art: Rect,
    title: Rect,
    artist: Rect,
    seek: Rect,
    prev: Rect,
    play: Rect,
    next: Rect,
}

fn layout(g: &Geom, line_h: u32) -> Layout {
    let cx = F + PAD_X;
    let cw = g.body_w - 2 * PAD_X;
    let mut y = PAD_V;
    let art = Rect::new(cx, y, cw, cw);
    y += cw + GAP;
    let title = Rect::new(cx, y, cw, line_h);
    y += line_h + GAP;
    let artist = Rect::new(cx, y, cw, line_h);
    y += line_h + GAP;
    let seek = Rect::new(cx, y + (SEEK_H - 6) / 2, cw, 6);
    y += SEEK_H + GAP;
    let row_w = ICON_SMALL * 2 + ICON_BIG + ICON_GAP * 2;
    let x0 = cx + cw.saturating_sub(row_w) / 2;
    let small_y = y + (TRANSPORT_H - ICON_SMALL) / 2;
    let big_y = y + (TRANSPORT_H - ICON_BIG) / 2;
    let prev = Rect::new(x0, small_y, ICON_SMALL, ICON_SMALL);
    let play = Rect::new(x0 + ICON_SMALL + ICON_GAP, big_y, ICON_BIG, ICON_BIG);
    let next = Rect::new(play.right() + ICON_GAP, small_y, ICON_SMALL, ICON_SMALL);
    Layout { art, title, artist, seek, prev, play, next }
}

/// Pointer targets: generous areas around the icons; the seek area spans the
/// full row height (the track itself is only 6px).
pub fn hits(g: &Geom, line_h: u32) -> Vec<crate::app::Hit> {
    let l = layout(g, line_h);
    let grow = |r: Rect, p: u32| Rect::new(r.x.saturating_sub(p), r.y.saturating_sub(p), r.w + 2 * p, r.h + 2 * p);
    let seek_area = Rect::new(l.seek.x, l.seek.y.saturating_sub((SEEK_H - 6) / 2 + 2), l.seek.w, SEEK_H + 4);
    vec![
        crate::app::Hit { area: seek_area, track: l.seek, target: Target::Seek },
        crate::app::Hit { area: grow(l.prev, 8), track: l.prev, target: Target::Prev },
        crate::app::Hit { area: grow(l.play, 8), track: l.play, target: Target::PlayPause },
        crate::app::Hit { area: grow(l.next, 8), track: l.next, target: Target::Next },
    ]
}

/// The panel's display list at unroll `ext_h` px. `pos` is the playback
/// position in seconds; `hover` highlights prev/next like NpContent.qml.
/// Side of the album-art square for this geometry (to pre-scale art).
pub fn art_size(g: &Geom) -> u32 {
    g.body_w - 2 * PAD_X
}

#[allow(clippy::too_many_arguments)]
pub fn items(
    g: &Geom,
    np: &NowPlaying,
    pos: f64,
    ext_h: u32,
    hover: Option<Target>,
    art: Option<&std::sync::Arc<Vec<u32>>>,
    fonts: &FontSet,
) -> Vec<Item> {
    let mut out = Vec::new();
    if ext_h == 0 {
        return out;
    }
    let (_, line_h) = fonts.metrics(Family::Sans, TEXT_SIZE);
    let l = layout(g, line_h);

    out.push(Item::Droplet {
        x: F as f32,
        y: 0.0,
        w: g.body_w as f32,
        ext: ext_h as f32,
        fillet: F as f32,
        radius: BR,
        color: N::bar_bg(),
    });

    // Album art, or (none / still loading) the rounded placeholder with a ♫
    // mark — what NpContent shows when there is no art.
    // Any square size (drawn resampled to fit: UI scale, sharing).
    match art.filter(|px| {
        let n = (px.len() as f64).sqrt() as usize;
        n > 0 && n * n == px.len()
    }) {
        Some(px) => out.push(Item::Image { rect: l.art, radius: 12.0, px: px.clone() }),
        None => {
            out.push(Item::Panel { rect: l.art, style: Style::default().bg(TRACK).radius(12.0), tag: None });
            let ns = l.art.w / 4;
            out.push(Item::Icon {
                rect: Rect::new(l.art.x + (l.art.w - ns) / 2, l.art.y + (l.art.h - ns) / 2, ns, ns),
                icon: Icon::Notes,
                color: N::dim(),
            });
        }
    }

    let text = |rect: Rect, s: &str, color| Item::Text {
        rect,
        text: fonts.elide(Family::Sans, s, TEXT_SIZE, rect.w),
        color,
        size: TEXT_SIZE,
        family: Family::Sans,
        tracking: 0.0,
        halign: HAlign::Center,
        valign: Align::Center,
        clip: false,
        tag: None,
    };
    out.push(text(l.title, &np.title, N::fg()));
    out.push(text(l.artist, &np.artist, N::dim()));

    // Seek bar: track, fill, 10px knob at the fill end.
    let frac = if np.length_us > 0 { (pos / (np.length_us as f64 / 1e6)).clamp(0.0, 1.0) } else { 0.0 };
    let fill_w = (l.seek.w as f64 * frac).round() as u32;
    out.push(Item::Panel { rect: l.seek, style: Style::default().bg(TRACK).radius(3.0), tag: None });
    if fill_w > 0 {
        out.push(Item::Panel {
            rect: Rect::new(l.seek.x, l.seek.y, fill_w, l.seek.h),
            style: Style::default().bg(N::accent()).radius(3.0),
            tag: None,
        });
    }
    let kx = (l.seek.x + fill_w).saturating_sub(5).max(l.seek.x.saturating_sub(5));
    out.push(Item::Panel {
        rect: Rect::new(kx, l.seek.y.saturating_sub(2), 10, 10),
        style: Style::default().bg(N::accent()).radius(5.0),
        tag: None,
    });

    // Transport: prev/next dim until hovered; play/pause always bright.
    let dim = |t| if hover == Some(t) { N::fg() } else { N::dim() };
    out.push(Item::Icon { rect: l.prev, icon: Icon::Prev, color: dim(Target::Prev) });
    out.push(Item::Icon {
        rect: l.play,
        icon: if np.playing { Icon::Pause } else { Icon::Play },
        color: N::fg(),
    });
    out.push(Item::Icon { rect: l.next, icon: Icon::Next, color: dim(Target::Next) });
    out
}

/// Repaint `clip` of a droplet panel: clear it, then draw the items, but
/// only where it is out (`shown`) — content is cut at the edge that moves
/// (Droplet.qml `clip: true`) and nothing beyond it is drawn at all, so early
/// frames of the roll (and partial redraws) are cheap.
pub fn draw(b: &mut crate::ui::render::fb::Buf, items: &[Item], shown: Rect, clip: Rect, fonts: &FontSet) {
    b.clipped(clip).fill(0);
    let visible = Rect::intersect(clip, shown);
    if visible.w == 0 || visible.h == 0 {
        return;
    }
    crate::ui::scene::CpuRenderer::new(fonts).render(items, &mut b.clipped(visible));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geom_matches_notch_qml_on_1080p() {
        // barW 1050, bump ~103: left = 960-525+20+12+8 = 475,
        // right = 960-51-24 = 885 -> body 410.
        let g = Geom::new(1920, 1050, 103, 18).unwrap();
        assert_eq!(g.body_w, 410);
        assert_eq!(g.margin_left, 475 - 12);
        assert_eq!(g.w, 410 + 24);
        // art is square at the content width
        assert_eq!(g.h, 14 + 378 + 10 + 18 + 10 + 18 + 10 + 14 + 10 + 24 + 14);
    }

    #[test]
    fn too_narrow_gives_none() {
        assert!(Geom::new(400, 380, 103, 18).is_none());
    }

    /// Out of the bar's side of it, and never beyond its body.
    #[test]
    fn a_panel_comes_out_of_the_bar_s_edge() {
        let g = Geom { margin_left: 0, top: 0, past: 0, w: 400 + 2 * F, h: 500, body_w: 400 };
        for at in [ScreenEdge::Top, ScreenEdge::Bottom, ScreenEdge::Left, ScreenEdge::Right] {
            let shown = |ext| g.shown(at, 300, ext);
            let all = Rect::new(F, g.sunk(at, 300), 400, 300);
            assert_eq!((shown(1.0), shown(9.0)), (all, all), "{at:?}");
            let none = shown(0.0);
            assert_eq!(none.w * none.h, 0, "{at:?}");
            let half = shown(0.5);
            assert_eq!(half.w * half.h * 2, all.w * all.h, "{at:?}");
            // The side at the bar stays where it is.
            let side = |r: Rect| match at {
                ScreenEdge::Top => r.y,
                ScreenEdge::Bottom => r.bottom(),
                ScreenEdge::Left => r.x,
                ScreenEdge::Right => r.right(),
            };
            assert_eq!((side(half), side(none)), (side(all), side(all)), "{at:?}");
        }
    }

    #[test]
    fn transport_hits_are_ordered_and_disjoint() {
        let g = Geom::new(1920, 1050, 103, 18).unwrap();
        let h = hits(&g, 18);
        let (p, pp, n) = (h[1].track, h[2].track, h[3].track);
        assert!(p.right() < pp.x && pp.right() < n.x);
        assert_eq!(h[0].target, Target::Seek);
    }
}
