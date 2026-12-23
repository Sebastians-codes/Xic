//! `zxdg_exporter_v2`: hands out handles by which other programs can name a
//! window.

use wire::proto::Iface;
use wire::proto::zxdg_exporter_v2::{Request, error};

use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::ExportToplevel { id: new, surface } => {
            let refused = Fault::protocol(id, error::INVALID_SURFACE, "not a toplevel");
            super::foreign::export(cx, (new, Iface::ZxdgExportedV2), surface, refused)
        }
    }
}
