//! Layer surfaces: which surface is which (`Kind`, `sid`), and `Surf` —
//! buffers, frame pacing, input region, presenting a frame.

use super::dock::Edge;
use super::*;
use crate::ui::scene::ScreenEdge;

/// Which of an output's surfaces something refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bar,
    /// Now-playing droplet panel.
    Np,
    /// Calendar droplet panel.
    Cal,
    /// The app launcher panel (bottom edge).
    Launcher,
    /// System droplet panel (under the sys dot).
    Sys,
    /// A widget's right-click menu.
    Menu,
    /// A desktop widget.
    W(W),
    /// The notification stack (one surface per monitor).
    Notifs,
    /// The wallpaper (background layer).
    Wall,
    /// The wallpaper carousel (picker).
    Carousel,
    /// The dock.
    Dock,
    /// The settings panel.
    Settings,
    /// The titles of the compositor's cards (Alt+Tab on xic).
    Titles,
    /// What is on windows' titlebars, which the compositor takes from it.
    Titlebars,
    /// xlip: the clips of games, and their editor.
    Xlip,
    /// The soundboard.
    Xsboard,
    /// The windows of a dock icon, small beside it.
    Previews,
}

/// Number of distinct [`Kind`]s (`Kind::code` < this; 5 bits in `sid`).
pub const KINDS: usize = 16 + W::ALL.len();

impl Kind {
    /// Dense code: 0 = bar, then the panels, then one per widget.
    pub fn code(self) -> usize {
        match self {
            Kind::Bar => 0,
            Kind::Np => 1,
            Kind::Cal => 2,
            Kind::Launcher => 3,
            Kind::Sys => 4,
            Kind::Menu => 5,
            Kind::W(w) => 6 + w.idx(),
            Kind::Notifs => 6 + W::ALL.len(),
            Kind::Wall => 7 + W::ALL.len(),
            Kind::Carousel => 8 + W::ALL.len(),
            Kind::Dock => 9 + W::ALL.len(),
            Kind::Settings => 10 + W::ALL.len(),
            Kind::Titles => 11 + W::ALL.len(),
            Kind::Xlip => 12 + W::ALL.len(),
            Kind::Xsboard => 13 + W::ALL.len(),
            Kind::Titlebars => 14 + W::ALL.len(),
            Kind::Previews => 15 + W::ALL.len(),
        }
    }

    pub fn from_code(c: usize) -> Kind {
        match c {
            1 => Kind::Np,
            2 => Kind::Cal,
            3 => Kind::Launcher,
            4 => Kind::Sys,
            5 => Kind::Menu,
            c if (6..6 + W::ALL.len()).contains(&c) => Kind::W(W::ALL[c - 6]),
            c if c == 6 + W::ALL.len() => Kind::Notifs,
            c if c == 7 + W::ALL.len() => Kind::Wall,
            c if c == 8 + W::ALL.len() => Kind::Carousel,
            c if c == 9 + W::ALL.len() => Kind::Dock,
            c if c == 10 + W::ALL.len() => Kind::Settings,
            c if c == 11 + W::ALL.len() => Kind::Titles,
            c if c == 12 + W::ALL.len() => Kind::Xlip,
            c if c == 13 + W::ALL.len() => Kind::Xsboard,
            c if c == 14 + W::ALL.len() => Kind::Titlebars,
            c if c == 15 + W::ALL.len() => Kind::Previews,
            _ => Kind::Bar,
        }
    }

    /// Index into `Out::drops` (everything but the bar).
    pub(super) fn drop_idx(self) -> usize {
        assert!(self != Kind::Bar, "the bar is not a droplet");
        self.code() - 1
    }

    /// The desktop widgets showing (part of) this panel.
    pub fn widgets(self) -> &'static [W] {
        match self {
            Kind::Np => &[W::Np],
            Kind::Cal => &[W::Cal],
            Kind::Sys => &[W::Stats, W::Net, W::Bt, W::Audio, W::Night, W::Power],
            _ => &[],
        }
    }

    /// Surfaces that belong to the bar (hovering them makes their output
    /// the active one); not the launcher, widgets or the menu.
    pub fn follows_bar(self) -> bool {
        matches!(self, Kind::Bar | Kind::Np | Kind::Cal | Kind::Sys)
    }

    pub fn is_widget(self) -> bool {
        matches!(self, Kind::W(_))
    }
}

/// Surface user-data id: output index plus a 5-bit [`Kind::code`]. Used
/// for the wl_surface, layer surface, frame callbacks and buffers.
pub fn sid(out: usize, kind: Kind) -> u32 {
    (out as u32) << 5 | kind.code() as u32
}

