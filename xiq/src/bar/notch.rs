//! The bar itself: notch geometry, the scene (builder DSL), the sliding
//! workspace indicator, the now-playing droplet shape, hit targets.

use crate::app::Hit;
use crate::config as N;
use crate::model::{BarModel, Target};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, Column, HAlign, Node, Notch, Pad, Panel, Row, Stack, Text};

/// Notch geometry for one output, mirroring Notch.qml:
/// `barW = min(screen-20, 1000) * 1.05`,
/// `sideF = min(12, max(0, floor((screen-barW)/2) - shadowPad))`,
/// window width = `barW + 2 * (sideF + shadowPad)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub bar_w: u32,
    pub side_f: u32,
    pub win_w: u32,
}

impl Geom {
    pub fn for_screen(screen_w: u32) -> Self {
        let base = screen_w.saturating_sub(20).min(N::BAR_W_MAX);
        let bar_w = ((base as f32 * 1.05).round() as u32).min(screen_w).max(1);
        let room = (screen_w as i64 - bar_w as i64) / 2 - N::SHADOW_PAD as i64;
        let side_f = room.clamp(0, N::SIDE_F as i64) as u32;
        let win_w = (bar_w + 2 * (side_f + N::SHADOW_PAD)).min(screen_w);
        Self { bar_w, side_f, win_w }
    }
}

/// Per-workspace animation (Notch.qml wsCell): the active pill's width
/// (220 ms OutCubic) and the hover tint (160 ms ColorAnimation).
#[derive(Clone, Copy, Debug)]
pub struct WsAnim {
    pub active: crate::ui::anim::Tween,
    pub hover: crate::ui::anim::Tween,
}

impl WsAnim {
    pub(crate) fn new(active: bool) -> Self {
        Self {
            active: crate::ui::anim::Tween::out_cubic(active as u8 as f32, N::WS_WIDTH_S),
            hover: crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S),
        }
    }
}

/// Settle tolerance for pixel-valued springs (well below what AA can show).
pub(crate) const PX_EPS: f32 = 0.02;

// Workspace indicator: the edge on the side it travels toward springs there
// fast, the opposite edge trails, so the pill stretches across the gap and
// then contracts into place (stiffnesses in `config`).
use crate::config::{IND_LEAD_K, IND_TRAIL_K};

/// The sliding active-workspace indicator for one output: its left and
/// right edges, relative to the start of the dot row, each on its own
/// critically damped spring.
#[derive(Clone, Copy, Debug)]
pub struct Indicator {
    pub left: crate::ui::anim::Anim,
    pub right: crate::ui::anim::Anim,
}

impl Indicator {
    pub(crate) fn at(l: f32, r: f32) -> Self {
        Self {
            left: crate::ui::anim::Anim::spring(l, IND_LEAD_K, 1.0).with_eps(PX_EPS),
            right: crate::ui::anim::Anim::spring(r, IND_LEAD_K, 1.0).with_eps(PX_EPS),
        }
    }

    /// Retarget; the edge facing the direction of travel leads.
    pub(crate) fn to(&mut self, l: f32, r: f32) {
        if l == self.left.target() && r == self.right.target() {
            return;
        }
        let moving_right = l > self.left.target();
        let (lk, rk) = if moving_right { (IND_TRAIL_K, IND_LEAD_K) } else { (IND_LEAD_K, IND_TRAIL_K) };
        self.left.set_stiffness(lk);
        self.right.set_stiffness(rk);
        self.left.to(l);
        self.right.to(r);
    }

    pub(crate) fn step(&mut self, dt: f32) -> bool {
        // Both must step (no short-circuit).
        self.left.step(dt) | self.right.step(dt)
    }

    pub(crate) fn is_active(&self) -> bool {
        self.left.is_active() || self.right.is_active()
    }
}

/// Where the active workspace's slot ends up, relative to the start of the
/// dot row, once the width animations settle: (left, right) in px.
pub(crate) fn indicator_target(model: &BarModel, output: &str) -> Option<(f32, f32)> {
    let mut x = 0.0;
    for ws in model.comp.on_output_named(output) {
        let w = if ws.active { N::WS_ACTIVE } else { N::WS_DOT } as f32;
        if ws.active {
            return Some((x, x + w));
        }
        x += w + N::WS_GAP as f32;
    }
    None
}

