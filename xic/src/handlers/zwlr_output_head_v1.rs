//! `zwlr_output_head_v1`: only releasing it.

use wire::proto::zwlr_output_head_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Release = request;
    Ok(())
}
