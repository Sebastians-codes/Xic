//! `zxdg_decoration_manager_v1`: decorations are always ours (`prefer-no-csd`).

use wire::proto::Iface;
use wire::proto::zxdg_decoration_manager_v1::Request;
use wire::proto::zxdg_toplevel_decoration_v1::{self, error, mode};

use crate::server::{Cx, Data, Fault, Object};
use crate::shell::{Kind, XdgId};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetToplevelDecoration { id: new, toplevel } => {
            let &Data::Toplevel(xdg) = cx.resources.data(toplevel) else {
                return Err(Fault::invalid_object(id, "not a toplevel"));
            };
            let window = cx.resources.shell.get(xdg).map(|x| x.surface);
            window.map_or(Ok(()), |surface| cx.settled(surface))?;
            cx.create(new, Iface::ZxdgToplevelDecorationV1, object.version)?;
            decorate(cx, new, xdg)
        }
    }
}

/// Says the decorations are drawn by the server.
pub(super) fn server_side(cx: &mut Cx<'_>, decoration: u32) -> Result<(), Fault> {
    cx.send(decoration, |out| {
        zxdg_toplevel_decoration_v1::ev::configure(out, decoration, mode::SERVER_SIDE)
    })
}

fn decorate(cx: &mut Cx<'_>, new: u32, xdg: XdgId) -> Result<(), Fault> {
    let refused = |code, why| Fault::protocol(new, code, why);
    let Some(x) = cx.resources.shell.get(xdg) else {
        return Ok(());
    };
    let surface = cx.resources.surfaces.get(x.surface);
    let drawn =
        surface.is_some_and(|s| s.current.buffer.is_some() || s.pending.attach.flatten().is_some());
    if drawn {
        return Err(refused(
            error::UNCONFIGURED_BUFFER,
            "the window has a buffer",
        ));
    }
    if let Some(Kind::Toplevel(t)) = cx.resources.shell.get_mut(xdg).map(|x| &mut x.kind) {
        if t.decoration.is_some() {
            return Err(refused(error::ALREADY_CONSTRUCTED, "it has a decoration"));
        }
        t.decoration = Some(new);
    }
    cx.resources.set(new, Data::Decoration(xdg));
    server_side(cx, new)?;
    super::xdg_toplevel::answer(cx, xdg)
}
