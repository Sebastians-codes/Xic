//! `wp_cursor_shape_manager_v1`: cursors by name.

use wire::proto::Iface;
use wire::proto::wp_cursor_shape_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetPointer {
            cursor_shape_device: new,
            pointer,
        } => {
            if !matches!(cx.resources.data(pointer), Data::Pointer) {
                return Err(Fault::invalid_object(id, "not a pointer"));
            }
            cx.create(new, Iface::WpCursorShapeDeviceV1, object.version)?;
            cx.resources.set(new, Data::CursorShape);
            Ok(())
        }
        // There are no tablets.
        Request::GetTabletToolV2 { .. } => Err(Fault::implementation(id, "no tablets")),
    }
}
