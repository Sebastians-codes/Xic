//! `wp_fractional_scale_manager_v1`: tells surfaces the scale to draw at,
//! which is 1 until outputs get scales.

use wire::proto::Iface;
use wire::proto::wp_fractional_scale_manager_v1::{Request, error};
use wire::proto::wp_fractional_scale_v1;

use crate::server::{Cx, Data, Fault, Object};

/// Scale 1, in 120ths.
const SCALE: u32 = 120;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetFractionalScale { id: new, surface } => {
            cx.create(new, Iface::WpFractionalScaleV1, 1)?;
            let found = cx.resources.surface(surface);
            let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                if s.fraction {
                    return Err(Fault::protocol(
                        id,
                        error::FRACTIONAL_SCALE_EXISTS,
                        "it has one",
                    ));
                }
                s.fraction = true;
            }
            cx.resources.set(new, Data::Fraction(surface));
            cx.send(new, |out| {
                wp_fractional_scale_v1::ev::preferred_scale(out, new, SCALE)
            })
        }
    }
}