/// Animated values the bar is drawn with (vs. the model's targets).
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// Bar content opacity: follows the reveal (Notch.qml `opacity: reveal`).
    pub alpha: f32,
    pub ws: &'a std::collections::HashMap<i64, WsAnim>,
    /// Displayed level fills (160 ms OutCubic toward the model values).
    pub vol: f32,
    pub bright: f32,
    /// 0 = normal fill color, 1 = muted red (160 ms ColorAnimation).
    pub mute: f32,
    /// 0 = normal brightness fill, 1 = night light on (warm tint).
    pub night: f32,
    /// Sys dot: 0 = resting dot, 1 = white (hovered or its panel open).
    pub sys: f32,
}

/// Bump width: clock text + horizontal padding (Notch.qml `bumpW`).
pub(crate) fn bump_width(model: &BarModel, bar_w: u32, fonts: &FontSet) -> u32 {
    let clock_w = fonts.measure(Family::Mono, &model.clock, N::CLOCK_SIZE, 0.0);
    (clock_w + recorded_w(model, fonts) + N::PAD_H * 2).min(bar_w)
}

/// The red dot, and how far it keeps from what is beside it.
pub(crate) const REC_DOT: u32 = 10;
pub(crate) const REC_GAP: u32 = 7;
const REC_SIZE: f32 = 13.0;
/// More than the clock's pill is wide.
const STOP_W: u32 = 260;

/// How much wider the clock is for the red dot and the time beside it.
pub(crate) fn recorded_w(model: &BarModel, fonts: &FontSet) -> u32 {
    let told = model.recording.as_ref();
    told.map_or(0, |t| REC_GAP * 3 + REC_DOT + fonts.measure(Family::Mono, t, REC_SIZE, 0.0))
}

/// The now-playing droplet (Notch.qml `dropBox`), appended on top of the
/// laid-out bar. Geometry in surface coordinates *before* the reveal slide:
///
/// - `ext = dropH * dropReveal` — how far the pill has rolled out.
/// - hanging (bar collapsed): top edge at `barH - dropH + ext`; after the slide
///   pushes the bar up by `barH`, that is the screen top, so the pill hangs
///   from the screen edge beside the bump.
/// - open bar: it rides up to `(barH - dropH) / 2`, i.e. retracts into the bar
///   body (same color), leaving just the song text inline in the bar. The
///   drawn shape stays attached to the bar's bottom edge throughout (see
///   below), so its curves meet the bar at every step of the way.
/// - x: right edge sits `2 * filletR` left of the bump.
///
/// Everything is snapped to whole pixels *in screen space* (after the
/// slide): the bar itself slides by whole pixels, so a sub-pixel droplet
/// would wobble against it while the bar opens.
///
/// Returns the hover zone for the now-playing panel (the pill's rect in the
/// fully open bar), or `None` when no droplet is shown.
#[allow(clippy::too_many_arguments)]
pub(crate) fn droplet_items(
    items: &mut Vec<crate::ui::scene::Item>,
    song: &str,
    surf_w: u32,
    bump_w: u32,
    reveal: f32,
    slide: u32,
    drop_reveal: f32,
    drop_w: f32,
) -> Option<Rect> {
    let (x, pill_top, y_open) = hang(items, surf_w, bump_w, reveal, slide, drop_reveal, drop_w, DropAt::LeftOfClock)?;
    let drop_w = drop_w.round();
    let dr = drop_reveal.clamp(0.0, 1.0);
    // The text rides inside the (whole) pill and fades in over the first half
    // of the roll; clipped to the pill's box.
    // (Scales the text colour's own alpha: a frosted one stays frosted.)
    let mut color = N::fg();
    color[3] = ((dr * 2.0).min(1.0) * color[3] as f32) as u8;
    let rect = Rect::new(x as u32, pill_top as u32, drop_w as u32, N::DROP_H);
    items.push(crate::ui::scene::Item::Text {
        rect,
        text: song.to_string(),
        color,
        size: N::DROP_SIZE,
        family: Family::Mono,
        tracking: 0.0,
        halign: HAlign::Center,
        valign: Align::Center,
        clip: true,
        tag: None,
    });
    Some(Rect::new(x as u32, y_open.round() as u32, drop_w as u32, N::DROP_H))
}

/// One workspace dot in the workspaces droplet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WsDot {
    pub active: bool,
    /// Its width animation (0 dot … 1 active), the bar's own.
    pub act: f32,
    pub occupied: bool,
    pub urgent: bool,
}

// The bar's own dot sizes, so the droplet can ride the bar's animations.
const WSD_DOT: f32 = N::WS_DOT as f32;
const WSD_ACTIVE: f32 = N::WS_ACTIVE as f32;
const WSD_GAP: f32 = N::WS_GAP as f32;
const WSD_PAD: f32 = 16.0;

