//! `zwlr_output_manager_v1`: monitors for the tools that arrange them.

use wire::proto::Iface;
use wire::proto::zwlr_output_manager_v1::{Request, ev};

use crate::server::{Cx, Data, Draft, Fault, Object};

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    cx.manage_outputs(id)
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreateConfiguration { id: new, serial } => {
            let version = cx.objects.get(id).map_or(1, |o| o.version);
            cx.create(new, Iface::ZwlrOutputConfigurationV1, version)?;
            let draft = Draft {
                serial,
                ..Draft::default()
            };
            cx.resources.set(new, Data::OutputConfig(Box::new(draft)));
            Ok(())
        }
        Request::Stop => {
            cx.send(id, |out| ev::finished(out, id))?;
            cx.destroy(id)
        }
    }
}
