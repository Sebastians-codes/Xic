//! `zwp_linux_buffer_params_v1`: collects a dmabuf's planes and makes the
//! `wl_buffer`.

use std::os::fd::{AsFd, OwnedFd};
use std::rc::Rc;
use std::sync::Arc;

use wire::proto::zwp_linux_buffer_params_v1::{self, Request, error};
use wire::proto::{Iface, wl_display};

use crate::backend::shm;
use crate::render::vulkan::ahead::MOST_AHEAD;
use crate::server::{Cx, DISPLAY, Data, Fault, Object};
use crate::surface::dmabuf::{Dmabuf, Early, MAX_PLANES_HELD, Params, Plane, Refusal};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        // Version 6, which we do not serve.
        Request::SetSamplingDevice { .. } => Err(Fault::implementation(id, "not served")),
        Request::Add {
            fd,
            plane_idx,
            offset,
            stride,
            modifier_hi,
            modifier_lo,
        } => {
            let modifier = u64::from(modifier_hi) << 32 | u64::from(modifier_lo);
            // Our own count apart, each clone is a plane held.
            if Rc::strong_count(&cx.resources.planes) > MAX_PLANES_HELD {
                let why = "too many dmabuf planes held";
                return Err(Fault::protocol(DISPLAY, wl_display::error::NO_MEMORY, why));
            }
            let plane = Plane {
                fd: Arc::new(fd),
                offset,
                stride,
                counted: Rc::clone(&cx.resources.planes),
            };
            let added = params(cx, id)?.add(plane_idx, plane, modifier);
            added.map_err(|why| fault(id, why))
        }
        Request::Create {
            width,
            height,
            format,
            flags,
        } => create(cx, id, (width, height), format, flags),
        Request::CreateImmed {
            buffer_id,
            width,
            height,
            format,
            flags,
        } => {
            cx.create(buffer_id, Iface::WlBuffer, 1)?;
            let dmabuf = take(cx, id, (width, height), format, flags)?;
            let dmabuf = dmabuf.map_err(|why| fault(id, why))?;
            hold(cx, buffer_id, dmabuf);
            Ok(())
        }
    }
}

fn params<'a>(cx: &'a mut Cx<'_>, id: u32) -> Result<&'a mut Params, Fault> {
    match cx.resources.data_mut(id) {
        Some(Data::Params(params)) => Ok(params),
        _ => Err(Fault::invalid_object(id, "not buffer params")),
    }
}

/// What the params describe, or why it is refused.
fn take(
    cx: &mut Cx<'_>,
    id: u32,
    size: (i32, i32),
    format: u32,
    flags: u32,
) -> Result<Result<Dmabuf, Refusal>, Fault> {
    cx.shared.imports += 1;
    let serial = cx.shared.imports;
    let offer = cx.shared.dmabuf.as_ref();
    let formats = &offer
        .ok_or(Fault::implementation(DISPLAY, "no dmabuf support"))?
        .formats;
    let Some(Data::Params(params)) = cx.resources.data_mut(id) else {
        return Err(Fault::invalid_object(id, "not buffer params"));
    };
    let answers = &mut cx.shared.answers;
    let length = |fd: &OwnedFd| answers.length(|| shm::length(fd.as_fd()));
    Ok(params.take(serial, size, format, flags, formats, length))
}

/// `create`: the buffer is of our naming, and a refusal for its flags is
/// only a failure.
fn create(
    cx: &mut Cx<'_>,
    id: u32,
    size: (i32, i32),
    format: u32,
    flags: u32,
) -> Result<(), Fault> {
    use zwp_linux_buffer_params_v1::ev;
    let dmabuf = match take(cx, id, size, format, flags)? {
        Ok(dmabuf) => dmabuf,
        Err(Refusal::Flags) => return cx.send(id, |out| ev::failed(out, id)),
        Err(why) => return Err(fault(id, why)),
    };
    let object = Object {
        iface: Iface::WlBuffer,
        version: 1,
    };
    let full = Fault::protocol(DISPLAY, wl_display::error::NO_MEMORY, "too many objects");
    let buffer = cx.objects.create(object).ok_or(full)?;
    hold(cx, buffer, dmabuf);
    cx.send(id, |out| ev::created(out, id, buffer))
}

/// Names the buffer `object`, and orders its import: the driver may take
/// far longer than a refresh.
fn hold(cx: &mut Cx<'_>, object: u32, mut dmabuf: Dmabuf) {
    // Our own count apart, each clone is an import made.
    if Rc::strong_count(&cx.resources.early) <= MOST_AHEAD
        && let Some(importer) = &cx.shared.importer
    {
        dmabuf.early = Some(Early {
            import: importer.order(&dmabuf),
            counted: Rc::clone(&cx.resources.early),
        });
    }
    let buffer = cx.resources.shm.add_dmabuf(dmabuf, object);
    cx.resources.set(object, Data::Buffer(buffer));
}

fn fault(id: u32, why: Refusal) -> Fault {
    let (code, message) = match why {
        Refusal::AlreadyUsed => (error::ALREADY_USED, "params already used"),
        Refusal::PlaneIndex => (error::PLANE_IDX, "no such plane"),
        Refusal::PlaneSet => (error::PLANE_SET, "plane already set"),
        Refusal::Incomplete => (error::INCOMPLETE, "planes missing or surplus"),
        Refusal::Format => (error::INVALID_FORMAT, "format and modifier not offered"),
        Refusal::Dimensions => (error::INVALID_DIMENSIONS, "impossible size"),
        Refusal::OutOfBounds => (error::OUT_OF_BOUNDS, "plane outside its descriptor"),
        Refusal::Flags => (error::INVALID_WL_BUFFER, "flags not supported"),
    };
    Fault::protocol(id, code, message)
}
