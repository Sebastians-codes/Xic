//! `ext_session_lock_manager_v1`: a locker asking to cover the screen.

use wire::proto::Iface;
use wire::proto::ext_session_lock_manager_v1::Request;
use wire::proto::ext_session_lock_v1::ev;

use crate::server::{Cx, Data, Fault, LockRef, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, _: u32, object: Object, request: Request) -> Result<(), Fault> {
    let Request::Lock { id } = request else {
        return Ok(());
    };
    cx.create(id, Iface::ExtSessionLockV1, object.version)?;
    cx.resources.set(id, Data::SessionLock);
    let who = LockRef {
        client: cx.client,
        object: id,
    };
    match cx.shared.lock.ask(who) {
        true => {
            cx.shared.lock.awaited(cx.shared.now);
            cx.shared.changed = true;
            Ok(())
        }
        // Someone holds it.
        false => cx.send(id, |out| ev::finished(out, id)),
    }
}
