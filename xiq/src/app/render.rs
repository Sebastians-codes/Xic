//! Creating surfaces and turning state into frames: the bar and the
//! droplet panels.

use super::dock::Edge;
use super::popups::Keys;
use super::*;
use crate::bar::parts::Side;
use crate::bar::status::{hangs_at, Place, Show};
use crate::ui::scene::ScreenEdge;

/// Where the notch bar takes the pointer, slid up by `shift`: its body and
/// the clock pill's bump.
pub(super) fn notch_input(w: u32, bar_w: u32, bar_h: u32, bump_w: u32, shift: u32) -> [[i32; 4]; 2] {
    let mut k = input_key(w, bar_w, bar_h, bump_w, shift);
    if k[7] < 4 {
        // Tucked away: a thin strip at the screen edge peeks it out.
        k[5] = 0;
        k[7] = 4;
    }
    [[k[0], k[1], k[2], k[3]], [k[4], k[5], k[6], k[7]]]
}

/// Asks for a panel's part of the keyboard, and the layer that goes with it: a
/// window over the panel is not to come in the way of one that stays open.
pub(super) fn keyboard(layer: &ZwlrLayerSurfaceV1, keys: Keys) {
    let (on, how) = match keys {
        Keys::None => (Layer::Top, KeyboardInteractivity::None),
        Keys::Beside => (Layer::Overlay, KeyboardInteractivity::OnDemand),
        Keys::All => (Layer::Top, KeyboardInteractivity::Exclusive),
    };
    layer.set_layer(on);
    layer.set_keyboard_interactivity(how);
}

/// Has what a panel shows begin with where it is out, in place of its
/// background, which the bar draws: where that changes, the panel is drawn anew.
pub(super) fn cut(items: &mut [crate::ui::scene::Item], shown: Rect) {
    if let Some(first) = items.first_mut() {
        let [x, y, w, h] = [shown.x, shown.y, shown.w, shown.h].map(|v| v as f32);
        *first = crate::ui::scene::Item::Card { x, y, w, h, fillet: 0.0, top_radius: 0.0, radius: 0.0, color: [0; 4] };
    }
}

impl AppState {
    /// Create the bar layer surface for every output once the needed
    /// globals exist. (Panels are created later, once the width is known.)
    pub fn setup_surfaces(&mut self, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else {
            return;
        };
        for i in 0..self.outs.len() {
            if self.outs[i].gone || self.outs[i].bar.surface.is_some() {
                continue;
            }
            let id = sid(i, Kind::Bar);
            let surface = comp.create_surface(qh, id);
            let layer =
                shell.get_layer_surface(&surface, Some(&self.outs[i].output), Layer::Top, "xiq".into(), qh, id);
            // Start stretched across the top edge (width 0 = "you pick") so
            // the first Configure tells us the output's *logical* width. Once
            // known, render_bar switches to a top-only anchor with an explicit
            // width: layer-shell then centers the surface horizontally itself.
            layer.set_anchor(Anchor::Left | Anchor::Right | Anchor::Top);
            layer.set_size(0, up(self.outs[i].surface_h(), self.outs[i].ui_scale()));
            // No exclusive zone: the notch floats on top of everything and
            // reserves no screen space (windows use the full output).
            layer.set_exclusive_zone(-1); // (unless reserving: see render_bar)
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            surface.set_buffer_scale(1);
            // Commit (no buffer yet) so the server sends its initial
            // Configure; nothing is attached until it has been acked.
            surface.commit();
            let bar = &mut self.outs[i].bar;
            bar.surface = Some(surface);
            bar.layer = Some(layer);
            bar.change = Change::Full;
        }
    }

