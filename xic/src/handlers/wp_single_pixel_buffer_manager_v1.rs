//! `wp_single_pixel_buffer_manager_v1`: buffers that are one colour, for
//! clients to stretch with a viewport. They take no memory but their own.

use wire::proto::Iface;
use wire::proto::wp_single_pixel_buffer_manager_v1::Request;

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::pixel::Pixel;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::CreateU32RgbaBuffer { id, r, g, b, a } => {
            cx.create(id, Iface::WlBuffer, 1)?;
            let buffer = cx.resources.shm.add_pixel(Pixel::new([r, g, b], a), id);
            cx.resources.set(id, Data::Buffer(buffer));
            Ok(())
        }
    }
}
