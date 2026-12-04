//! What each request does, one file per protocol interface. This file only
//! routes: it parses a request with the generated code, calls its handler and
//! destroys the object after a destructor.

pub mod wl_callback;
pub mod wl_display;
pub mod wl_fixes;
pub mod wl_registry;

use wire::conn::Message;
use wire::proto::{self, Iface};

use crate::server::{Cx, Fault, Object};

pub fn request(
    cx: &mut Cx<'_>,
    id: u32,
    object: Object,
    message: &mut Message<'_>,
) -> Result<(), Fault> {
    macro_rules! route {
        ($interface:ident) => {{
            let request = proto::$interface::Request::parse(message.opcode, &mut message.args)
                .map_err(|_| Fault::invalid_method(id, "malformed request"))?;
            let last = request.is_destructor();
            $interface::request(cx, id, object, request)?;
            if last {
                cx.destroy(id)?;
            }
            Ok(())
        }};
    }
    match object.iface {
        Iface::WlDisplay => route!(wl_display),
        Iface::WlRegistry => route!(wl_registry),
        Iface::WlFixes => route!(wl_fixes),
        _ => Err(Fault::implementation(id, "interface not implemented")),
    }
}
