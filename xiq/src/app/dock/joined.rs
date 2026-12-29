//! A dock beside the bar: at one end of it, or at the bar's own edge. Where the
//! bar is one all along its edge, the two are one piece: neither ends where
//! they meet, one curve leads from the one into the other, and so do their line
//! and their shadow. Each still draws its own part, on its own surface.

use super::look::{DockLook, Plan};
use super::Edge;
use crate::app::*;
use crate::bar::full;
use crate::ui::render::deco::{Open, SHADOW_REACH};
use crate::ui::scene::{Item, ScreenEdge};

/// The bar of the dock's monitor, where the dock's surface is at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beside {
    /// The dock's own edge, or that at one of its ends.
    pub edge: Edge,
    /// How far the bar reaches over the dock's surface now: only one that hides
    /// does (the dock begins after one that stays), and one all but away less
    /// than nothing.
    pub over: f32,
    /// The furthest it ever does.
    pub most: u32,
    /// The bar is one all along its edge, its ends curving this far: the dock
    /// is one piece with it.
    pub one: Option<u32>,
}

/// What a bar that stays keeps of the screen: so much at its edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kept {
    pub edge: Edge,
    pub by: u32,
}

impl Kept {
    pub fn at(self, edge: Edge) -> u32 {
        if self.edge == edge { self.by } else { 0 }
    }
}

/// The dock's part of the piece that it and the bar are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Joined {
    /// Its shapes, as they lie on the bar's surface.
    pub shapes: Vec<Item>,
    /// Which of the bar's ends (the left or the top one, and the other) are at
    /// the dock, and do not curve by themselves.
    pub ends: [bool; 2],
}

impl Edge {
    pub fn side(self) -> ScreenEdge {
        match self {
            Edge::Bottom => ScreenEdge::Bottom,
            Edge::Top => ScreenEdge::Top,
            Edge::Left => ScreenEdge::Left,
            Edge::Right => ScreenEdge::Right,
        }
    }

    /// It is at the left or the top end of what lies along the others.
    fn first(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }
}

/// The bar's surface, for what lies on it to be placed: all in pixels but for
/// the scale.
#[derive(Clone, Copy, Debug)]
pub struct BarAt {
    pub edge: Edge,
    pub surface: (u32, u32),
    /// How deep the bar is.
    pub deep: u32,
    /// How far it has slid away.
    pub away: u32,
    pub scale: f32,
}

impl BarAt {
    /// Where a dock's surface begins on it, which is `size` large; of one that
    /// a bar which `stays` has made room for.
    fn dock(&self, plan: &Plan, size: (u32, u32), stays: bool) -> (i32, i32) {
        let (w, h) = (self.surface.0 as i32, self.surface.1 as i32);
        let (dw, dh) = (size.0 as i32, size.1 as i32);
        let deep = (if stays { self.deep } else { self.away }) as i32;
        // (Along the bar: at one of its ends, or in the middle.)
        let along = |whole: i32, of: i32| match plan.edge {
            edge if edge == self.edge => (whole - of) / 2,
            edge if edge.first() => 0,
            _ => whole - of,
        };
        match self.edge {
            Edge::Top => (along(w, dw), deep),
            Edge::Bottom => (along(w, dw), h - deep - dh),
            Edge::Left => (deep, along(h, dh)),
            Edge::Right => (w - deep - dw, along(h, dh)),
        }
    }

    /// Of its pixels, those beside the bar that the dock may have.
    pub fn beside(&self) -> Rect {
        let ((w, h), deep) = (self.surface, self.deep);
        // (No shadow of the bar's, nor its line, gets further.)
        let far = up(SHADOW_REACH, self.scale);
        match self.edge {
            Edge::Top => Rect::new(0, deep.min(h), w, h.saturating_sub(deep).min(far)),
            Edge::Bottom => { let rest = h.saturating_sub(deep); Rect::new(0, rest.saturating_sub(far), w, rest.min(far)) }
            Edge::Left => Rect::new(deep.min(w), 0, w.saturating_sub(deep).min(far), h),
            Edge::Right => { let rest = w.saturating_sub(deep); Rect::new(rest.saturating_sub(far), 0, rest.min(far), h) }
        }
    }
}

