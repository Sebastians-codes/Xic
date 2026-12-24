//! `xic_picker_v1`: xic's own protocol by which the screen-share portal has
//! the user pick what to share.

use wire::proto::Iface;
use wire::proto::xic_picker_v1::{Request, error, kind};

use crate::server::capture::Kinds;
use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let (new, kinds, app) = match request {
        Request::Destroy => return Ok(()),
        Request::Pick { id, kinds, app } => (id, kinds, app),
    };
    if kinds == 0 || kinds & !(kind::OUTPUT | kind::WINDOW) != 0 {
        let code = error::INVALID_KINDS;
        return Err(Fault::protocol(id, code, "no such kinds to pick from"));
    }
    let kinds = Kinds {
        screens: kinds & kind::OUTPUT != 0,
        windows: kinds & kind::WINDOW != 0,
    };
    cx.create(new, Iface::XicPickV1, object.version)?;
    cx.ask_pick(new, kinds, app)
}
