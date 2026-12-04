//! `wp_cursor_shape_device_v1`: sets the shape while the pointer is over the
//! client.

use wire::proto::wp_cursor_shape_device_v1::{Request, error, shape};

use crate::server::{Cursor, Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::SetShape {
            serial,
            shape: asked,
        } => {
            if !(shape::DEFAULT..=shape::ZOOM_OUT).contains(&asked) {
                return Err(Fault::protocol(id, error::INVALID_SHAPE, "no such shape"));
            }
            if cx.may_point(serial) {
                cx.set_cursor(Cursor::Shape(asked));
            }
            Ok(())
        }
    }
}
