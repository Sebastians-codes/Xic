//! `ext_session_lock_surface_v1`: a surface covering one monitor.

use wire::proto::ext_session_lock_surface_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let surface = cx.resources.lock_surface(id).map(|l| l.surface);
    match request {
        Request::Destroy => {
            cx.remove_lock_surface(id);
            surface.map_or(Ok(()), |surface| cx.forget_commits(surface))
        }
        Request::AckConfigure { serial } => {
            // The size a commit must have goes by what was acknowledged.
            surface.map_or(Ok(()), |surface| cx.settled(surface))?;
            cx.ack_lock_configure(id, serial)
        }
    }
}
