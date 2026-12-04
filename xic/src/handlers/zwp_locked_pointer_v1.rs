//! `zwp_locked_pointer_v1`: a lock's region and where to leave the pointer.

use wire::proto::zwp_locked_pointer_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => cx.constraint_destroyed(id),
        Request::SetCursorPositionHint {
            surface_x,
            surface_y,
        } => {
            let found = cx.resources.constraints.iter_mut().find(|c| c.object == id);
            if let Some(c) = found {
                c.next_hint = Some((surface_x.0 >> 8, surface_y.0 >> 8));
            }
        }
        Request::SetRegion { region } => super::wl_region::pend(cx, id, region),
    }
    Ok(())
}
