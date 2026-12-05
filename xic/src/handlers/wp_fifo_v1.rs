//! `wp_fifo_v1`: a commit that sets a barrier, and one that waits for the
//! barrier set before it to clear, which a refresh does.

use wire::proto::wp_fifo_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::Delta;

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::Fifo(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a fifo object"));
    };
    let change: fn(&mut Delta) = match request {
        Request::Destroy => {
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.fifo = false;
            }
            return Ok(());
        }
        Request::SetBarrier => |pending| pending.set_barrier = true,
        Request::WaitBarrier => |pending| pending.wait_barrier = true,
    };
    let found = cx.resources.surfaces.get_mut(surface);
    let gone = Fault::protocol(id, error::SURFACE_DESTROYED, "the surface is gone");
    change(&mut found.ok_or(gone)?.pending);
    Ok(())
}
