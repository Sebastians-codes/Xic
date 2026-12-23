//! `zxdg_imported_v2`: another program's window, as a parent for one's own.

use wire::proto::zxdg_imported_v2::{Request, error};

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => super::foreign::forget(cx, id),
        Request::SetParentOf { surface } => {
            let refused = Fault::protocol(id, error::INVALID_SURFACE, "not a toplevel");
            super::foreign::set_parent_of(cx, id, surface, refused)
        }
    }
}
