//! `zwp_confined_pointer_v1`: a confinement's region.

use wire::proto::zwp_confined_pointer_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => cx.constraint_destroyed(id),
        Request::SetRegion { region } => super::wl_region::pend(cx, id, region),
    }
    Ok(())
}
