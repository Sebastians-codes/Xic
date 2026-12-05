//! `zwlr_output_configuration_head_v1`: what is asked of the head. Here only
//! the scale can differ from what is; anything else asked to be otherwise
//! makes the configuration fail.

use wire::proto::zwlr_output_configuration_head_v1::{Request, error};

use crate::render::scale;
use crate::server::{Cx, Data, Draft, Fault, Object};

/// The properties, as bits of those set.
const MODE: u8 = 1;
const POSITION: u8 = 2;
const TRANSFORM: u8 = 4;
const SCALE: u8 = 8;
const SYNC: u8 = 16;

/// What a request asks: of which property, and whether it can be had.
fn asked(cx: &Cx<'_>, id: u32, request: Request) -> Result<(u8, bool, Option<u32>), Fault> {
    let refuse = |code, why| Err(Fault::protocol(id, code, why));
    let monitor = cx.shared.outputs.iter().next().map(|o| &o.info);
    Ok(match request {
        Request::SetMode { mode } => {
            if !matches!(cx.resources.data(mode), Data::OutputMode) {
                return refuse(error::INVALID_MODE, "not a mode of the head");
            }
            (MODE, cx.current_mode(mode), None)
        }
        Request::SetCustomMode {
            width,
            height,
            refresh,
        } => {
            if width <= 0 || height <= 0 || refresh < 0 {
                return refuse(error::INVALID_CUSTOM_MODE, "no such mode");
            }
            let is = monitor
                .is_some_and(|m| m.window == (width, height) && [0, m.refresh].contains(&refresh));
            (MODE, is, None)
        }
        Request::SetPosition { x, y } => {
            let is = monitor.is_some_and(|m| m.position == (x, y));
            (POSITION, is, None)
        }
        Request::SetTransform { transform } => {
            if !(0..=7).contains(&transform) {
                return refuse(error::INVALID_TRANSFORM, "no such transform");
            }
            (TRANSFORM, transform == 0, None)
        }
        Request::SetScale { scale: asked } => {
            if asked.0 <= 0 {
                return refuse(error::INVALID_SCALE, "not a scale");
            }
            let steps = (i64::from(asked.0) * i64::from(scale::ONE) + 128) / 256;
            let steps = u32::try_from(steps).unwrap_or(u32::MAX);
            let can = (scale::ONE..=scale::MOST).contains(&steps);
            (SCALE, can, can.then_some(steps))
        }
        Request::SetAdaptiveSync { state } => {
            if state > 1 {
                return refuse(error::INVALID_ADAPTIVE_SYNC_STATE, "no such state");
            }
            (SYNC, state == 0, None)
        }
    })
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let (property, can, scale) = asked(cx, id, request)?;
    let Data::ConfigHead(of) = *cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a configured head"));
    };
    let Data::OutputConfig(draft) = cx.resources.data(of) else {
        return Ok(());
    };
    let mut draft: Draft = **draft;
    if draft.set & property != 0 {
        return Err(Fault::protocol(id, error::ALREADY_SET, "set twice"));
    }
    draft.set |= property;
    draft.wrong |= !can;
    draft.scale = scale.or(draft.scale);
    cx.resources.set(of, Data::OutputConfig(Box::new(draft)));
    Ok(())
}
