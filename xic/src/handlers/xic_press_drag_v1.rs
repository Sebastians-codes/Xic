//! `xic_press_drag_v1`: xic's own protocol by which a program inside a window
//! drags with the button held on it.

use wire::proto::xic_press_drag_v1::{Request, error};

use super::wl_data_device::{is_source, take_icon};
use crate::server::{Cx, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let (source, icon) = match request {
        Request::Destroy => return Ok(()),
        Request::StartDrag { source, icon } => (source, icon),
    };
    if !is_source(cx, source) {
        return Err(Fault::protocol(id, error::ROLE, "not a data source"));
    }
    let icon = icon.map(|icon| take_icon(cx, id, icon)).transpose()?;
    cx.ask_press_drag(id, source, icon)
}