/// Has a dock's shapes lie elsewhere, also before where they did.
fn moved(shapes: &mut [Item], dx: f32, dy: f32) {
    for it in shapes {
        if let Item::Curved { x, y, .. } | Item::Card { x, y, .. } | Item::Droplet { x, y, .. } | Item::Rise { x, bottom: y, .. } | Item::SideDrop { edge: x, top: y, .. } = it {
            *x += dx;
            *y += dy;
        }
    }
}

impl Joined {
    /// Of a dock that is `ext` of the way out, on a surface `size` pixels large.
    pub fn new(plan: &Plan, ext: f32, color: N::Rgba, size: (u32, u32), bar: &BarAt) -> Self {
        let Some((beside, _)) = plan.joined(ext) else { return Self::default() };
        let mut shapes = plan.shapes(ext, color);
        let (x, y) = bar.dock(plan, size, beside.most == 0);
        moved(&mut shapes, x as f32 / bar.scale, y as f32 / bar.scale);
        let same = plan.edge == bar.edge;
        let ends = if same { [plan.stretches(); 2] } else { [plan.edge.first(), !plan.edge.first()] };
        Self { shapes, ends }
    }
}

impl Plan {
    /// Which sides of its surface go on, at that scale: beyond the screen, or
    /// as the bar.
    pub fn sides(&self, ext: f32, scale: f32) -> Open {
        let solid = self.joined(ext).map(|(b, _)| (b.edge.side(), (b.over.max(0.0) * scale).round() as u32));
        Open { solid, ..self.open(ext) }
    }

    /// What the compositor is told of it, which how far a bar is out is not.
    pub(super) fn at_rest(self) -> Plan {
        self.with(self.beside.map(|b| Beside { over: 0.0, ..b })).on(None, 1.0)
    }

    /// The part of its surface that no bar is over.
    pub fn free(&self) -> Rect {
        let (w, h) = self.surface();
        let over = self.beside.map_or(0, |b| b.over.max(0.0) as u32);
        match self.beside.map(|b| b.edge) {
            Some(Edge::Top) => Rect::new(0, over, w, h.saturating_sub(over)),
            Some(Edge::Bottom) => Rect::new(0, 0, w, h.saturating_sub(over)),
            Some(Edge::Left) => Rect::new(over, 0, w.saturating_sub(over), h),
            Some(Edge::Right) => Rect::new(0, 0, w.saturating_sub(over), h),
            None => Rect::new(0, 0, w, h),
        }
    }
}

impl AppState {
    /// Which edge monitor `i`'s bar is at.
    pub(in crate::app) fn bar_edge(&self, i: usize) -> Edge {
        self.outs.get(i).map_or(Edge::Top, |o| self.bar_prefs.of(&o.name).at())
    }

    /// The look that monitor `i`'s dock has: the chosen one, or beside a bar at
    /// the same edge that it can't grow out of, the one like it off the edge.
    fn dock_drawn(&self, i: usize) -> DockLook {
        let (look, style) = (self.dock_look(i), self.bar_style(i));
        let grows = style == STYLE_NOTCH || full::whole(style).is_some() || self.dock_edge(i) != self.bar_edge(i);
        if grows { look } else { look.off_the_edge() }
    }

    /// Monitor `i` has a classic bar where its dock is too: at the same edge, or
    /// at an end of one as long as its edge. And whether that bar stays.
    fn dock_at_bar(&self, i: usize) -> Option<bool> {
        let (bar, dock) = (self.bar_edge(i), self.dock_edge(i));
        let touch = bar == dock || bar.vertical() != dock.vertical() && self.dock_look(i).stretches();
        (touch && self.bar_style(i) != STYLE_NOTCH).then(|| self.bar_prefs.of(&self.outs[i].name).clock_mode == 0)
    }

    /// Monitor `i`'s dock is at the bar's own edge, and both always stay there.
    pub(in crate::app) fn dock_stays_at_bar(&self, i: usize) -> bool {
        self.dock_at_bar(i) == Some(true) && self.bar_edge(i) == self.dock_edge(i) && self.dock_mode(i) == super::Mode::Always
    }

