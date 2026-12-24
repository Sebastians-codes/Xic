//! `zwlr_layer_surface_v1`: what a layer surface asks for.

use wire::proto::zwlr_layer_shell_v1::error as shell_error;
use wire::proto::zwlr_layer_surface_v1::{Request, error};

use crate::server::{Cx, Fault, Object};

/// Lengths beyond any monitor mean no more than that.
fn length(asked: u32) -> i32 {
    asked.min(1 << 20) as i32
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let refused = |code, why| Err(Fault::protocol(id, code, why));
    let surface = cx.resources.layer(id).map(|l| l.surface);
    // All but these count from the next commit on.
    match (&request, surface) {
        (Request::Destroy, Some(surface)) => cx.forget_commits(surface)?,
        (Request::GetPopup { .. }, _) | (_, None) => {}
        (_, Some(surface)) => cx.settled(surface)?,
    }
    match request {
        Request::SetSize { width, height } => {
            cx.want(id, |w| w.size = (length(width), length(height)));
        }
        Request::SetAnchor { anchor } => {
            if anchor > 15 {
                return refused(error::INVALID_ANCHOR, "no such edges");
            }
            cx.want(id, |w| w.anchor = anchor);
        }
        Request::SetExclusiveZone { zone } => cx.want(id, |w| w.exclusive = zone),
        Request::SetMargin {
            top,
            right,
            bottom,
            left,
        } => cx.want(id, |w| w.margin = [top, right, bottom, left]),
        Request::SetKeyboardInteractivity {
            keyboard_interactivity: wanted,
        } => {
            // On demand came with version 4.
            let most = if object.version >= 4 { 2 } else { 1 };
            if wanted > most {
                let code = error::INVALID_KEYBOARD_INTERACTIVITY;
                return refused(code, "no such interactivity");
            }
            cx.want(id, |w| w.keyboard = wanted);
        }
        Request::SetLayer { layer } => {
            if layer > 3 {
                return refused(shell_error::INVALID_LAYER, "no such layer");
            }
            cx.want(id, |w| w.layer = layer);
        }
        Request::AckConfigure { serial } => return cx.ack_layer(id, serial),
        Request::Destroy => return cx.remove_layer(|l| l.object == id),
        Request::GetPopup { popup } => return cx.adopt_popup(id, popup),
        // Version 5, which we do not serve.
        Request::SetExclusiveEdge { .. } => return Err(Fault::implementation(id, "not served")),
    }
    Ok(())
}
