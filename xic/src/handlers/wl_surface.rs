//! `wl_surface`: pending state and `commit`.

pub(crate) mod synced;

use wire::proto::wl_surface::{Request, error};
use wire::proto::{Iface, wp_viewport, xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::server::{Cx, Data, Fault, Object, Resources, WindowRef, Wish};
use crate::shell::{Commit, Kind, Limits, Parent, XdgId};
use crate::surface::region::add_damage;
use crate::surface::{Attached, CommitError, Delta, Rect, SurfaceId};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let surface = cx
        .resources
        .surface(id)
        .ok_or(Fault::invalid_object(id, "not a surface"))?;
    match request {
        Request::Destroy => {
            if cx.resources.shell.of_surface(surface).is_some() {
                return Err(Fault::protocol(
                    id,
                    error::DEFUNCT_ROLE_OBJECT,
                    "its xdg_surface is left",
                ));
            }
            cx.forget_commits(surface)?;
            let resources = &mut *cx.resources;
            resources.sync.forget(|s| s.surface == surface);
            resources.lock_surfaces.retain(|l| l.surface != surface);
            resources.idle_inhibitors.retain(|i| i.surface != surface);
            cx.remove_layer(|l| l.surface == surface)?;
            let resources = &mut *cx.resources;
            resources.surfaces.destroy(surface, &mut resources.effects);
            resources.queue.forget_uncached(&resources.surfaces);
            cx.shared.changed = true;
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
        Request::Commit => {
            crate::latency::commit();
            commit(cx, id, surface)
        }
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
        release: None,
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

/// Applies the surface's pending state, now or, while its buffers are still
/// being written, say, later.
fn commit(cx: &mut Cx<'_>, id: u32, surface: SurfaceId) -> Result<(), Fault> {
    drop_destroyed(cx.resources, surface);
    synced::unfinished(cx, surface)?;
    synced::take_points(cx, surface);
    let resources = &mut *cx.resources;
    if resources.surfaces.synchronized(surface) {
        let found = resources.surfaces.get(surface);
        let anew = found.is_some_and(|s| s.pending.attach.is_some());
        resources.queue.leave_to_parent(surface, anew);
    } else if let Some(wait) = cx.has_to_wait(surface) {
        cx.trace_held(surface, crate::server::wait_name(wait));
        return cx.hold_commit(id, surface);
    }
    apply(cx, (id, surface), None)
}

/// What is pending of the surface takes effect, or for a synchronized
/// subsurface goes to what waits for its parent. `acks`: how often its window
/// had acknowledged by the commit, if that was not made just now.
pub(crate) fn apply(
    cx: &mut Cx<'_>,
    (id, surface): (u32, SurfaceId),
    acks: Option<u64>,
) -> Result<(), Fault> {
    // It has drawn what it was told to; one still waiting for its GPU has not.
    let drawn = !cx.resources.queue.left(surface);
    if let Some(surface) = cx.resources.surfaces.get_mut(surface).filter(|_| drawn) {
        surface.told = false;
    }
    let seen = cx.resources.surfaces.visible(surface);
    cx.lock_commit(surface)?;
    cx.layer_commit(surface)?;
    let role = shell_commit(cx, surface, acks)?;
    let resources = &mut *cx.resources;
    let committed = resources.surfaces.commit(surface, &mut resources.effects);
    committed.map_err(|why| refused(cx, id, surface, why))?;
    cx.trace_applied(surface);
    cx.settle_surfaces()?;
    cx.lock_committed(surface)?;
    cx.layer_committed(surface)?;
    cx.cursor_committed(surface);
    cx.constraints_committed(surface);
    let followed = match role {
        Some((xdg, happened)) => shell_follow(cx, xdg, happened),
        None => Ok(()),
    };
    changed(cx, surface, seen);
    followed
}

/// Has the screen drawn again for an applied commit, if it can show it: with
/// the surface out of sight before and after, no picture does.
fn changed(cx: &mut Cx<'_>, surface: SurfaceId, seen: bool) {
    if !(seen || cx.resources.surfaces.visible(surface)) {
        return;
    }
    // What no monitor shows waits for its own pace.
    match cx.resources.surfaces.apart(surface) {
        true => cx.drew_apart(surface),
        false => cx.shared.changed = true,
    }
}

/// The protocol error of a refused commit, on the object it is about.
fn refused(cx: &Cx<'_>, id: u32, surface: SurfaceId, why: CommitError) -> Fault {
    let mut standing = cx.resources.iter();
    let viewport = standing.find(|(_, d)| matches!(d, Data::Viewport(of) if *of == surface));
    let viewport = viewport.map(|(object, _)| object);
    let viewport = viewport.unwrap_or(id);
    match why {
        CommitError::InvalidSize => {
            Fault::protocol(id, error::INVALID_SIZE, "size not divisible by the scale")
        }
        CommitError::FractionalCrop => Fault::protocol(
            viewport,
            wp_viewport::error::BAD_SIZE,
            "a fractional crop needs a size",
        ),
        CommitError::CropOutside => Fault::protocol(
            viewport,
            wp_viewport::error::OUT_OF_BUFFER,
            "crop outside the buffer",
        ),
    }
}

/// What the commit means for the surface's `xdg_surface`, refusing it before
/// anything changes if it may not happen.
fn shell_commit(
    cx: &mut Cx<'_>,
    surface: SurfaceId,
    acks: Option<u64>,
) -> Result<Option<(XdgId, Commit)>, Fault> {
    let Some(xdg) = cx.resources.shell.of_surface(surface) else {
        return Ok(None);
    };
    let found = cx.resources.surfaces.get(surface);
    let content = found.is_some_and(|s| match s.pending.attach {
        Some(attach) => attach.is_some(),
        None => s.current.buffer.is_some(),
    });
    let Some(x) = cx.resources.shell.get(xdg) else {
        return Ok(None);
    };
    let (object, clash) = match &x.kind {
        Kind::Toplevel(t) => (t.object, x.asked.limits.clash()),
        _ => (x.object, false),
    };
    if clash {
        let code = xdg_toplevel::error::INVALID_SIZE;
        return Err(Fault::protocol(object, code, "minimum above maximum"));
    }
    if matches!(&x.kind, Kind::Popup(p) if matches!(p.parent, Parent::Awaited(_))) {
        let code = xdg_wm_base::error::INVALID_POPUP_PARENT;
        return Err(Fault::protocol(x.base, code, "no parent was named"));
    }
    let xdg_object = x.object;
    let acks = acks.unwrap_or(x.serials.acks());
    // A window closing by losing its buffer: what it showed is kept first.
    if x.mapped && !content {
        match x.kind {
            Kind::Toplevel(_) => cx.keep_window(xdg),
            _ => cx.keep_popup(xdg),
        }
    }
    let happened = cx.resources.shell.commit(xdg, content, acks).map_err(|_| {
        let code = xdg_surface::error::UNCONFIGURED_BUFFER;
        Fault::protocol(xdg_object, code, "buffer before the first ack")
    })?;
    Ok(Some((xdg, happened)))
}

fn shell_follow(cx: &mut Cx<'_>, xdg: XdgId, happened: Commit) -> Result<(), Fault> {
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let Some(x) = cx.resources.shell.get(xdg) else {
        return Ok(());
    };
    let popup_parent = match &x.kind {
        Kind::Popup(p) => Some(p.parent),
        _ => None,
    };
    match (happened, popup_parent) {
        (Commit::Nothing, None) => {
            super::xdg_toplevel::follow_size(cx, xdg);
            Ok(())
        }
        (Commit::Limited, None) => {
            if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
                let Limits { min, max } = t.limits;
                cx.shared.wishes.push(Wish::Limits { window, min, max });
            }
            super::xdg_toplevel::follow_size(cx, xdg);
            Ok(())
        }
        (Commit::Nothing | Commit::Limited, Some(_)) => Ok(()),
        (Commit::Configure, Some(_)) => cx.tell_popup(xdg),
        (Commit::Configure, None) => first_configure(cx, xdg),
        (Commit::Map, Some(parent)) => {
            show_popup(cx, xdg, parent);
            cx.popup_opened(xdg)
        }
        (Commit::Map, None) => {
            cx.forget_window(xdg)?;
            let fullscreen =
                super::xdg_toplevel::toplevel(cx, xdg).is_some_and(|t| t.wants_fullscreen);
            let about = super::xdg_toplevel::about(cx, xdg);
            let settle = cx.shared.proxy == Some(cx.client);
            cx.shared.wishes.push(Wish::Mapped {
                window,
                fullscreen,
                settle,
                about,
            });
            Ok(())
        }
        (Commit::Unmap, Some(_)) => super::xdg_toplevel::dismiss_popups(cx, Parent::Xdg(xdg)),
        (Commit::Unmap, None) => {
            // `commit` already reset the exchange; report the window gone.
            super::xdg_toplevel::dismiss_popups(cx, Parent::Xdg(xdg))?;
            cx.shared.wishes.push(Wish::Unmapped(window));
            Ok(())
        }
    }
}

/// The answer to a toplevel's initial commit: the size it will likely get.
fn first_configure(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    super::xdg_toplevel::expect_shape(cx, xdg);
    super::xdg_toplevel::answer(cx, xdg)
}

/// A popup is in sight when its parent is.
fn show_popup(cx: &mut Cx<'_>, popup: XdgId, parent: Parent) {
    let resources = &mut *cx.resources;
    let of = |id| resources.shell.get(id).map(|x| x.surface);
    let popup = of(popup);
    let parent = match parent {
        Parent::Xdg(id) => of(id),
        Parent::Layer(object) => resources.layer(object).map(|l| l.surface),
        Parent::Awaited(_) => None,
    };
    let (Some(popup), Some(parent)) = (popup, parent) else {
        return;
    };
    let shown = resources.surfaces.get(parent).is_some_and(|s| s.shown);
    if let Some(s) = resources.surfaces.get_mut(popup) {
        s.shown = shown;
    }
}
