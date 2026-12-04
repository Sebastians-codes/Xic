//! `zwp_pointer_constraints_v1`: asking to lock or confine the pointer.

use wire::proto::Iface;
use wire::proto::zwp_pointer_constraints_v1::{Request, error, lifetime};

use crate::server::{Constraint, Cx, Data, Fault, Grip, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

struct Asked {
    new: u32,
    surface: u32,
    pointer: u32,
    region: Option<u32>,
    life: u32,
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let (hold, asked) = match request {
        Request::Destroy => return Ok(()),
        Request::LockPointer {
            id: new,
            surface,
            pointer,
            region,
            lifetime,
        } => {
            let life = lifetime;
            (
                Grip::Lock,
                Asked {
                    new,
                    surface,
                    pointer,
                    region,
                    life,
                },
            )
        }
        Request::ConfinePointer {
            id: new,
            surface,
            pointer,
            region,
            lifetime,
        } => {
            let life = lifetime;
            (
                Grip::Confine,
                Asked {
                    new,
                    surface,
                    pointer,
                    region,
                    life,
                },
            )
        }
    };
    if !matches!(cx.resources.data(asked.pointer), Data::Pointer) {
        return Err(Fault::invalid_object(id, "not a pointer"));
    }
    let Some(surface) = cx.resources.surface(asked.surface) else {
        return Err(Fault::invalid_object(id, "not a surface"));
    };
    if cx
        .resources
        .constraints
        .iter()
        .any(|c| c.surface == surface)
    {
        let code = error::ALREADY_CONSTRAINED;
        return Err(Fault::protocol(
            id,
            code,
            "the pointer is constrained there",
        ));
    }
    if ![lifetime::ONESHOT, lifetime::PERSISTENT].contains(&asked.life) {
        return Err(Fault::invalid_object(id, "no such lifetime"));
    }
    let iface = match hold {
        Grip::Lock => Iface::ZwpLockedPointerV1,
        Grip::Confine => Iface::ZwpConfinedPointerV1,
    };
    cx.create(asked.new, iface, 1)?;
    let persistent = asked.life == lifetime::PERSISTENT;
    let mut constraint = Constraint::new(asked.new, surface, hold, persistent);
    constraint.region = super::wl_region::copy(cx, asked.region);
    cx.resources.constraints.push(constraint);
    cx.resources.set(asked.new, Data::Constraint);
    cx.shared.changed = true;
    Ok(())
}