/// Inverse of [`sid`].
pub fn unsid(id: u32) -> (usize, Kind) {
    ((id >> 5) as usize, Kind::from_code((id & 31) as usize))
}

/// A droplet panel surface (now playing or calendar) and its layout state.
#[derive(Default)]
pub struct Drop {
    pub surf: Surf,
    /// Geometry last sent to the compositor.
    pub geom: Option<crate::bar::nowplaying::Geom>,
    /// Where on the screen it was last put, of those that can stand anywhere.
    pub(super) stand: Option<super::stand::Stand>,
    /// Pointer targets (panel surface coordinates).
    pub hits: Vec<Hit>,
    /// Unrolled height of the last frame (skip redrawing 0 -> 0).
    pub(super) drawn_h: Option<u32>,
    /// Its part of the keyboard, as last told to the compositor.
    pub(super) keys: super::popups::Keys,
    /// Widgets: margins (left, top) last committed, and whether the surface
    /// is on the Top layer (while detaching) rather than Bottom.
    pub(super) pos: Option<(i32, i32)>,
    pub(super) on_top: bool,
    /// The position the compositor is known to have applied (confirmed by
    /// a `wl_display.sync` after the move): pointer coordinates are
    /// relative to this, not to `pos`, until the sync comes back.
    pub applied: Option<(i32, i32)>,
    /// Widgets: the surface's room around them.
    pub(super) room: Room,
}

/// A widget surface's room for its shadow (layout px): up to `side` left of
/// and `top` above the widget's place, and the whole surface's size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub side: u32,
    pub top: u32,
    pub w: u32,
    pub h: u32,
}

impl Room {
    /// The room a widget of body and fillets `w`×`h` wants: a shadow's
    /// margin beyond its card, which has a fillet of `f` to each side.
    pub fn of(w: u32, h: u32, f: u32, shadow: bool) -> Room {
        let m = if shadow { crate::ui::render::deco::SHADOW_MARGIN } else { 0 };
        let side = m.saturating_sub(f);
        Room { side, top: m, w: w + 2 * side, h: h + 2 * m }
    }

    /// How far the surface of a widget at `pos` starts left of and above it:
    /// as much of the room as the screen has there.
    pub fn inset(&self, pos: (i32, i32)) -> (u32, u32) {
        (pos.0.clamp(0, self.side as i32) as u32, pos.1.clamp(0, self.top as i32) as u32)
    }
}

/// User data of the sync sent after moving a widget: its surface id and
/// the margins that commit applied.
#[derive(Clone, Copy, Debug)]
pub struct MoveSync {
    pub sid: u32,
    pub pos: (i32, i32),
}

/// Per-buffer-slot damage bookkeeping for partial redraws.
///
/// With double buffering, the slot being drawn last showed a frame from two
/// commits ago, so it must catch up on everything that changed since —
/// including what changed while the *other* slot was on screen. Each slot
/// accumulates the regions changed while it was not drawn into.
#[derive(Default)]
pub struct Damage {
    pending: Vec<Option<Rect>>,
}

impl Damage {
    /// New buffers (or a resize): every slot needs a full paint.
    pub fn reset(&mut self, slots: usize, full: Rect) {
        self.pending = vec![Some(full); slots];
    }

    /// A frame that changed `changed` is drawn into `slot`: returns the
    /// region that slot must repaint, and records `changed` for the others.
    pub fn frame(&mut self, slot: usize, changed: Rect) -> Rect {
        let repaint = self.pending.get(slot).copied().flatten().map_or(changed, |p| Rect::union(p, changed));
        for (i, p) in self.pending.iter_mut().enumerate() {
            *p = if i == slot { None } else { Some(p.map_or(changed, |q| Rect::union(q, changed))) };
        }
        repaint
    }
}

/// One layer surface and everything needed to present frames on it.
#[derive(Default)]
pub struct Surf {
    pub surface: Option<WlSurface>,
    pub layer: Option<ZwlrLayerSurfaceV1>,
    /// Acked size from the last Configure, in layout coordinates (the
    /// compositor's size divided by the UI scale).
    pub conf: Option<(u32, u32)>,
    /// The same in pixels (what the buffers are).
    pub conf_px: Option<(u32, u32)>,
    /// UI scale (0 = unset = 1): pixels per layout unit.
    pub scale: f32,
    pub buffers: Option<ShmBuffers>,
    pub frame_cb: Option<WlCallback>,
    pub(super) frame_at: Option<Instant>,
    pub change: Change,
    /// Last input region sent (rects), to avoid re-sending identical ones.
    pub(super) input: Option<Vec<[i32; 4]>>,
    pub(super) damage: Damage,
    /// Display list of the last committed frame (partial-redraw diffing).
    pub(super) prev_items: Vec<crate::ui::scene::Item>,
    /// The bar's slide in the last committed frame.
    pub(super) prev_slide: Option<u32>,
    /// Committed without a buffer to (re)map; waiting for the Configure.
    pub(crate) awaiting_conf: bool,
    /// Compositor blur behind this surface (created on first use; one per
    /// wl_surface for its lifetime), and the region last sent.
    pub(super) blur: Option<wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1>,
    pub(super) blur_sent: Option<Vec<[i32; 4]>>,
    /// What shows it fainter as a whole, and the factor it was given last (see
    /// `veil`).
    pub(super) veiled: Option<(wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1, u32)>,
    /// The shapes the blur region was last traced from, the size it was, and
    /// that region.
    blur_shapes: Vec<crate::ui::scene::Item>,
    blur_size: (u32, u32),
    blur_traced: Vec<[i32; 4]>,
    /// Outline / shadow coverage around its shapes (see `ui::render::deco`).
    pub(super) deco: crate::ui::render::deco::Cache,
}

