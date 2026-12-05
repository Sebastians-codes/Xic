//! `zwp_idle_inhibitor_v1`: one surface's inhibition.

use wire::proto::zwp_idle_inhibitor_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Destroy = request;
    cx.resources.idle_inhibitors.retain(|i| i.object != id);
    Ok(())
}
