//! `zwlr_output_configuration_v1`: a change of the monitors being put
//! together, then tried or made.

use wire::proto::Iface;
use wire::proto::zwlr_output_configuration_v1::{Request, error};

use crate::server::{Choice, Configured, Cx, Data, Draft, Fault, Object};

fn draft(cx: &Cx<'_>, id: u32) -> Result<Draft, Fault> {
    match cx.resources.data(id) {
        Data::OutputConfig(draft) => Ok(Draft::clone(draft)),
        _ => Err(Fault::invalid_object(id, "not a configuration")),
    }
}

fn keep(cx: &mut Cx<'_>, id: u32, draft: Draft) {
    cx.resources.set(id, Data::OutputConfig(Box::new(draft)));
}

/// A head is chosen for, once per configuration: the registry name of its
/// output.
fn choose(cx: &mut Cx<'_>, id: u32, head: u32, choice: Choice) -> Result<u32, Fault> {
    let Data::OutputHead(output) = *cx.resources.data(head) else {
        return Err(Fault::invalid_object(head, "not a head"));
    };
    let mut draft = unused(cx, id)?;
    if draft.heads.iter().any(|h| h.output == output) {
        let code = error::ALREADY_CONFIGURED_HEAD;
        return Err(Fault::protocol(id, code, "the head was chosen for"));
    }
    draft.heads.push(Configured::new(output, choice));
    keep(cx, id, draft);
    Ok(output)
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
    if cx.left_out(&draft) {
        let code = error::UNCONFIGURED_HEAD;
        return Err(Fault::protocol(id, code, "a head was left out"));
    }
    draft.used = true;
    keep(cx, id, draft.clone());
    cx.judge_outputs(id, &draft, apply)
}

/// Ends the objects made for the head in configuration `id`.
fn forget_heads(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let mut last = 0;
    while let Some(object) = cx.resources.after(last) {
        last = object;
        if matches!(cx.resources.data(object), Data::ConfigHead(of, _) if *of == id) {
            cx.destroy(object)?;
        }
    }
    Ok(())
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    match request {
        Request::EnableHead { id: new, head } => {
            let output = choose(cx, id, head, Choice::Enabled)?;
            let version = cx.objects.get(id).map_or(1, |o| o.version);
            cx.create(new, Iface::ZwlrOutputConfigurationHeadV1, version)?;
            cx.resources.set(new, Data::ConfigHead(id, output));
            Ok(())
        }
        Request::DisableHead { head } => choose(cx, id, head, Choice::Disabled).map(|_| ()),
        Request::Apply => settle(cx, id, true),
        Request::Test => settle(cx, id, false),
        Request::Destroy => forget_heads(cx, id),
    }
}
