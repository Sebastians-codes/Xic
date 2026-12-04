//! `zwp_relative_pointer_manager_v1`: pointer motion without a position.

use wire::proto::Iface;
use wire::proto::zwp_relative_pointer_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::GetRelativePointer { id: new, pointer } = request else {
        return Ok(());
    };
    if !matches!(cx.resources.data(pointer), Data::Pointer) {
        return Err(Fault::invalid_object(id, "not a pointer"));
    }
    cx.create(new, Iface::ZwpRelativePointerV1, 1)?;
    cx.resources.set(new, Data::RelativePointer);
    Ok(())
}
