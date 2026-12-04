//! `wp_viewport`: crops a surface's buffer and scales what is left.

use wire::codec::Fixed;
use wire::proto::wp_viewport::{Request, error};

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::Delta;

/// -1 in 24.8 fixed point, which unsets.
const UNSET: i32 = -256;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Viewport(surface) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a viewport"));
    };
    let Some(s) = cx.resources.surfaces.get_mut(surface) else {
        return match request {
            Request::Destroy => Ok(()),
            _ => Err(Fault::protocol(
                id,
                error::NO_SURFACE,
                "its surface is gone",
            )),
        };
    };
    let set = match request {
        Request::Destroy => {
            s.viewport = false;
            s.pending.source = Some(None);
            s.pending.destination = Some(None);
            Ok(())
        }
        Request::SetSource {
            x,
            y,
            width,
            height,
        } => source(&mut s.pending, [x, y, width, height].map(|Fixed(v)| v)),
        Request::SetDestination { width, height } => destination(&mut s.pending, (width, height)),
    };
    set.map_err(|why| Fault::protocol(id, error::BAD_VALUE, why))
}

fn source(pending: &mut Delta, crop: [i32; 4]) -> Result<(), &'static str> {
    if crop == [UNSET; 4] {
        pending.source = Some(None);
        return Ok(());
    }
    let [x, y, w, h] = crop;
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return Err("impossible crop");
    }
    pending.source = Some(Some(crop));
    Ok(())
}

fn destination(pending: &mut Delta, size: (i32, i32)) -> Result<(), &'static str> {
    pending.destination = Some(match size {
        (-1, -1) => None,
        (w, h) if w > 0 && h > 0 => Some(size),
        _ => return Err("impossible size"),
    });
    Ok(())
}
