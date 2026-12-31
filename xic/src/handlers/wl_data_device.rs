//! `wl_data_device`: setting the selection and starting a drag.

use wire::proto::wl_data_device::{Request, error};

use crate::server::{Board, Cx, Data, Fault, Object};
use crate::surface::{Role, SurfaceId};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetSelection { source, serial } => {
            if !source.is_none_or(|s| is_source(cx, s)) {
                return Err(Fault::protocol(id, error::ROLE, "not a data source"));
            }
            cx.select(Board::Clipboard, source, serial)
        }
        Request::StartDrag {
            source,
            icon,
            serial,
            ..
        } => {
            if !source.is_none_or(|s| is_source(cx, s)) {
                return Err(Fault::protocol(id, error::ROLE, "not a data source"));
            }
            let icon = icon.map(|icon| take_icon(cx, id, icon)).transpose()?;
            match (cx.may_drag(serial), source) {
                (true, source) => cx.start_drag(source, icon),
                // Refused: the source learns that nothing came of it.
                (false, Some(source)) => cx.cancel(Board::Clipboard, source),
                (false, None) => Ok(()),
            }
        }
        Request::Release => Ok(()),
    }
}

pub(super) fn is_source(cx: &Cx<'_>, object: u32) -> bool {
    matches!(cx.resources.data(object), Data::Source(Board::Clipboard, _))
}

/// Gives the icon's surface its role.
pub(super) fn take_icon(cx: &mut Cx<'_>, id: u32, object: u32) -> Result<SurfaceId, Fault> {
    let found = cx.resources.surface(object);
    found.map_or(Ok(()), |icon| cx.settled(icon))?;
    match found.and_then(|id| Some((id, cx.resources.surfaces.get_mut(id)?))) {
        Some((icon, s)) if matches!(s.role, Role::None | Role::DragIcon) => {
            s.role = Role::DragIcon;
            Ok(icon)
        }
        _ => Err(Fault::protocol(id, error::ROLE, "the surface has a role")),
    }
}
