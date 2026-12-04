//! `wp_linux_drm_syncobj_surface_v1`: the points of a surface's next commit.

use std::rc::Rc;

use wire::proto::wp_linux_drm_syncobj_surface_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Imported, Object};
use crate::surface::SurfaceId;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::Synced(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a synchronized surface"));
    };
    match request {
        Request::Destroy => {
            cx.resources.sync.forget(|s| s.object == id);
            Ok(())
        }
        Request::SetAcquirePoint {
            timeline,
            point_hi,
            point_lo,
        } => set(cx, id, surface, timeline, (point_hi, point_lo), true),
        Request::SetReleasePoint {
            timeline,
            point_hi,
            point_lo,
        } => set(cx, id, surface, timeline, (point_hi, point_lo), false),
    }
}

fn set(
    cx: &mut Cx<'_>,
    id: u32,
    surface: SurfaceId,
    timeline: u32,
    (high, low): (u32, u32),
    acquire: bool,
) -> Result<(), Fault> {
    let Data::Timeline(imported) = cx.resources.data(timeline) else {
        return Err(Fault::invalid_object(id, "not a timeline"));
    };
    let imported: Rc<Imported> = Rc::clone(imported);
    let gone = Fault::protocol(id, error::NO_SURFACE, "the surface is gone");
    if cx.resources.surfaces.get(surface).is_none() {
        return Err(gone);
    }
    let synced = cx.resources.sync.of(surface).ok_or(gone)?;
    let point = Some((imported, u64::from(high) << 32 | u64::from(low)));
    match acquire {
        true => synced.pending.acquire = point,
        false => synced.pending.release = point,
    }
    Ok(())
}