/// Layout -> compositor (pixel) units at scale `s`.
pub fn up(v: u32, s: f32) -> u32 {
    (v as f32 * s).round() as u32
}
pub fn upi(v: i32, s: f32) -> i32 {
    (v as f32 * s).round() as i32
}
fn up_rects(rs: &[[i32; 4]], s: f32) -> Vec<[i32; 4]> {
    if (s - 1.0).abs() < 1e-4 {
        return rs.to_vec();
    }
    rs.iter()
        .map(|r| {
            let (x0, y0) = ((r[0] as f32 * s).floor() as i32, (r[1] as f32 * s).floor() as i32);
            let (x1, y1) = (((r[0] + r[2]) as f32 * s).ceil() as i32, ((r[1] + r[3]) as f32 * s).ceil() as i32);
            [x0, y0, x1 - x0, y1 - y0]
        })
        .collect()
}

/// What `shapes` cover wholly of a surface of `w`×`h` pixels at scale `s`, as
/// rectangles in pixels; rows that are alike are one. (A pixel they cover in
/// part is left out: a region has whole ones only, and there it would show as
/// steps outside their smooth edge.)
pub fn trace(shapes: &[crate::ui::scene::Item], (w, h): (u32, u32), s: f32, fonts: &FontSet) -> Vec<[i32; 4]> {
    if w == 0 || h == 0 || shapes.is_empty() {
        return Vec::new();
    }
    let mut px = vec![0u32; (w * h) as usize];
    crate::ui::scene::CpuRenderer::new(fonts).render(&crate::ui::render::deco::opaque(shapes), &mut Buf::new(&mut px, w, h, w).with_scale(s));
    let mut out: Vec<[i32; 4]> = Vec::new();
    let (mut spans, mut start) = (Vec::new(), 0);
    let row = |y: usize| &px[y * w as usize..(y + 1) * w as usize];
    for y in 0..=h as usize {
        if y > 0 && y < h as usize && row(y) == row(y - 1) {
            continue;
        }
        let now = if y < h as usize { covered(row(y)) } else { Vec::new() };
        if now != spans {
            out.extend(spans.iter().map(|&(x0, x1)| [x0, start, x1 - x0, y as i32 - start]));
            (spans, start) = (now, y as i32);
        }
    }
    out
}

/// Where a row is covered: from, to.
fn covered(row: &[u32]) -> Vec<(i32, i32)> {
    let full = |px: &u32| px >> 24 >= 250;
    let mut spans = Vec::new();
    let mut x = 0;
    while let Some(from) = row[x..].iter().position(full).map(|n| x + n) {
        x = row[from..].iter().position(|px| !full(px)).map_or(row.len(), |n| from + n);
        spans.push((from as i32, x as i32));
    }
    spans
}

/// If the compositor withholds a frame callback this long (e.g. the output
/// is off), draw anyway so state never gets stuck.
pub(super) const FRAME_TIMEOUT: Duration = Duration::from_millis(100);

impl Surf {
    /// Wants a redraw, and the compositor is ready for one. Pacing frames on
    /// `wl_surface.frame` keeps animation in step with the display instead of
    /// committing faster than it refreshes (which drops frames unevenly).
    /// With a frame-rate cap (Settings → Theme), also not before the cap's
    /// interval since the last frame.
    pub(super) fn ready(&self) -> bool {
        let cap = crate::config::fps_cap();
        self.change != Change::Nothing
            && (self.frame_cb.is_none() || self.frame_at.is_none_or(|t| t.elapsed() > FRAME_TIMEOUT))
            && (cap == 0 || self.frame_at.is_none_or(|t| t.elapsed().as_secs_f32() >= 1.0 / cap as f32))
    }

