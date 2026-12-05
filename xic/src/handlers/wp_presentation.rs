//! `wp_presentation`: when content was shown, as the frames are.

use wire::proto::Iface;
use wire::proto::wp_presentation::{self, Request};

use crate::server::{Cx, Fault, Object};

/// `CLOCK_MONOTONIC`, whose readings our times are offsets of.
const CLOCK: u32 = 1;

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    cx.send(id, |out| wp_presentation::ev::clock_id(out, id, CLOCK))
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::Feedback { surface, callback } => {
            cx.create(callback, Iface::WpPresentationFeedback, object.version)?;
            let found = cx.resources.surface(surface);
            let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
            if let Some(s) = cx.resources.surfaces.get_mut(surface) {
                s.pending.feedback.push(callback);
            }
            Ok(())
        }
    }
}
