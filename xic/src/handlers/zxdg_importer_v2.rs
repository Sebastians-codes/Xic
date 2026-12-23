//! `zxdg_importer_v2`: takes in a window of another program by its handle.

use wire::proto::Iface;
use wire::proto::zxdg_importer_v2::Request;

use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::ImportToplevel { id, handle } => {
            super::foreign::import(cx, (id, Iface::ZxdgImportedV2), handle)
        }
    }
}
