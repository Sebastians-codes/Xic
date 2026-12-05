//! `wp_tearing_control_v1`: the hint is kept with the surface. Nested
//! pictures are never torn; hardware output will read it.

use wire::proto::wp_tearing_control_v1::{Request, presentation_hint};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::Tearing(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a tearing object"));
    };
    let asynchronous = match request {
        Request::Destroy => false,
        Request::SetPresentationHint { hint } => match hint {
            presentation_hint::VSYNC => false,
            presentation_hint::ASYNC => true,
            _ => return Err(Fault::invalid_method(id, "no such presentation hint")),
        },
    };
    let destroyed = matches!(request, Request::Destroy);
    if let Some(s) = cx.resources.surfaces.get_mut(surface) {
        s.pending.asynchronous = Some(asynchronous);
        s.tearing &= !destroyed;
    }
    Ok(())
}
