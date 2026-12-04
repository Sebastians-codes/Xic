//! `wl_keyboard`: only releasing it.

use wire::proto::wl_keyboard::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Release = request;
    Ok(())
}
