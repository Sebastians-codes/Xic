//! `ext_data_control_device_v1`: a tool setting a selection.

use wire::proto::ext_data_control_device_v1::Request;

use crate::server::{Board, Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetSelection { source } => cx.control_select(id, Board::Clipboard, source),
        Request::SetPrimarySelection { source } => cx.control_select(id, Board::Primary, source),
        Request::Destroy => Ok(()),
    }
}
