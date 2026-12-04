//! `wl_buffer`: only destroying it.

use wire::proto::wl_buffer::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Destroy = request;
    if let Some(buffer) = cx.resources.buffer(id) {
        cx.resources.shm.destroy_buffer(buffer);
    }
    Ok(())
}
