//! `zxdg_toplevel_decoration_v1`: whatever mode the client prefers, the
//! answer is server side.

use wire::proto::zxdg_toplevel_decoration_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Decoration(xdg) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a decoration"));
    };
    match request {
        Request::Destroy => {
            if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
                t.decoration = None;
            }
            Ok(())
        }
        Request::SetMode { .. } | Request::UnsetMode => {
            super::zxdg_decoration_manager_v1::server_side(cx, id)?;
            super::xdg_toplevel::answer(cx, xdg)
        }
    }
}
