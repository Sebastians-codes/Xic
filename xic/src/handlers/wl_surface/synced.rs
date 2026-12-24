//! What a commit waits for, and the points explicit synchronization adds to
//! it.

use std::os::fd::{AsFd, OwnedFd};
use std::rc::Rc;

use wire::proto::wp_linux_drm_syncobj_surface_v1::error;

use crate::log::Level;
use crate::server::{Cx, Fault};
use crate::surface::SurfaceId;
use crate::surface::dmabuf::Dmabuf;
use crate::surface::shm::Memory;
use crate::surface::sync::{self, Content, Violation};

fn code(violation: Violation) -> (u32, &'static str) {
    match violation {
        Violation::NoBuffer => (error::NO_BUFFER, "points without a buffer"),
        Violation::NoAcquire => (error::NO_ACQUIRE_POINT, "no acquire point"),
        Violation::NoRelease => (error::NO_RELEASE_POINT, "no release point"),
        Violation::Unsupported => (error::UNSUPPORTED_BUFFER, "not a dmabuf"),
        Violation::Conflict => (error::CONFLICTING_POINTS, "released before it is acquired"),
    }
}

fn content(cx: &Cx<'_>, surface: SurfaceId) -> Content {
    let resources = &cx.resources;
    let found = resources.surfaces.get(surface);
    let Some(attached) = found.and_then(|s| s.pending.attach.flatten()) else {
        return Content::None;
    };
    match resources.shm.buffer(attached.buffer).map(|b| &b.memory) {
        Some(Memory::Dmabuf(_)) => Content::Dmabuf,
        _ => Content::Other,
    }
}

/// Notes what a commit has to wait for before it may take effect: its acquire
/// point, or for a surface without explicit synchronization the writers of
/// the dmabuf it attaches; and until that is imported. Refuses a commit with
/// the wrong points.
pub fn unfinished(cx: &mut Cx<'_>, surface: SurfaceId) -> Result<(), Fault> {
    let content = content(cx, surface);
    let waited = match cx.resources.sync.of(surface) {
        Some(synced) => {
            let same = Rc::ptr_eq;
            let points = sync::check(&synced.pending, content, same).map_err(|violation| {
                let (code, why) = code(violation);
                Fault::protocol(synced.object, code, why)
            })?;
            let acquire = synced.pending.acquire.as_ref().filter(|_| points);
            match acquire {
                Some((imported, point)) => imported.timeline.wait(*point),
                None => return Ok(()),
            }
        }
        None => match written(cx, surface) {
            Some(waited) => waited,
            None => return Ok(()),
        },
    };
    // If readiness cannot be asked, the buffer is shown as it is.
    let failed = waited.as_ref().err();
    failed.inspect(|e| crate::log!(Level::Debug, "a buffer's readiness is unknown: {e}"));
    let importing = importing(cx, surface);
    let answers = &mut cx.shared.answers;
    let import = answers.busy(|| importing);
    let written = answers.busy(|| waited.ok().flatten());
    let queue = &mut cx.resources.queue;
    let fences = import.into_iter().chain(written);
    fences.for_each(|fence| queue.wait_for(fence));
    Ok(())
}

/// The dmabuf a commit attaches, if it attaches one.
fn attached<'a>(cx: &'a Cx<'_>, surface: SurfaceId) -> Option<&'a Dmabuf> {
    let resources = &cx.resources;
    let attached = resources.surfaces.get(surface)?.pending.attach??;
    match &resources.shm.buffer(attached.buffer)?.memory {
        Memory::Dmabuf(dmabuf) => Some(dmabuf),
        _ => None,
    }
}

/// The import of the dmabuf a commit attaches, while it is being made: shown
/// before that, the picture would wait for the driver, and with it all.
fn importing(cx: &Cx<'_>, surface: SurfaceId) -> Option<OwnedFd> {
    attached(cx, surface)?.early.as_ref()?.import.unfinished()
}

/// The writers of the dmabuf a commit attaches, if it attaches one.
fn written(cx: &Cx<'_>, surface: SurfaceId) -> Option<std::io::Result<Option<OwnedFd>>> {
    let dmabuf = attached(cx, surface)?;
    Some(cx.shared.fences.written(&dmabuf.planes.first()?.fd))
}

/// Moves the commit's release point onto the buffer it attaches, to be
/// signalled when that is let go; the acquire point has been waited for.
pub fn take_points(cx: &mut Cx<'_>, surface: SurfaceId) {
    let resources = &mut *cx.resources;
    let Some(synced) = resources.sync.of(surface) else {
        return;
    };
    synced.pending.acquire = None;
    let Some(release) = synced.pending.release.take() else {
        return;
    };
    let found = resources.surfaces.get_mut(surface);
    if let Some(attached) = found.and_then(|s| s.pending.attach.as_mut()?.as_mut()) {
        attached.release = Some(resources.sync.keep(release));
    }
}

/// Lets the buffer attached with release point `number` go: the point signals
/// once the buffer's fences have, those of our frames included.
pub fn release(cx: &mut Cx<'_>, buffer: crate::surface::BufferId, number: u32) {
    let resources = &mut *cx.resources;
    let found = resources.shm.buffer(buffer).and_then(|b| match &b.memory {
        Memory::Dmabuf(dmabuf) => dmabuf.planes.first(),
        Memory::Pool(_) | Memory::Pixel(_) => None,
    });
    resources.sync.release(number, found.map(|p| p.fd.as_fd()));
}
