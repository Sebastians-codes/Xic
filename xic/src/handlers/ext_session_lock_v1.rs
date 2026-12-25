//! `ext_session_lock_v1`: one lock: its surfaces, and its end.

use wire::proto::Iface;
use wire::proto::ext_session_lock_v1::{Request, error};

use crate::server::{Cx, Data, Fault, LockRef, Object};
use crate::surface::{Role, SurfaceId};

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    let who = LockRef {
        client: cx.client,
        object: id,
    };
    match request {
        Request::Destroy => {
            if cx.shared.lock.told(who) {
                let why = "destroyed while locked: unlock first";
                return Err(Fault::protocol(id, error::INVALID_DESTROY, why));
            }
            cx.shared.lock.withdraw(who);
            cx.shared.changed = true;
            Ok(())
        }
        Request::UnlockAndDestroy => {
            if !cx.shared.lock.unlock(who) {
                let why = "this lock was never told it holds the session";
                return Err(Fault::protocol(id, error::INVALID_UNLOCK, why));
            }
            cx.uncover(id);
            cx.shared.changed = true;
            Ok(())
        }
        Request::GetLockSurface {
            id: new,
            surface,
            output,
        } => {
            let surface = free(cx, id, surface)?;
            let &Data::Output(output) = cx.resources.data(output) else {
                return Err(Fault::invalid_object(id, "not an output"));
            };
            let mut others = cx.resources.lock_surfaces.iter();
            if others.any(|l| l.lock == id && l.output == output) {
                let why = "the output has a lock surface";
                return Err(Fault::protocol(id, error::DUPLICATE_OUTPUT, why));
            }
            cx.create(new, Iface::ExtSessionLockSurfaceV1, object.version)?;
            cx.resources.set(new, Data::LockSurface);
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.role = Role::Lock;
            }
            cx.add_lock_surface(new, id, surface, output)
        }
    }
}

/// The surface behind `object`, free to become a lock surface.
fn free(cx: &Cx<'_>, id: u32, object: u32) -> Result<SurfaceId, Fault> {
    let found = cx.resources.surface(object);
    let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
    cx.settled(surface)?;
    let state = cx.resources.surfaces.get(surface);
    let taken = state.is_none_or(|s| s.sub_object || !matches!(s.role, Role::None | Role::Lock));
    if taken || cx.resources.lock_surface_of_any(surface) {
        return Err(Fault::protocol(id, error::ROLE, "the surface is taken"));
    }
    let empty =
        state.is_some_and(|s| s.current.buffer.is_none() && s.pending.attach.flatten().is_none());
    match empty {
        true => Ok(surface),
        false => {
            let why = "the surface has a buffer";
            Err(Fault::protocol(id, error::ALREADY_CONSTRUCTED, why))
        }
    }
}
