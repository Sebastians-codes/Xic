//! `zwp_primary_selection_source_v1`: what a primary selection offers.

use wire::proto::zwp_primary_selection_source_v1::Request;

use crate::server::{Board, Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Offer { mime_type } => super::wl_data_source::offer(cx, id, mime_type),
        Request::Destroy => {
            super::wl_data_source::destroyed(cx, Board::Primary, id);
            Ok(())
        }
    }
}
