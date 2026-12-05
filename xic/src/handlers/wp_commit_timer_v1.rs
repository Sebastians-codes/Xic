//! `wp_commit_timer_v1`: the time before which the next commit is not to be
//! shown.

use std::time::Duration;

use wire::proto::wp_commit_timer_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let Data::Timer(surface) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a commit timer"));
    };
    match request {
        Request::Destroy => {
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.timer = false;
            }
            Ok(())
        }
        Request::SetTimestamp {
            tv_sec_hi,
            tv_sec_lo,
            tv_nsec,
        } => {
            let refused = |code, why| Fault::protocol(id, code, why);
            if tv_nsec >= 1_000_000_000 {
                return Err(refused(error::INVALID_TIMESTAMP, "nanoseconds of a second"));
            }
            let found = cx.resources.surfaces.get_mut(surface);
            let gone = refused(error::SURFACE_DESTROYED, "the surface is gone");
            let pending = &mut found.ok_or(gone)?.pending;
            if pending.timestamp.is_some() {
                return Err(refused(error::TIMESTAMP_EXISTS, "a timestamp is set"));
            }
            let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
            pending.timestamp = Some(Duration::new(seconds, tv_nsec));
            Ok(())
        }
    }
}
