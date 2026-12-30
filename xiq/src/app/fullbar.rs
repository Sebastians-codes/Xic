//! Drawing the classic bars (`crate::bar::full`): all but the notch, chosen
//! per monitor in Settings → Bar, as is the screen's edge that they are at.
//! They're always there and reserve their space; the panels (now playing,
//! calendar, the popups) come out of their inner side, beside what opens them.

use super::dock::Edge;
use super::*;
use crate::bar::full::{self, Laid};
use crate::bar::size::Size;
use crate::bar::status::{hangs_at, Show};
use crate::bar::upright;
use crate::ui::render::deco::Open;
use crate::ui::scene::{translate_items, Item, ScreenEdge};

/// The now-playing panel's body width (its art is this wide, less padding).
const NP_W: i32 = 380;

/// Where a classic bar that takes the pointer in `holds` does so slid up by
/// `shift`, on a surface `w` wide. One that can
/// tuck (`tucks`) takes everything from the screen's top edge down to what
/// shows of it: the strip that calls it out lies in the floating bar's gap, so
/// the bar that comes out has to hold that too, or it would leave the pointer
/// behind and tuck again. A click there does what the bar's edge does (the hit
/// areas start at the screen edge). All of it as for a bar at the top.
pub(super) fn classic_input(holds: &[Rect], w: u32, shift: u32, tucks: bool) -> Vec<[i32; 4]> {
    let vis = holds.iter().map(|r| r.bottom() as i32 - shift as i32).max().unwrap_or(0).max(0);
    // (Tucked all the way, a thin strip along the screen edge peeks it out.)
    if tucks || vis < 4 {
        return vec![[0, 0, w as i32, vis.max(4)]];
    }
    let at = |r: &Rect| {
        let top = (r.y as i32 - shift as i32).max(0);
        [r.x as i32, top, r.w as i32, r.bottom() as i32 - shift as i32 - top]
    };
    holds.iter().map(at).collect()
}

/// Such an area on the surface of a bar at `at`, which is `deep` from the
/// screen's edge on.
fn turned(at: ScreenEdge, deep: u32, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
    let r = full::turn(at, deep, Rect::new(x as u32, y as u32, w as u32, h as u32));
    [r.x as i32, r.y as i32, r.w as i32, r.h as i32]
}

/// The sides of a bar's surface that lie on the screen's edges: all but the
/// inner one, of a bar that comes out of its edge.
fn open(at: ScreenEdge, style: u8) -> Open {
    if ![STYLE_FULL, STYLE_TABS, STYLE_CURVED].contains(&style) {
        return Open::NONE;
    }
    Open {
        top: at != ScreenEdge::Bottom,
        right: at != ScreenEdge::Left,
        bottom: at != ScreenEdge::Top,
        left: at != ScreenEdge::Right,
        ..Open::NONE
    }
}

/// Where along the bar a panel `long` begins whose middle is to be at `middle`.
fn beside(middle: i32, long: i32, room: (i32, i32)) -> i32 {
    (middle - long / 2).clamp(room.0, (room.1 - long).max(room.0))
}

impl AppState {
    /// Monitor `i`'s bar style.
    pub(super) fn bar_style(&self, i: usize) -> u8 {
        self.outs.get(i).map_or(STYLE_NOTCH, |o| self.bar_prefs.of(&o.name).style)
    }

    /// A classic bar on monitor `i` slides away (the clock pill's setting:
    /// autohide, or dodge while a window covers it) — never while one of
    /// its panels or its menu is open.
    pub(super) fn classic_tucked(&self, i: usize) -> bool {
        let Some(o) = self.outs.get(i) else { return false };
        let panels = i == self.active_out
            && [&self.np_ext, &self.cal_ext, &self.sys_ext].iter().any(|t| t.target() > 0.0 || t.value() > 0.001);
        if panels || self.menu.is_some_and(|m| m.out == i) {
            return false;
        }
        match self.bar_prefs.of(&o.name).clock_mode {
            1 => true,
            2 => {
                let (at, (sw, sh)) = (self.bar_edge(i), o.screen());
                let (long, deep) = if at.vertical() { (sh, sw) } else { (sw, sh) };
                self.dock_covered(i, full::turn(at.side(), deep, Rect::new(0, 0, long.max(1), o.bar_h())), self.tuck_wanted(i))
            }
            _ => false,
        }
    }

    /// How far monitor `i`'s classic bar has slid out of sight (autohide or
    /// dodge): the shadow under it goes too.
    pub(super) fn bar_away(&self, i: usize) -> u32 {
        let prefs = self.bar_prefs.of(&self.outs[i].name);
        let all = crate::ui::render::deco::tucked_away(prefs.size.h() + full::below(prefs.style), N::shadows());
        (self.tuck_of(i) * all as f32).round() as u32
    }

