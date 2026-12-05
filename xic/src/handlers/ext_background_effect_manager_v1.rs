//! `ext_background_effect_manager_v1`: gives surfaces their background
//! effect, which here is blur.

use wire::proto::Iface;
use wire::proto::ext_background_effect_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    cx.resources.set(id, Data::EffectManager);
    cx.tell_effects(id)
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetBackgroundEffect { id: new, surface } => {
            cx.create(new, Iface::ExtBackgroundEffectSurfaceV1, 1)?;
            let found = cx.resources.surface(surface);
            let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                if s.effect {
                    let code = error::BACKGROUND_EFFECT_EXISTS;
                    return Err(Fault::protocol(id, code, "it has one"));
                }
                s.effect = true;
            }
            cx.resources.set(new, Data::Effect(surface));
            Ok(())
        }
    }
}
