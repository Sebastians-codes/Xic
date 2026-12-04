//! `wp_fractional_scale_v1`: only destroying it.

use wire::proto::wp_fractional_scale_v1::Request;

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Request::Destroy = request;
    if let &Data::Fraction(surface) = cx.resources.data(id)
        && let Some(s) = cx.resources.surfaces.get_mut(surface)
    {
        s.fraction = false;
    }
    Ok(())
}