    /// The style or the size changed: set the surface up afresh (anchors, size,
    /// the reserved space and where the panels hang are all re-sent).
    pub(super) fn bar_switch(&mut self, i: usize, style: u8, size: Size) {
        let o = &mut self.outs[i];
        (o.bar_style, o.bar_size) = (style, size);
        o.sized = false;
        o.bar_req_h = 0;
        o.bar_zone = i32::MIN;
        o.bar.prev_items.clear();
        o.bar.prev_slide = None;
        o.bar.change = Change::Full;
        for k in [Kind::Np, Kind::Cal, Kind::Sys] {
            o.drop_mut(k).geom = None;
        }
        o.drop_mut(Kind::Notifs).surf.change = Change::Full; // (below the bar)
        if style != STYLE_NOTCH {
            self.sys_stats = self.sampler.sample(); // battery / network right away
            full::refresh_gaps();
        }
    }

    /// Monitor `i`'s bar goes to another edge: its surface goes, and is put
    /// there anew. (Turned while it shows, it would lie there as it is until it
    /// is drawn again.)
    pub(super) fn bar_moves(&mut self, i: usize, to: Edge) {
        let o = &mut self.outs[i];
        o.bar_edge = to;
        o.bar.unmap();
        (o.sized, o.bar_req_h, o.bar_zone, o.joined) = (false, 0, i32::MIN, Default::default());
        o.hits.clear();
        o.np_zone = None;
        // What was open came out of where the bar was.
        for k in [Kind::Np, Kind::Cal, Kind::Sys] {
            let d = o.drop_mut(k);
            if d.drawn_h.take().is_some() {
                d.surf.unmap();
            }
            d.geom = None;
        }
        o.dock.told = None;
        for k in [Kind::Notifs, Kind::Dock] {
            o.drop_mut(k).surf.change = Change::Full;
        }
        let deep = up(o.surface_h(), o.ui_scale());
        let (edge, along) = to.anchors();
        if let (Some(layer), Some(surface)) = (&o.bar.layer, &o.bar.surface) {
            layer.set_anchor(edge | along);
            layer.set_size(if to.vertical() { deep } else { 0 }, if to.vertical() { 0 } else { deep });
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            surface.commit();
        }
        (o.bar.awaiting_conf, o.bar.change) = (true, Change::Full);
        if self.pointer.is_some_and(|p| p.out == i && p.kind.follows_bar()) {
            self.pointer = None;
        }
    }

    /// Where the panels come out of an upright bar on a screen `high`: each
    /// beside the middle of what opens it, the song's (`song`), the clock's and
    /// the open popup's icon's (`icon`).
    fn place_side_panels(&mut self, i: usize, high: u32, [song, clock, icon]: [Option<i32>; 3], qh: &QueueHandle<AppState>) {
        let line_h = self.fonts.as_ref().unwrap().metrics(Family::Sans, 13.0).1;
        let room = self.panel_room(i, high);
        let middle = high as i32 / 2;
        if let Some(g) = crate::bar::nowplaying::Geom::span(0, NP_W, line_h) {
            let top = beside(song.or(clock).unwrap_or(middle), g.h as i32, room);
            self.place_drop(i, Kind::Np, crate::bar::nowplaying::Geom { top, ..g }, qh);
        }
        if N::CALENDAR {
            if let Some(g) = crate::bar::calendar::geom_at(self.outs[i].screen_w, crate::bar::nowplaying::F as i32) {
                let top = beside(clock.unwrap_or(middle), g.h as i32, room);
                self.place_drop(i, Kind::Cal, crate::bar::nowplaying::Geom { top, ..g }, qh);
            }
        }
        self.place_popup(i, icon, room, qh);
    }

    /// Where along monitor `i`'s bar, which is `long`, its popups may be: clear
    /// of a dock at one of its ends.
    fn panel_room(&mut self, i: usize, long: u32) -> (i32, i32) {
        let mut room = full::room(self.outs[i].bar_style, long, self.outs[i].bar_size);
        let icons = self.dock_count();
        let clear = self.dock_plan(i, icons).out(self.outs[i].dock.ext()) as i32;
        let (bar, dock) = (self.bar_edge(i), self.dock_edge(i));
        match dock {
            _ if bar.vertical() == dock.vertical() => {}
            Edge::Left | Edge::Top => room.0 += clear,
            Edge::Right | Edge::Bottom => room.1 -= clear,
        }
        room
    }

