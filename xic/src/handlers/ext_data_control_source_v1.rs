//! `ext_data_control_source_v1`: what a tool can give of what it copied.

use wire::proto::ext_data_control_source_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let &Data::ControlSource(used, _) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a source"));
    };
    match request {
        Request::Offer { .. } if used.is_some() => {
            let code = error::INVALID_OFFER;
            Err(Fault::protocol(id, code, "offered after it was used"))
        }
        Request::Offer { mime_type } => super::wl_data_source::offer(cx, id, mime_type),
        Request::Destroy => {
            if let Some(board) = used {
                super::wl_data_source::destroyed(cx, board, id);
            }
            Ok(())
        }
    }
}
