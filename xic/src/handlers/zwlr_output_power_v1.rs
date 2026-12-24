//! `zwlr_output_power_v1`: one display lit or dark.

use wire::proto::zwlr_output_power_v1::{Request, error, mode};

use crate::server::{Cx, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::SetMode { mode } => match mode {
            mode::ON | mode::OFF => {
                cx.switch_display(id, mode == mode::ON);
                Ok(())
            }
            _ => Err(Fault::protocol(id, error::INVALID_MODE, "no such mode")),
        },
        Request::Destroy => {
            cx.remove_power_control(id);
            Ok(())
        }
    }
}
