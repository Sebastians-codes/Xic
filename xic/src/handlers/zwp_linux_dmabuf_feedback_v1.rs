//! `zwp_linux_dmabuf_feedback_v1`: told everything when made; only destroyed.

use wire::proto::zwp_linux_dmabuf_feedback_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Destroy = request;
    Ok(())
}
