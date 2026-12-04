//! `xdg_positioner`: collects where a popup should go.

use wire::proto::xdg_positioner::{Request, error};

use crate::server::{Cx, Data, Fault, Object};
use crate::shell::Positioner;
use crate::surface::Rect;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Some(Data::Positioner(positioner)) = cx.resources.data_mut(id) else {
        return Err(Fault::invalid_object(id, "not a positioner"));
    };
    match set(positioner, request) {
        true => Ok(()),
        false => Err(Fault::protocol(
            id,
            error::INVALID_INPUT,
            "impossible value",
        )),
    }
}

/// False for a value that cannot be.
fn set(p: &mut Positioner, request: Request) -> bool {
    match request {
        Request::SetSize { width, height } => {
            p.size = Some((width, height));
            width > 0 && height > 0
        }
        Request::SetAnchorRect {
            x,
            y,
            width,
            height,
        } => {
            p.anchor_rect = Some(Rect::new(x, y, width, height));
            width >= 0 && height >= 0
        }
        Request::SetAnchor { anchor } => {
            p.anchor = anchor;
            anchor <= 8
        }
        Request::SetGravity { gravity } => {
            p.gravity = gravity;
            gravity <= 8
        }
        Request::SetOffset { x, y } => {
            p.offset = (x, y);
            true
        }
        Request::SetConstraintAdjustment {
            constraint_adjustment,
        } => {
            p.adjust = constraint_adjustment;
            true
        }
        // Popups are not moved after their parent, so these feed nothing.
        Request::Destroy
        | Request::SetReactive
        | Request::SetParentSize { .. }
        | Request::SetParentConfigure { .. } => true,
    }
}
