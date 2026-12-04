//! `wp_linux_drm_syncobj_timeline_v1`: it only goes; the points set from it
//! stay.

use wire::proto::wp_linux_drm_syncobj_timeline_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
    }
}