    /// Unmap (attach no buffer) and free the buffers — a closed panel costs
    /// no memory. Mapping again needs a fresh Configure ([`Surf::request_map`]).
    pub(super) fn unmap(&mut self) {
        if let Some(s) = &self.surface {
            s.attach(None, 0, 0);
            s.commit();
        }
        let (surface, layer, blur, veiled, scale) = (self.surface.take(), self.layer.take(), self.blur.take(), self.veiled.take(), self.scale);
        // (The blur object lives as long as the wl_surface, and so do the
        // fading one and its factor: keep them.)
        *self = Surf { surface, layer, blur, veiled, scale, change: Change::Nothing, ..Default::default() };
    }

    /// Unmapped and about to show: commit without a buffer once so the
    /// compositor sends the Configure that allows mapping. True while waiting.
    pub(super) fn request_map(&mut self) -> bool {
        if self.conf.is_some() {
            return false;
        }
        if !self.awaiting_conf {
            if let Some(s) = &self.surface {
                s.commit();
                self.awaiting_conf = true;
            }
        }
        self.change = Change::Nothing;
        true
    }

    /// The compositor settled on a new size: everything must be painted
    /// again at it. (Forgetting the last frame's display list matters: the
    /// frame drawn while the resize was pending looks identical to the next
    /// one, and "nothing changed, skip" would leave the old size on screen.)
    pub fn resized(&mut self, w: u32, h: u32) {
        let s = self.sc();
        self.conf_px = Some((w, h));
        self.conf = Some(((w as f32 / s).round() as u32, (h as f32 / s).round() as u32));
        self.change = Change::Full;
        self.prev_items.clear();
        self.prev_slide = None;
        self.input = None;
    }

    /// The theme's border and shadow are `deco` now. What was drawn with
    /// others is drawn anew, all of it: they are in no display list, so that
    /// nothing would seem to have changed.
    pub(super) fn redecorate(&mut self, deco: crate::ui::render::deco::Deco) {
        if !self.prev_items.is_empty() && self.deco.deco() != deco {
            self.prev_items.clear();
            self.change = Change::Full;
        }
    }

    /// The region to blur behind `shapes`, in pixels, while they frost: just
    /// what they cover, fillets and flares included, at every moment of an
    /// animation. Kept until they change.
    pub(super) fn frost(&mut self, on: bool, shapes: &[crate::ui::scene::Item], fonts: &FontSet) -> Option<Vec<[i32; 4]>> {
        let size = self.conf_px.filter(|_| on)?;
        if self.blur_size != size || self.blur_shapes.as_slice() != shapes {
            self.blur_traced = trace(shapes, size, self.sc(), fonts);
            self.blur_shapes = shapes.to_vec();
            self.blur_size = size;
        }
        Some(self.blur_traced.clone())
    }

    /// The same for a bar at `at` that shows `shift` nearer to that than it is
    /// drawn.
    pub(super) fn frost_slid(&mut self, on: bool, shapes: &[crate::ui::scene::Item], (at, shift): (ScreenEdge, u32), fonts: &FontSet) -> Option<Vec<[i32; 4]>> {
        let (w, h) = self.conf_px.map(|(w, h)| (w as i32, h as i32))?;
        let by = up(shift, self.sc()) as i32;
        let (dx, dy) = match at {
            ScreenEdge::Top => (0, -by),
            ScreenEdge::Bottom => (0, by),
            ScreenEdge::Left => (-by, 0),
            ScreenEdge::Right => (by, 0),
        };
        let slid = |[x, y, rw, rh]: [i32; 4]| {
            let (x0, y0, x1, y1) = ((x + dx).max(0), (y + dy).max(0), (x + rw + dx).min(w), (y + rh + dy).min(h));
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
        };
        Some(self.frost(on, shapes, fonts)?.into_iter().filter_map(slid).collect())
    }

    /// Ask the compositor to blur `rects` (in pixels) behind this
    /// surface — `None` for no blur. Applies with the next commit.
    pub(super) fn set_blur(
        &mut self,
        mgr: Option<&wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
        comp: &WlCompositor,
        qh: &QueueHandle<AppState>,
        rects: Option<Vec<[i32; 4]>>,
    ) -> bool {
        if self.blur_sent == rects {
            return false;
        }
        let (Some(mgr), Some(surface)) = (mgr, self.surface.as_ref()) else { return false };
        if self.blur.is_none() {
            if rects.is_none() {
                return false;
            }
            self.blur = Some(mgr.get_background_effect(surface, qh, ()));
        }
        let Some(effect) = &self.blur else { return false };
        match &rects {
            Some(rs) => {
                let region = comp.create_region(qh, ());
                for r in rs {
                    region.add(r[0], r[1], r[2], r[3]);
                }
                effect.set_blur_region(Some(&region));
                region.destroy();
            }
            None => effect.set_blur_region(None),
        }
        self.blur_sent = rects;
        true // (applies with the next commit)
    }

