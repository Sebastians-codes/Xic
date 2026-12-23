//! `wl_data_source`: what a client can give of what it copied.

use wire::proto::wl_data_device_manager::dnd_action;
use wire::proto::wl_data_source::{Request, error};
use wire::proto::wl_display;

use crate::server::{Board, Cx, DISPLAY, Data, Fault, MOST_TYPES, Object, Selection};

pub(super) fn offer(cx: &mut Cx<'_>, id: u32, kind: &str) -> Result<(), Fault> {
    let data = cx.resources.data_mut(id);
    let Some(Data::Source(_, types) | Data::ControlSource(_, types)) = data else {
        return Err(Fault::invalid_object(id, "not a source"));
    };
    if types.len() >= MOST_TYPES {
        return Err(Fault::protocol(
            DISPLAY,
            wl_display::error::NO_MEMORY,
            "too many types",
        ));
    }
    types.push(kind.to_owned());
    Ok(())
}

/// A source that owned the selection leaves it empty.
pub(super) fn destroyed(cx: &mut Cx<'_>, board: Board, id: u32) {
    cx.shared.gone_sources.push((cx.client, id));
    if cx.shared.boards.owns(board, cx.client, id) {
        cx.shared.boards.take(board, None, None);
    }
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    match request {
        Request::Offer { mime_type } => offer(cx, id, mime_type),
        Request::Destroy => {
            destroyed(cx, Board::Clipboard, id);
            Ok(())
        }
        Request::SetActions { dnd_actions } => {
            let all = dnd_action::COPY | dnd_action::MOVE | dnd_action::ASK;
            if dnd_actions & !all != 0 {
                let code = error::INVALID_ACTION_MASK;
                return Err(Fault::protocol(id, code, "no such action"));
            }
            let source = Selection {
                client: cx.client,
                source: id,
            };
            cx.shared.dnd_actions.set(source, dnd_actions);
            Ok(())
        }
    }
}