    /// Where the panels hang under a classic bar on a screen `sw` wide, with
    /// that in its middle: now playing beside it, or under the song (`song`)
    /// where nothing is there, the calendar under the clock and the open popup
    /// under its icon.
    fn place_classic_panels(&mut self, i: usize, sw: u32, middle: (u32, u32), [song, clock, icon]: [Option<i32>; 3], qh: &QueueHandle<AppState>) {
        const F: i32 = crate::bar::nowplaying::F as i32;
        let line_h = self.fonts.as_ref().unwrap().metrics(Family::Sans, 13.0).1;
        let (sw_i, room) = (sw as i32, self.panel_room(i, sw));
        // (Ending short of the middle, where it can.)
        let left = match middle {
            (from, 1..) => from as i32 - 2 * N::FILLET as i32 - NP_W,
            _ => song.unwrap_or(sw_i / 2) - NP_W / 2,
        };
        let left = left.min(sw_i - F - NP_W).max(F);
        if let Some(g) = crate::bar::nowplaying::Geom::span(left, left + NP_W, line_h).filter(|_| left + NP_W + F <= sw_i) {
            self.place_drop(i, Kind::Np, g, qh);
        }
        if N::CALENDAR {
            let long = crate::bar::calendar::WIDTH as i32;
            // (A bar that is shorter than it has it under its middle.)
            let room = if room.1 - room.0 < long { (F, sw_i - F) } else { room };
            if let Some(g) = crate::bar::calendar::geom_at(sw, beside(clock.unwrap_or(sw_i / 2), long, room)) {
                self.place_drop(i, Kind::Cal, g, qh);
            }
        }
        self.place_popup(i, icon, room, qh);
    }

