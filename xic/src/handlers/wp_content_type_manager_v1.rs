//! `wp_content_type_manager_v1`: surfaces that say what kind of picture they
//! show.

use wire::proto::Iface;
use wire::proto::wp_content_type_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetSurfaceContentType { id: new, surface } => {
            let surface = cx.resources.surface(surface);
            let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
            let taken = cx.resources.surfaces.get(surface).is_some_and(|s| s.typed);
            if taken {
                let why = "the surface has a content type object";
                return Err(Fault::protocol(id, error::ALREADY_CONSTRUCTED, why));
            }
            cx.create(new, Iface::WpContentTypeV1, object.version)?;
            cx.resources.set(new, Data::ContentType(surface));
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.typed = true;
            }
            Ok(())
        }
    }
}
