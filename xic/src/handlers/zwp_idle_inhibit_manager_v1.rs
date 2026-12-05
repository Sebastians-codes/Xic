//! `zwp_idle_inhibit_manager_v1`: a surface asking that the user not count as
//! idle while it is in sight.

use wire::proto::Iface;
use wire::proto::zwp_idle_inhibit_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::CreateInhibitor { id: new, surface } = request else {
        return Ok(());
    };
    let found = cx.resources.surface(surface);
    let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
    cx.create(new, Iface::ZwpIdleInhibitorV1, 1)?;
    cx.resources.set(new, Data::IdleInhibitor);
    cx.add_idle_inhibitor(new, surface)
}
