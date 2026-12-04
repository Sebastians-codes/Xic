//! `wl_region`: rectangles added and taken away.

use wire::proto::wl_display::error;
use wire::proto::wl_region::Request;

use crate::server::{Cx, DISPLAY, Data, Fault, Object};
use crate::surface::Rect;

fn change(cx: &mut Cx<'_>, id: u32, add: bool, rect: Rect) -> Result<(), Fault> {
    let Some(Data::Region(region)) = cx.resources.data_mut(id) else {
        return Err(Fault::invalid_object(id, "not a region"));
    };
    match region.apply(add, rect) {
        true => Ok(()),
        false => Err(Fault::protocol(
            DISPLAY,
            error::NO_MEMORY,
            "region too complex",
        )),
    }
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::Add {
            x,
            y,
            width,
            height,
        } => change(cx, id, true, Rect::new(x, y, width, height)),
        Request::Subtract {
            x,
            y,
            width,
            height,
        } => change(cx, id, false, Rect::new(x, y, width, height)),
    }
}
