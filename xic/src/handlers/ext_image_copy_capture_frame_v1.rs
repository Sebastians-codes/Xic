//! `ext_image_copy_capture_frame_v1`: a buffer to be filled with the source.

use wire::proto::ext_image_copy_capture_frame_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => {
            cx.end_capture_frame(id);
            Ok(())
        }
        Request::AttachBuffer { buffer } => cx.capture_attach(id, buffer),
        Request::DamageBuffer {
            x,
            y,
            width,
            height,
        } => cx.capture_damage(id, [x, y, width, height]),
        Request::Capture => cx.capture(id),
    }
}
