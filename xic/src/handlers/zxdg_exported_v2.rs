//! `zxdg_exported_v2`: a handle is good for as long as this object is there.

use wire::proto::zxdg_exported_v2::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => super::foreign::unexport(cx, id),
    }
}
