//! `zxdg_toplevel_decoration_v1`: whether a client would draw its own
//! titlebar. The manager's module says what it is answered.

use wire::proto::zxdg_toplevel_decoration_v1::{Request, mode};

use crate::server::{Cx, Data, Fault, Object, WindowRef, Wish};
use crate::shell::XdgId;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Decoration(xdg) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a decoration"));
    };
    match request {
        // What it asked for last stands: a window that closes lets go of this
        // first, and is not to be drawn otherwise as it goes.
        Request::Destroy => {
            if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
                t.decoration = None;
            }
            Ok(())
        }
        Request::SetMode { mode } => wants(cx, id, xdg, mode != mode::CLIENT_SIDE),
        Request::UnsetMode => wants(cx, id, xdg, true),
    }
}

/// The client leaves its titlebar to us from now on, or draws its own.
fn wants(cx: &mut Cx<'_>, id: u32, xdg: XdgId, leaves_bar: bool) -> Result<(), Fault> {
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let mapped = cx.resources.shell.get(xdg).is_some_and(|x| x.mapped);
    if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
        let had = std::mem::replace(&mut t.leaves_bar, leaves_bar);
        if mapped && had != leaves_bar {
            let own = !leaves_bar;
            cx.shared.wishes.push(Wish::OwnBar { window, own });
        }
    }
    super::zxdg_decoration_manager_v1::say(cx, id, xdg)?;
    super::xdg_toplevel::answer(cx, xdg)
}
