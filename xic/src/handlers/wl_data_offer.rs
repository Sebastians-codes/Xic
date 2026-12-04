//! `wl_data_offer`: asking for what another client copied.

use wire::proto::wl_data_offer::Request;

use crate::server::{Clipboard, Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let &Data::Offer(from) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not an offer"));
    };
    match request {
        Request::Receive { mime_type, fd } => {
            cx.shared.clipboard.push(Clipboard::Paste {
                from,
                kind: mime_type.to_owned(),
                into: fd,
            });
            Ok(())
        }
        // What is left concerns drag and drop.
        Request::Accept { .. }
        | Request::Destroy
        | Request::Finish
        | Request::SetActions { .. } => Ok(()),
    }
}
