//! `ext_idle_notifier_v1`: asking to hear when the user does nothing.

use std::time::Duration;

use wire::proto::Iface;
use wire::proto::ext_idle_notifier_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let (new, timeout, seat, input_only) = match request {
        Request::Destroy => return Ok(()),
        Request::GetIdleNotification { id, timeout, seat } => (id, timeout, seat, false),
        Request::GetInputIdleNotification { id, timeout, seat } => (id, timeout, seat, true),
    };
    if cx
        .objects
        .get(seat)
        .is_none_or(|o| o.iface != Iface::WlSeat)
    {
        return Err(Fault::invalid_object(id, "not a seat"));
    }
    cx.create(new, Iface::ExtIdleNotificationV1, object.version)?;
    cx.resources.set(new, Data::IdleNotification);
    let timeout = Duration::from_millis(timeout.into());
    cx.add_idle_notification(new, timeout, input_only)
}
