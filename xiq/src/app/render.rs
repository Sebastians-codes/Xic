//! Creating surfaces and turning state into frames: the bar and the
//! droplet panels.

use super::*;

/// Where the notch bar takes the pointer, slid up by `shift`: its body and
/// the clock pill's bump.
pub(super) fn notch_input(w: u32, bar_w: u32, bump_w: u32, shift: u32) -> [[i32; 4]; 2] {
    let mut k = input_key(w, bar_w, bump_w, shift);
    if k[7] < 4 {
        // Tucked away: a thin strip at the screen edge peeks it out.
        k[5] = 0;
        k[7] = 4;
    }
    [[k[0], k[1], k[2], k[3]], [k[4], k[5], k[6], k[7]]]
}

/// For a panel that has the keyboard to itself, as something is typed into
/// it, or none.
pub(super) fn keyboard(keys: bool) -> KeyboardInteractivity {
    if keys { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None }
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
            layer.set_size(0, up(N::SURFACE_H, self.outs[i].ui_scale()));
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
    /// top-left with margins: it sits right under the bar, at the x
    /// Notch.qml computes for it. It stays unmapped (no buffer) until it
    /// first opens.
    pub(super) fn place_drop(&mut self, i: usize, kind: Kind, g: crate::bar::nowplaying::Geom, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else {
            return;
        };
        if self.outs[i].gone { return; }
        let keys = kind == Kind::Sys && i == self.active_out && self.password_wants_keys();
        let output = self.outs[i].output.clone();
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
                layer.set_layer(Layer::Top); // reset too after an unmap
                layer.set_anchor(Anchor::Top | Anchor::Left);
                layer.set_exclusive_zone(-1); // ignore reserved space: hang right under the bar
                layer.set_keyboard_interactivity(keyboard(keys));
                layer.set_size(crate::app::up(g.w, d.surf.sc()), crate::app::up(g.h, d.surf.sc()));
                layer.set_margin(crate::app::upi(N::BAR_H as i32, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(g.margin_left, d.surf.sc()));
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
            self.outs[i].bar.scale = s;
            let wall = Kind::Wall.drop_idx();
            for (k, d) in self.outs[i].drops.iter_mut().enumerate() {
                d.surf.scale = if k == wall { 1.0 } else { s };
            }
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
            if self.outs[i].drop(Kind::Titles).surf.ready() {
                self.render_titles(i, qh);
            }
            if self.outs[i].drop(Kind::Settings).surf.ready() {
                self.render_settings(i, qh);
            }
            if self.outs[i].drop(Kind::Dock).surf.ready() {
                self.render_dock(i, qh);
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
    }

    /// Panel `kind`'s background on monitor `i` as it is now (unrolled so
    /// far), in screen coordinates — drawn by the bar, so bar and panel are
    /// one shape with one blur (two surfaces blurred apart left a seam).
    pub(super) fn panel_shape(&self, i: usize, kind: Kind) -> Option<crate::ui::scene::Item> {
        if i != self.active_out {
            return None;
        }
        let g = self.outs[i].drop(kind).geom?;
        let ext_h = match kind {
            Kind::Np => g.ext_h(self.np_ext.value()),
            Kind::Cal => g.ext_h(self.cal_ext.value()),
            _ => ((self.sys_body.value() * self.sys_ext.value().clamp(0.0, 1.0)).round() as u32).min(g.h),
        };
        if ext_h == 0 {
            return None;
        }
        let f = crate::bar::nowplaying::F as f32;
        Some(crate::ui::scene::Item::Droplet {
            x: g.margin_left as f32 + f,
            y: N::BAR_H as f32,
            w: g.body_w as f32,
            ext: ext_h as f32,
            fillet: f,
            radius: 18.0,
            color: N::bar_bg(),
        })
    }

    /// How tall the bar surface must be now: its own height, or down to the
    /// bottom of any panel that is (or is about to be) open.
    pub(super) fn bar_surface_h(&self, i: usize) -> u32 {
        let mut h = N::SURFACE_H;
        if i == self.active_out {
            let open = [(Kind::Np, self.np_ext.target().max(self.np_ext.value())), (Kind::Cal, self.cal_ext.target().max(self.cal_ext.value())), (Kind::Sys, self.sys_ext.target().max(self.sys_ext.value()))];
            for (k, e) in open {
                if e > 0.0 {
                    if let Some(g) = self.outs[i].drop(k).geom {
                        h = h.max(N::BAR_H + g.h + 2);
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
        let style = self.bar_style(i);
        if self.outs[i].bar_style != style {
            self.bar_style_switch(i, style);
        }
        if style != STYLE_NOTCH {
            return self.render_classic_bar(i, qh, w, h, style);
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
                    layer.set_size(up(Geom::for_screen(sw).win_w, sc), up(N::SURFACE_H, sc));
                    o.bar_req_h = N::SURFACE_H;
                }
                o.shrunk(Geom::for_screen(sw).win_w);
            }
        }

        let fonts = self.fonts.as_ref().unwrap();
        let sw = if self.outs[i].screen_w > 0 { self.outs[i].screen_w } else { w };
        let g = Geom::for_screen(sw);
        let bar_w = g.bar_w.min(w);
        let bump_w = bump_width(&self.model, bar_w, fonts);
        let (_, line_h) = fonts.metrics(Family::Sans, 13.0);
        if self.outs[i].sized {
            if let Some(pg) = crate::bar::nowplaying::Geom::new(sw, bar_w, bump_w, line_h) {
                self.place_drop(i, Kind::Np, pg, qh);
            }
            if let Some(cg) = crate::bar::calendar::geom(sw, bump_w).filter(|_| N::CALENDAR) {
                self.place_drop(i, Kind::Cal, cg, qh);
            }
            if self.sys_body.target() > 0.0 || self.outs[i].drop(Kind::Sys).drawn_h.is_some() {
                if let Some(sg) = crate::bar::syspanel::geom(sw, bar_w, bump_w, self.sys_surf_h()) {
                    self.place_drop(i, Kind::Sys, sg, qh);
                }
            }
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
        let bm = self.bar_prefs.of(&self.outs[i].name);
        let zone = if !bm.reserve || bm.clock_mode != 0 || !self.outs[i].sized {
            -1
        } else if self.pinned {
            N::SURFACE_H.min(N::BAR_H + N::BUMP_H) as i32
        } else {
            // What hangs from the top at rest: the clock pill, else (clock
            // off) the workspaces droplet in its place. (Not the song: it
            // comes and goes with playback — windows would jump.)
            let pill = bm.clock && !self.clock_tucked(i);
            if pill {
                N::BUMP_H as i32
            } else if !bm.clock && bm.ws_drop {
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

        let reveal = self.reveal_of(i);
        // A now-playing widget on this monitor replaces the song droplet.
        // (Or switched off for this monitor in Settings.)
        let name = &self.outs[i].name;
        let np_widget = !self.bar_prefs.np(name);
        let clock_out = !self.clock_shown(name);
        // A tucked clock pill slides further up, out of the surface.
        // (With the clock off, the workspaces droplet in its place tucks
        // away as the pill would: autohide / dodge.)
        let ws_in_clock = clock_out && self.bar_prefs.of(name).ws_drop;
        let tuck = if clock_out && !ws_in_clock { 0.0 } else { self.tuck_of(i) };
        let drop_reveal = if np_widget { 0.0 } else { self.drop_reveal.value() };
        let ws_drop = self.bar_prefs.of(name).ws_drop;
        let ws_drop_reveal = self.ws_drop.value();
        let drop_w = self.drop_w.value();
        let slide = ((1.0 - reveal) * N::BAR_H as f32).round().max(0.0) as u32;
        // Everything shifts up by `shift`: the bar's slide plus the pill's tuck.
        let shift = slide + super::input::pill_rise(tuck).round() as u32;
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, model, shm, comp, ws_anim, ws_ind, vol_disp, bright_disp, mute_disp, night_disp, sys_dot_disp, .. } =
            self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let out = &mut outs[i];
        let look = Look {
            alpha: reveal.clamp(0.0, 1.0),
            ws: ws_anim,
            vol: vol_disp.value(),
            bright: bright_disp.value(),
            mute: mute_disp.value(),
            night: night_disp.value(),
            sys: sys_dot_disp.value(),
        };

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
        let root = notch_scene(model, &look, &out.name, bar_w, bump_w, g.side_f, slide, clock_out);
        // (Laid out in the bar's own height: the surface may be taller while
        // a panel is open — that part only holds the panels' backgrounds.)
        let mut items = crate::ui::scene::layout(&root, w, h.min(N::SURFACE_H), fonts);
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
        out.hits = hit_targets(&items);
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
                color: fade(N::accent(), look.alpha),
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
            ws_droplet_items(&mut items, &dots, w, bump_w, reveal, slide, ws_drop_reveal * (1.0 - out_of_sight), anchor, ind);
        }
        // The song where it always hangs, left of the clock pill (or where
        // it would be: it shows with the clock off too).
        out.np_zone = droplet_items(&mut items, &model.np.song, w, bump_w, reveal, slide, drop_reveal, drop_w);
        // Input region = exactly what is painted: the visible part of the bar
        // body plus the bump. Without this the whole rectangular surface
        // (transparent area beside the bump, the hidden bar while collapsed)
        // catches the pointer and opens the bar.
        let input = notch_input(w, bar_w, bump_w, shift).to_vec();
        // Partial redraw: while the bar rests (no slide), only the region
        // whose items changed is redrawn — hover tints, the indicator, a
        // level, the clock. A sliding bar moves every pixel: full frame.
        let changed = if shift == 0 && out.bar.prev_slide == Some(0) {
            match crate::ui::scene::damage(&out.bar.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if out.bar.input.as_ref() == Some(&input) && out.bar.settled() => {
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
        let d = outs[i].drop_mut(kind);
        let Some(g) = d.geom else {
            d.surf.change = Change::Nothing;
            return;
        };
        let ext_h = g.ext_h(ext);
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
                crate::bar::nowplaying::items(&g, &model.np, *np_pos, ext_h, *drop_hover_target, art.as_ref(), fonts)
            }
            _ => {
                d.hits = crate::bar::calendar::hits(&month, fonts);
                crate::bar::calendar::items(&g, &month, ext_h, *drop_hover_target, fonts)
            }
        };
        // (The background is drawn — and frosted — by the bar: here only
        // the content, over it.)
        let mut items = items;
        if let Some(crate::ui::scene::Item::Droplet { color, .. }) = items.first_mut() {
            *color = [0, 0, 0, 0];
        }
        // Hover only once it is meaningfully open (Droplet.qml: ext > 0.05),
        // and only over the body that has unrolled so far.
        let input = if ext > 0.05 { vec![[crate::bar::nowplaying::F as i32, 0, g.body_w as i32, ext_h as i32]] } else { vec![] };
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            Some(r) => Some(r),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                d.surf.change = Change::Nothing; // identical frame: skip
                return;
            }
            None => None,
        };
        let _ = frost_theme;
        let frost: Option<Vec<[i32; 4]>> = None;
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let committed = d.surf.present(shm, comp, qh, sid(i, kind), input, changed, |b, clip| {
            crate::bar::nowplaying::draw(b, &items, ext_h, clip, fonts);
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