    /// Forget everything (layer surface closed).
    pub fn reset(&mut self) {
        *self = Surf { scale: self.scale, ..Surf::default() };
    }

    /// The UI scale (1 when unset).
    pub fn sc(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    /// Where it takes input, from its next commit on.
    fn take_input(&mut self, comp: &WlCompositor, qh: &QueueHandle<AppState>, input: Vec<[i32; 4]>) {
        let Some(surface) = self.surface.as_ref().filter(|_| self.input.as_ref() != Some(&input)) else { return };
        let region = comp.create_region(qh, ());
        for r in input.iter().filter(|r| r[2] > 0 && r[3] > 0) {
            region.add(r[0], r[1], r[2], r[3]);
        }
        surface.set_input_region(Some(&region));
        region.destroy();
        self.input = Some(input);
    }

    /// Nowhere: clicks go to what is under it.
    pub(super) fn let_through(&mut self, comp: &WlCompositor, qh: &QueueHandle<AppState>) {
        self.take_input(comp, qh, Vec::new());
    }

    /// Draw and commit a frame. `changed` is the region that differs from
    /// the previous frame (`None` = everything). `draw` gets the region it
    /// must repaint in this buffer — `changed` plus whatever this slot missed
    /// while the other one was on screen — and only that is redrawn; only
    /// `changed` is reported to the compositor as damage. Returns whether a
    /// frame was committed (false: no free buffer yet; retried later).
    pub(super) fn present(
        &mut self,
        shm: &WlShm,
        comp: &WlCompositor,
        qh: &QueueHandle<AppState>,
        id: u32,
        input: Vec<[i32; 4]>,
        changed: Option<Rect>,
        draw: impl FnOnce(&mut Buf, Rect),
    ) -> bool {
        // Never attach before the initial Configure is acked (niri raises a
        // protocol error otherwise).
        let Some((w, h)) = self.conf_px else {
            self.change = Change::Nothing;
            return false;
        };
        let s = self.sc();
        let Some(surface) = self.surface.clone() else { return false };
        let full = Rect::new(0, 0, w, h);
        // A shadow reaches past the shapes that changed: repaint that much
        // around them too, or a shrinking shape leaves its old shadow behind.
        let changed = changed.map(|r| {
            if self.deco.deco().shadow {
                let m = crate::ui::render::deco::SHADOW_REACH;
                let (x, y) = (r.x.saturating_sub(m), r.y.saturating_sub(m));
                Rect::new(x, y, r.right() + m - x, r.bottom() + m - y)
            } else {
                r
            }
        });
        let changed = changed.map(|r| crate::ui::render::fb::scale_rect_out(r, s));
        let input = up_rects(&input, s);
        if self.buffers.as_ref().is_none_or(|b| b.w != w || b.h != h) {
            match ShmBuffers::alloc_n(shm, w, h, qh, id, 2, unsid(id).1 != Kind::Wall) {
                Ok(b) => {
                    self.damage.reset(b.slots(), full);
                    self.buffers = Some(b);
                }
                Err(e) => {
                    eprintln!("xiq: shm alloc failed: {e}");
                    self.change = Change::Nothing;
                    return false;
                }
            }
        }
        let buffers = self.buffers.as_mut().unwrap();
        let Some(slot) = buffers.free_slot() else {
            return false; // both busy; retry next loop (change stays set)
        };
        let changed = Rect::intersect(changed.unwrap_or(full), full);
        let repaint = Rect::intersect(self.damage.frame(slot, changed), full);
        // The drawing works in layout coordinates.
        let clip = crate::ui::render::fb::unscale_rect_out(repaint, s);
        draw(&mut buffers.view(slot).with_scale(s), clip);
        let wl = buffers.buffer(slot).clone();

        self.take_input(comp, qh, input);
        surface.attach(Some(&wl), 0, 0);
        surface.damage(changed.x as i32, changed.y as i32, changed.w as i32, changed.h as i32);
        if self.frame_cb.is_none() {
            self.frame_cb = Some(surface.frame(qh, id));
        }
        self.frame_at = Some(Instant::now());
        surface.commit();
        self.change = Change::Nothing;
        true
    }
}

pub struct Out {
    pub name: String,
    /// What its maker calls it, and which one it is on any connector, as the
    /// compositor describes it.
    pub model: String,
    pub identity: String,
    /// Refreshes a second, in thousandths.
    pub rate: i32,
    /// Where it lies among all, and how large it is there.
    pub places: Option<ZxdgOutputV1>,
    pub lies: (i32, i32),
    pub logical: (u32, u32),
    pub output: WlOutput,
    /// Registry name of the `wl_output` global, and whether it has been
    /// unplugged. The slot stays (indices are surface ids); a gone output
    /// gets no surfaces.
    pub global: u32,
    pub gone: bool,
    /// Current-mode width from `wl_output` — only a fallback if the
    /// compositor's first full-width Configure reports no width.
    pub geom_w: u32,
    pub geom_h: u32,
    /// Logical output width, learned from the first (full-width) Configure.
    pub screen_w: u32,
    /// The same in pixels (as the compositor reported it).
    pub screen_px: u32,
    /// UI scale on this monitor (0 = 1), and a change waiting to apply.
    pub scale: f32,
    pub rescale: Option<f32>,
    pub sized: bool,
    pub(crate) measure: super::screen::Measure,
    pub bar: Surf,
    /// Droplet panels: [now playing, calendar, launcher] (see [`Kind::drop_idx`]).
    pub drops: [Drop; KINDS - 1],
    /// Wallpaper state, and the carousel's last sent size.
    pub wall: super::wallpaper::WallOut,
    pub carousel_geom: Option<super::stand::Stand>,
    /// The bar surface's height last asked for (taller while a panel is
    /// open: it draws their backgrounds).
    pub bar_req_h: u32,
    /// The clock pill tucked up out of sight (1) or showing (0), eased;
    /// and how long a peek holds it out after the pointer leaves.
    pub tuck: Option<crate::ui::anim::Tween>,
    pub tuck_hold: Option<Instant>,
    /// The pointer is on the bar, peeking the pill out: the hold starts
    /// when it leaves.
    pub peeked: bool,
    /// The bar's exclusive zone last sent (space reserved for it).
    pub bar_zone: i32,
    pub dock: super::dock::DockOut,
    /// What the dock has of the one piece that it and the bar are, as the bar
    /// was drawn with it.
    pub joined: super::dock::Joined,
    /// Launcher surface geometry last sent, and whether it currently has
    /// exclusive keyboard focus.
    pub launcher_geom: Option<crate::launcher::view::Geom>,
    pub launcher_kb: bool,
    /// Bar pointer targets from the last frame (fully revealed coordinates).
    pub hits: Vec<Hit>,
    /// The now-playing droplet's hover zone in the open bar, if shown.
    pub np_zone: Option<Rect>,
    /// The bar style the bar surface is set up for (`scale::BAR_STYLES`).
    pub bar_style: u8,
    /// The size it is set up for, and the screen's edge that it is at.
    pub bar_size: crate::bar::size::Size,
    pub bar_edge: Edge,
}

impl Out {
    /// How large its screen is, in what xiq draws in there.
    pub fn screen(&self) -> (u32, u32) {
        let h = if self.geom_w > 0 { self.geom_h * self.screen_w / self.geom_w } else { self.geom_h };
        (self.screen_w, h)
    }

