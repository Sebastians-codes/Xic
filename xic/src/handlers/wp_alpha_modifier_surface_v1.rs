//! `wp_alpha_modifier_surface_v1`: what a surface's alpha is multiplied by,
//! from its next commit on.

use wire::proto::wp_alpha_modifier_surface_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::Alpha(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not an alpha modifier"));
    };
    let surface = cx.resources.surfaces.get_mut(surface);
    match (request, surface) {
        (Request::Destroy, None) => {}
        (Request::Destroy, Some(s)) => {
            s.pending.opacity = Some(1.0);
            s.alpha = false;
        }
        (Request::SetMultiplier { factor }, Some(s)) => {
            s.pending.opacity = Some((f64::from(factor) / f64::from(u32::MAX)) as f32);
        }
        (Request::SetMultiplier { .. }, None) => {
            return Err(Fault::protocol(
                id,
                error::NO_SURFACE,
                "its surface is gone",
            ));
        }
    }
    Ok(())
}
