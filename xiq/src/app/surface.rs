//! Layer surfaces: which surface is which (`Kind`, `sid`), and `Surf` —
//! buffers, frame pacing, input region, presenting a frame.

use super::*;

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
    /// xlip: the clips of games, and their editor.
    Xlip,
}

/// Number of distinct [`Kind`]s (`Kind::code` < this; 5 bits in `sid`).
pub const KINDS: usize = 13 + W::ALL.len();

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
    /// The shapes the blur region was last traced from, and that region.
    blur_shapes: Vec<crate::ui::scene::Item>,
    blur_traced: Vec<[i32; 4]>,
    /// The region above was traced quickly (coarse: mid-animation), and
    /// when the shapes last changed.
    blur_coarse: bool,
    blur_at: Option<Instant>,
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

/// Rasterize `shapes` (opaque) into a coverage mask and turn each row's
/// covered spans (≥ half coverage) into rectangles, merging rows whose spans
/// are the same.
/// [`trace`] at a quarter of the size — only cells the shapes fill
/// completely, so the blur never shows outside them (it may stop up to 4 px
/// short of the edges: fine for the few frames of an animation).
pub fn trace_coarse(shapes: &[crate::ui::scene::Item], w: u32, h: u32, fonts: &FontSet) -> Vec<[i32; 4]> {
    const Q: u32 = 4;
    let (w4, h4) = (w / Q, h / Q);
    if w4 == 0 || h4 == 0 {
        return Vec::new();
    }
    let scaled: Vec<crate::ui::scene::Item> = {
        let mut v = shapes.to_vec();
        crate::ui::scene::scale_items(&mut v, 1.0 / Q as f32);
        v
    };
    trace_at(&scaled, w4, h4, fonts, 250).into_iter().map(|[x, y, rw, rh]| [x * Q as i32, y * Q as i32, rw * Q as i32, rh * Q as i32]).collect()
}

pub fn trace(shapes: &[crate::ui::scene::Item], w: u32, h: u32, fonts: &FontSet) -> Vec<[i32; 4]> {
    trace_at(shapes, w, h, fonts, 128)
}

/// Rows of the shapes' coverage (≥ `min` alpha) merged into rectangles.
fn trace_at(shapes: &[crate::ui::scene::Item], w: u32, h: u32, fonts: &FontSet, min: u32) -> Vec<[i32; 4]> {
    use crate::ui::scene::Item;
    if w == 0 || h == 0 || shapes.is_empty() {
        return Vec::new();
    }
    let opaque: Vec<Item> = shapes
        .iter()
        .cloned()
        .map(|mut it| {
            match &mut it {
                Item::Notch { color, .. }
                | Item::Droplet { color, .. }
                | Item::Card { color, .. }
                | Item::Rise { color, .. }
                | Item::Hang { color, .. }
                | Item::SideDrop { color, .. } => *color = [255, 255, 255, 255],
                Item::Panel { style, .. } => style.bg = Some([255, 255, 255, 255]),
                _ => {}
            }
            it
        })
        .collect();
    let mut px = vec![0u32; (w * h) as usize];
    crate::ui::scene::CpuRenderer::new(fonts).render(&opaque, &mut Buf::new(&mut px, w, h, w));
    let mut out: Vec<[i32; 4]> = Vec::new();
    let mut prev: Vec<(i32, i32)> = Vec::new();
    let mut start = 0i32;
    for y in 0..=h as i32 {
        let spans: Vec<(i32, i32)> = if y == h as i32 {
            Vec::new()
        } else {
            let row = &px[(y as u32 * w) as usize..((y as u32 + 1) * w) as usize];
            let mut v = Vec::new();
            let mut x = 0usize;
            while x < row.len() {
                if row[x] >> 24 >= min {
                    let s = x;
                    while x < row.len() && row[x] >> 24 >= min {
                        x += 1;
                    }
                    v.push((s as i32, x as i32));
                } else {
                    x += 1;
                }
            }
            v
        };
        if spans != prev {
            for (a, b) in &prev {
                out.push([*a, start, b - a, y - start]);
            }
            prev = spans;
            start = y;
        }
    }
    out
}

