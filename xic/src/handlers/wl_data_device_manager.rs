//! `wl_data_device_manager`: copy and paste.

use wire::proto::Iface;
use wire::proto::wl_data_device_manager::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreateDataSource { id: new } => {
            cx.create(new, Iface::WlDataSource, object.version)?;
            cx.resources.set(new, Data::Source(Vec::new()));
            Ok(())
        }
        Request::GetDataDevice { id: new, .. } => {
            cx.create(new, Iface::WlDataDevice, object.version)?;
            cx.resources.set(new, Data::DataDevice);
            cx.offer_selection()
        }
        // Version 4, which we do not serve.
        Request::Release => Err(Fault::implementation(id, "not served")),
    }
}
