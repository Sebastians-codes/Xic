//! `wp_commit_timing_manager_v1`: surfaces whose commits may name a time.

use wire::proto::Iface;
use wire::proto::wp_commit_timing_manager_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_cx: &mut Cx<'_>, _id: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::GetTimer { id: new, surface } => {
            let surface = cx.resources.surface(surface);
            let surface = surface.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if cx.resources.surfaces.get(surface).is_some_and(|s| s.timer) {
                let why = "the surface has a commit timer";
                return Err(Fault::protocol(id, error::COMMIT_TIMER_EXISTS, why));
            }
            cx.create(new, Iface::WpCommitTimerV1, object.version)?;
            cx.resources.set(new, Data::Timer(surface));
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.timer = true;
            }
            Ok(())
        }
    }
}
