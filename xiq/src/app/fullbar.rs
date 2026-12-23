//! Drawing the classic bars (`crate::bar::full`): Full and Floating, chosen
//! per monitor in Settings → Bar. They're always there and reserve their
//! space; the panels (now playing, calendar, system) hang from their bottom
//! edge under what opens them.

use super::*;
use crate::bar::full::{self, Laid, View};

/// The system panel's body width under a classic bar.
const SYS_W: i32 = 440;
/// The now-playing panel's body width (its art is this wide, less padding).
const NP_W: i32 = 380;

/// Where a classic bar takes the pointer, slid up by `shift`. One that can
/// tuck (`tucks`) takes everything from the screen's top edge down to what
/// shows of it: the strip that calls it out lies in the floating bar's gap, so
/// the bar that comes out has to hold that too, or it would leave the pointer
/// behind and tuck again. A click there does what the bar's edge does (the hit
/// areas start at the screen edge).
pub(super) fn classic_input(style: u8, w: u32, shift: u32, tucks: bool) -> [i32; 4] {
    let (bar, _) = full::frame(style, w);
    let vis = (bar.bottom() as i32 - shift as i32).max(0);
    let top = (bar.y as i32 - shift as i32).max(0);
    // (Tucked all the way, a thin strip along the screen edge peeks it out.)
    if tucks || vis < 4 {
        [0, 0, w as i32, vis.max(4)]
    } else {
        [bar.x as i32, top, bar.w as i32, vis - top]
    }
}

impl AppState {
    /// Monitor `i`'s bar style.
    pub(super) fn bar_style(&self, i: usize) -> u8 {
        self.outs.get(i).map_or(STYLE_NOTCH, |o| self.bar_prefs.of(&o.name).style)
    }

