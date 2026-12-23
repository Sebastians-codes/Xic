//! `zwp_pointer_gestures_v1`: swipes and pinches on a touchpad.

use wire::proto::Iface;
use wire::proto::zwp_pointer_gestures_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let (new, pointer, iface, data) = match request {
        Request::GetSwipeGesture { id: new, pointer } => {
            let iface = Iface::ZwpPointerGestureSwipeV1;
            (new, pointer, iface, Data::SwipeGesture)
        }
        Request::GetPinchGesture { id: new, pointer } => {
            let iface = Iface::ZwpPointerGesturePinchV1;
            (new, pointer, iface, Data::PinchGesture)
        }
        Request::Release => return Ok(()),
        // Version 3, which is not offered.
        Request::GetHoldGesture { .. } => return Ok(()),
    };
    if !matches!(cx.resources.data(pointer), Data::Pointer) {
        return Err(Fault::invalid_object(id, "not a pointer"));
    }
    cx.create(new, iface, object.version)?;
    cx.resources.set(new, data);
    Ok(())
}
