//! `zwp_pointer_gesture_pinch_v1`: only to be destroyed.

use wire::proto::zwp_pointer_gesture_pinch_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
    }
}
