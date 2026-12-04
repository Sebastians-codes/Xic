//! `wl_data_source`: what a client can give of what it copied.

use wire::proto::wl_data_source::Request;
use wire::proto::wl_display;

use crate::server::{Clipboard, Cx, DISPLAY, Data, Fault, MOST_TYPES, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Offer { mime_type } => {
            let Some(Data::Source(types)) = cx.resources.data_mut(id) else {
                return Err(Fault::invalid_object(id, "not a data source"));
            };
            if types.len() >= MOST_TYPES {
                return Err(Fault::protocol(
                    DISPLAY,
                    wl_display::error::NO_MEMORY,
                    "too many types",
                ));
            }
            types.push(mime_type.to_owned());
            Ok(())
        }
        Request::Destroy => {
            let ours = cx
                .shared
                .selection
                .is_some_and(|s| s.client == cx.client && s.source == id);
            if ours {
                cx.shared.selection = None;
                cx.shared
                    .clipboard
                    .push(Clipboard::Changed { replaced: None });
            }
            Ok(())
        }
        // Drag and drop is not served yet.
        Request::SetActions { .. } => Ok(()),
    }
}