    pub fn bar_h(&self) -> u32 {
        self.bar_size.h()
    }

    /// How far from the bar's edge of the screen what opens out of it begins.
    pub fn hang(&self) -> u32 {
        self.bar_h() + crate::bar::full::free(self.bar_style)
    }

    /// How far down the screen the bar reaches, where it is at the top.
    pub fn at_top(&self) -> u32 {
        if self.bar_edge == Edge::Top { self.bar_h() } else { 0 }
    }

    /// The screen without what the bar reserves of it.
    pub fn free(&self) -> Rect {
        let ((w, h), kept) = (self.screen(), self.bar_zone.max(0) as u32);
        match self.bar_edge {
            Edge::Top => Rect::new(0, kept, w, h.saturating_sub(kept)),
            Edge::Bottom => Rect::new(0, 0, w, h.saturating_sub(kept)),
            Edge::Left => Rect::new(kept, 0, w.saturating_sub(kept), h),
            Edge::Right => Rect::new(0, 0, w.saturating_sub(kept), h),
        }
    }

    /// Where on the screen the surface of the bar's panel `g` begins.
    pub fn panel_from(&self, g: &crate::bar::nowplaying::Geom) -> (i32, i32) {
        let ((sw, sh), hang, f) = (self.screen(), (self.hang() + g.past) as i32, crate::bar::nowplaying::F as i32);
        match self.bar_edge {
            Edge::Top => (g.margin_left, hang),
            Edge::Bottom => (g.margin_left, sh as i32 - hang - g.h as i32),
            Edge::Left => (hang - f, g.top),
            Edge::Right => (sw as i32 - hang - g.body_w as i32 - f, g.top),
        }
    }

