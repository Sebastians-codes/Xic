//! `ext_idle_notification_v1`: one such wish.

use wire::proto::ext_idle_notification_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Destroy = request;
    cx.remove_idle_notification(id);
    Ok(())
}