    /// Create (or re-place) droplet panel `kind` for output `i`. Anchored
    /// with margins: it sits right at the bar's inner side, and along that where
    /// `g` says. It stays unmapped (no buffer) until it first opens.
    pub(super) fn place_drop(&mut self, i: usize, kind: Kind, g: crate::bar::nowplaying::Geom, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else {
            return;
        };
        if self.outs[i].gone { return; }
        let g = crate::bar::nowplaying::Geom { past: self.dock_between(i, &g), ..g };
        let keys = if kind == Kind::Sys && i == self.active_out { self.popup_keys() } else { Keys::None };
        let output = self.outs[i].output.clone();
        let (at, hang, f) = (self.outs[i].bar_edge, (self.outs[i].hang() + g.past) as i32, crate::bar::nowplaying::F as i32);
        let d = self.outs[i].drop_mut(kind);
        if d.surf.surface.is_none() {
            let id = sid(i, kind);
            let ns = match kind {
                Kind::Np => "xiq-np",
                Kind::Sys => "xiq-sys",
                _ => "xiq-cal",
            };
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Top, ns.into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        // (Re)send all layer state when the geometry is unknown: on creation,
        // on a resize, and after an unmap — which resets a layer surface to
        // its just-created state (anchor, size, margins all forgotten).
        if d.geom != Some(g) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                // (From the bar's edge on, so that it is where the bar draws
                // its background, whatever the screen's size comes to.)
                let (anchor, margins) = match at {
                    Edge::Top => (Anchor::Top | Anchor::Left, [hang, 0, 0, g.margin_left]),
                    Edge::Bottom => (Anchor::Bottom | Anchor::Left, [0, 0, hang, g.margin_left]),
                    Edge::Left => (Anchor::Top | Anchor::Left, [g.top, 0, 0, hang - f]),
                    Edge::Right => (Anchor::Top | Anchor::Right, [g.top, hang - f, 0, 0]),
                };
                layer.set_anchor(anchor);
                layer.set_exclusive_zone(-1); // ignore reserved space: hang right under the bar
                keyboard(layer, keys); // reset too after an unmap
                layer.set_size(crate::app::up(g.w, d.surf.sc()), crate::app::up(g.h, d.surf.sc()));
                let [top, right, bottom, left] = margins.map(|m| upi(m, d.surf.sc()));
                layer.set_margin(top, right, bottom, left);
                // Unmapped: commit now to get a Configure. Mapped: the next
                // frame's commit carries it.
                if d.drawn_h.is_none() {
                    surface.commit();
                }
            }
            d.geom = Some(g);
            d.keys = keys;
            d.surf.change = Change::Full;
        }
    }

    pub fn render(&mut self, qh: &QueueHandle<AppState>) {
        if self.shm.is_none() || self.comp.is_none() {
            return;
        }
        for i in 0..self.outs.len() {
            self.apply_rescale(i, qh);
            // Every xiq surface here draws at the monitor's UI scale (the
            // wallpaper always at its native pixels).
            // Colours from this monitor's wallpaper (if matching), and its
            // own background look.
            N::set_wall_colours(self.outs[i].wall.col_shown);
            N::set_monitor_look(self.bar_prefs.of(&self.outs[i].name).look);
            let s = self.outs[i].ui_scale();
            N::border::set_size(s);
            self.outs[i].bar.scale = s;
            let wall = Kind::Wall.drop_idx();
            for (k, d) in self.outs[i].drops.iter_mut().enumerate() {
                d.surf.scale = if k == wall { 1.0 } else { s };
            }
            // (An applet may be without the border, and sees to it itself.)
            let deco = N::chrome_deco();
            self.outs[i].bar.redecorate(deco);
            for kind in [Kind::Carousel, Kind::Xlip, Kind::Xsboard, Kind::Settings, Kind::Dock, Kind::Previews, Kind::Notifs, Kind::Menu, Kind::Launcher] {
                self.outs[i].drop_mut(kind).surf.redecorate(deco);
            }
            self.join_dock(i);
            if self.outs[i].bar.ready() {
                self.render_bar(i, qh);
            }
            for kind in [Kind::Np, Kind::Cal] {
                if self.outs[i].drop(kind).surf.ready() {
                    self.render_drop(i, kind, qh);
                }
            }
            if self.outs[i].drop(Kind::Sys).surf.ready() {
                self.render_sys(i, qh);
            }
            for w in W::ALL {
                if self.outs[i].drop(Kind::W(w)).surf.ready() {
                    self.render_widget(i, Kind::W(w), qh);
                }
            }
            if self.outs[i].drop(Kind::Wall).surf.ready() {
                self.render_wall(i, qh);
            }
            if self.outs[i].drop(Kind::Carousel).surf.ready() {
                self.render_carousel(i, qh);
            }
            if self.outs[i].drop(Kind::Xlip).surf.ready() {
                self.render_xlip(i, qh);
            }
            if self.outs[i].drop(Kind::Xsboard).surf.ready() {
                self.render_xsboard(i, qh);
            }
            if self.outs[i].drop(Kind::Titles).surf.ready() {
                self.render_titles(i, qh);
            }
            if self.outs[i].drop(Kind::Titlebars).surf.ready() {
                self.render_titlebars(i, qh);
            }
            if self.outs[i].drop(Kind::Settings).surf.ready() {
                self.render_settings(i, qh);
            }
            if self.outs[i].drop(Kind::Dock).surf.ready() {
                self.render_dock(i, qh);
            }
            if self.outs[i].drop(Kind::Previews).surf.ready() {
                self.render_previews(i, qh);
            }
            if self.outs[i].drop(Kind::Notifs).surf.ready() {
                self.render_notes(i, qh);
            }
            if self.outs[i].drop(Kind::Menu).surf.ready() {
                self.render_menu(i, qh);
            }
            if self.outs[i].drop(Kind::Launcher).surf.ready() {
                self.render_launcher(i, qh);
            }
        }
        N::set_wall_colours(None);
        N::set_monitor_look(None);
        N::border::set_size(1.0);
    }

    /// How high panel `kind` of monitor `i` is, all out, and how far out it is.
    fn panel_out(&self, i: usize, kind: Kind) -> Option<(crate::bar::nowplaying::Geom, u32, f32)> {
        let g = self.outs[i].drop(kind).geom?;
        Some(match kind {
            Kind::Np => (g, g.h, self.np_ext.value()),
            Kind::Cal => (g, g.h, self.cal_ext.value()),
            _ => (g, (self.sys_body.value().round() as u32).min(g.h), self.sys_ext.value()),
        })
    }

    /// Panel `kind`'s background on monitor `i` as it is now (unrolled so
    /// far) — drawn by the bar, so bar and panel are one shape with one blur
    /// (two surfaces blurred apart left a seam). Along the bar it is where it is
    /// on the screen, and away from it where that is on the bar's surface.
    pub(super) fn panel_shape(&self, i: usize, kind: Kind) -> Option<crate::ui::scene::Item> {
        use crate::ui::scene::Item;
        if i != self.active_out {
            return None;
        }
        let (g, high, ext) = self.panel_out(i, kind)?;
        let (o, radius, color) = (&self.outs[i], 18.0, N::bar_bg());
        let at = o.bar_edge.side();
        let shown = g.shown(at, high, ext);
        if shown.w == 0 || shown.h == 0 {
            return None;
        }
        let (f, hang) = (crate::bar::nowplaying::F as f32, (o.hang() + g.past) as f32);
        // (Its far side as the compositor has it, not rounded to layout units.)
        let far = |px: u32| px as f32 / o.bar.sc() - hang;
        let (sw, sh) = o.bar.conf_px?;
        let (w, h) = (shown.w as f32, shown.h as f32);
        let (x, y) = match at {
            ScreenEdge::Top => (g.margin_left as f32 + f, hang),
            ScreenEdge::Bottom => (g.margin_left as f32 + f, far(sh) - h),
            ScreenEdge::Left => (hang, g.top as f32),
            ScreenEdge::Right => (far(sw) - w, g.top as f32),
        };
        if o.hang() + g.past > o.bar_h() {
            return Some(Item::Card { x, y, w, h, fillet: 0.0, top_radius: radius, radius, color });
        }
        Some(match at {
            ScreenEdge::Top => Item::Droplet { x, y, w, ext: h, fillet: f, radius, color },
            ScreenEdge::Bottom => Item::Rise { x, bottom: y + h, w, ext: h, fillet: f, radius, color },
            ScreenEdge::Left => Item::SideDrop { edge: x, top: y, h, ext: w, fillet: f, radius, color, left: true },
            ScreenEdge::Right => Item::SideDrop { edge: x + w, top: y, h, ext: w, fillet: f, radius, color, left: false },
        })
    }

    /// How deep the bar surface must be now, from the screen's edge on: as the
    /// bar is, or to the end of any panel that is (or is about to be) open.
    pub(super) fn bar_surface_h(&self, i: usize) -> u32 {
        let mut h = self.outs[i].surface_h();
        if i == self.active_out {
            let open = [(Kind::Np, self.np_ext.target().max(self.np_ext.value())), (Kind::Cal, self.cal_ext.target().max(self.cal_ext.value())), (Kind::Sys, self.sys_ext.target().max(self.sys_ext.value()))];
            for (k, e) in open {
                if e > 0.0 {
                    if let Some(g) = self.outs[i].drop(k).geom {
                        let o = &self.outs[i];
                        h = h.max(o.hang() + g.past + if o.bar_edge.vertical() { g.body_w } else { g.h } + 2);
                    }
                }
            }
        }
        // Room below the shapes for their shadow.
        if N::shadows() {
            h += crate::ui::render::deco::SHADOW_MARGIN;
        }
        h
    }

    pub(super) fn render_bar(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let Some((w, h)) = self.outs[i].bar.conf else {
            self.outs[i].bar.change = Change::Nothing;
            return;
        };
        // The bar's style (Settings → Bar): the notch below, or a classic bar.
        let prefs = self.bar_prefs.of(&self.outs[i].name);
        let (style, size) = (prefs.style, prefs.size);
        if (self.outs[i].bar_style, self.outs[i].bar_size) != (style, size) {
            self.bar_switch(i, style, size);
        }
        if self.outs[i].bar_edge != prefs.at() {
            return self.bar_moves(i, prefs.at());
        }
        let (bar_h, rest_h) = (size.h(), self.outs[i].surface_h());
        if style != STYLE_NOTCH {
            return self.render_classic_bar(i, qh, (w, h), style);
        }

        // Once the screen width is known, shrink to the notch footprint and
        // let the compositor center it (top-only anchor). This frame still
        // renders at the acked full width — the scene centers itself, so it
        // looks identical — and the next Configure brings the new size.
        if !self.outs[i].sized && !self.outs[i].measuring() {
            let o = &mut self.outs[i];
            let sw = if o.screen_w > 0 { o.screen_w } else { o.geom_w };
            if sw > 0 {
                o.screen_w = sw;
                if let Some(layer) = &o.bar.layer {
                    layer.set_anchor(Anchor::Top);
                    let sc = o.ui_scale();
                    layer.set_size(up(Geom::sized(sw, size).win_w, sc), up(rest_h, sc));
                    o.bar_req_h = rest_h;
                }
                o.shrunk(Geom::sized(sw, size).win_w);
            }
        }

        let fonts = self.fonts.as_ref().unwrap();
        let sw = if self.outs[i].screen_w > 0 { self.outs[i].screen_w } else { w };
        let g = Geom::sized(sw, size);
        let bar_w = g.bar_w.min(w);
        let bump_w = bump_width(&self.model, bar_w, fonts);
        let (_, line_h) = fonts.metrics(Family::Sans, 13.0);
        if self.outs[i].sized {
            // (Its art is as wide as it is: a wider bar makes it no larger.)
            let np_bar = bar_w.min(Geom::for_screen(sw).bar_w);
            if let Some(pg) = crate::bar::nowplaying::Geom::new(sw, np_bar, bump_w, line_h) {
                self.place_drop(i, Kind::Np, pg, qh);
            }
            if let Some(cg) = crate::bar::calendar::geom(sw, bump_w).filter(|_| N::CALENDAR) {
                self.place_drop(i, Kind::Cal, cg, qh);
            }
        }

        let reveal = self.reveal_of(i);
        let clock_out = !self.clock_shown(&self.outs[i].name);
        let drop_reveal = if prefs.np { self.drop_reveal.value() } else { 0.0 };
        // What is at the open bar's sides, and the song, which makes way for
        // it as the bar opens.
        let (sides, song_w) = self.notch_sides(i, w, bar_w, bump_w, reveal, drop_reveal);
        if self.outs[i].sized {
            // Beside the bump, or anywhere along a bar without one.
            let (mid, half) = (sw as i32 / 2, bar_w as i32 / 2 - (N::PAD_H + N::FILLET + 8) as i32);
            let past = bump_w as i32 / 2 + 2 * N::FILLET as i32;
            let middle = hangs_at(&sides, self.popups.from(), ScreenEdge::Top).map(|x| x as i32 + (sw as i32 - w as i32) / 2);
            let room = match middle {
                _ if clock_out => (mid - half, mid + half),
                Some(x) if x < mid => (mid - half, mid - past),
                _ => (mid + past, mid + half),
            };
            self.place_popup(i, middle, room, qh);
        }

        // Taller while a panel is open (it draws their backgrounds); back to
        // the bar's own height once they've all rolled up.
        let want_h = self.bar_surface_h(i);
        if self.outs[i].sized && self.outs[i].bar_req_h != want_h {
            let o = &mut self.outs[i];
            if let Some(layer) = &o.bar.layer {
                let sc = o.ui_scale();
                layer.set_size(up(g.win_w, sc), up(want_h, sc));
            }
            o.bar_req_h = want_h;
        }
        // Reserved space (Settings): what the bar takes at rest — all of it
        // pinned open, else the clock pill while it shows. (Hover-opening
        // floats over windows: no resizing them on every hover.)
        // (Reserving only with the pill always visible; else -1: ignore other
        // reserved space too, staying on the screen edge.)
        let zone = if !prefs.reserve || prefs.clock_mode != 0 || !self.outs[i].sized {
            -1
        } else if self.pinned {
            rest_h as i32
        } else {
            // What hangs from the top at rest: the clock pill, else (clock
            // off) the workspaces droplet in its place. (Not the song: it
            // comes and goes with playback — windows would jump.)
            let pill = prefs.clock && !self.clock_tucked(i);
            if pill {
                N::BUMP_H as i32
            } else if !prefs.clock && prefs.ws_drop {
                N::DROP_H as i32
            } else {
                -1
            }
        };
        if self.outs[i].bar_zone != zone {
            let o = &mut self.outs[i];
            if let Some(layer) = &o.bar.layer {
                layer.set_exclusive_zone(if zone < 0 { -1 } else { upi(zone, o.ui_scale()) });
            }
            o.bar_zone = zone;
            o.bar.change = Change::Full; // (applies with the next commit)
        }
        let panel_shapes: Vec<crate::ui::scene::Item> =
            [Kind::Np, Kind::Cal, Kind::Sys].iter().filter_map(|k| self.panel_shape(i, *k)).collect();

        // A tucked clock pill slides further up, out of the surface.
        // (With the clock off, the workspaces droplet in its place tucks
        // away as the pill would: autohide / dodge.)
        let ws_in_clock = clock_out && prefs.ws_drop;
        let tuck = if clock_out && !ws_in_clock { 0.0 } else { self.tuck_of(i) };
        let ws_drop = prefs.ws_drop;
        let ws_drop_reveal = self.ws_drop.value();
        let slide = ((1.0 - reveal) * bar_h as f32).round().max(0.0) as u32;
        // Everything shifts up by `shift`: the bar's slide plus the pill's tuck.
        let shift = slide + super::input::pill_rise(tuck).round() as u32;
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, model, shm, comp, ws_anim, ws_ind, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let out = &mut outs[i];
        let alpha = reveal.clamp(0.0, 1.0);

        // The workspaces droplet: this output's dots, the bar's animations.
        use crate::bar::notch::{ws_droplet_items, DropAt, WsDot};
        let dots: Vec<WsDot> = if ws_drop {
            model
                .comp
                .on_output_named(&out.name)
                .map(|ws| WsDot {
                    active: ws.active,
                    act: ws_anim.get(&ws.id).map_or(ws.active as u8 as f32, |a| a.active.value()),
                    urgent: ws.urgent,
                    occupied: model.comp.windows.iter().any(|x| x.ws_id == Some(ws.id)),
                })
                .collect()
        } else {
            Vec::new()
        };
        let ind = ws_ind.get(&out.name).map(|i| (i.left.value(), i.right.value()));

        // model -> scene tree -> display list -> pixels.
        let root = notch_scene(model, alpha, size, prefs.date, bar_w, bump_w, g.side_f, slide, clock_out);
        // (Laid out in the bar's own height: the surface may be taller while
        // a panel is open — that part only holds the panels' backgrounds.)
        let mut items = crate::ui::scene::layout(&root, w, h.min(rest_h), fonts);
        items.extend(sides);
        // The open panels' backgrounds, under everything (the surface is
        // centred on the screen: screen x -> surface x).
        let left = (out.screen_w as f32 - w as f32) / 2.0;
        let mut shapes = panel_shapes;
        for s in &mut shapes {
            if let crate::ui::scene::Item::Droplet { x, .. } = s {
                *x -= left;
            }
        }
        items.splice(0..0, shapes);
        // The clock is out on the desktop: the bar has no bump, so at rest
        // nothing shows — the bump's input region stays, so hovering the top
        // centre still opens the bar.
        let hidden = clock_out && reveal < 0.02;
        out.hits = hit_targets(&items, bar_h);
        // The sliding indicator rides on top of the dots, positioned from the
        // row's start (the first workspace slot never moves).
        let row_start = out
            .hits
            .iter()
            .filter(|h| matches!(h.target, Target::Workspace(_)))
            .map(|h| h.track)
            .min_by_key(|t| t.x);
        if let (Some(t), Some(ind)) = (row_start, ws_ind.get(&out.name)) {
            let (l, r) = (ind.left.value(), ind.right.value());
            items.push(crate::ui::scene::Item::Pill {
                x: t.x as f32 + l,
                y: t.y as f32,
                w: (r - l).max(N::WS_H as f32),
                h: N::WS_H as f32,
                color: fade(N::accent(), alpha),
            });
        }
        if hidden {
            items.clear(); // the bar's away: only the droplets below
        }
        if ws_drop {
            // The workspace dots: their own droplet right of the clock pill
            // (tucking away with it: autohide / dodge), or in its place with
            // the clock off. Both roll up into the bar like the song.
            let (anchor, out_of_sight) = if clock_out { (DropAt::InClock, tuck) } else { (DropAt::RightOfClock, tuck) };
            ws_droplet_items(&mut items, &dots, bar_h, w, bump_w, reveal, slide, ws_drop_reveal * (1.0 - out_of_sight), anchor, ind);
        }
        // The song where it always hangs, left of the clock pill (or where
        // it would be: it shows with the clock off too).
        out.np_zone = droplet_items(&mut items, &model.np.song, bar_h, w, bump_w, reveal, slide, drop_reveal, song_w);
        // Input region = exactly what is painted: the visible part of the bar
        // body plus the bump. Without this the whole rectangular surface
        // (transparent area beside the bump, the hidden bar while collapsed)
        // catches the pointer and opens the bar.
        let input = notch_input(w, bar_w, bar_h, bump_w, shift).to_vec();
        // Partial redraw: while the bar rests (no slide), only the region
        // whose items changed is redrawn — hover tints, the indicator, a
        // level, the clock. A sliding bar moves every pixel: full frame.
        let changed = if shift == 0 && out.bar.prev_slide == Some(0) {
            match crate::ui::scene::damage(&out.bar.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if out.bar.input.as_ref() == Some(&input) => {
                    out.bar.change = Change::Nothing; // identical frame: skip
                    return;
                }
                None => Some(Rect::new(0, 0, 0, 0)), // only the input region changed
            }
        } else {
            None
        };
        // Frosted bar (translucent theme background): blur behind the body
        // and the bump.
        // Traced from the notch (and the song droplet) itself: the side
        // flares and the bump's fillets frost too. The frame is drawn then
        // shifted up by `slide`, so the region shifts with it.
        // (Hidden bar: only the droplets, if any, to frost.)
        let shapes: Vec<crate::ui::scene::Item> =
            items.iter().filter(|it| matches!(it, crate::ui::scene::Item::Notch { .. } | crate::ui::scene::Item::Hang { .. } | crate::ui::scene::Item::Droplet { .. })).cloned().collect();
        let frost = out.bar.frost_slid(frost_theme, &shapes, (ScreenEdge::Top, shift), fonts);
        out.bar.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline / shadow around the notch and its droplets; the screen's
        // top edge (where the frame's top sits before the slide) gets none.
        let deco = N::chrome_deco();
        let open = crate::ui::render::deco::Open { top_row: (slide as f32 * out.bar.sc()).round() as u32, ..crate::ui::render::deco::Open::TOP };
        let mut deco_c = out.bar.deco.take_out();
        let committed = out.bar.present(shm, comp, qh, sid(i, Kind::Bar), input, changed, |b, clip| {
            // Transparent background; the notch silhouette is opaque.
            b.clipped(clip).fill(0);
            deco_c.under(&mut b.clipped(clip), &shapes, deco, open, fonts);
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
            deco_c.over(&mut b.clipped(clip), deco);
            // Animated slide in pixels (negative layer-shell margins are not
            // portable — niri clamps them to zero): reveal 0 -> the bar is
            // pushed up out of the surface and only the bump peeks at the
            // screen top; reveal 1 -> everything is flush at y=0. (Only on
            // full frames: `changed` is None whenever slide > 0.)
            if shift > 0 {
                b.shift_up(shift);
            }
        });
        // (Back for the next frame: kept up to date, and it tells the next
        // commit there's a shadow to repaint around changes.)
        out.bar.deco = deco_c;
        if committed {
            out.bar.prev_items = items;
            out.bar.prev_slide = Some(shift);
        }
    }

    /// The parts at the open notch's sides, on a surface `w` wide, and how
    /// wide the song beside them is.
    fn notch_sides(&mut self, i: usize, w: u32, bar_w: u32, bump_w: u32, reveal: f32, drop_reveal: f32) -> (Vec<crate::ui::scene::Item>, f32) {
        let song = self.drop_w.value();
        if reveal < 0.001 {
            return (Vec::new(), song);
        }
        let tray = self.tray_icons();
        let Some(fonts) = self.fonts.as_ref() else { return (Vec::new(), song) };
        let prefs = self.bar_prefs.of(&self.outs[i].name);
        let (size, parts) = (prefs.size, prefs.arranged());
        let look = self.look(reveal.clamp(0.0, 1.0));
        let show = Show {
            model: &self.model,
            look: &look,
            output: &self.outs[i].name,
            stats: &self.sys_stats,
            snap: &self.sys_snap,
            tray: &tray,
            title: None,
            style: STYLE_NOTCH,
            size,
            at: ScreenEdge::Top,
            pinned: self.popups.pinned().filter(|_| i == self.active_out),
            fonts,
        };
        let middle = crate::bar::notch::middle_half(&self.model, size, prefs.date, fonts);
        let there = (drop_reveal > 0.01).then_some(song);
        let ([left, right], short) = crate::bar::notch::sides(bar_w, bump_w, middle, there, show.whole(&parts, Side::Left));
        let x = (w - bar_w) / 2;
        let place = |outer, room| Place { y: 0, h: size.h(), outer, room };
        let mut items = show.lay(&parts, Side::Left, place(x + N::PAD_H, left)).0;
        items.extend(show.lay(&parts, Side::Right, place((x + bar_w).saturating_sub(N::PAD_H), right)).0);
        let song = if there.is_some() { song + (short - song) * reveal.clamp(0.0, 1.0) } else { song };
        (items, song)
    }

    /// What the bar's parts are drawn with now.
    pub(super) fn look(&self, alpha: f32) -> Look<'_> {
        Look {
            alpha,
            ws: &self.ws_anim,
            vol: self.vol_disp.value(),
            bright: self.bright_disp.value(),
            mute: self.mute_disp.value(),
            night: self.night_disp.value(),
            heart: self.heart.look(),
            lit: self.popups.lit(),
        }
    }

    /// The current track's art at `size`² (else the largest there is).
    pub(super) fn art_px(&self, size: u32) -> Option<std::sync::Arc<Vec<u32>>> {
        let mine = self.art_scaled.iter().filter(|(u, _, _)| *u == self.model.np.art_url);
        mine.clone().find(|(_, s, _)| *s == size).or_else(|| mine.max_by_key(|(_, s, _)| *s)).map(|(_, _, px)| px.clone())
    }

    /// Cover-scaled art at `size`² for a now-playing panel / widget.
    pub(super) fn prepare_art(&mut self, size: u32) {
        if size == 0 {
            return;
        }
        let url = self.model.np.art_url.clone();
        self.art_scaled.retain(|(u, _, _)| *u == url);
        if !self.art_scaled.iter().any(|(_, s, _)| *s == size) {
            // (The decoded image is kept while the track plays: another size
            // can come along — another monitor's scale, a widget.)
            match self.art.as_ref() {
                Some((u, img)) if *u == url => {
                    let px = crate::bar::art::cover_square(img, size);
                    if self.art_scaled.len() >= 4 {
                        self.art_scaled.remove(0);
                    }
                    self.art_scaled.push((url.clone(), size, std::sync::Arc::new(px)));
                    self.trim_due = true;
                }
                _ if !url.is_empty() && self.art_refetch != Some(size) => {
                    self.art_refetch = Some(size);
                    if let Some(l) = self.art_loader.as_ref() {
                        l.request(&url);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn render_drop(&mut self, i: usize, kind: Kind, qh: &QueueHandle<AppState>) {
        // Cover-scale the art once per (track, size) and drop the decoded
        // full-size image (1.6 MB for Spotify's 640²): only the scaled copy
        // is kept. A new size (rare) re-decodes from the disk cache.
        // Only while the panel shows: a now-playing widget scales the same
        // art to its own size, and two sizes fighting over one cache would
        // flip between art and placeholder.
        if kind == Kind::Np && (self.np_ext.target() > 0.0 || self.np_ext.value() > 0.0) {
            if let Some(g) = self.outs[i].drop(Kind::Np).geom {
                // (At the pixels it takes on this monitor's UI scale.)
                self.prepare_art(up(crate::bar::nowplaying::art_size(&g), self.outs[i].ui_scale()));
            }
        }
        let art = self.outs[i].drop(Kind::Np).geom.and_then(|g| self.art_px(up(crate::bar::nowplaying::art_size(&g), self.outs[i].ui_scale())));
        let month = crate::bar::calendar::Month::new(self.today, self.cal_offset);
        let ext = match kind {
            _ if i != self.active_out => 0.0, // panels live on the active output
            Kind::Cal => self.cal_ext.value(),
            _ => self.np_ext.value(),
        };
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, model, shm, comp, np_pos, drop_hover_target, trim_due, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let at = outs[i].bar_edge.side();
        let d = outs[i].drop_mut(kind);
        let Some(g) = d.geom else {
            d.surf.change = Change::Nothing;
            return;
        };
        let shown = g.shown(at, g.h, ext);
        // (How far out it is: 0 is all in.)
        let ext_h = if at.upright() { shown.w } else { shown.h };
        if ext_h == 0 && d.drawn_h.is_none_or(|h| h == 0) {
            // Rolled up and the blank frame is on screen: let the buffers go.
            if d.drawn_h == Some(0) {
                d.surf.unmap();
                d.drawn_h = None;
                d.geom = None; // unmapped = reset: re-send everything
                *trim_due = true;
            }
            d.surf.change = Change::Nothing;
            return;
        }
        if d.surf.request_map() {
            return; // reopening: wait for the Configure
        }
        let items = match kind {
            Kind::Np => {
                let (_, line_h) = fonts.metrics(Family::Sans, 13.0);
                d.hits = crate::bar::nowplaying::hits(&g, line_h);
                crate::bar::nowplaying::items(&g, &model.np, *np_pos, ext_h.min(g.h), *drop_hover_target, art.as_ref(), fonts)
            }
            _ => {
                d.hits = crate::bar::calendar::hits(&month, fonts);
                crate::bar::calendar::items(&g, &month, ext_h.min(g.h), *drop_hover_target, fonts)
            }
        };
        // (The background is drawn — and frosted — by the bar: here only
        // the content, over it.)
        let mut items = items;
        cut(&mut items, shown);
        // Hover only once it is meaningfully open (Droplet.qml: ext > 0.05),
        // and only over the body that has unrolled so far.
        let input = if ext > 0.05 { vec![[shown.x as i32, shown.y as i32, shown.w as i32, shown.h as i32]] } else { vec![] };
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            Some(r) => Some(r),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() => {
                d.surf.change = Change::Nothing; // identical frame: skip
                return;
            }
            None => None,
        };
        let _ = frost_theme;
        let frost: Option<Vec<[i32; 4]>> = None;
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let committed = d.surf.present(shm, comp, qh, sid(i, kind), input, changed, |b, clip| {
            crate::bar::nowplaying::draw(b, &items, shown, clip, fonts);
        });
        if committed {
            d.drawn_h = Some(ext_h);
            d.surf.prev_items = items;
            if ext_h == 0 {
                // Come back once this blank frame is shown, to unmap.
                d.surf.change = Change::Full;
            }
        }
    }
}
