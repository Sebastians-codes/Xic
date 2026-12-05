//! `ext_background_effect_surface_v1`: the region of a surface behind which
//! to blur, from its next commit.

use wire::proto::ext_background_effect_surface_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Effect(surface) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a background effect"));
    };
    match request {
        Request::Destroy => {
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.effect = false;
                s.pending.blur = Some(Vec::new());
            }
            Ok(())
        }
        Request::SetBlurRegion { region } => match cx.resources.blur_region(surface, region) {
            true => Ok(()),
            false => Err(Fault::protocol(
                id,
                error::SURFACE_DESTROYED,
                "its surface is gone",
            )),
        },
    }
}
