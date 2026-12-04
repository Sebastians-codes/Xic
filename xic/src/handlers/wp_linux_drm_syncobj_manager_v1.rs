//! `wp_linux_drm_syncobj_manager_v1`: clients' timelines, and which surfaces
//! synchronize explicitly.

use std::os::fd::OwnedFd;

use wire::proto::Iface;
use wire::proto::wp_linux_drm_syncobj_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object, Synced};
use crate::surface::sync::Pending;

pub fn bind(_cx: &mut Cx<'_>, _id: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetSurface { id: new, surface } => get_surface(cx, id, object, new, surface),
        Request::ImportTimeline { id: new, fd } => {
            cx.create(new, Iface::WpLinuxDrmSyncobjTimelineV1, object.version)?;
            import(cx, id, new, &fd)
        }
    }
}

fn get_surface(
    cx: &mut Cx<'_>,
    id: u32,
    object: Object,
    new: u32,
    surface: u32,
) -> Result<(), Fault> {
    let surface = cx.resources.surface(surface);
    let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
    if cx.resources.sync.of(surface).is_some() {
        let why = "the surface synchronizes already";
        return Err(Fault::protocol(id, error::SURFACE_EXISTS, why));
    }
    cx.create(new, Iface::WpLinuxDrmSyncobjSurfaceV1, object.version)?;
    cx.resources.set(new, Data::Synced(surface));
    cx.resources.sync.surfaces.push(Synced {
        object: new,
        surface,
        pending: Pending::default(),
    });
    Ok(())
}

fn import(cx: &mut Cx<'_>, id: u32, new: u32, fd: &OwnedFd) -> Result<(), Fault> {
    let refused = |why| Fault::protocol(id, error::INVALID_TIMELINE, why);
    if cx.resources.sync.full() {
        return Err(refused("too many timelines"));
    }
    let timelines = cx.shared.timelines.as_ref();
    let timelines = timelines.ok_or(Fault::implementation(id, "no timelines"))?;
    let found = timelines
        .import(fd)
        .map_err(|_| refused("not a timeline"))?;
    let imported = cx.resources.sync.imported(found);
    cx.resources.set(new, Data::Timeline(imported));
    Ok(())
}
