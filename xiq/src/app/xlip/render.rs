//! xlip's surface: put on the bottom edge and drawn as the wallpaper picker.

use super::*;
use crate::ui::render::deco;
use crate::ui::scene::{damage, translate_items, CpuRenderer};
use view::{layout, F, PAD};

impl AppState {
    pub(super) fn unmap_xlip(&mut self, i: usize) {
        let o = &mut self.outs[i];
        o.xlip_geom = None;
        let d = o.drop_mut(Kind::Xlip);
        if d.drawn_h.take().is_some() {
            d.surf.unmap();
        }
        d.surf.change = Change::Nothing;
    }

    /// Makes the surface, or gives it its new size.
    fn place_xlip(&mut self, i: usize, (w, h): (u32, u32), qh: &QueueHandle<AppState>) -> bool {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return false };
        let o = &mut self.outs[i];
        if o.gone {
            return false;
        }
        let output = o.output.clone();
        let d = &mut o.drops[Kind::Xlip.drop_idx()];
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Xlip);
            let surface = comp.create_surface(qh, id);
            d.surf.layer = Some(shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-xlip".into(), qh, id));
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
        }
        if o.xlip_geom != Some((w, h)) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                layer.set_layer(Layer::Overlay);
                layer.set_anchor(Anchor::Bottom);
                layer.set_exclusive_zone(-1); // over the space bar and dock reserve
                // One works beside it: it has the keyboard as it opens, then
                // as a window does.
                layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                layer.set_size(crate::app::up(w, d.surf.sc()), crate::app::up(h, d.surf.sc()));
                if d.drawn_h.is_none() {
                    surface.commit();
                }
            }
            o.xlip_geom = Some((w, h));
            d.surf.change = Change::Full;
        }
        true
    }

    pub(in crate::app) fn render_xlip(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if !self.xlip.panel.as_ref().is_some_and(|p| p.out == i && p.ready) {
            self.unmap_xlip(i);
            if std::mem::take(&mut self.xlip.record_next) {
                self.record();
            }
            return;
        }
        let sw = self.outs[i].screen_w;
        if sw == 0 {
            return;
        }
        let Some(tab) = self.xlip.panel.as_ref().map(|p| p.tab) else { return };
        let shape = Shape::new(sw, tab);
        // Room above and beside it for its shadow.
        let m = if N::shadows() { deco::SHADOW_MARGIN } else { 0 };
        let (w, h) = (shape.w + 2 * F + 2 * m, shape.h + m);
        if !self.place_xlip(i, (w, h), qh) {
            return;
        }
        let (blur, frost_theme, rec) = (self.blur(), AppState::frost_theme(), self.recorder());
        let AppState { fonts, outs, shm, comp, xlip, drop_hover_target, .. } = self;
        let (Some(fonts), Some(shm), Some(comp), Some(p)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref(), xlip.panel.as_mut()) else { return };
        let d = outs[i].drop_mut(Kind::Xlip);
        p.fit_frames(&shape, d.surf.sc());
        if d.surf.request_map() {
            return;
        }
        let ext_h = (shape.h as f32 * p.ext.value()).round() as u32;
        let (mut items, hits) = layout(p, xlip.store.rules, rec.as_ref(), shape, ext_h, *drop_hover_target, fonts, wallpaper::unix_now());
        translate_items(&mut items, m, m);
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        let hits = hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target });
        d.hits = if p.ext.value() > 0.95 { hits.collect() } else { Vec::new() };
        let top = shape.h - ext_h + m;
        let input = vec![[(F + m) as i32, top as i32, shape.w as i32, ext_h as i32]];
        let changed = if p.ext.is_active() { None } else { damage(&d.surf.prev_items, &items, fonts) };
        if changed.is_none() && !p.ext.is_active() && d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() {
            d.surf.change = Change::Nothing;
            return;
        }
        let frost = d.surf.frost(frost_theme, &items[..1], w, h, fonts);
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let body = Rect::new(F + m, PAD - 8 + m, shape.w, shape.h);
        let inner = Rect::new(F + m + 8, m, shape.w - 16, shape.h);
        let bg = crate::ui::render::fb::premul(N::bar_bg());
        let chrome = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let (risen, still) = (p.ext.value() > 0.999, !p.ext.is_active());
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Xlip), input, changed, |b, clip| {
            let r = CpuRenderer::new(fonts);
            let flat = still && risen && Rect::intersect(clip, body) == clip;
            if flat {
                // Well inside the body the background is flat: no need to
                // shape the droplet again for every picture that plays.
                b.clipped(clip).fill(bg);
            } else {
                b.clipped(clip).fill(0);
                dc.under(&mut b.clipped(clip), &items[..1], chrome, deco::Open::BOTTOM, fonts);
                r.render(&items[..1], &mut b.clipped(clip));
            }
            let vis = Rect::intersect(Rect::intersect(clip, Rect::new(0, top, w, ext_h)), inner);
            if vis.w > 0 && vis.h > 0 {
                r.render(&items[1..], &mut b.clipped(vis));
            }
            dc.over(&mut b.clipped(clip), chrome);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(ext_h);
            d.surf.prev_items = items;
        }
    }
}
