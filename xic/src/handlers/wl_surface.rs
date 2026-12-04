//! `wl_surface`: pending state and `commit`.

use wire::proto::Iface;
use wire::proto::wl_surface::{Request, error};

use crate::server::{Cx, Fault, Object, Resources};
use crate::surface::region::add_damage;
use crate::surface::{Attached, Delta, Rect, SurfaceId};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let surface = cx
        .resources
        .surface(id)
        .ok_or(Fault::invalid_object(id, "not a surface"))?;
    match request {
        Request::Destroy => {
            let resources = &mut *cx.resources;
            resources.surfaces.destroy(surface, &mut resources.effects);
            cx.settle_surfaces()
        }
        Request::Attach { buffer, x, y } => attach(cx, id, object, surface, buffer, (x, y)),
        Request::Damage {
            x,
            y,
            width,
            height,
        } => pending(cx, surface, |p| {
            add_damage(&mut p.damage, Rect::new(x, y, width, height));
        }),
        Request::DamageBuffer {
            x,
            y,
            width,
            height,
        } => pending(cx, surface, |p| {
            add_damage(&mut p.buffer_damage, Rect::new(x, y, width, height));
        }),
        Request::Frame { callback } => {
            cx.create(callback, Iface::WlCallback, 1)?;
            pending(cx, surface, |p| p.frames.push(callback))
        }
        Request::SetOpaqueRegion { region } => set_region(cx, id, surface, region, true),
        Request::SetInputRegion { region } => set_region(cx, id, surface, region, false),
        Request::Commit => commit(cx, id, surface),
        Request::SetBufferTransform { transform } => {
            if !(0..8).contains(&transform) {
                return Err(Fault::protocol(
                    id,
                    error::INVALID_TRANSFORM,
                    "no such transform",
                ));
            }
            pending(cx, surface, |p| p.transform = Some(transform))
        }
        Request::SetBufferScale { scale } => {
            if scale < 1 {
                return Err(Fault::protocol(id, error::INVALID_SCALE, "scale below 1"));
            }
            pending(cx, surface, |p| p.scale = Some(scale))
        }
        Request::Offset { x, y } => pending(cx, surface, |p| shift(p, (x, y))),
        // Version 7, which we do not serve.
        Request::GetRelease { .. } => Err(Fault::implementation(id, "not served")),
    }
}

fn pending(
    cx: &mut Cx<'_>,
    surface: SurfaceId,
    change: impl FnOnce(&mut Delta),
) -> Result<(), Fault> {
    if let Some(surface) = cx.resources.surfaces.get_mut(surface) {
        change(&mut surface.pending);
    }
    Ok(())
}

fn shift(pending: &mut Delta, by: (i32, i32)) {
    pending.offset.0 = pending.offset.0.saturating_add(by.0);
    pending.offset.1 = pending.offset.1.saturating_add(by.1);
}

fn attach(
    cx: &mut Cx<'_>,
    id: u32,
    object: Object,
    surface: SurfaceId,
    buffer: Option<u32>,
    by: (i32, i32),
) -> Result<(), Fault> {
    // Since version 5 movement has a request of its own.
    if object.version >= 5 && by != (0, 0) {
        return Err(Fault::protocol(
            id,
            error::INVALID_OFFSET,
            "use wl_surface.offset",
        ));
    }
    let attached = match buffer {
        Some(buffer) => Some(attached(cx, buffer)?),
        None => None,
    };
    pending(cx, surface, |p| {
        p.attach = Some(attached);
        shift(p, by);
    })
}

fn attached(cx: &Cx<'_>, object: u32) -> Result<Attached, Fault> {
    let resources = &cx.resources;
    let id = resources.buffer(object);
    let found = id.and_then(|id| Some((id, resources.shm.buffer(id)?.layout)));
    let (buffer, layout) = found.ok_or(Fault::invalid_object(object, "not a buffer"))?;
    Ok(Attached {
        buffer,
        width: layout.width,
        height: layout.height,
    })
}

/// No region means none of the surface is opaque, all of it takes input.
fn set_region(
    cx: &mut Cx<'_>,
    id: u32,
    surface: SurfaceId,
    region: Option<u32>,
    opaque: bool,
) -> Result<(), Fault> {
    match region {
        Some(region) => match cx.resources.copy_region(surface, region, opaque) {
            true => Ok(()),
            false => Err(Fault::invalid_object(id, "not a region")),
        },
        None => pending(cx, surface, |p| match opaque {
            true => {
                p.opaque.reset(false);
                p.opaque_set = true;
            }
            false => {
                p.input.reset(true);
                p.input_set = true;
            }
        }),
    }
}

/// A buffer destroyed between `attach` and `commit` leaves nothing to show.
fn drop_destroyed(resources: &mut Resources, surface: SurfaceId) {
    let Some(s) = resources.surfaces.get_mut(surface) else {
        return;
    };
    let attached = s.pending.attach.flatten();
    let found = attached.map(|a| resources.shm.buffer(a.buffer));
    if found.is_some_and(|b| b.is_none_or(|b| b.object.is_none())) {
        s.pending.attach = Some(None);
    }
}

fn commit(cx: &mut Cx<'_>, id: u32, surface: SurfaceId) -> Result<(), Fault> {
    let resources = &mut *cx.resources;
    drop_destroyed(resources, surface);
    let committed = resources.surfaces.commit(surface, &mut resources.effects);
    committed
        .map_err(|_| Fault::protocol(id, error::INVALID_SIZE, "size not divisible by the scale"))?;
    cx.settle_surfaces()
}
