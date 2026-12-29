//! Drawing the classic bars (`crate::bar::full`): all but the notch, chosen
//! per monitor in Settings → Bar. They're always there and reserve their
//! space; the panels (now playing, calendar, the popups) hang from their
//! bottom edge under what opens them.

use super::*;
use crate::bar::full::{self, Laid, Middle};
use crate::bar::size::Size;
use crate::bar::status::{hangs_at, Show};

/// The now-playing panel's body width (its art is this wide, less padding).
const NP_W: i32 = 380;

/// Where a classic bar that takes the pointer in `holds` does so slid up by
/// `shift`, on a surface `w` wide. One that can
/// tuck (`tucks`) takes everything from the screen's top edge down to what
/// shows of it: the strip that calls it out lies in the floating bar's gap, so
/// the bar that comes out has to hold that too, or it would leave the pointer
/// behind and tuck again. A click there does what the bar's edge does (the hit
/// areas start at the screen edge).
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
            2 => self.dock_covered(i, Rect::new(0, 0, o.screen_w.max(1), o.bar_h()), self.tuck_wanted(i)),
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

    /// Where the panels hang under a classic bar on a screen `sw` wide, its
    /// clock from `clock.0` and `clock.1` wide, and the open popup's icon at
    /// `icon`.
    fn place_classic_panels(&mut self, i: usize, sw: u32, clock: (i32, u32), icon: Option<i32>, qh: &QueueHandle<AppState>) {
        let line_h = self.fonts.as_ref().unwrap().metrics(Family::Sans, 13.0).1;
        let mid = clock.0 + clock.1 as i32 / 2;
        // Now playing: under the song, ending short of the clock.
        let right = clock.0 - 2 * N::FILLET as i32;
        if right - NP_W >= crate::bar::nowplaying::F as i32 {
            if let Some(g) = crate::bar::nowplaying::Geom::span(right - NP_W, right, line_h) {
                self.place_drop(i, Kind::Np, g, qh);
            }
        }
        // The calendar: centred under the clock.
        if N::CALENDAR {
            if let Some(g) = crate::bar::calendar::geom_at(sw, mid - crate::bar::calendar::WIDTH as i32 / 2) {
                self.place_drop(i, Kind::Cal, g, qh);
            }
        }
        // The popups: under their icons, and clear of a dock beside the bar.
        let mut room = full::room(self.outs[i].bar_style, sw, self.outs[i].bar_size);
        let icons = self.dock_count();
        let clear = self.dock_plan(i, icons).out(self.outs[i].dock.ext()) as i32;
        match self.dock_edge(i) {
            super::dock::Edge::Left => room.0 += clear,
            super::dock::Edge::Right => room.1 -= clear,
            _ => {}
        }
        self.place_popup(i, icon, room, qh);
    }

    pub(super) fn render_classic_bar(&mut self, i: usize, qh: &QueueHandle<AppState>, w: u32, style: u8) {
        let sw = if self.outs[i].screen_w > 0 { self.outs[i].screen_w } else { w };
        let name = self.outs[i].name.clone();
        let prefs = self.bar_prefs.of(&name);
        let size = prefs.size;
        let shift = self.bar_away(i);
        let tray = self.tray_icons();
        let Laid { mut items, shapes: mut bar_shapes, holds, middle, np_zone } = {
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
                pinned: self.popups.pinned().filter(|_| i == self.active_out),
                fonts: self.fonts.as_ref().unwrap(),
            };
            let song = (self.model.np.song.as_str(), if prefs.np { self.drop_reveal.value() } else { 0.0 });
            full::layout(&show, &prefs.arranged(), Middle { clock: prefs.clock, date: prefs.date, song: Some(song) }, w)
        };
        // As one with the dock, if that is at one of its ends or its edge; and
        // to whole pixels.
        if let (Some(on), Some(at)) = (full::whole(style), self.bar_at(i)) {
            let ends = self.outs[i].joined.ends.map(|docks| if docks { 0.0 } else { on as f32 });
            let shape = full::along(at.edge.side(), (at.surface.0 as f32 / at.scale, at.surface.1 as f32 / at.scale), at.deep as f32 / at.scale, ends, N::bar_bg());
            (items[0], bar_shapes[0]) = (shape.clone(), shape);
        }
        let (at, across) = (self.bar_at(i), self.frame_across(i, Kind::Bar));
        let left = (sw as f32 - w as f32) / 2.0;
        let icon = hangs_at(&items, self.popups.from()).map(|x| x as i32 + left as i32);
        self.place_classic_panels(i, sw, (middle.0 as i32 + left as i32, middle.1), icon, qh);
        // Across the top edge (the compositor gives it the screen's width),
        // taller while a panel is open: it draws their backgrounds.
        let want_h = self.bar_surface_h(i);
        {
            let o = &mut self.outs[i];
            if !o.sized || o.bar_req_h != want_h {
                if let Some(layer) = &o.bar.layer {
                    let sc = o.ui_scale();
                    layer.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
                    layer.set_size(0, up(want_h, sc));
                }
                o.sized = true;
                o.bar_req_h = want_h;
            }
            // Reserving (Settings, while always visible): windows tile
            // below it. Else it floats over them, on the screen edge.
            let zone = if prefs.clock_mode == 0 && prefs.reserve { size.h() as i32 } else { -1 };
            if o.bar_zone != zone {
                if let Some(layer) = &o.bar.layer {
                    layer.set_exclusive_zone(if zone < 0 { -1 } else { upi(zone, o.ui_scale()) });
                }
                o.bar_zone = zone;
                o.bar.change = Change::Full;
            }
        }
        let panel_shapes: Vec<crate::ui::scene::Item> =
            [Kind::Np, Kind::Cal, Kind::Sys].iter().filter_map(|k| self.panel_shape(i, *k)).collect();
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, comp, ws_ind, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let out = &mut outs[i];
        // The open panels' backgrounds, under everything (screen x ->
        // surface x: the surface spans the screen).
        let mut shapes = panel_shapes;
        for s in &mut shapes {
            if let crate::ui::scene::Item::Droplet { x, .. } | crate::ui::scene::Item::Card { x, .. } = s {
                *x -= left;
            }
        }
        items.splice(0..0, shapes.iter().cloned());
        shapes.extend(bar_shapes);
        out.hits = hit_targets(&items, size.h());
        out.np_zone = np_zone;
        // The accent pill sliding over the workspace dots (from the row's start).
        let row_start = out.hits.iter().filter(|h| matches!(h.target, Target::Workspace(_))).map(|h| h.track).min_by_key(|t| t.x);
        if let (Some(t), Some(ind)) = (row_start, ws_ind.get(&out.name)) {
            let (l, r) = (ind.left.value(), ind.right.value());
            items.push(crate::ui::scene::Item::Pill {
                x: t.x as f32 + l,
                y: t.y as f32,
                w: (r - l).max(N::WS_H as f32),
                h: N::WS_H as f32,
                color: N::accent(),
            });
        }
        let input = classic_input(&holds, w, shift, prefs.clock_mode != 0);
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
        // (Blur behind the shapes, slid up with them.)
        let frost = out.bar.frost_slid(frost_theme, &shapes, shift, fonts);
        out.bar.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline / shadow: the top and the ends of a bar that doesn't float
        // lie on the screen edge.
        let deco = N::chrome_deco();
        let open = if [STYLE_FULL, STYLE_TABS, STYLE_CURVED].contains(&style) {
            crate::ui::render::deco::Open { top: true, left: true, right: true, ..crate::ui::render::deco::Open::NONE }
        } else {
            crate::ui::render::deco::Open::NONE
        };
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
                b.shift_up(shift);
            }
        });
        (out.bar.deco, out.joined) = (deco_c, joined);
        if committed {
            out.bar.prev_items = items;
            out.bar.prev_slide = Some(shift);
        }
    }
}
