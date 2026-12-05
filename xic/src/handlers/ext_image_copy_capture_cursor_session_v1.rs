//! `ext_image_copy_capture_cursor_session_v1`: the pointer on its own, which
//! xic does not capture: its capture session is stopped as it is made.

use wire::proto::Iface;
use wire::proto::ext_image_copy_capture_cursor_session_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetCaptureSession { session } => {
            let Some(Data::CursorCapture(taken)) = cx.resources.data_mut(id) else {
                return Err(Fault::invalid_object(id, "not a cursor session"));
            };
            if std::mem::replace(taken, true) {
                let twice = "the capture session was asked for";
                return Err(Fault::protocol(id, error::DUPLICATE_SESSION, twice));
            }
            cx.create(session, Iface::ExtImageCopyCaptureSessionV1, object.version)?;
            cx.capture_session(session, None, false)
        }
    }
}