/// The workspaces droplet's width for these dots.
pub fn ws_droplet_w(dots: &[WsDot]) -> f32 {
    let n = dots.len().max(1) as f32;
    let active = dots.iter().filter(|d| d.active).count() as f32;
    2.0 * WSD_PAD + (n - active) * WSD_DOT + active * WSD_ACTIVE + (n - 1.0) * WSD_GAP
}

/// Where a droplet hangs off the bar's bottom edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)] // each is a place by the clock
pub enum DropAt {
    /// Left of the clock pill (the song).
    LeftOfClock,
    /// Right of the clock pill, mirroring the song (the workspace dots).
    RightOfClock,
    /// In the pill's place, starting where it would (no clock pill).
    InClock,
}

/// The workspaces droplet: this output's dots in a droplet of their own,
/// right of the clock pill (or in its place without one). It rolls up into
/// the bar as the bar opens, like the song droplet, the dots fading as they
/// go (the open bar has its own).
#[allow(clippy::too_many_arguments)]
pub(crate) fn ws_droplet_items(
    items: &mut Vec<crate::ui::scene::Item>,
    dots: &[WsDot],
    surf_w: u32,
    bump_w: u32,
    reveal: f32,
    slide: u32,
    ws_reveal: f32,
    anchor: DropAt,
    ind: Option<(f32, f32)>,
) {
    if dots.is_empty() {
        return;
    }
    let w = ws_droplet_w(dots).round();
    let Some((x, pill_top, _)) = hang(items, surf_w, bump_w, reveal, slide, ws_reveal, w, anchor) else { return };
    let fade = (ws_reveal.clamp(0.0, 1.0) * 2.0).min(1.0) * (1.0 - reveal.clamp(0.0, 1.0));
    let cy = pill_top + N::DROP_H as f32 / 2.0;
    ws_dot_row(items, dots, x + WSD_PAD, cy, x + w, fade, ind);
}

/// As in the bar: dim dots growing / shrinking with their width animations,
/// and the accent pill sliding between them on top (`ind`, the bar's
/// indicator, from the row's start). Only what fits before `end`.
fn ws_dot_row(items: &mut Vec<crate::ui::scene::Item>, dots: &[WsDot], row: f32, cy: f32, end: f32, fade: f32, ind: Option<(f32, f32)>) {
    let mut cx = row;
    for d in dots {
        let dw = (WSD_DOT + (WSD_ACTIVE - WSD_DOT) * d.act).round();
        if cx + dw > end {
            break; // folding away: only what still fits
        }
        let c = if d.urgent {
            N::ERROR
        } else if d.occupied {
            N::dim()
        } else {
            N::dot()
        };
        let mut color = c;
        color[3] = (color[3] as f32 * fade) as u8;
        items.push(crate::ui::scene::Item::Pill { x: cx, y: cy - WSD_DOT / 2.0, w: dw, h: WSD_DOT, color });
        cx += dw + WSD_GAP;
    }
    let ind = ind.or_else(|| {
        // (No indicator yet: the active slot, still.)
        let mut l = 0.0;
        for d in dots {
            if d.active {
                return Some((l, l + WSD_ACTIVE));
            }
            l += WSD_DOT + WSD_GAP;
        }
        None
    });
    if let Some((l, r)) = ind.filter(|(_, r)| row + r <= end) {
        let mut color = N::accent();
        color[3] = (color[3] as f32 * fade) as u8;
        items.push(crate::ui::scene::Item::Pill { x: row + l, y: cy - WSD_DOT / 2.0, w: (r - l).max(WSD_DOT), h: WSD_DOT, color });
    }
}