    /// Where on the screen the bar's own surface begins. (The notch's is in the
    /// middle.)
    pub fn bar_from(&self) -> (i32, i32) {
        let ((sw, sh), (w, h)) = (self.screen(), self.bar.conf.unwrap_or((self.screen_w, 0)));
        match self.bar_edge {
            Edge::Top => ((sw as i32 - w as i32) / 2, 0),
            Edge::Bottom => (0, sh as i32 - h as i32),
            Edge::Left => (0, 0),
            Edge::Right => (sw as i32 - w as i32, 0),
        }
    }

    /// The bar's surface at rest: the bar, and what hangs from it.
    pub fn surface_h(&self) -> u32 {
        self.bar_h() + crate::config::BUMP_H.max(crate::bar::full::below(self.bar_style))
    }

    pub fn new(output: WlOutput) -> Self {
        Self {
            name: String::new(),
            model: String::new(),
            identity: String::new(),
            rate: 0,
            places: None,
            lies: (0, 0),
            logical: (0, 0),
            output,
            global: 0,
            gone: false,
            geom_w: 0,
            geom_h: 0,
            screen_w: 0,
            screen_px: 0,
            scale: 1.0,
            rescale: None,
            sized: false,
            measure: Default::default(),
            bar: Surf::default(),
            drops: Default::default(),
            wall: Default::default(),
            carousel_geom: None,
            bar_req_h: 0,
            tuck: None,
            tuck_hold: None,
            peeked: false,
            bar_zone: -1,
            dock: Default::default(),
            joined: Default::default(),
            launcher_geom: None,
            launcher_kb: false,
            hits: Vec::new(),
            np_zone: None,
            bar_style: 0,
            bar_size: Default::default(),
            bar_edge: Edge::Top,
        }
    }

