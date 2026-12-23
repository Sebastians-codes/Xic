//! `zxdg_importer_v1`: takes in a window of another program by its handle.

use wire::proto::Iface;
use wire::proto::zxdg_importer_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::Import { id, handle } => {
            super::foreign::import(cx, (id, Iface::ZxdgImportedV1), handle)
        }
    }
}
