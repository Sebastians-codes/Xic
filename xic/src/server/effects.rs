//! Effects clients may ask for behind their surfaces: whether blur is on, and
//! telling whoever bound the protocol.

use wire::proto::ext_background_effect_manager_v1::{self as manager, capability};

use super::{Cx, Data, Fault, Resources, Server};
use crate::surface::SurfaceId;

#[derive(Debug)]
pub struct Effects {
    /// Surfaces that ask have what lies behind them blurred.
    pub blur: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Effects { blur: true }
    }
}

impl Cx<'_> {
    pub(crate) fn tell_effects(&mut self, manager: u32) -> Result<(), Fault> {
        let flags = if self.shared.effects.blur {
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
    /// Switches blur on or off, as the settings now say.
    pub fn set_blur(&mut self, on: bool) {
        if std::mem::replace(&mut self.shared.effects.blur, on) == on {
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
