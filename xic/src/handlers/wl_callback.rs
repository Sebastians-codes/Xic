//! `wl_callback`: it takes no requests; we fire it once and destroy it.

use wire::proto::wl_callback;

use crate::server::{Cx, Fault};

pub fn done(cx: &mut Cx<'_>, id: u32, data: u32) -> Result<(), Fault> {
    cx.send(id, |out| wl_callback::ev::done(out, id, data))?;
    cx.destroy(id)
}
