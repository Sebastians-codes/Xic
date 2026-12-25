//! xlip's surface: put where it is to stand and drawn as the wallpaper picker.

use super::*;
use crate::app::stand::{Stand, Which};
use view::layout;

impl AppState {
    pub(in crate::app) fn render_xlip(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if !self.xlip.panel.as_ref().is_some_and(|p| p.out == i && p.ready) {
            self.unmap_standing(i, Kind::Xlip);
            if std::mem::take(&mut self.xlip.record_next) {
                self.record();
            }
            return;
        }
        if self.outs[i].screen_w == 0 {
            return;
        }
        let Some(shape) = self.xlip.panel.as_ref().map(|p| p.shape(self.outs[i].screen(), &self.panels)) else { return };
        let stand = Stand::new(self.panels.spot(Which::Xlip), shape.w, shape.h);
        if !self.place_standing(i, Kind::Xlip, "xiq-xlip", stand, qh) {
            return;
        }
        let rec = self.recorder();
        let AppState { fonts, outs, xlip, drop_hover_target, panels, .. } = self;
        let (Some(fonts), Some(p)) = (fonts.as_ref(), xlip.panel.as_mut()) else { return };
        let d = outs[i].drop_mut(Kind::Xlip);
        p.look = panels.clips;
        p.fit_frames(&shape, d.surf.sc());
        if d.surf.request_map() {
            return;
        }
        p.write_on();
        let drawn = layout(p, xlip.store.rules, rec.as_ref(), shape, *drop_hover_target, fonts, wallpaper::unix_now());
        let out = p.ext;
        self.draw_standing(i, Kind::Xlip, stand, &out, drawn, qh);
    }
}
