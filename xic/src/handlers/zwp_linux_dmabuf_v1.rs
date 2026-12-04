//! `zwp_linux_dmabuf_v1`: what may be shared as a dmabuf, and the params
//! objects buffers are made through.

use wire::proto::wl_display;
use wire::proto::zwp_linux_dmabuf_v1::{self, Request};
use wire::proto::{Iface, zwp_linux_dmabuf_feedback_v1};

use crate::server::{Cx, DISPLAY, Data, Fault, Object};

/// Since this version formats are told by feedback, not events.
const FEEDBACK: u32 = 4;
/// Since this version a format comes with its modifiers.
const MODIFIERS: u32 = 3;

pub fn bind(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let version = cx.objects.get(id).map_or(1, |o| o.version);
    let Some(offer) = cx.shared.dmabuf.as_ref().filter(|_| version < FEEDBACK) else {
        return Ok(());
    };
    let formats = offer.formats.clone();
    for (index, format) in formats.iter().enumerate() {
        if version >= MODIFIERS {
            let (high, low) = ((format.modifier >> 32) as u32, format.modifier as u32);
            cx.send(id, |out| {
                zwp_linux_dmabuf_v1::ev::modifier(out, id, format.fourcc, high, low)
            })?;
        } else if !formats[..index].iter().any(|f| f.fourcc == format.fourcc) {
            cx.send(id, |out| {
                zwp_linux_dmabuf_v1::ev::format(out, id, format.fourcc)
            })?;
        }
    }
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, object: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::Destroy => Ok(()),
        Request::CreateParams { params_id } => {
            cx.create(params_id, Iface::ZwpLinuxBufferParamsV1, object.version)?;
            cx.resources.set(params_id, Data::Params(Box::default()));
            Ok(())
        }
        Request::GetDefaultFeedback { id: new } => feedback(cx, new, object.version),
        // One GPU renders every surface: each gets the same.
        Request::GetSurfaceFeedback { id: new, surface } => {
            if cx.resources.surface(surface).is_none() {
                return Err(Fault::invalid_object(id, "not a surface"));
            }
            feedback(cx, new, object.version)
        }
    }
}

/// Creates a feedback object and says everything on it at once.
fn feedback(cx: &mut Cx<'_>, id: u32, version: u32) -> Result<(), Fault> {
    use zwp_linux_dmabuf_feedback_v1::ev;
    cx.create(id, Iface::ZwpLinuxDmabufFeedbackV1, version)?;
    let unshared = Fault::protocol(DISPLAY, wl_display::error::NO_MEMORY, "no format table");
    let offer = cx.shared.dmabuf.as_ref();
    let offer = offer.ok_or(Fault::implementation(DISPLAY, "no dmabuf support"))?;
    let (table, length) = offer.table().map_err(|_| unshared)?;
    let (device, indices) = (offer.device.to_ne_bytes(), offer.indices());
    cx.send(id, |out| {
        ev::format_table(out, id, table, length)?;
        ev::main_device(out, id, &device)?;
        ev::tranche_target_device(out, id, &device)?;
        ev::tranche_flags(out, id, 0)?;
        ev::tranche_formats(out, id, &indices)?;
        ev::tranche_done(out, id)?;
        ev::done(out, id)
    })
}
