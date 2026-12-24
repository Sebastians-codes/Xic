//! `ext_image_copy_capture_manager_v1`: sessions that capture a source.

use wire::proto::Iface;
use wire::proto::ext_image_copy_capture_manager_v1::{Request, error, options};

use crate::server::capture::Captured;
use crate::server::{Cx, Data, Fault, Object};

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

/// What a source object is of.
fn source(cx: &Cx<'_>, id: u32, source: u32) -> Result<Option<Captured>, Fault> {
    match cx.resources.data(source) {
        &Data::CaptureSource(of) => Ok(of),
        _ => Err(Fault::invalid_object(id, "not a capture source")),
    }
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::CreateSession {
            session,
            source: of,
            options: asked,
        } => {
            if asked & !options::PAINT_CURSORS != 0 {
                return Err(Fault::protocol(id, error::INVALID_OPTION, "unknown option"));
            }
            let of = source(cx, id, of)?;
            cx.create(session, Iface::ExtImageCopyCaptureSessionV1, object.version)?;
            cx.capture_session(session, of, asked & options::PAINT_CURSORS != 0)
        }
        // The pointer is captured only as part of the picture: such a
        // session never hears of it.
        Request::CreatePointerCursorSession {
            session,
            source: of,
            ..
        } => {
            source(cx, id, of)?;
            let iface = Iface::ExtImageCopyCaptureCursorSessionV1;
            cx.create(session, iface, object.version)?;
            cx.resources.set(session, Data::CursorCapture(false));
            Ok(())
        }
    }
}