    /// Any monitor has a classic bar (they show live stats: battery, network).
    pub(super) fn classic_bar_any(&self) -> bool {
        (0..self.outs.len()).any(|i| self.bar_style(i) != STYLE_NOTCH)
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
            2 => self.dock_covered(i, Rect::new(0, 0, o.screen_w.max(1), N::BAR_H), self.tuck_wanted(i)),
            _ => false,
        }
    }

    /// The style changed: set the surface up afresh (anchors, size, the
    /// reserved space and where the panels hang are all re-sent).
    pub(super) fn bar_style_switch(&mut self, i: usize, style: u8) {
        let o = &mut self.outs[i];
        o.bar_style = style;
        o.sized = false;
        o.bar_req_h = 0;
        o.bar_zone = i32::MIN;
        o.bar.prev_items.clear();
        o.bar.prev_slide = None;
        o.bar.change = Change::Full;
        for k in [Kind::Np, Kind::Cal, Kind::Sys] {
            o.drop_mut(k).geom = None;
        }
        if style != STYLE_NOTCH {
            self.sys_stats = self.sampler.sample(); // battery / network right away
            full::refresh_gaps();
        }
    }

    /// Where the panels hang under a classic bar on a screen `sw` wide.
    fn place_classic_panels(&mut self, i: usize, sw: u32, style: u8, qh: &QueueHandle<AppState>) {
        let (cw, line_h) = {
            let fonts = self.fonts.as_ref().unwrap();
            let clock = self.bar_prefs.clock(&self.outs[i].name);
            (full::center_w(&self.model, clock, fonts), fonts.metrics(Family::Sans, 13.0).1)
        };
        let mid = sw as i32 / 2;
        let f = crate::bar::nowplaying::F as i32;
        // Now playing: under the song, ending short of the clock.
        let right = mid - cw as i32 / 2 - 2 * N::FILLET as i32;
        if right - NP_W >= f {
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
        // The system panel: at the bar's right end, under its dot.
        if self.sys_body.target() > 0.0 || self.outs[i].drop(Kind::Sys).drawn_h.is_some() {
            let (bar, _) = full::frame(style, sw);
            let right = bar.right() as i32 - 12;
            if let Some(g) = crate::bar::syspanel::geom_span((right - SYS_W).max(f), right, self.sys_surf_h()) {
                self.place_drop(i, Kind::Sys, g, qh);
            }
        }
    }

    pub(super) fn render_classic_bar(&mut self, i: usize, qh: &QueueHandle<AppState>, w: u32, h: u32, style: u8) {
        let sw = if self.outs[i].screen_w > 0 { self.outs[i].screen_w } else { w };
        let (prefs_mode, prefs_reserve) = {
            let b = self.bar_prefs.of(&self.outs[i].name);
            (b.clock_mode, b.reserve)
        };
        // Slid up out of sight by this much (autohide / dodge): the shadow
        // under it goes too.
        let away = crate::ui::render::deco::tucked_away(N::BAR_H, N::shadows());
        let shift = (self.tuck_of(i) * away as f32).round() as u32;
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
            let zone = if prefs_mode == 0 && prefs_reserve { N::BAR_H as i32 } else { -1 };
            if o.bar_zone != zone {
                if let Some(layer) = &o.bar.layer {
                    layer.set_exclusive_zone(if zone < 0 { -1 } else { upi(zone, o.ui_scale()) });
                }
                o.bar_zone = zone;
                o.bar.change = Change::Full;
            }
        }
        self.place_classic_panels(i, sw, style, qh);
        let panel_shapes: Vec<crate::ui::scene::Item> =
            [Kind::Np, Kind::Cal, Kind::Sys].iter().filter_map(|k| self.panel_shape(i, *k)).collect();
        let tray = self.tray_icons();
        let name = self.outs[i].name.clone();
        let prefs = self.bar_prefs.of(&name);
        let song_shown = if prefs.np { self.drop_reveal.value() } else { 0.0 };
        let focused = self.model.comp.focused_output == name || self.model.comp.focused_output.is_empty();
        let net = full::net_kind(&self.sys_stats.route);
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, model, shm, comp, ws_anim, ws_ind, vol_disp, bright_disp, mute_disp, night_disp, sys_dot_disp, sys_stats, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let out = &mut outs[i];
        let look = Look {
            alpha: 1.0,
            ws: ws_anim,
            vol: vol_disp.value(),
            bright: bright_disp.value(),
            mute: mute_disp.value(),
            night: night_disp.value(),
            sys: sys_dot_disp.value(),
        };
        let view = View {
            model,
            look: &look,
            output: &out.name,
            style,
            clock: prefs.clock,
            song: Some((model.np.song.as_str(), song_shown)),
            title: focused.then_some(model.comp.title.as_str()),
            tray: &tray,
            stats: sys_stats,
            net,
        };
        let Laid { mut items, shape, np_zone } = full::layout(&view, w, fonts);
        // The open panels' backgrounds, under everything (screen x ->
        // surface x: the surface spans the screen).
        let left = (out.screen_w as f32 - w as f32) / 2.0;
        let mut shapes = panel_shapes;
        for s in &mut shapes {
            if let crate::ui::scene::Item::Droplet { x, .. } = s {
                *x -= left;
            }
        }
        items.splice(0..0, shapes.iter().cloned());
        shapes.push(shape);
        out.hits = hit_targets(&items);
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
        let input = vec![classic_input(style, w, shift, prefs_mode != 0)];
        // Partial redraw: only what changed (a level, the clock, a hover).
        // A sliding bar moves every pixel: full frames.
        let changed = if shift == 0 && out.bar.prev_slide == Some(0) {
            match crate::ui::scene::damage(&out.bar.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if out.bar.input.as_ref() == Some(&input) && out.bar.settled() => {
                    out.bar.change = Change::Nothing; // identical frame: skip
                    return;
                }
                None => Some(Rect::new(0, 0, 0, 0)),
            }
        } else {
            None
        };
        // (Blur behind the shapes, slid up with them.)
        let frost = out.bar.frost(frost_theme, &shapes, w, h, fonts).map(|traced| {
            traced
                .into_iter()
                .filter_map(|[x, y, rw, rh]| {
                    let (y0, y1) = ((y - shift as i32).max(0), y + rh - shift as i32);
                    (y1 > y0).then_some([x, y0, rw, y1 - y0])
                })
                .collect::<Vec<_>>()
        });
        out.bar.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline / shadow: a full bar's top and ends lie on the screen edge.
        let deco = N::chrome_deco();
        let open = if style == STYLE_FULL {
            crate::ui::render::deco::Open { top: true, left: true, right: true, ..crate::ui::render::deco::Open::NONE }
        } else {
            crate::ui::render::deco::Open::NONE
        };
        let mut deco_c = out.bar.deco.take_out();
        let committed = out.bar.present(shm, comp, qh, sid(i, Kind::Bar), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            deco_c.under(&mut b.clipped(clip), &shapes, deco, open, fonts);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
            deco_c.over(&mut b.clipped(clip), deco);
            if shift > 0 {
                b.shift_up(shift);
            }
        });
        out.bar.deco = deco_c;
        if committed {
            out.bar.prev_items = items;
            out.bar.prev_slide = Some(shift);
        }
    }
}