/// A rounded rectangle as a union of rectangles (what a `wl_region` can
/// hold): the corners stepped row by row, `rt` / `rb` the top / bottom
/// corner radii.
pub fn rounded_rects(x: i32, y: i32, w: i32, h: i32, rt: f32, rb: f32) -> Vec<[i32; 4]> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let inset = |r: f32, row: i32| -> i32 {
        // Horizontal inset of a circle of radius r at `row` from its top.
        let dy = r - (row as f32 + 0.5);
        (r - (r * r - dy * dy).max(0.0).sqrt()).ceil() as i32
    };
    let (rt, rb) = (rt.min(h as f32 / 2.0).max(0.0), rb.min(h as f32 / 2.0).max(0.0));
    let (nt, nb) = (rt.ceil() as i32, rb.ceil() as i32);
    let mut v = Vec::new();
    for row in 0..nt {
        let i = inset(rt, row);
        v.push([x + i, y + row, w - 2 * i, 1]);
    }
    if h - nt - nb > 0 {
        v.push([x, y + nt, w, h - nt - nb]);
    }
    for row in 0..nb {
        let i = inset(rb, nb - 1 - row);
        v.push([x + i, y + h - nb + row, w - 2 * i, 1]);
    }
    v.retain(|r| r[2] > 0);
    v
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

    /// The blur region for `shapes` drawn on a `w`×`h` surface: traced from
    /// their real coverage (fillets and flares included), so the frost
    /// follows the silhouette exactly. Cached until the shapes change.
    fn trace_region(&mut self, shapes: &[crate::ui::scene::Item], w: u32, h: u32, fonts: &FontSet) -> Vec<[i32; 4]> {
        if self.blur_shapes.as_slice() != shapes {
            // Changing frame after frame (an unroll, a slide): a quick
            // quarter-size trace — a full one is a whole frame's work. The
            // exact one follows once it holds still (see `present`).
            let animating = self.blur_at.is_some_and(|t| t.elapsed() < Duration::from_millis(80));
            self.blur_traced = if animating { trace_coarse(shapes, w, h, fonts) } else { trace(shapes, w, h, fonts) };
            self.blur_coarse = animating;
            self.blur_at = Some(Instant::now());
            self.blur_shapes = shapes.to_vec();
        } else if self.blur_coarse {
            self.blur_traced = trace(shapes, w, h, fonts);
            self.blur_coarse = false;
        }
        self.blur_traced.clone()
    }

    /// The blur region for `shapes` while they frost, or none; without one
    /// there is nothing left to refine either: a panel hidden as its coarse
    /// region was out would else be drawn again at every refresh.
    pub(super) fn frost(&mut self, on: bool, shapes: &[crate::ui::scene::Item], w: u32, h: u32, fonts: &FontSet) -> Option<Vec<[i32; 4]>> {
        if on {
            return Some(self.trace_region(shapes, w, h, fonts));
        }
        if std::mem::take(&mut self.blur_coarse) {
            self.blur_shapes.clear();
        }
        None
    }

    /// Nothing left to refine (no coarse blur region on screen): a frame
    /// identical to the last may be skipped.
    pub(super) fn settled(&self) -> bool {
        !self.blur_coarse
    }

    /// Ask the compositor to blur `rects` (surface coordinates) behind this
    /// surface — `None` for no blur. Applies with the next commit.
    pub(super) fn set_blur(
        &mut self,
        mgr: Option<&wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
        comp: &WlCompositor,
        qh: &QueueHandle<AppState>,
        rects: Option<Vec<[i32; 4]>>,
    ) -> bool {
        let rects = rects.map(|r| up_rects(&r, self.sc()));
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
        // (A coarse blur region: one more frame, for the exact one.)
        self.change = if self.blur_coarse { Change::Full } else { Change::Nothing };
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
    /// xlip's last sent size.
    pub xlip_geom: Option<super::stand::Stand>,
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
    /// The size it is set up for.
    pub bar_size: crate::bar::size::Size,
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

    /// How far down the screen what opens under the bar begins.
    pub fn hang_y(&self) -> u32 {
        self.bar_h() + crate::bar::full::free(self.bar_style)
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
            xlip_geom: None,
            bar_req_h: 0,
            tuck: None,
            tuck_hold: None,
            peeked: false,
            bar_zone: -1,
            dock: Default::default(),
            launcher_geom: None,
            launcher_kb: false,
            hits: Vec::new(),
            np_zone: None,
            bar_style: 0,
            bar_size: Default::default(),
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

    #[test]
    fn rounded_regions_follow_the_corners() {
        let v = rounded_rects(10, 0, 100, 60, 0.0, 12.0);
        let area: i32 = v.iter().map(|r| r[2] * r[3]).sum();
        let ideal = 100.0 * 60.0 - (4.0 - std::f32::consts::PI) * 144.0 / 2.0;
        assert!((area as f32 - ideal).abs() < 60.0, "area {area} vs {ideal}");
        assert_eq!(v[0], [10, 0, 100, 48], "square top, straight middle");
        let last = v.last().unwrap();
        assert!(last[0] > 10 + 5 && last[1] == 59, "the bottom row is inset: {last:?}");
        assert!(v.iter().all(|r| r[0] >= 10 && r[0] + r[2] <= 110 && r[1] + r[3] <= 60));
        assert!(rounded_rects(0, 0, 0, 10, 4.0, 4.0).is_empty());
    }

    /// A dock halfway out, `ext` pixels of it.
    fn rising(ext: f32) -> [crate::ui::scene::Item; 1] {
        [crate::ui::scene::Item::Rise { x: 12.0, bottom: 68.0, w: 100.0, ext, fillet: 12.0, radius: 18.0, color: [0, 0, 0, 200] }]
    }

    #[test]
    fn accepts_a_panel_hidden_while_its_blur_was_coarse_as_settled() {
        let fonts = crate::ui::scene::test_fonts();
        let mut s = Surf::default();
        s.frost(true, &rising(40.0), 124, 68, &fonts);
        s.frost(true, &rising(20.0), 124, 68, &fonts);
        assert!(!s.settled(), "still moving");
        assert_eq!(s.frost(false, &rising(0.0), 124, 68, &fonts), None);
        assert!(s.settled(), "hidden: nothing to refine");
    }

    #[test]
    fn rejects_a_panel_that_stopped_with_a_coarse_blur_as_settled() {
        let fonts = crate::ui::scene::test_fonts();
        let mut s = Surf::default();
        s.frost(true, &rising(40.0), 124, 68, &fonts);
        s.frost(true, &rising(68.0), 124, 68, &fonts);
        assert!(!s.settled());
        s.frost(true, &rising(68.0), 124, 68, &fonts);
        assert!(s.settled(), "traced exactly");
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
        assert_eq!(Kind::Xlip.code() + 1, KINDS);
        const { assert!(KINDS <= 32, "5 bits") };
    }
}
