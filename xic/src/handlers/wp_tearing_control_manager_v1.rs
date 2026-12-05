//! `wp_tearing_control_manager_v1`: surfaces that say whether they may tear.

use wire::proto::Iface;
use wire::proto::wp_tearing_control_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_cx: &mut Cx<'_>, _id: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetTearingControl { id: new, surface } => {
            let surface = cx.resources.surface(surface);
            let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if cx
                .resources
                .surfaces
                .get(surface)
                .is_some_and(|s| s.tearing)
            {
                let why = "the surface has a tearing object";
                return Err(Fault::protocol(id, error::TEARING_CONTROL_EXISTS, why));
            }
            cx.create(new, Iface::WpTearingControlV1, object.version)?;
            cx.resources.set(new, Data::Tearing(surface));
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.tearing = true;
            }
            Ok(())
        }
    }
}
