//! `wl_fixes`: lets a client destroy its registry.

use wire::proto::Iface;
use wire::proto::wl_fixes::Request;

use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        // Version 2, which we do not serve.
        Request::AckGlobalRemove { .. } => Err(Fault::implementation(id, "not served")),
        Request::Destroy => Ok(()),
        Request::DestroyRegistry { registry } => {
            let found = cx.objects.get(registry).map(|o| o.iface);
            if found != Some(Iface::WlRegistry) {
                return Err(Fault::invalid_object(id, "not a registry"));
            }
            cx.destroy(registry)
        }
    }
}
