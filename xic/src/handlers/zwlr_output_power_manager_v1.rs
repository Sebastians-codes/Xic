//! `zwlr_output_power_manager_v1`: controls of whether displays are lit.

use wire::proto::Iface;
use wire::proto::zwlr_output_power_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let (new, output) = match request {
        Request::Destroy => return Ok(()),
        Request::GetOutputPower { id, output } => (id, output),
    };
    let known = cx.objects.get(output);
    if known.is_none_or(|o| o.iface != Iface::WlOutput) {
        return Err(Fault::invalid_object(id, "not an output"));
    }
    let output = match cx.resources.data(output) {
        &Data::Output(global) => Some(global),
        _ => None,
    };
    cx.create(new, Iface::ZwlrOutputPowerV1, object.version)?;
    cx.add_power_control(new, output)
}
