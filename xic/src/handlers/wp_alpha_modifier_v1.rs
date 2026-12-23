//! `wp_alpha_modifier_v1`: surfaces shown fainter than their buffers are.

use wire::proto::Iface;
use wire::proto::wp_alpha_modifier_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetSurface { id: new, surface } => {
            let surface = cx.resources.surface(surface);
            let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
            let taken = cx.resources.surfaces.get(surface).is_some_and(|s| s.alpha);
            if taken {
                let why = "the surface has an alpha modifier";
                return Err(Fault::protocol(id, error::ALREADY_CONSTRUCTED, why));
            }
            cx.create(new, Iface::WpAlphaModifierSurfaceV1, object.version)?;
            cx.resources.set(new, Data::Alpha(surface));
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.alpha = true;
            }
            Ok(())
        }
    }
}
