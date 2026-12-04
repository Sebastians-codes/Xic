//! `zwp_primary_selection_device_manager_v1`: what is selected, pasted with
//! the middle button.

use wire::proto::Iface;
use wire::proto::zwp_primary_selection_device_manager_v1::Request;

use crate::server::{Board, Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreateSource { id: new } => {
            cx.create(new, Iface::ZwpPrimarySelectionSourceV1, 1)?;
            cx.resources
                .set(new, Data::Source(Board::Primary, Vec::new()));
            Ok(())
        }
        Request::GetDevice { id: new, .. } => {
            cx.create(new, Iface::ZwpPrimarySelectionDeviceV1, 1)?;
            cx.resources.set(new, Data::Device(Board::Primary));
            cx.offer_selections()
        }
        Request::Destroy => Ok(()),
    }
}
