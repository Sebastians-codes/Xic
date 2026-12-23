//! `ext_data_control_manager_v1`: the clipboard for tools without a window.

use wire::proto::Iface;
use wire::proto::ext_data_control_manager_v1::Request;

use crate::server::{Clipboard, Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreateDataSource { id: new } => {
            cx.create(new, Iface::ExtDataControlSourceV1, 1)?;
            cx.resources.set(new, Data::ControlSource(None, Vec::new()));
        }
        Request::GetDataDevice { id: new, .. } => {
            cx.create(new, Iface::ExtDataControlDeviceV1, 1)?;
            cx.resources.set(new, Data::ControlDevice(false));
            cx.shared.boards.asked.push(Clipboard::Greet);
        }
        Request::Destroy => {}
    }
    Ok(())
}
