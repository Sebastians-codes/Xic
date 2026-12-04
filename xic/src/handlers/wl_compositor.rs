//! `wl_compositor`: makes surfaces and regions.

use wire::proto::Iface;
use wire::proto::wl_compositor::Request;

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::Region;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreateSurface { id: new } => {
            cx.create(new, Iface::WlSurface, object.version)?;
            let surface = cx.resources.surfaces.create();
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.object = new;
            }
            cx.resources.set(new, Data::Surface(surface));
        }
        Request::CreateRegion { id: new } => {
            cx.create(new, Iface::WlRegion, object.version)?;
            cx.resources.set(new, Data::Region(Region::default()));
        }
        // Version 7, which we do not serve.
        Request::Release => return Err(Fault::implementation(id, "not served")),
    }
    Ok(())
}
