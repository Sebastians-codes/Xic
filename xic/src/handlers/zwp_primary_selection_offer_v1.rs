//! `zwp_primary_selection_offer_v1`: asking for the primary selection.

use wire::proto::zwp_primary_selection_offer_v1::Request;

use crate::server::{Clipboard, Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let &Data::Offer(board, from) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not an offer"));
    };
    if let Request::Receive { mime_type, fd } = request {
        cx.shared.boards.asked.push(Clipboard::Paste {
            board,
            from,
            kind: mime_type.to_owned(),
            into: fd,
        });
    }
    Ok(())
}
