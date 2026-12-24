//! `wl_subsurface`: position, stacking and synchronization. Once its surface
//! is gone the object does nothing.

use wire::proto::wl_subsurface::{Request, error};

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::SurfaceId;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Subsurface(surface) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a subsurface"));
    };
    // What a waiting commit has of the tree would come after this one.
    match request {
        Request::SetSync => cx.tree_settled(surface)?,
        Request::Destroy | Request::SetDesync => cx.tree_drawn(surface)?,
        _ => {}
    }
    let resources = &mut *cx.resources;
    match request {
        Request::Destroy => resources.surfaces.unlink(surface, &mut resources.effects),
        Request::SetPosition { x, y } => resources.surfaces.set_position(surface, x, y),
        Request::PlaceAbove { sibling } => return place(cx, id, surface, sibling, true),
        Request::PlaceBelow { sibling } => return place(cx, id, surface, sibling, false),
        Request::SetSync => {
            resources
                .surfaces
                .set_sync(surface, true, &mut resources.effects);
        }
        Request::SetDesync => {
            resources
                .surfaces
                .set_sync(surface, false, &mut resources.effects);
        }
    }
    cx.settle_surfaces()
}

fn place(
    cx: &mut Cx<'_>,
    id: u32,
    surface: SurfaceId,
    sibling: u32,
    above: bool,
) -> Result<(), Fault> {
    let refused = || Fault::protocol(id, error::BAD_SURFACE, "not a sibling or the parent");
    let beside = cx.resources.surface(sibling).ok_or_else(refused)?;
    let placed = cx.resources.surfaces.place(surface, beside, above);
    placed.map_err(|_| refused())
}
