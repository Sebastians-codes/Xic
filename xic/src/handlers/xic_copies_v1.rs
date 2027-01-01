//! `xic_copies_v1`: xic's own protocol by which what keeps the copies hears
//! what it may keep.

use wire::proto::xic_copies_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    cx.resources.set(id, Data::CopyRules);
    cx.tell_copy_rules(id)
}

pub fn request(_: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
    }
}
