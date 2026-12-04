//! `wp_viewporter`: gives surfaces viewports.

use wire::proto::Iface;
use wire::proto::wp_viewporter::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetViewport { id: new, surface } => {
            cx.create(new, Iface::WpViewport, 1)?;
            let found = cx.resources.surface(surface);
            let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                if s.viewport {
                    return Err(Fault::protocol(id, error::VIEWPORT_EXISTS, "it has one"));
                }
                s.viewport = true;
            }
            cx.resources.set(new, Data::Viewport(surface));
            Ok(())
        }
    }
}
