//! `wl_pointer`: the cursor surface is accepted, and takes that role.

use wire::proto::wl_pointer::{Request, error};

use crate::server::{Cx, Fault, Object};
use crate::surface::Role;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetCursor { surface: None, .. } | Request::Release => Ok(()),
        Request::SetCursor {
            surface: Some(object),
            ..
        } => {
            let found = cx.resources.surface(object);
            let surface = found.and_then(|s| cx.resources.surfaces.get_mut(s));
            match surface {
                Some(s) if matches!(s.role, Role::None | Role::Cursor) => {
                    s.role = Role::Cursor;
                    Ok(())
                }
                _ => Err(Fault::protocol(id, error::ROLE, "the surface has a role")),
            }
        }
    }
}