/// The droplet shape hanging off the bar's bottom edge at `anchor`:
/// pushes it and returns (x, pill top, its y when open), or `None` while
/// it's up / there's no room.
fn hang(items: &mut Vec<crate::ui::scene::Item>, surf_w: u32, bump_w: u32, reveal: f32, slide: u32, drop_reveal: f32, drop_w: f32, anchor: DropAt) -> Option<(f32, f32, f32)> {
    let dr = drop_reveal.clamp(0.0, 1.0);
    if dr < 0.001 {
        return None;
    }
    let (bar_h, drop_h) = (N::BAR_H as f32, N::DROP_H as f32);
    let ext = (drop_h * dr).round();
    let y_hang = bar_h - drop_h + ext;
    let y_open = (bar_h - drop_h) / 2.0;
    let r = reveal.clamp(0.0, 1.0);
    // Exact (unrounded) pill top relative to the bar, before the slide.
    let y_exact = y_hang + (y_open - y_hang) * r;
    let y_screen = (y_exact - (1.0 - r) * bar_h).round();
    let y = y_screen + slide as f32;
    let drop_w = drop_w.round();
    // Two quarter fillets (2·FILLET) from the pill's edge, so a droplet
    // beside it meets it in a clean half circle; or in the pill's place.
    let (mid, half, gap) = (surf_w as f32 / 2.0, bump_w as f32 / 2.0, 2.0 * N::FILLET as f32);
    let x = match anchor {
        DropAt::LeftOfClock => mid - half - gap - drop_w,
        DropAt::RightOfClock => mid + half + gap,
        DropAt::InClock => mid - half,
    }
    .round();
    if x < 0.0 {
        return None; // no room (very narrow output)
    }
    // The pill keeps its real shape (dropH tall, rounded bottom) and is only
    // ever seen below the bar's bottom edge (`bar_h` before the slide; the
    // screen top while collapsed): as it rides up into the bar it slides
    // behind that edge, its rounded bottom tapering into a thin lens, with
    // fillets tangent to the edge and its sides/corners — smooth curves into
    // the bar on every frame. The hanging depth is *not* rounded, so the last
    // sliver fades out through anti-aliasing instead of popping from a hard
    // 1px strip to nothing. (The bar edge itself is on a whole pixel, so
    // nothing wobbles.)
    let hang_h = y_exact + ext - bar_h;
    if hang_h > 0.0 {
        items.push(crate::ui::scene::Item::Hang {
            x,
            edge: bar_h,
            w: drop_w,
            h: hang_h,
            pill_h: drop_h,
            radius: N::DROP_R as f32,
            fillet: N::DROP_F as f32,
            color: N::bar_bg(),
        });
    }
    let pill_top = (y + ext - drop_h).max(0.0);
    Some((x, pill_top, y_open))
}

/// Pointer targets from a laid-out frame. The dots and tracks are only 6px
/// tall, so each input area spans the full bar height and half the gap on
/// either side (sliders: a few px past each end, so 0% and 100% are easy).
pub(crate) fn hit_targets(items: &[crate::ui::scene::Item]) -> Vec<Hit> {
    items
        .iter()
        .filter_map(|it| match it {
            crate::ui::scene::Item::Panel { rect, tag: Some(target), .. }
            | crate::ui::scene::Item::Text { rect, tag: Some(target), .. } => {
                let pad = match target {
                    Target::Workspace(_) => N::WS_GAP / 2,
                    Target::Date => 12,
                    _ => N::LVL_GAP / 2,
                };
                // The clock bump is its own (taller) area.
                let area = if matches!(target, Target::Clock | Target::Recording) {
                    *rect
                } else {
                    Rect::new(rect.x.saturating_sub(pad), 0, rect.w + pad * 2, N::BAR_H)
                };
                Some(Hit { area, track: *rect, target: *target })
            }
            _ => None,
        })
        .collect()
}

/// Two rects `[x, y, w, h]` (bar body, bump) in surface coordinates after the
/// reveal slide, clipped to the surface top. Both are horizontally centered,
/// matching how the scene lays them out.
pub(crate) fn input_key(surf_w: u32, bar_w: u32, bump_w: u32, slide: u32) -> [i32; 8] {
    let (sw, bw, pw) = (surf_w as i32, bar_w as i32, bump_w as i32);
    let (bar_h, bump_h, s) = (N::BAR_H as i32, N::BUMP_H as i32, slide as i32);
    let bar_vis = (bar_h - s).max(0);
    let bump_y = bar_h - s;
    [(sw - bw) / 2, 0, bw, bar_vis, (sw - pw) / 2, bump_y.max(0), pw, bump_h + bump_y.min(0)]
}

