//! Effects clients may ask for behind their surfaces: whether blur is on, and
//! telling whoever bound the protocol.

use wire::proto::ext_background_effect_manager_v1::{self as manager, capability};

use super::{Cx, Data, Fault, Resources, Server};
use crate::surface::SurfaceId;

#[derive(Debug)]
pub struct Effects {
    /// Blur is switched on (`xic set blur`).
    wanted: bool,
    /// The renderer in use draws it.
    drawn: bool,
}

impl Default for Effects {
    fn default() -> Self {
        // Nothing draws it until a renderer says it does.
        Effects {
            wanted: true,
            drawn: false,
        }
    }
}

impl Effects {
    /// Whether surfaces that ask have what lies behind them blurred. Only
    /// then is the protocol's capability given: a client told of it makes
    /// itself translucent, and counts on what shows through being blurred.
    pub fn blur(&self) -> bool {
        self.wanted && self.drawn
    }
}

impl Cx<'_> {
    pub(crate) fn tell_effects(&mut self, manager: u32) -> Result<(), Fault> {
        let flags = if self.shared.effects.blur() {
            capability::BLUR
        } else {
            0
        };
        self.send(manager, |out| {
            manager::ev::capabilities(out, manager, flags)
        })
    }
}

impl Resources {
    /// Puts the region object named, or none, in a surface's pending state;
    /// false when the surface is gone.
    pub(crate) fn blur_region(&mut self, surface: SurfaceId, region: Option<u32>) -> bool {
        let mut pieces = Vec::new();
        if let Some(Data::Region(region)) = region.map(|r| self.data(r)) {
            region.pieces(&mut pieces);
        }
        let found = self.surfaces.get_mut(surface);
        found.map(|s| s.pending.blur = Some(pieces)).is_some()
    }
}

impl Server {
    /// Whether clients are offered blur now.
    pub fn offers_blur(&self) -> bool {
        self.shared.effects.blur()
    }

    /// Switches blur on or off, as the settings now say.
    pub fn set_blur(&mut self, on: bool) {
        self.change_effects(|effects| effects.wanted = on);
    }

    /// Whether the renderer in use draws blur.
    pub fn renderer_blurs(&mut self, can: bool) {
        self.change_effects(|effects| effects.drawn = can);
    }

    /// Tells whoever bound the protocol, if what can be had has changed.
    fn change_effects(&mut self, change: impl FnOnce(&mut Effects)) {
        let had = self.shared.effects.blur();
        change(&mut self.shared.effects);
        if self.shared.effects.blur() == had {
            return;
        }
        self.shared.changed = true;
        let ids: Vec<_> = self.clients().map(|(id, _)| id).collect();
        for id in ids {
            self.on_client(id, |cx| {
                cx.each(
                    |d| matches!(d, Data::EffectManager),
                    |cx, manager, _| cx.tell_effects(manager),
                )
            });
        }
    }
}