    /// How far monitor `i`'s dock has the bar's panel `g` begin past where it
    /// would: beyond the dock, where that stays between the two.
    pub(in crate::app) fn dock_between(&mut self, i: usize, g: &crate::bar::nowplaying::Geom) -> u32 {
        let icons = self.dock_count();
        if !self.dock_stays_at_bar(i) || !self.dock_on(i) || icons.all() == 0 {
            return 0;
        }
        let (dock, (sw, sh), f) = (self.dock_screen_rect(i, icons), self.outs[i].screen(), crate::bar::nowplaying::F as i32);
        let (inner, from, to) = match self.bar_edge(i) {
            Edge::Top => (dock.bottom(), dock.x, dock.right()),
            Edge::Bottom => (sh.saturating_sub(dock.y), dock.x, dock.right()),
            Edge::Left => (dock.right(), dock.y, dock.bottom()),
            Edge::Right => (sw.saturating_sub(dock.x), dock.y, dock.bottom()),
        };
        let (start, long) = if self.bar_edge(i).vertical() { (g.top, g.h) } else { (g.margin_left + f, g.body_w) };
        let meet = start < to as i32 && (from as i32) < start + long as i32;
        if meet { (inner + full::FREE).saturating_sub(self.outs[i].hang()) } else { 0 }
    }

    /// What the bar keeps of the screen from monitor `i`'s dock.
    pub(in crate::app) fn dock_kept(&self, i: usize) -> Kept {
        let by = if self.dock_at_bar(i) == Some(true) { self.outs[i].hang() } else { 0 };
        Kept { edge: self.bar_edge(i), by }
    }

    /// The bar beside monitor `i`'s dock.
    fn dock_beside(&self, i: usize) -> Option<Beside> {
        let (stays, edge, o) = (self.dock_at_bar(i)?, self.bar_edge(i), &self.outs[i]);
        let one = full::whole(self.bar_style(i));
        if one.is_none() && edge != self.dock_edge(i) {
            return None;
        }
        let s = o.ui_scale();
        let shows = up(o.hang(), s) as f32 - up(self.bar_away(i), s) as f32;
        let (over, most) = if stays { (0.0, 0) } else { (shows / s, o.hang()) };
        Some(Beside { edge, over, most, one })
    }

    /// The dock on output `i`, with `n` icons.
    pub(in crate::app) fn dock_plan(&self, i: usize, n: impl Into<super::Icons>) -> Plan {
        let o = &self.outs[i];
        let (look, edge, (sw, sh), kept) = (self.dock_drawn(i), self.dock_edge(i), o.screen(), self.dock_kept(i));
        // One as long as its edge has the length that the compositor gave it,
        // once it has: others may keep some of the edge for themselves.
        let given = o.dock.told.filter(|t| t.plan.stretches() && t.plan.edge == edge).and(o.drop(Kind::Dock).surf.conf);
        let whole = match given {
            Some((w, h)) => if edge.vertical() { h } else { w },
            None if edge.vertical() => sh.saturating_sub(kept.at(Edge::Top) + kept.at(Edge::Bottom)),
            None => sw.saturating_sub(kept.at(Edge::Left) + kept.at(Edge::Right)),
        };
        Plan::new(look, self.dock.size_of(&o.name), edge, n, whole, super::dock_room()).with(self.dock_beside(i)).on(o.drop(Kind::Dock).surf.conf_px, o.ui_scale())
    }

    /// How far down monitor `i`'s screen the bar and a dock that stays reach,
    /// where what hangs at its right side is, which is `wide`.
    pub(in crate::app) fn top_right(&mut self, i: usize, wide: u32) -> u32 {
        let (bar, sw) = (self.outs[i].at_top(), self.outs[i].screen_w);
        let stays = self.dock_on(i) && self.dock_edge(i) == Edge::Top && self.dock.mode_of(&self.outs[i].name) == super::Mode::Always;
        let icons = self.dock_count();
        if !stays || icons.all() == 0 {
            return bar;
        }
        let dock = self.dock_screen_rect(i, icons);
        if dock.right() + wide > sw { bar.max(dock.bottom()) } else { bar }
    }