/// The notch bar in the builder DSL. One SDF silhouette (rounded bar smooth-
/// unioned with the clock bump, concave fillet at the join, concave flares
/// into the screen top) sits behind; content is laid on top, centered.
/// `slide` = rows of the bar currently pushed off the top of the screen: the
/// silhouette's top edge (with its concave flares into the screen edge) is
/// drawn right there, so the visible part of the bar always meets the screen
/// with proper curves while it slides away.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notch_scene(
    model: &BarModel,
    look: &Look,
    output: &str,
    pill_w: u32,
    bump_w: u32,
    side_f: u32,
    slide: u32,
    clock_out: bool,
) -> Node {
    // The clock is out on the desktop: no bump at all (and no fillets
    // flaring into one) — the bar's bottom edge runs straight.
    let (bump_h, fillet) = if clock_out { (0, 0.0) } else { (N::BUMP_H, N::FILLET as f32) };
    Stack::new()
        // background: the smooth notch shape
        .child(
            Notch::new(pill_w, bump_w, N::BAR_H, bump_h)
                .radius(N::WIN_R as f32)
                .fillet(fillet)
                .side(side_f as f32)
                .top_inset(slide)
                .color(N::bar_bg()),
        )
        // content: bar row on top, clock in the bump
        .child(
            Column::new()
                .align(Align::Center)
                .child(centered(pill_area(model, look, output, pill_w)))
                .child(centered(if clock_out { Panel::new().size(bump_w, 0).into() } else { bump_area(model, bump_w) })),
        )
        .into()
}

/// Wrap a fixed-width node in a `Row` with spacers so it centers in the area
/// the parent hands it (the full surface width).
pub(crate) fn centered(node: Node) -> Node {
    Row::new().spacer().child(node).spacer().into()
}

/// The bar content region: a transparent sizing panel fixes the width so the
/// left/center/right clusters hug the pill edges. The visible background comes
/// from the `Notch` silhouette, not here.
pub(crate) fn pill_area(model: &BarModel, look: &Look, output: &str, pill_w: u32) -> Node {
    Stack::new()
        .child(Panel::new().size(pill_w, N::BAR_H))
        .child(Pad::new(pill_content(model, look, output)).xh(N::PAD_H, 0))
        .into()
}

/// The bump's clock text, centered in a transparent sizing panel.
pub(crate) fn bump_area(model: &BarModel, bump_w: u32) -> Node {
    if let Some(told) = &model.recording {
        return recorded_area(&model.clock, told, bump_w);
    }
    let clock = &model.clock;
    Stack::new()
        .child(Panel::new().size(bump_w, N::BUMP_H).tag(Target::Clock))
        .child({
            // Notch.qml nudges the clock 2px above the bump's center.
            let mut p = Pad::new(
                Text::new(clock.to_string())
                    .family(Family::Mono)
                    .size(N::CLOCK_SIZE)
                    .color(N::fg())
                    .halign(HAlign::Center)
                    .valign(Align::Center),
            );
            p.insets.b = 4;
            p
        })
        .into()
}

/// The clock with what is recorded beside it, all of which ends that.
fn recorded_area(clock: &str, told: &str, bump_w: u32) -> Node {
    let text = |t: &str, size: f32, color| Text::new(t.to_string()).family(Family::Mono).size(size).color(color).valign(Align::Center);
    let dot = Panel::new().size(REC_DOT, REC_DOT).bg(N::RECORDING).radius(REC_DOT as f32 / 2.0);
    let row = Row::new()
        .gap(REC_GAP)
        .align(Align::Center)
        .spacer()
        .child(text(clock, N::CLOCK_SIZE, N::fg()))
        .child(Panel::new().size(0, 1))
        .child(dot)
        .child(text(told, REC_SIZE, N::fg()))
        .spacer();
    let mut inner = Pad::new(row);
    inner.insets.b = 4;
    Stack::new().child(Panel::new().size(bump_w, N::BUMP_H).tag(Target::Recording)).child(inner).into()
}

/// Left: this output's workspace dots; center: date; right: levels + dot.
/// Overlaid in the pill via `Stack` so each hugs its own edge — mirroring the
/// QML's independent anchoring. (Notch.qml shows no window title.)
pub(crate) fn pill_content(model: &BarModel, look: &Look, output: &str) -> Node {
    Stack::new()
        .child(Row::new().align(Align::Center).child(ws_dots(model, look, output)).spacer())
        .child(center_date(model, look))
        .child(right_cluster(model, look))
        .into()
}

