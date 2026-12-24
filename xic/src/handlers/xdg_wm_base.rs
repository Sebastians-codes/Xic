//! `xdg_wm_base`: positioners, `xdg_surface`s and answers to pings.

use wire::proto::Iface;
use wire::proto::wl_display;
use wire::proto::xdg_wm_base::{Request, error};

use crate::server::{Cx, DISPLAY, Data, Fault, Object};
use crate::shell::Positioner;
use crate::surface::{Role, SurfaceId};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => {
            if cx.resources.shell.iter().any(|(_, x)| x.base == id) {
                return Err(Fault::protocol(
                    id,
                    error::DEFUNCT_SURFACES,
                    "surfaces left",
                ));
            }
            Ok(())
        }
        Request::CreatePositioner { id: new } => {
            cx.create(new, Iface::XdgPositioner, object.version)?;
            cx.resources
                .set(new, Data::Positioner(Positioner::default()));
            Ok(())
        }
        Request::GetXdgSurface { id: new, surface } => {
            let found = cx.resources.surface(surface);
            found.map_or(Ok(()), |surface| cx.settled(surface))?;
            cx.create(new, Iface::XdgSurface, object.version)?;
            get_xdg_surface(cx, id, new, surface)
        }
        Request::Pong { serial } => {
            if cx.resources.ping.is_some_and(|p| p.0 == serial) {
                cx.resources.ping = None;
                cx.resources.hung = false;
            }
            Ok(())
        }
    }
}

/// The surface must be free to take an `xdg_shell` role and have no content.
fn free(cx: &Cx<'_>, id: u32, surface: SurfaceId) -> Result<(), Fault> {
    let found = cx.resources.surfaces.get(surface);
    let role = found.map(|s| s.role);
    if !matches!(role, Some(Role::None | Role::Toplevel | Role::Popup))
        || cx.resources.shell.of_surface(surface).is_some()
    {
        return Err(Fault::protocol(id, error::ROLE, "the surface is taken"));
    }
    let empty =
        found.is_some_and(|s| s.current.buffer.is_none() && s.pending.attach.flatten().is_none());
    match empty {
        true => Ok(()),
        false => Err(Fault::protocol(
            id,
            error::INVALID_SURFACE_STATE,
            "the surface has a buffer",
        )),
    }
}

fn get_xdg_surface(cx: &mut Cx<'_>, id: u32, new: u32, wl_surface: u32) -> Result<(), Fault> {
    let found = cx.resources.surface(wl_surface);
    let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
    free(cx, id, surface)?;
    let made = cx.resources.shell.create(surface, wl_surface, new, id);
    let xdg = made.ok_or(Fault::protocol(
        DISPLAY,
        wl_display::error::NO_MEMORY,
        "too many xdg surfaces",
    ))?;
    cx.resources.set(new, Data::XdgSurface(xdg));
    Ok(())
}