    /// What the bar's surface on monitor `i` is now.
    pub(in crate::app) fn bar_at(&self, i: usize) -> Option<BarAt> {
        let o = &self.outs[i];
        let scale = o.bar.sc();
        Some(BarAt { edge: self.bar_edge(i), surface: o.bar.conf_px?, deep: up(o.bar_h(), scale), away: up(self.bar_away(i), scale), scale })
    }

    /// The dock's part of the piece that it and the bar on monitor `i` are.
    pub(in crate::app) fn dock_joined(&mut self, i: usize) -> Joined {
        let (ext, icons) = (self.outs[i].dock.ext(), self.dock_count());
        let (Some(bar), Some(size)) = (self.bar_at(i), self.outs[i].drop(Kind::Dock).surf.conf_px) else { return Joined::default() };
        if self.outs[i].drop(Kind::Dock).drawn_h.is_none() {
            return Joined::default();
        }
        Joined::new(&self.dock_plan(i, icons), ext, N::bar_bg(), size, &bar)
    }

    /// Before a frame: where either of the bar and the dock of monitor `i` came
    /// or went, both are drawn anew.
    pub(in crate::app) fn join_dock(&mut self, i: usize) {
        if self.outs[i].bar_style == STYLE_NOTCH && self.outs[i].joined == Joined::default() {
            return;
        }
        let joined = self.dock_joined(i);
        let o = &mut self.outs[i];
        if o.joined != joined {
            o.joined = joined;
            o.bar.prev_slide = None;
            o.bar.change = Change::Full;
        }
        let beside = self.dock_beside(i);
        let o = &mut self.outs[i];
        if o.dock.beside != beside {
            o.dock.beside = beside;
            o.drop_mut(Kind::Dock).surf.change = Change::Full;
        }
    }

    /// All of monitor `i`'s screen, from where a surface begins that is beside
    /// the bar: from its own dock's, or the bar's. The line round what is one
    /// piece runs from one colour to the other across it.
    pub(in crate::app) fn frame_across(&self, i: usize, of: Kind) -> Option<[f32; 4]> {
        let (o, bar) = (&self.outs[i], self.bar_at(i)?);
        let (sw, sh) = o.screen();
        let (sw, sh) = (sw as f32 * bar.scale, sh as f32 * bar.scale);
        let one = self.dock_on(i) && self.dock_at_bar(i).is_some() && full::whole(self.bar_style(i)).is_some();
        let (x, y) = if of == Kind::Bar {
            let (w, h) = (bar.surface.0 as f32, bar.surface.1 as f32);
            match bar.edge {
                Edge::Bottom => (0.0, h - sh - bar.away as f32),
                Edge::Right => (w - sw - bar.away as f32, 0.0),
                // (It is drawn as if it had not slid away.)
                Edge::Top => (0.0, bar.away as f32),
                Edge::Left => (bar.away as f32, 0.0),
            }
        } else {
            let (w, h) = o.drop(Kind::Dock).surf.conf_px.map(|(w, h)| (w as f32, h as f32))?;
            let (edge, kept) = (self.dock_edge(i), |edge| up(self.dock_kept(i).at(edge), bar.scale) as f32);
            let along = |whole: f32, of: f32, first| if self.dock_look(i).stretches() { kept(first) } else { (whole - of) / 2.0 };
            let (x, y) = match edge {
                Edge::Bottom => (along(sw, w, Edge::Left), sh - kept(edge) - h),
                Edge::Top => (along(sw, w, Edge::Left), kept(edge)),
                Edge::Left => (kept(edge), along(sh, h, Edge::Top)),
                Edge::Right => (sw - kept(edge) - w, along(sh, h, Edge::Top)),
            };
            (-x, -y)
        };
        one.then_some([x, y, sw, sh])
    }
}

#[cfg(test)]
#[path = "joined_tests.rs"]
mod tests;
