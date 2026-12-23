//! `wl_seat`, a skeleton: one seat with a keyboard and a pointer. Keyboard
//! focus follows the layout; keys and pointer events come with a backend that
//! forwards them.

use std::fs::File;

use wire::proto::wl_seat::{self, Request, capability, error};
use wire::proto::{Iface, wl_keyboard};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let version = cx.objects.get(id).map_or(1, |o| o.version);
    cx.send(id, |out| {
        wl_seat::ev::capabilities(out, id, capability::POINTER | capability::KEYBOARD)?;
        match version {
            1 => Ok(()),
            _ => wl_seat::ev::name(out, id, "seat0"),
        }
    })
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::GetPointer { id: new } => {
            cx.create(new, Iface::WlPointer, object.version)?;
            cx.resources.set(new, Data::Pointer);
            cx.pointer_bound(new, object.version)
        }
        Request::GetKeyboard { id: new } => {
            cx.create(new, Iface::WlKeyboard, object.version)?;
            cx.resources.set(new, Data::Keyboard);
            keyboard(cx, new, object.version)
        }
        Request::GetTouch { .. } => Err(Fault::protocol(
            id,
            error::MISSING_CAPABILITY,
            "there is no touch",
        )),
        Request::Release => Ok(()),
    }
}

/// A new keyboard learns the keymap, how keys repeat and where focus is.
fn keyboard(cx: &mut Cx<'_>, id: u32, version: u32) -> Result<(), Fault> {
    keymap(cx, id)?;
    if version >= 4 {
        let (rate, delay) = cx.shared.seat.repeat;
        cx.send(id, |out| wl_keyboard::ev::repeat_info(out, id, rate, delay))?;
    }
    let focus = cx.shared.focus.filter(|f| f.client == cx.client);
    let surface = focus.and_then(|f| cx.resources.shell.get(f.xdg));
    let own = cx.shared.keyboard.filter(|k| k.0 == cx.client);
    let menu = cx.shared.menu.filter(|m| m.0 == cx.client);
    let window = menu.map(|m| m.1).or(surface.map(|x| x.wl_surface));
    match window.or(own.map(|k| k.1)) {
        Some(surface) => cx.tell_keyboard(id, surface, true),
        None => Ok(()),
    }
}

pub(crate) fn keymap(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let given = match &cx.shared.keymap {
        Some((file, size)) => file
            .try_clone()
            .map(|f| (wl_keyboard::keymap_format::XKB_V1, f, *size)),
        // The event must carry a descriptor even when there is no keymap.
        None => File::open("/dev/null").map(|f| (wl_keyboard::keymap_format::NO_KEYMAP, f, 0)),
    };
    let (format, file, size) = given.map_err(|_| Fault::implementation(id, "no keymap file"))?;
    cx.send(id, |out| {
        wl_keyboard::ev::keymap(out, id, format, file.into(), size)
    })
}