    pub fn ui_scale(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    pub fn drop(&self, kind: Kind) -> &Drop {
        &self.drops[kind.drop_idx()]
    }

    pub fn drop_mut(&mut self, kind: Kind) -> &mut Drop {
        &mut self.drops[kind.drop_idx()]
    }

    /// Redraw every surface of this output (its name or size became known:
    /// what was skipped for lack of it can show now).
    pub fn dirty_all(&mut self) {
        self.bar.change = Change::Full;
        for d in self.drops.iter_mut() {
            d.surf.change = Change::Full;
        }
    }

    pub fn surf_mut(&mut self, kind: Kind) -> &mut Surf {
        match kind {
            Kind::Bar => &mut self.bar,
            k => &mut self.drop_mut(k).surf,
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_border_draws_a_surface_anew_and_the_same_one_does_not() {
        use crate::ui::render::deco::Deco;
        let drawn = || Surf { change: Change::Nothing, prev_items: vec![crate::ui::scene::Item::Pill { x: 0.0, y: 0.0, w: 1.0, h: 1.0, color: [0; 4] }], ..Default::default() };
        let mut same = drawn();
        same.redecorate(Deco::default());
        assert!(same.change == Change::Nothing && !same.prev_items.is_empty());
        let mut other = drawn();
        other.redecorate(Deco { shadow: true, ..Default::default() });
        assert!(other.change == Change::Full && other.prev_items.is_empty());
        // One that isn't shown has nothing to draw.
        let mut hidden = Surf { change: Change::Nothing, ..Default::default() };
        hidden.redecorate(Deco { shadow: true, ..Default::default() });
        assert!(hidden.change == Change::Nothing);
    }

    /// What tracing costs: `cargo test --release trace_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn trace_cost() {
        use crate::ui::scene::Item;
        let fonts = crate::ui::scene::test_fonts();
        let color = [0, 0, 0, 90];
        let card = |x, y, w, h| Item::Card { x, y, w, h, fillet: 0.0, top_radius: 18.0, radius: 18.0, color };
        let bar = vec![card(384.0, 6.0, 768.0, 38.0), card(900.0, 52.0, 380.0, 240.0)];
        let launcher = vec![Item::Rise { x: 52.0, bottom: 580.0, w: 1048.0, ext: 530.0, fillet: 14.0, radius: 18.0, color }];
        for (name, shapes, (w, h)) in [("bar and popup", bar, (1920, 440)), ("launcher", launcher, (1440, 724)), ("small", vec![card(20.0, 20.0, 300.0, 160.0)], (440, 260))] {
            let mut took: Vec<f32> = (0..60).map(|_| { let t = Instant::now(); std::hint::black_box(trace(&shapes, (w, h), 1.25, &fonts)); t.elapsed().as_secs_f32() * 1e3 }).collect();
            took.sort_by(f32::total_cmp);
            println!("{name:14} {:.2} ms, at most {:.2}, {} rectangles", took[30], took[59], trace(&shapes, (w, h), 1.25, &fonts).len());
        }
    }

    /// A popup half out over a bar's end, on a surface of 200 by 120.
    fn half_out(ext: f32) -> [crate::ui::scene::Item; 2] {
        let card = |x, y, w, h| crate::ui::scene::Item::Card { x, y, w, h, fillet: 0.0, top_radius: 18.0, radius: 18.0, color: [0, 0, 0, 90] };
        [card(10.0, 6.0, 180.0, 38.0), card(100.0, 52.0, 80.0, ext)]
    }

    /// Whatever moves on it, and at any size, what is frosted is all that the
    /// shapes cover, and not a pixel beside them.
    #[test]
    fn what_is_frosted_follows_the_shapes_to_the_pixel_as_they_move() {
        let fonts = crate::ui::scene::test_fonts();
        for scale in [1.0f32, 1.25, 1.5] {
            let (w, h) = (up(200, scale), up(120, scale));
            let mut s = Surf { conf_px: Some((w, h)), scale, ..Default::default() };
            for ext in [20.0, 23.0, 40.0, 60.0] {
                let shapes = half_out(ext);
                let mut px = vec![0u32; (w * h) as usize];
                crate::ui::scene::CpuRenderer::new(&fonts).render(&crate::ui::render::deco::opaque(&shapes), &mut Buf::new(&mut px, w, h, w).with_scale(scale));
                let mut frosted = vec![0u8; px.len()];
                for [x, y, rw, rh] in s.frost(true, &shapes, &fonts).unwrap() {
                    for y in y..y + rh {
                        frosted[(y * w as i32 + x) as usize..][..rw as usize].iter_mut().for_each(|n| *n += 1);
                    }
                }
                let wrong = px.iter().zip(&frosted).filter(|(px, n)| u8::from(**px >> 24 >= 250) != **n).count();
                assert_eq!(wrong, 0, "at {scale}, {ext} out");
            }
        }
    }

    #[test]
    fn what_is_frosted_slides_up_with_the_bar_and_ends_with_the_frost() {
        let fonts = crate::ui::scene::test_fonts();
        let mut s = Surf { conf_px: Some((250, 150)), scale: 1.25, ..Default::default() };
        let area = |r: Vec<[i32; 4]>| r.iter().map(|r| r[2] * r[3]).sum::<i32>();
        let all = s.frost(true, &half_out(40.0), &fonts).unwrap();
        assert_eq!(s.frost_slid(true, &half_out(40.0), (ScreenEdge::Top, 0), &fonts), Some(all.clone()));
        let slid = s.frost_slid(true, &half_out(40.0), (ScreenEdge::Top, 20), &fonts).unwrap();
        assert!(slid.iter().all(|r| r[1] >= 0 && r[3] > 0) && area(slid) < area(all));
        assert_eq!(s.frost_slid(true, &half_out(40.0), (ScreenEdge::Top, 200), &fonts), Some(vec![]));
        assert_eq!(s.frost(false, &half_out(40.0), &fonts), None);
    }

    #[test]
    fn damage_catches_up_the_slot_that_missed_changes() {
        let full = Rect::new(0, 0, 100, 50);
        let mut d = Damage::default();
        d.reset(2, full);
        // First use of each slot: full paint (fresh buffers).
        assert_eq!(d.frame(0, Rect::new(10, 10, 5, 5)), full);
        assert_eq!(d.frame(1, Rect::new(40, 10, 5, 5)), full);
        // Slot 0 missed the change drawn into slot 1, and needs its own.
        let a = Rect::new(40, 10, 5, 5);
        let b = Rect::new(70, 20, 5, 5);
        assert_eq!(d.frame(0, b), Rect::union(a, b));
        // Slot 1 now only needs what changed since it was drawn: slot 0's
        // change plus the new one.
        let c = Rect::new(0, 0, 3, 3);
        assert_eq!(d.frame(1, c), Rect::union(b, c));
    }

    #[test]
    fn sid_roundtrip() {
        assert_eq!(unsid(sid(3, Kind::Np)), (3, Kind::Np));
        assert_eq!(unsid(sid(5, Kind::Cal)), (5, Kind::Cal));
        assert_eq!(unsid(sid(0, Kind::Bar)), (0, Kind::Bar));
        assert_eq!(unsid(sid(2, Kind::Titles)), (2, Kind::Titles));
        assert_eq!(unsid(sid(2, Kind::Titlebars)), (2, Kind::Titlebars));
        assert_eq!(unsid(sid(1, Kind::Xlip)), (1, Kind::Xlip));
        assert_eq!(unsid(sid(1, Kind::Xsboard)), (1, Kind::Xsboard));
        assert_eq!(unsid(sid(1, Kind::Previews)), (1, Kind::Previews));
        assert_eq!(Kind::Previews.code() + 1, KINDS);
        const { assert!(KINDS <= 32, "5 bits") };
    }
}
