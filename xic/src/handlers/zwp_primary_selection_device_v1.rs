//! `zwp_primary_selection_device_v1`: setting the primary selection.

use wire::proto::zwp_primary_selection_device_v1::Request;

use crate::server::{Board, Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetSelection { source, serial } => {
            let ours = source
                .is_none_or(|s| matches!(cx.resources.data(s), Data::Source(Board::Primary, _)));
            if !ours {
                return Err(Fault::invalid_object(id, "not a primary source"));
            }
            cx.select(Board::Primary, source, serial)
        }
        Request::Destroy => Ok(()),
    }
}
