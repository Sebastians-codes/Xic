//! `zxdg_output_manager_v1`: asking where a monitor lies among all, and its
//! logical size.

use wire::proto::Iface;
use wire::proto::zxdg_output_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetXdgOutput { id: new, output } => {
            let &Data::Output(global) = cx.resources.data(output) else {
                return Err(Fault::invalid_object(id, "not an output"));
            };
            cx.create(new, Iface::ZxdgOutputV1, object.version)?;
            cx.resources.set(new, Data::XdgOutput(global));
            cx.introduce_xdg_output(new, global, output)
        }
    }
}
