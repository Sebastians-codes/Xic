//! `wl_data_offer`: asking for what another copied or drags.

use wire::proto::wl_data_device_manager::dnd_action;
use wire::proto::wl_data_offer::{Request, error};

use crate::server::{Clipboard, Cx, Data, Fault, Object};

const ALL: u32 = dnd_action::COPY | dnd_action::MOVE | dnd_action::ASK;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let &Data::Offer(board, from) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not an offer"));
    };
    match request {
        Request::Receive { mime_type, fd } => {
            cx.shared.boards.asked.push(Clipboard::Paste {
                board,
                from,
                kind: mime_type.to_owned(),
                into: fd,
            });
            Ok(())
        }
        Request::Accept { mime_type, .. } => {
            cx.drag_accept(id, mime_type);
            Ok(())
        }
        Request::SetActions {
            dnd_actions,
            preferred_action,
        } => {
            if dnd_actions & !ALL != 0 {
                return Err(Fault::protocol(
                    id,
                    error::INVALID_ACTION_MASK,
                    "no such action",
                ));
            }
            let one = preferred_action & preferred_action.wrapping_sub(1) == 0;
            if !one || preferred_action & !dnd_actions != 0 {
                return Err(Fault::protocol(
                    id,
                    error::INVALID_ACTION,
                    "not one of them",
                ));
            }
            cx.drag_actions(id, dnd_actions, preferred_action)
        }
        Request::Finish => cx.drag_finish(id),
        Request::Destroy => {
            cx.drag_offer_destroyed(id);
            Ok(())
        }
    }
}
