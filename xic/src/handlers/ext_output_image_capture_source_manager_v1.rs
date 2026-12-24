//! `ext_output_image_capture_source_manager_v1`: a monitor as something to
//! capture.

use wire::proto::Iface;
use wire::proto::ext_output_image_capture_source_manager_v1::Request;

use crate::server::capture::Captured;
use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::CreateSource { source, output } => {
            let &Data::Output(global) = cx.resources.data(output) else {
                return Err(Fault::invalid_object(id, "not an output"));
            };
            cx.create(source, Iface::ExtImageCaptureSourceV1, object.version)?;
            cx.resources
                .set(source, Data::CaptureSource(Some(Captured::Output(global))));
            Ok(())
        }
    }
}
