//! `xic_pick_v1`: one question to the user, and what they picked as something
//! to capture.

use wire::proto::Iface;
use wire::proto::xic_pick_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => {
            cx.take_back_pick(id);
            Ok(())
        }
        Request::CreateSource { source } => {
            let &Data::Pick(Some(picked)) = cx.resources.data(id) else {
                return Err(Fault::protocol(id, error::NOT_PICKED, "nothing was picked"));
            };
            cx.create(source, Iface::ExtImageCaptureSourceV1, object.version)?;
            cx.resources.set(source, Data::CaptureSource(Some(picked)));
            Ok(())
        }
    }
}
