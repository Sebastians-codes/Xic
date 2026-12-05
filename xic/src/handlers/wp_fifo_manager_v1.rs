//! `wp_fifo_manager_v1`: a surface's refresh constraints.

use wire::proto::Iface;
use wire::proto::wp_fifo_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_cx: &mut Cx<'_>, _id: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetFifo { id: new, surface } => {
            let surface = cx.resources.surface(surface);
            let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
            let taken = cx.resources.surfaces.get(surface).is_some_and(|s| s.fifo);
            if taken {
                let why = "the surface has a fifo object";
                return Err(Fault::protocol(id, error::ALREADY_EXISTS, why));
            }
            cx.create(new, Iface::WpFifoV1, object.version)?;
            cx.resources.set(new, Data::Fifo(surface));
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.fifo = true;
            }
            Ok(())
        }
    }
}
