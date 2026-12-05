//! `ext_image_copy_capture_session_v1`: the frames of one capture.

use wire::proto::ext_image_copy_capture_session_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => cx.end_capture_session(id),
        Request::CreateFrame { frame } => cx.capture_frame(id, frame, object.version),
    }
}
