//! `xdg_popup`, minimal: placed by its positioner, dismissed when asked.

use wire::proto::xdg_popup::{Request, error};
use wire::proto::{xdg_popup, xdg_wm_base};

use crate::server::{Cx, Data, Fault, NotGrabbed, Object};
use crate::shell::{Kind, Parent, Popup, XdgId};

fn popup<'a>(cx: &'a mut Cx<'_>, xdg: XdgId) -> Option<&'a mut Popup> {
    match &mut cx.resources.shell.get_mut(xdg)?.kind {
        Kind::Popup(p) => Some(p),
        _ => None,
    }
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request) -> Result<(), Fault> {
    let &Data::Popup(xdg) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "not a popup"));
    };
    match request {
        Request::Destroy => destroy(cx, xdg),
        Request::Grab { serial, .. } => grab(cx, id, xdg, serial),
        Request::Reposition { positioner, token } => reposition(cx, id, xdg, positioner, token),
    }
}

fn grab(cx: &mut Cx<'_>, id: u32, xdg: XdgId, serial: u32) -> Result<(), Fault> {
    let refused = |why| Fault::protocol(id, error::INVALID_GRAB, why);
    if cx.resources.shell.get(xdg).is_some_and(|x| x.mapped) {
        return Err(refused("already mapped"));
    }
    cx.take_grab(xdg, serial).map_err(|why| match why {
        NotGrabbed::Parent => refused("its parent popup has no grab"),
        NotGrabbed::Fault(fault) => fault,
    })
}

fn destroy(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    let Some(base) = cx.resources.shell.get(xdg).map(|x| x.base) else {
        return Ok(());
    };
    if cx.resources.shell.has_popup_on(Parent::Xdg(xdg)) {
        return Err(Fault::protocol(
            base,
            xdg_wm_base::error::NOT_THE_TOPMOST_POPUP,
            "popups open on it",
        ));
    }
    cx.keep_popup(xdg);
    if let Some(x) = cx.resources.shell.get_mut(xdg) {
        x.reset();
        x.kind = Kind::Bare;
        let surface = x.surface;
        if let Some(s) = cx.resources.surfaces.get_mut(surface) {
            s.shown = false;
        }
        cx.forget_commits(surface)?;
    }
    Ok(())
}

fn reposition(
    cx: &mut Cx<'_>,
    id: u32,
    xdg: XdgId,
    positioner: u32,
    token: u32,
) -> Result<(), Fault> {
    let parent = popup(cx, xdg).map(|p| p.parent);
    let bounds = parent.and_then(|p| cx.screen_around(p));
    let place = match cx.resources.data(positioner) {
        Data::Positioner(p) => p.place(bounds).map(|at| (at, p.out_of(at))),
        _ => None,
    };
    let base = cx.resources.shell.get(xdg).map_or(id, |x| x.base);
    let place = place.ok_or(Fault::protocol(
        base,
        xdg_wm_base::error::INVALID_POSITIONER,
        "incomplete positioner",
    ))?;
    if let Some(p) = popup(cx, xdg) {
        (p.place, p.out_of) = place;
    }
    cx.send(id, |out| xdg_popup::ev::repositioned(out, id, token))?;
    match cx.resources.shell.get(xdg).is_some_and(|x| x.configured) {
        true => cx.tell_popup(xdg),
        false => Ok(()),
    }
}
