//! `zwp_keyboard_shortcuts_inhibit_manager_v1`: a surface asking for the keys
//! xic's binds would take.

use wire::proto::Iface;
use wire::proto::zwp_keyboard_shortcuts_inhibit_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Inhibitor, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::InhibitShortcuts {
        id: new, surface, ..
    } = request
    else {
        return Ok(());
    };
    let Some(surface) = cx.resources.surface(surface) else {
        return Err(Fault::invalid_object(id, "not a surface"));
    };
    if cx.resources.inhibitors.iter().any(|i| i.surface == surface) {
        let code = error::ALREADY_INHIBITED;
        return Err(Fault::protocol(id, code, "the surface has an inhibitor"));
    }
    cx.create(new, Iface::ZwpKeyboardShortcutsInhibitorV1, 1)?;
    cx.resources.inhibitors.push(Inhibitor {
        object: new,
        surface,
        active: false,
        dismissed: false,
    });
    cx.resources.set(new, Data::Inhibitor);
    cx.shared.changed = true;
    Ok(())
}
