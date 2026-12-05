//! `zwlr_output_configuration_v1`: a change of the monitors being put
//! together, then tried or made.

use wire::proto::Iface;
use wire::proto::zwlr_output_configuration_v1::{Request, error};

use crate::server::{Choice, Cx, Data, Draft, Fault, Object};

fn draft(cx: &Cx<'_>, id: u32) -> Result<Draft, Fault> {
    match cx.resources.data(id) {
        Data::OutputConfig(draft) => Ok(**draft),
        _ => Err(Fault::invalid_object(id, "not a configuration")),
    }
}

fn keep(cx: &mut Cx<'_>, id: u32, draft: Draft) {
    cx.resources.set(id, Data::OutputConfig(Box::new(draft)));
}

/// The head is chosen for, once per configuration.
fn choose(cx: &mut Cx<'_>, id: u32, choice: Choice) -> Result<(), Fault> {
    let mut draft = unused(cx, id)?;
    if draft.head != Choice::Unmentioned {
        let code = error::ALREADY_CONFIGURED_HEAD;
        return Err(Fault::protocol(id, code, "the head was chosen for"));
    }
    draft.head = choice;
    keep(cx, id, draft);
    Ok(())
}

fn unused(cx: &Cx<'_>, id: u32) -> Result<Draft, Fault> {
    let draft = draft(cx, id)?;
    match draft.used {
        false => Ok(draft),
        true => Err(Fault::protocol(id, error::ALREADY_USED, "it was used")),
    }
}

fn settle(cx: &mut Cx<'_>, id: u32, apply: bool) -> Result<(), Fault> {
    let mut draft = unused(cx, id)?;
    if draft.head == Choice::Unmentioned {
        let code = error::UNCONFIGURED_HEAD;
        return Err(Fault::protocol(id, code, "a head was left out"));
    }
    draft.used = true;
    keep(cx, id, draft);
    cx.judge_outputs(id, draft, apply)
}

/// Ends the objects made for the head in configuration `id`.
fn forget_heads(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    for object in 0..cx.resources.objects() {
        if matches!(cx.resources.data(object), Data::ConfigHead(of) if *of == id) {
            cx.destroy(object)?;
        }
    }
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::EnableHead { id: new, .. } => {
            choose(cx, id, Choice::Enabled)?;
            let version = cx.objects.get(id).map_or(1, |o| o.version);
            cx.create(new, Iface::ZwlrOutputConfigurationHeadV1, version)?;
            cx.resources.set(new, Data::ConfigHead(id));
            Ok(())
        }
        Request::DisableHead { .. } => choose(cx, id, Choice::Disabled),
        Request::Apply => settle(cx, id, true),
        Request::Test => settle(cx, id, false),
        Request::Destroy => forget_heads(cx, id),
    }
}
