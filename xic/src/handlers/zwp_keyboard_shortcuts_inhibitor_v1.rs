//! `zwp_keyboard_shortcuts_inhibitor_v1`: only to be destroyed.

use wire::proto::zwp_keyboard_shortcuts_inhibitor_v1::Request;

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => {
            cx.resources.inhibitors.retain(|i| i.object != id);
            cx.shared.changed = true;
            Ok(())
        }
    }
}
