//! `wl_shm_pool`: buffers cut from a pool, and growing it.

use wire::proto::Iface;
use wire::proto::wl_shm::error;
use wire::proto::wl_shm_pool::Request;

use crate::backend::shm;
use crate::server::{Cx, Data, Fault, Object};
use crate::surface::shm::{BufferError, Layout, PoolId};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Pool(pool) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a pool"));
    };
    match request {
        Request::CreateBuffer {
            id: new,
            offset,
            width,
            height,
            stride,
            format,
        } => {
            cx.create(new, Iface::WlBuffer, 1)?;
            let layout = Layout {
                offset,
                width,
                height,
                stride,
                format,
            };
            create_buffer(cx, id, new, pool, layout)
        }
        Request::Destroy => {
            cx.resources.shm.destroy_pool(pool);
            Ok(())
        }
        Request::Resize { size } => resize(cx, id, pool, size),
    }
}

fn create_buffer(
    cx: &mut Cx<'_>,
    id: u32,
    new: u32,
    pool: PoolId,
    layout: Layout,
) -> Result<(), Fault> {
    let buffer = cx.resources.shm.create_buffer(pool, layout, new);
    let buffer = buffer.map_err(|why| match why {
        BufferError::Format => Fault::protocol(id, error::INVALID_FORMAT, "format not offered"),
        BufferError::Bounds => {
            Fault::protocol(id, error::INVALID_STRIDE, "buffer outside its pool")
        }
    })?;
    cx.resources.set(new, Data::Buffer(buffer));
    Ok(())
}

/// Pools only grow.
fn resize(cx: &mut Cx<'_>, id: u32, pool: PoolId, size: i32) -> Result<(), Fault> {
    let refused = |why| Fault::protocol(id, error::INVALID_FD, why);
    let found = cx.resources.shm.pool_mut(pool);
    let pool = found.ok_or(Fault::invalid_object(id, "not a pool"))?;
    let size = usize::try_from(size).ok().filter(|&size| size >= pool.size);
    let size = size.ok_or(refused("pools cannot shrink"))?;
    let answers = &mut cx.shared.answers;
    let held = answers.length(|| shm::length(pool.mapping.file()));
    if held.is_none_or(|held| held < size as u64) {
        return Err(refused("cannot map the new size"));
    }
    pool.mapping
        .resize(size)
        .map_err(|_| refused("cannot map the new size"))?;
    pool.size = size;
    Ok(())
}