/// Mix two plain RGBA colors (`t` = 0 -> `a`, 1 -> `b`).
pub(crate) fn mix(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Scale a color's alpha by `a` (content fading with the reveal).
pub(crate) fn fade(mut c: [u8; 4], a: f32) -> [u8; 4] {
    c[3] = (c[3] as f32 * a.clamp(0.0, 1.0)).round() as u8;
    c
}

/// One dot per workspace on `output`: the active one is a wide pill, urgent
/// ones are red. Each dot is tagged with its workspace id for clicks.
/// Slot widths and the hover tint animate (`look.ws`). Slots are always
/// drawn dim: the bright active pill is the sliding indicator drawn on top
/// (see `render_bar`), so a switch reads as one pill travelling across.
pub(crate) fn ws_dots(model: &BarModel, look: &Look, output: &str) -> Node {
    let mut row = Row::new().gap(N::WS_GAP).align(Align::Center);
    for ws in model.comp.on_output_named(output) {
        let (act, hov) = look
            .ws
            .get(&ws.id)
            .map(|a| (a.active.value(), a.hover.value()))
            .unwrap_or((ws.active as u8 as f32, 0.0));
        let width = (N::WS_DOT as f32 + (N::WS_ACTIVE - N::WS_DOT) as f32 * act).round() as u32;
        let color = if ws.urgent { N::ERROR } else { mix(N::dot(), N::HOVER, hov) };
        let color = fade(color, look.alpha);
        row = row.child(
            Panel::new()
                .size(width, N::WS_H)
                .bg(color)
                .radius((N::WS_H / 2) as f32)
                .tag(Target::Workspace(ws.id)),
        );
    }
    row.into()
}

pub(crate) fn center_date(model: &BarModel, look: &Look) -> Node {
    if model.recording.is_some() {
        // Where the closed bar has the red dot: it is still under a pointer
        // that opened the bar on its way there.
        let stop = Text::new("Stop recording".to_string()).family(Family::Sans).size(N::DATE_SIZE);
        let stop = stop.color(fade(N::fg(), look.alpha)).halign(HAlign::Center).valign(Align::Center);
        return centered(Stack::new().child(Panel::new().size(STOP_W, N::BAR_H).tag(Target::Recording)).child(stop).into());
    }
    let mut date = Text::new(model.date.clone())
        .family(Family::Sans)
        .size(N::DATE_SIZE)
        .tracking(N::DATE_TRACK)
        .color(fade(N::dim(), look.alpha));
    if N::CALENDAR {
        date = date.tag(Target::Date); // hovering it opens the calendar
    }
    Row::new().spacer().child(date).spacer().into()
}

pub(crate) fn right_cluster(model: &BarModel, look: &Look) -> Node {
    let a = look.alpha;
    let mut row = Row::new().gap(N::LVL_GAP).align(Align::Center).spacer();
    // Muted keeps the level visible but turns it red (so "muted" and "0%"
    // look different), as in Notch.qml; the color change fades.
    let vol_fill = fade(mix(N::accent(), N::ERROR, look.mute), a);
    row = row.child(level(look.vol, vol_fill, fade(N::dot(), a), Target::Volume));
    if model.has_backlight {
        // Night light on tints the brightness level warm.
        let fill = fade(mix(N::accent(), N::NIGHT_TINT, look.night), a);
        row = row.child(level(look.bright, fill, fade(N::dot(), a), Target::Brightness));
    }
    row = row.child(
        Panel::new()
            .size(N::SYS_DOT, N::SYS_DOT)
            .bg(fade(mix(N::dot(), N::accent(), look.sys), a))
            .radius((N::SYS_DOT / 2) as f32)
            .tag(Target::SysDot), // hovering it opens the sys panel
    );
    row.into()
}

/// A level slider: translucent track with a solid fill of `frac` width,
/// left-aligned; the track is the pointer target for `target`.
pub(crate) fn level(frac: f32, fill: [u8; 4], track: [u8; 4], target: Target) -> Node {
    let frac = frac.clamp(0.0, 1.0);
    let fillw = ((N::LVL_W as f32 * frac) as u32).min(N::LVL_W);
    Stack::new()
        // The track carries the tag: its rect is the slider's 0..100% span.
        .child(
            Row::new()
                .child(Panel::new().size(N::LVL_W, N::WS_H).bg(track).radius((N::WS_H / 2) as f32).tag(target))
                .spacer(),
        )
        .child(Row::new().child(Panel::new().size(fillw, N::WS_H).bg(fill).radius((N::WS_H / 2) as f32)).spacer())
        .into()
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geom_matches_notch_qml() {
        let g = Geom::for_screen(1920);
        assert_eq!(g.bar_w, 1050); // min(1900, 1000) * 1.05
        assert_eq!(g.side_f, 12);
        assert_eq!(g.win_w, 1050 + 2 * 22);
    }

    #[test]
    fn geom_clamps_on_narrow_screens() {
        let g = Geom::for_screen(800);
        assert!(g.win_w <= 800 && g.bar_w <= 800);
        assert_eq!(g.side_f, 0);
    }

    #[test]
    fn the_red_dot_ends_the_recording_with_the_bar_closed_or_open() {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let mut model = BarModel { clock: "11:15".into(), ..BarModel::default() };
        let plain = bump_width(&model, 1050, &fonts);
        model.recording = Some("1:02:07".into());
        let bump_w = bump_width(&model, 1050, &fonts);
        assert!(plain < bump_w && bump_w <= STOP_W);
        let ws = std::collections::HashMap::new();
        for (alpha, slide) in [(0.0, N::BAR_H), (1.0, 0)] {
            let look = Look { alpha, ws: &ws, vol: 0.0, bright: 0.0, mute: 0.0, night: 0.0, sys: 0.0 };
            let root = notch_scene(&model, &look, "A", 1050, bump_w, 12, slide, false);
            let items = crate::ui::scene::layout(&root, 1094, N::SURFACE_H, &fonts);
            let hits = hit_targets(&items);
            // Over all of the closed bar's pill, wherever the bar is.
            for x in [547 - bump_w / 2 + 1, 547, 547 + bump_w / 2 - 1] {
                let hit = hits.iter().find(|h| x >= h.area.x && x < h.area.right() && 12 >= h.area.y && 12 < h.area.bottom());
                assert_eq!(hit.map(|h| h.target), Some(Target::Recording), "{x} {slide}");
            }
        }
    }

    #[test]
    fn level_tracks_are_hit_targets_with_track_rect() {
        let root: Node = Row::new().child(level(0.3, N::fg(), N::dot(), Target::Volume)).into();
        let fonts = crate::ui::render::font::FontSet::new(
            crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).or_else(|_| crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[2])).unwrap(),
            crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).or_else(|_| crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[2])).unwrap(),
        );
        let items = crate::ui::scene::layout(&root, 200, N::BAR_H, &fonts);
        let hits = hit_targets(&items);
        assert_eq!(hits.len(), 1, "only the track is tagged, not the fill");
        assert_eq!(hits[0].target, Target::Volume);
        assert_eq!(hits[0].track.w, N::LVL_W);
        assert_eq!(hits[0].area.h, N::BAR_H, "input spans the bar height");
    }

    #[test]
    fn droplet_moves_in_whole_screen_pixels_monotonically() {
        // While the bar opens, the pill's top edge on screen (y - slide) must
        // be integral and never step backwards (that was the jitter).
        let mut last = f32::MIN;
        for i in 0..=100 {
            let reveal = i as f32 / 100.0;
            let slide = ((1.0 - reveal) * N::BAR_H as f32).round() as u32;
            let mut items = Vec::new();
            droplet_items(&mut items, "song", 1094, 103, reveal, slide, 1.0, 120.0);
            // The moving part is the song text (the shape stays on the bar edge).
            let Some(crate::ui::scene::Item::Text { rect, .. }) =
                items.iter().find(|it| matches!(it, crate::ui::scene::Item::Text { .. }))
            else {
                panic!()
            };
            let screen = rect.y as f32 - slide as f32;
            assert!(rect.h <= N::DROP_H, "never extends past its height");
            assert!(screen >= last, "stepped back at reveal {reveal}: {screen} < {last}");
            last = screen;
        }
    }

    #[test]
    fn indicator_stretches_toward_target_then_lands() {
        // Active slot moves from (0,22) to (56,78): 4 dots to the right.
        let mut ind = Indicator::at(0.0, 22.0);
        ind.to(56.0, 78.0);
        let mut max_w: f32 = 0.0;
        for _ in 0..90 {
            ind.step(1.0 / 60.0);
            let (l, r) = (ind.left.value(), ind.right.value());
            assert!(r - l >= 22.0 - 0.01, "never squashes below its size");
            max_w = max_w.max(r - l);
        }
        assert!(max_w > 35.0, "the leading edge runs ahead: stretched to {max_w}");
        assert!((ind.left.value() - 56.0).abs() < 0.01 && (ind.right.value() - 78.0).abs() < 0.01);
        assert!(!ind.is_active(), "settles");

        // Going back left: now the left edge leads.
        ind.to(0.0, 22.0);
        ind.step(1.0 / 60.0);
        let moved_l = 56.0 - ind.left.value();
        let moved_r = 78.0 - ind.right.value();
        assert!(moved_l > moved_r, "left edge leads when moving left: {moved_l} vs {moved_r}");
    }

    #[test]
    fn indicator_target_follows_final_layout() {
        use crate::services::compositor::{CompState, Workspace};
        let ws = |id, active| Workspace { id, idx: id, name: id.to_string(), output: "A".into(), active, urgent: false };
        let mut m = BarModel::default();
        m.set_comp(&CompState { workspaces: vec![ws(1, false), ws(2, false), ws(3, true)], title: String::new(), ..Default::default() });
        // two dots (6 + gap 8 each) then the 22px active slot
        assert_eq!(indicator_target(&m, "A"), Some((28.0, 50.0)));
        assert_eq!(indicator_target(&m, "B"), None);
    }

    #[test]
    fn droplet_stays_attached_to_the_bar_edge_while_retracting() {
        let mut last_ext = f32::MAX;
        let mut gone = false;
        for i in 0..=100 {
            let reveal = i as f32 / 100.0;
            let slide = ((1.0 - reveal) * N::BAR_H as f32).round() as u32;
            let mut items = Vec::new();
            droplet_items(&mut items, "song", 1094, 103, reveal, slide, 1.0, 120.0);
            let shape = items.iter().find_map(|it| match it {
                crate::ui::scene::Item::Hang { edge, h, .. } => Some((*edge, *h)),
                _ => None,
            });
            match shape {
                Some((edge, h)) => {
                    assert!(!gone, "reappeared at reveal {reveal}");
                    assert_eq!(edge, N::BAR_H as f32, "hangs from the bar's bottom edge at reveal {reveal}");
                    assert!(h <= last_ext, "hanging part only shrinks: {h} > {last_ext}");
                    last_ext = h;
                }
                None => gone = true,
            }
            // The text keeps riding up into the bar.
            assert!(items.iter().any(|it| matches!(it, crate::ui::scene::Item::Text { .. })));
        }
        assert!(gone, "fully inside the bar once open");
    }

    #[test]
    fn sliding_bar_is_trimmed_to_its_visible_rows() {
        let model = BarModel::default();
        let ws = std::collections::HashMap::new();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.0, bright: 0.0, mute: 0.0, night: 0.0, sys: 0.0 };
        let fonts = crate::ui::render::font::FontSet::new(
            crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).unwrap(),
            crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).unwrap(),
        );
        for slide in [0, 10, 30, N::BAR_H] {
            let root = notch_scene(&model, &look, "A", 1050, 103, 12, slide, false);
            let items = crate::ui::scene::layout(&root, 1094, N::SURFACE_H, &fonts);
            let Some(crate::ui::scene::Item::Notch { bar, bump, .. }) = items.first() else { panic!() };
            assert_eq!(bar.y, slide, "top edge sits on the screen edge after the slide");
            assert_eq!(bar.bottom(), N::BAR_H, "bottom edge never moves");
            assert_eq!(bump.y, N::BAR_H, "bump hangs from the bar's bottom");
        }
    }

    #[test]
    fn clock_out_bar_has_no_bump_or_slivers() {
        let model = BarModel { clock: "21:30".into(), ..Default::default() };
        let ws = std::collections::HashMap::new();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.0, bright: 0.0, mute: 0.0, night: 0.0, sys: 0.0 };
        let p = || crate::ui::render::font::Painter::new(crate::config::MONO_FONTS[0]).unwrap();
        let fonts = crate::ui::render::font::FontSet::new(p(), p());
        let (w, h) = (1094, N::SURFACE_H);
        let root = notch_scene(&model, &look, "A", 1050, 103, 12, 0, true);
        let items = crate::ui::scene::layout(&root, w, h, &fonts);
        assert!(!items.iter().any(|it| matches!(it, crate::ui::scene::Item::Text { text, .. } if text == "21:30")), "no clock");
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
        let below = (N::BAR_H + 1..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| fb.pixel(x, y) >> 24 > 8).count();
        assert_eq!(below, 0, "nothing painted below the bar's bottom edge");
        let bar = (0..N::BAR_H).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| fb.pixel(x, y) >> 24 >= 250).count();
        assert!(bar > (1000 * N::BAR_H as usize) * 9 / 10, "the bar itself is there: {bar} px, center {:08x}", fb.pixel(w / 2, N::BAR_H / 2));
    }

    #[test]
    fn collapsed_input_is_only_the_bump() {
        let k = input_key(1094, 1050, 100, N::BAR_H);
        assert_eq!(k[3], 0, "hidden bar takes no input");
        assert_eq!(&k[4..], &[497, 0, 100, N::BUMP_H as i32]);
        let open = input_key(1094, 1050, 100, 0);
        assert_eq!(&open[..4], &[22, 0, 1050, N::BAR_H as i32]);
    }
}