    /// Draws the bar on its surface, which is `size` large.
    pub(super) fn render_classic_bar(&mut self, i: usize, qh: &QueueHandle<AppState>, (w, h): (u32, u32), style: u8) {
        let edge = self.outs[i].bar_edge.side();
        let long = if edge.upright() { h } else { w };
        let name = self.outs[i].name.clone();
        let prefs = self.bar_prefs.of(&name);
        let size = prefs.size;
        let shift = self.bar_away(i);
        let tray = self.tray_icons();
        let Laid { mut items, shapes: mut bar_shapes, holds, middle, hours, np_zone } = {
            let look = self.look(1.0);
            let focused = self.model.comp.focused_output == name || self.model.comp.focused_output.is_empty();
            let show = Show {
                model: &self.model,
                look: &look,
                output: &name,
                stats: &self.sys_stats,
                snap: &self.sys_snap,
                tray: &tray,
                title: focused.then_some(self.model.comp.title.as_str()),
                style,
                size,
                at: edge,
                pinned: self.popups.pinned().filter(|_| i == self.active_out),
                fonts: self.fonts.as_ref().unwrap(),
            };
            let song = (self.model.np.song.as_str(), if prefs.np { self.drop_reveal.value() } else { 0.0 });
            full::layout(&show, &prefs.arranged(), Some(song), long)
        };
        let mut hits = if edge.upright() { upright::hit_targets(&items, size.h()) } else { hit_targets(&items, size.h()) };
        let icon = hangs_at(&items, self.popups.from(), edge).map(|at| at as i32);
        // Onto the surface, which is deeper: the bar is at its far side where
        // that is at the screen's edge.
        let (dx, dy) = match edge {
            ScreenEdge::Right => (w.saturating_sub(size.h()), 0),
            ScreenEdge::Bottom => (0, h.saturating_sub(size.h())),
            ScreenEdge::Top | ScreenEdge::Left => (0, 0),
        };
        let there = |r: Rect| Rect { x: r.x + dx, y: r.y + dy, ..r };
        translate_items(&mut items, dx, dy);
        translate_items(&mut bar_shapes, dx, dy);
        hits.iter_mut().for_each(|h| (h.area, h.track) = (there(h.area), there(h.track)));
        let np_zone = np_zone.map(there);
        // As one with the dock, if that is at one of its ends or its edge; and
        // to whole pixels.
        if let (Some(on), Some(at)) = (full::whole(style), self.bar_at(i)) {
            let ends = self.outs[i].joined.ends.map(|docks| if docks { 0.0 } else { on as f32 });
            let shape = full::along(at.edge.side(), (at.surface.0 as f32 / at.scale, at.surface.1 as f32 / at.scale), at.deep as f32 / at.scale, ends, N::bar_bg());
            (items[0], bar_shapes[0]) = (shape.clone(), shape);
        }
        let (at, across) = (self.bar_at(i), self.frame_across(i, Kind::Bar));
        // (Under the one that is pointed at, where they are apart.)
        let clock = hours[(self.cal_from == Some(Target::Date)) as usize].or(hours[0]).or(hours[1]).map(|at| at as i32);
        let song = np_zone.map(|z| (if edge.upright() { z.y + z.h / 2 } else { z.x + z.w / 2 }) as i32);
        if edge.upright() {
            self.place_side_panels(i, h, [song, clock, icon], qh);
        } else {
            self.place_classic_panels(i, w, middle, [song, clock, icon], qh);
        }
        // All along its edge (the compositor gives it the screen's length),
        // deeper while a panel is open: it draws their backgrounds.
        let want_h = self.bar_surface_h(i);
        {
            let o = &mut self.outs[i];
            if !o.sized || o.bar_req_h != want_h {
                if let Some(layer) = &o.bar.layer {
                    let (deep, (at, along)) = (up(want_h, o.ui_scale()), o.bar_edge.anchors());
                    layer.set_anchor(at | along);
                    if edge.upright() { layer.set_size(deep, 0) } else { layer.set_size(0, deep) }
                }
                o.sized = true;
                o.bar_req_h = want_h;
            }
            // Reserving (Settings, while always visible): windows tile
            // beside it. Else it floats over them, on the screen edge.
            let zone = if prefs.clock_mode == 0 && prefs.reserve { size.h() as i32 } else { -1 };
            if o.bar_zone != zone {
                if let Some(layer) = &o.bar.layer {
                    layer.set_exclusive_zone(if zone < 0 { -1 } else { upi(zone, o.ui_scale()) });
                }
                o.bar_zone = zone;
                o.bar.change = Change::Full;
            }
        }
        let mut shapes: Vec<Item> =
            [Kind::Np, Kind::Cal, Kind::Sys].iter().filter_map(|k| self.panel_shape(i, *k)).collect();
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, comp, ws_ind, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let out = &mut outs[i];
        // The open panels' backgrounds, under everything (the surface is as
        // long as the screen).
        items.splice(0..0, shapes.iter().cloned());
        shapes.extend(bar_shapes);
        (out.hits, out.np_zone) = (hits, np_zone);
        // The accent pill sliding over the workspace dots (from the row's start).
        let row_start = out.hits.iter().filter(|h| matches!(h.target, Target::Workspace(_))).map(|h| h.track).min_by_key(|t| (t.x, t.y));
        if let (Some(t), Some(ind)) = (row_start, ws_ind.get(&out.name)) {
            let (l, r) = (ind.left.value(), ind.right.value());
            let (x, y, long, thick, color) = (t.x as f32, t.y as f32, (r - l).max(N::WS_H as f32), N::WS_H as f32, N::accent());
            items.push(if edge.upright() { Item::Pill { x, y: y + l, w: thick, h: long, color } } else { Item::Pill { x: x + l, y, w: long, h: thick, color } });
        }
        let deep = if edge.upright() { w } else { h };
        let input: Vec<_> = classic_input(&holds, long, shift, prefs.clock_mode != 0).into_iter().map(|r| turned(edge, deep, r)).collect();
        // Partial redraw: only what changed (a level, the clock, a hover).
        // A sliding bar moves every pixel: full frames.
        let changed = if shift == 0 && out.bar.prev_slide == Some(0) {
            match crate::ui::scene::damage(&out.bar.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if out.bar.input.as_ref() == Some(&input) => {
                    out.bar.change = Change::Nothing; // identical frame: skip
                    return;
                }
                None => Some(Rect::new(0, 0, 0, 0)),
            }
        } else {
            None
        };
        // (Blur behind the shapes, slid away with them.)
        let frost = out.bar.frost_slid(frost_theme, &shapes, (edge, shift), fonts);
        out.bar.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline / shadow.
        let (deco, open) = (N::chrome_deco(), open(edge, style));
        let mut deco_c = out.bar.deco.take_out();
        deco_c.across(across);
        let joined = std::mem::take(&mut out.joined);
        let docks = at.map(|at| at.beside()).unwrap_or_default();
        let committed = out.bar.present(shm, comp, qh, sid(i, Kind::Bar), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            deco_c.beside(b, &joined.shapes, docks, fonts);
            deco_c.under(&mut b.clipped(clip), &shapes, deco, open, fonts);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
            deco_c.leave(&mut b.clipped(clip));
            deco_c.over(&mut b.clipped(clip), deco);
            if shift > 0 {
                b.slide(edge, shift);
            }
        });
        (out.bar.deco, out.joined) = (deco_c, joined);
        if committed {
            out.bar.prev_items = items;
            out.bar.prev_slide = Some(shift);
        }
    }
}
