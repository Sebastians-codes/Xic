//! `wl_shm`: shared-memory pools.

use std::os::fd::{AsFd, OwnedFd};

use wire::proto::Iface;
use wire::proto::wl_display;
use wire::proto::wl_shm::{self, Request, error};

use crate::backend::mapping::Mapping;
use crate::backend::shm;
use crate::server::{Cx, DISPLAY, Data, Fault, Object};
use crate::surface::shm::FORMATS;

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    FORMATS
        .iter()
        .try_for_each(|&format| cx.send(id, |out| wl_shm::ev::format(out, id, format)))
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::CreatePool { id: new, fd, size } => {
            cx.create(new, Iface::WlShmPool, object.version)?;
            create_pool(cx, id, new, fd, size)
        }
        Request::Release => Ok(()),
    }
}

fn create_pool(cx: &mut Cx<'_>, id: u32, new: u32, fd: OwnedFd, size: i32) -> Result<(), Fault> {
    let size = usize::try_from(size).ok().filter(|&size| size > 0);
    let size = size.ok_or(Fault::protocol(
        id,
        error::INVALID_STRIDE,
        "pool size not positive",
    ))?;
    let unmapped = || Fault::protocol(id, error::INVALID_FD, "cannot map the pool");
    let held = cx.shared.answers.length(|| shm::length(fd.as_fd()));
    if held.is_none_or(|held| held < size as u64) {
        return Err(unmapped());
    }
    let mapping = Mapping::new(fd, size).map_err(|_| unmapped())?;
    let pool = cx
        .resources
        .shm
        .add_pool(mapping, size)
        .ok_or(Fault::protocol(
            DISPLAY,
            wl_display::error::NO_MEMORY,
            "too many pools",
        ))?;
    cx.resources.set(new, Data::Pool(pool));
    Ok(())
}
