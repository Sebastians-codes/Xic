//! `wl_display`: `sync` and `get_registry`.

use wire::proto::wl_display::Request;
use wire::proto::{Iface, wl_registry};

use super::wl_callback;
use crate::server::{Cx, Fault, OUTPUT_VERSION, Object, registry};

pub fn request(cx: &mut Cx<'_>, _id: u32, display: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Sync { callback } => {
            // Requests run in order, so everything before this one is done.
            cx.create(callback, Iface::WlCallback, display.version)?;
            let serial = cx.shared.next_serial();
            wl_callback::done(cx, callback, serial)
        }
        Request::GetRegistry { registry } => get_registry(cx, registry, display.version),
    }
}

fn get_registry(cx: &mut Cx<'_>, id: u32, version: u32) -> Result<(), Fault> {
    cx.create(id, Iface::WlRegistry, version)?;
    let globals = cx.shared.globals;
    for (name, global) in registry::visible(globals, cx.trust) {
        if !cx.shared.offers(global.iface) {
            continue;
        }
        cx.send(id, |out| {
            wl_registry::ev::global(out, id, name, global.iface.name(), global.version)
        })?;
    }
    let outputs: Vec<u32> = cx.shared.outputs.iter().map(|o| o.global).collect();
    for name in outputs {
        cx.send(id, |out| {
            wl_registry::ev::global(out, id, name, Iface::WlOutput.name(), OUTPUT_VERSION)
        })?;
    }
    Ok(())
}
