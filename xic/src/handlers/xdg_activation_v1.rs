//! `xdg_activation_v1`: asking for tokens, and spending them for focus.

use wire::proto::Iface;
use wire::proto::xdg_activation_v1::Request;

use crate::server::{Cx, Data, Fault, Object, WindowRef, Wish};
use crate::shell::Kind;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetActivationToken { id: new } => {
            cx.create(new, Iface::XdgActivationTokenV1, 1)?;
            cx.resources.set(new, Data::Token(Default::default()));
            Ok(())
        }
        Request::Activate { token, surface } => {
            let found = cx.resources.surface(surface);
            let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
            // A token that isn't good moves no focus: its window only asks
            // for attention, which Mod+U answers.
            let good = cx.shared.tokens.spend(token, cx.shared.now);
            wish(cx, surface, good);
            Ok(())
        }
    }
}

fn wish(cx: &mut Cx<'_>, surface: crate::surface::SurfaceId, good: bool) {
    let shell = &cx.resources.shell;
    let found = shell.of_surface(surface).filter(|&xdg| {
        let x = shell.get(xdg);
        x.is_some_and(|x| x.mapped && matches!(x.kind, Kind::Toplevel(_)))
    });
    if let Some(xdg) = found {
        let window = WindowRef {
            client: cx.client,
            xdg,
        };
        cx.shared.wishes.push(match good {
            true => Wish::Activate(window),
            false => Wish::Attention(window),
        });
    }
}
