//! `xdg_surface`: takes a role, and the configure/ack exchange.

use wire::proto::Iface;
use wire::proto::xdg_surface::{Request, error};
use wire::proto::{xdg_toplevel, xdg_wm_base};

use crate::server::{Cx, Data, Fault, Object};
use crate::shell::{Grab, Kind, Limits, Parent, Popup, Toplevel, XdgId};
use crate::surface::{Rect, Role};

fn found(cx: &Cx<'_>, id: u32) -> Result<XdgId, Fault> {
    match cx.resources.data(id) {
        Data::XdgSurface(xdg) => Ok(*xdg),
        _ => Err(Fault::invalid_object(id, "not an xdg surface")),
    }
}

fn constructed(cx: &Cx<'_>, xdg: XdgId) -> bool {
    let found = cx.resources.shell.get(xdg);
    found.is_some_and(|x| !matches!(x.kind, Kind::Bare))
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let xdg = found(cx, id)?;
    let unconstructed = || Fault::protocol(id, error::NOT_CONSTRUCTED, "it has no role yet");
    match request {
        Request::Destroy => {
            if constructed(cx, xdg) {
                return Err(Fault::protocol(id, error::DEFUNCT_ROLE_OBJECT, "role left"));
            }
            let gone = cx.resources.shell.remove(xdg).map(|x| x.surface);
            if let Some(s) = gone.and_then(|s| cx.resources.surfaces.get_mut(s)) {
                (s.peeked, s.pinned, s.captured) = (false, false, false);
            }
            gone.map_or(Ok(()), |surface| cx.forget_commits(surface))
        }
        Request::GetToplevel { id: new } => {
            cx.create(new, Iface::XdgToplevel, object.version)?;
            take_role(cx, id, xdg, Role::Toplevel)?;
            get_toplevel(cx, xdg, new)
        }
        Request::GetPopup {
            id: new,
            parent,
            positioner,
        } => {
            cx.create(new, Iface::XdgPopup, object.version)?;
            take_role(cx, id, xdg, Role::Popup)?;
            get_popup(cx, xdg, new, parent, positioner)
        }
        Request::SetWindowGeometry {
            x,
            y,
            width,
            height,
        } => {
            if width <= 0 || height <= 0 {
                return Err(Fault::protocol(id, error::INVALID_SIZE, "empty geometry"));
            }
            if !constructed(cx, xdg) {
                return Err(unconstructed());
            }
            if let Some(x_surface) = cx.resources.shell.get_mut(xdg) {
                x_surface.asked.geometry = Some(Rect::new(x, y, width, height));
            }
            Ok(())
        }
        Request::AckConfigure { serial } => {
            if !constructed(cx, xdg) {
                return Err(unconstructed());
            }
            let x = cx.resources.shell.get_mut(xdg);
            match x.is_some_and(|x| x.serials.acknowledge(serial)) {
                true => Ok(()),
                false => Err(Fault::protocol(
                    id,
                    error::INVALID_SERIAL,
                    "not outstanding",
                )),
            }
        }
    }
}

/// An `xdg_surface` gets one role object at a time, and its surface keeps the
/// kind of role it first took.
fn take_role(cx: &mut Cx<'_>, id: u32, xdg: XdgId, role: Role) -> Result<(), Fault> {
    if constructed(cx, xdg) {
        return Err(Fault::protocol(
            id,
            error::ALREADY_CONSTRUCTED,
            "it has a role",
        ));
    }
    let Some(x) = cx.resources.shell.get(xdg) else {
        return Ok(());
    };
    let base = x.base;
    let surface = cx.resources.surfaces.get_mut(x.surface);
    match surface {
        Some(s) if s.role == Role::None || s.role == role => {
            s.role = role;
            Ok(())
        }
        _ => Err(Fault::protocol(
            base,
            xdg_wm_base::error::ROLE,
            "another role",
        )),
    }
}

fn get_toplevel(cx: &mut Cx<'_>, xdg: XdgId, new: u32) -> Result<(), Fault> {
    if let Some(x) = cx.resources.shell.get_mut(xdg) {
        x.asked.limits = Limits::default();
        x.kind = Kind::Toplevel(Toplevel {
            object: new,
            ..Toplevel::default()
        });
    }
    cx.resources.set(new, Data::Toplevel(xdg));
    if cx.objects.get(new).is_some_and(|o| o.version >= 5) {
        let can = xdg_toplevel::wm_capabilities::FULLSCREEN.to_ne_bytes();
        cx.send(new, |out| xdg_toplevel::ev::wm_capabilities(out, new, &can))?;
    }
    Ok(())
}

fn get_popup(
    cx: &mut Cx<'_>,
    xdg: XdgId,
    new: u32,
    parent: Option<u32>,
    positioner: u32,
) -> Result<(), Fault> {
    let Some(base) = cx.resources.shell.get(xdg).map(|x| x.base) else {
        return Ok(());
    };
    let refused = |code, why| Fault::protocol(base, code, why);
    let &Data::Positioner(positioner) = cx.resources.data(positioner) else {
        return Err(refused(
            xdg_wm_base::error::INVALID_POSITIONER,
            "not a positioner",
        ));
    };
    let parent = match parent {
        // Another protocol names it before the first commit.
        None => Parent::Awaited(positioner),
        Some(object) => {
            let found = match cx.resources.data(object) {
                Data::XdgSurface(found) => Some(*found),
                _ => None,
            };
            let usable = found.filter(|&p| p != xdg && constructed(cx, p));
            Parent::Xdg(usable.ok_or(refused(
                xdg_wm_base::error::INVALID_POPUP_PARENT,
                "no usable parent",
            ))?)
        }
    };
    let place = positioner.place(cx.screen_around(parent));
    let place = place.ok_or(refused(
        xdg_wm_base::error::INVALID_POSITIONER,
        "incomplete positioner",
    ))?;
    if let Some(x) = cx.resources.shell.get_mut(xdg) {
        x.kind = Kind::Popup(Popup {
            object: new,
            parent,
            place,
            out_of: positioner.out_of(place),
            since: None,
            grab: Grab::Never,
        });
    }
    cx.resources.set(new, Data::Popup(xdg));
    Ok(())
}
