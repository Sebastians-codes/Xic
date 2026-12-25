//! xlip's surface: put where it is to stand and drawn as the wallpaper picker.

use super::*;
use crate::app::stand::{Stand, Which};
use crate::ui::scene::{damage, translate_items, CpuRenderer};
use view::{layout, PAD};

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
    fn place_xlip(&mut self, i: usize, stand: Stand, qh: &QueueHandle<AppState>) -> bool {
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
        if o.xlip_geom != Some(stand) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                stand.put(layer, d.surf.sc());
                // One works beside it: it has the keyboard as it opens, then
                // as a window does.
                layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                if d.drawn_h.is_none() {
                    surface.commit();
                }
            }
            o.xlip_geom = Some(stand);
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
        if self.outs[i].screen_w == 0 {
            return;
        }
        let Some(tab) = self.xlip.panel.as_ref().map(|p| p.tab) else { return };
        let shape = Shape::on(self.outs[i].screen(), &self.panels, tab);
        let stand = Stand::new(self.panels.spot(Which::Xlip), shape.w, shape.h);
        let ((w, h), body) = (stand.surface(), stand.body());
        if !self.place_xlip(i, stand, qh) {
            return;
        }
        let (blur, frost_theme, rec) = (self.blur(), AppState::frost_theme(), self.recorder());
        let AppState { fonts, outs, shm, comp, xlip, drop_hover_target, panels, fade_mgr, .. } = self;
        let (Some(fonts), Some(shm), Some(comp), Some(p)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref(), xlip.panel.as_mut()) else { return };
        let d = outs[i].drop_mut(Kind::Xlip);
        p.look = panels.clips;
        p.fit_frames(&shape, d.surf.sc());
        if d.surf.request_map() {
            return;
        }
        let (ext, shows) = stand.comes(p.ext.value(), fade_mgr.is_some());
        let veiled = d.surf.veil(fade_mgr.as_ref(), qh, shows);
        let rolls = p.ext.is_active() && shows == 1.0;
        let (content, hits) = layout(p, xlip.store.rules, rec.as_ref(), shape, *drop_hover_target, fonts, wallpaper::unix_now());
        let mut items = vec![stand.shape(shape.h, ext)];
        items.extend(content);
        let (dx, dy) = (body.x, body.y);
        translate_items(&mut items[1..], dx, dy);
        let shift = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        let hits = hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target });
        d.hits = if p.ext.value() > 0.95 { hits.collect() } else { Vec::new() };
        let input = stand.input(shape.h, ext);
        let all = rolls || d.drawn_h.is_none();
        let changed = if all { None } else { damage(&d.surf.prev_items, &items, fonts) };
        if changed.is_none() && !all && d.surf.input.as_ref() == Some(&input) && d.surf.settled() {
            match veiled {
                true => d.surf.recommit(qh, sid(i, Kind::Xlip)),
                false => d.surf.change = Change::Nothing,
            }
            return;
        }
        let frost = d.surf.frost(frost_theme, &items[..1], w, h, fonts);
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        // (Clear of its round corners, wherever those are.)
        let flat = Rect::new(body.x, body.y + PAD - 8, body.w, body.h - 2 * (PAD - 8));
        let inner = Rect::intersect(stand.seen(shape.h, ext), Rect::new(body.x + 8, body.y, body.w - 16, body.h));
        let bg = crate::ui::render::fb::premul(N::bar_bg());
        let chrome = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let (risen, still) = (ext > 0.999, !rolls);
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Xlip), input, changed, |b, clip| {
            let r = CpuRenderer::new(fonts);
            let flat = still && risen && Rect::intersect(clip, flat) == clip;
            if flat {
                // Well inside the body the background is flat: no need to
                // shape the droplet again for every picture that plays.
                b.clipped(clip).fill(bg);
            } else {
                b.clipped(clip).fill(0);
                dc.under(&mut b.clipped(clip), &items[..1], chrome, stand.open(), fonts);
                r.render(&items[..1], &mut b.clipped(clip));
            }
            let vis = Rect::intersect(clip, inner);
            if vis.w > 0 && vis.h > 0 {
                r.render(&items[1..], &mut b.clipped(vis));
            }
            dc.over(&mut b.clipped(clip), chrome);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(inner.w.min(inner.h));
            d.surf.prev_items = items;
        }
    }
}
