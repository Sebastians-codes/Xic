//! `zxdg_decoration_manager_v1`: decorations are ours (`prefer-no-csd`), but
//! where windows have titlebars a client may draw its own instead.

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

/// Says who draws a window's decorations. A client that would have its own is
/// told to where it would else have two titlebars; where windows have none it
/// is to have none either.
pub(super) fn say(cx: &mut Cx<'_>, decoration: u32, xdg: XdgId) -> Result<(), Fault> {
    let bars = cx.shared.new_window.titlebars;
    let own = super::xdg_toplevel::toplevel(cx, xdg).is_some_and(|t| !t.leaves_bar);
    let mode = match bars && own {
        true => mode::CLIENT_SIDE,
        false => mode::SERVER_SIDE,
    };
    cx.send(decoration, |out| {
        zxdg_toplevel_decoration_v1::ev::configure(out, decoration, mode)
    })
}

/// Windows have titlebars from now on, or none any more: the clients that
/// would draw their own hear whether they are to.
pub fn say_anew(cx: &mut Cx<'_>) -> Result<(), Fault> {
    let shell = cx.resources.shell.iter();
    let own = shell.filter_map(|(id, x)| match &x.kind {
        Kind::Toplevel(t) if !t.leaves_bar => Some((id, t.decoration?)),
        _ => None,
    });
    for (xdg, decoration) in own.collect::<Vec<_>>() {
        say(cx, decoration, xdg)?;
        super::xdg_toplevel::answer(cx, xdg)?;
    }
    Ok(())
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
        // Until it asks for something it has no wish of its own.
        (t.decoration, t.leaves_bar) = (Some(new), true);
    }
    cx.resources.set(new, Data::Decoration(xdg));
    say(cx, new, xdg)?;
    super::xdg_toplevel::answer(cx, xdg)
}
