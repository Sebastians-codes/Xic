//! `wl_subcompositor`: gives a surface a parent.

use wire::proto::wl_subcompositor::{Request, error};
use wire::proto::{Iface, wl_display};

use crate::server::{Cx, DISPLAY, Data, Fault, Object};
use crate::surface::TreeError;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetSubsurface {
            id: new,
            surface,
            parent,
        } => get_subsurface(cx, id, new, surface, parent),
    }
}

fn get_subsurface(
    cx: &mut Cx<'_>,
    id: u32,
    new: u32,
    child: u32,
    parent: u32,
) -> Result<(), Fault> {
    let child = cx.resources.surface(child);
    child.map_or(Ok(()), |child| cx.tree_settled(child))?;
    cx.create(new, Iface::WlSubsurface, 1)?;
    let child = child.ok_or(Fault::protocol(id, error::BAD_SURFACE, "not a surface"))?;
    let parent = cx.resources.surface(parent);
    let parent = parent.ok_or(Fault::protocol(id, error::BAD_PARENT, "not a surface"))?;
    let linked = cx.resources.surfaces.link(child, parent);
    linked.map_err(|why| match why {
        TreeError::BadParent => Fault::protocol(id, error::BAD_PARENT, "it would be a cycle"),
        TreeError::TooDeep => Fault::implementation(id, "subsurfaces nested too deep"),
        TreeError::TooMany => Fault::protocol(
            DISPLAY,
            wl_display::error::NO_MEMORY,
            "too many subsurfaces",
        ),
        TreeError::BadSurface | TreeError::BadSibling => {
            Fault::protocol(id, error::BAD_SURFACE, "the surface already has a role")
        }
    })?;
    cx.resources.set(new, Data::Subsurface(child));
    Ok(())
}
