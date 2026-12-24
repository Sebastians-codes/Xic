//! `wl_pointer`: the cursor surface.

use wire::proto::wl_pointer::{Request, error};

use crate::server::{Cursor, Cx, Fault, Object};
use crate::surface::Role;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::SetCursor {
        serial,
        surface,
        hotspot_x,
        hotspot_y,
    } = request
    else {
        return Ok(());
    };
    let surface = match surface {
        Some(object) => {
            let found = cx.resources.surface(object);
            found.map_or(Ok(()), |surface| cx.settled(surface))?;
            let taken = found.and_then(|s| Some((s, cx.resources.surfaces.get_mut(s)?)));
            match taken {
                Some((surface, s)) if matches!(s.role, Role::None | Role::Cursor) => {
                    s.role = Role::Cursor;
                    Some(surface)
                }
                _ => return Err(Fault::protocol(id, error::ROLE, "the surface has a role")),
            }
        }
        None => None,
    };
    // Only the client under the pointer decides what it looks like.
    if cx.may_point(serial) {
        let client = cx.client;
        cx.set_cursor(surface.map_or(Cursor::Hidden, |surface| Cursor::Surface {
            client,
            surface,
            hotspot: (hotspot_x, hotspot_y),
        }));
    }
    Ok(())
}
