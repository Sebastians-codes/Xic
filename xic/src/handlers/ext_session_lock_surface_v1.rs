//! `ext_session_lock_surface_v1`: a surface covering one monitor.

use wire::proto::ext_session_lock_surface_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => {
            cx.remove_lock_surface(id);
            Ok(())
        }
        Request::AckConfigure { serial } => cx.ack_lock_configure(id, serial),
    }
}
