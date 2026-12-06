//! `xdg_toplevel`: a window. Interactive moving, resizing, maximizing and
//! minimizing mean nothing on the strip; they are accepted and answered.

use wire::proto::xdg_toplevel::{Request, error};
use wire::proto::zxdg_toplevel_decoration_v1;

use crate::server::{Cx, Data, Fault, Object, WindowRef, Wish};
use crate::shell::{Kind, Parent, Shape, Toplevel, XdgId};

fn found(cx: &Cx<'_>, id: u32) -> Result<XdgId, Fault> {
    match cx.resources.data(id) {
        Data::Toplevel(xdg) => Ok(*xdg),
        _ => Err(Fault::invalid_object(id, "not a toplevel")),
    }
}

pub(super) fn toplevel<'a>(cx: &'a mut Cx<'_>, xdg: XdgId) -> Option<&'a mut Toplevel> {
    match &mut cx.resources.shell.get_mut(xdg)?.kind {
        Kind::Toplevel(t) => Some(t),
        _ => None,
    }
}

/// Requests that must be answered with a configure even if nothing changes.
pub(super) fn answer(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    if let Some(t) = toplevel(cx, xdg) {
        t.told = None;
    }
    cx.tell_toplevel(xdg)
}

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let xdg = found(cx, id)?;
    match request {
        Request::Destroy => destroy(cx, xdg),
        Request::SetTitle { title } => {
            if let Some(t) = toplevel(cx, xdg) {
                title.clone_into(&mut t.title);
                cx.shared.ipc.touch();
            }
            Ok(())
        }
        Request::SetAppId { app_id } => {
            if let Some(t) = toplevel(cx, xdg) {
                app_id.clone_into(&mut t.app_id);
                cx.shared.ipc.touch();
                // Some apps are drawn otherwise.
                cx.shared.changed = true;
            }
            Ok(())
        }
        Request::SetParent { parent } => {
            let usable = parent.is_none_or(
                |p| matches!(cx.resources.data(p), Data::Toplevel(other) if *other != xdg),
            );
            match usable {
                true => Ok(()),
                false => Err(Fault::protocol(id, error::INVALID_PARENT, "not a parent")),
            }
        }
        Request::SetMaxSize { width, height } => limit(cx, id, xdg, (width, height), true),
        Request::SetMinSize { width, height } => limit(cx, id, xdg, (width, height), false),
        Request::SetFullscreen { .. } => fullscreen(cx, xdg, true),
        Request::UnsetFullscreen => fullscreen(cx, xdg, false),
        Request::SetMaximized | Request::UnsetMaximized => answer(cx, xdg),
        Request::ShowWindowMenu { .. }
        | Request::Move { .. }
        | Request::Resize { .. }
        | Request::SetMinimized => Ok(()),
    }
}

/// Gives a window not yet mapped the shape it will likely get: the screen's
/// if it asks for that. A game may draw its first picture, and set its
/// resolution, by what it is told here.
pub(super) fn expect_shape(cx: &mut Cx<'_>, xdg: XdgId) {
    let new = cx.shared.new_window;
    if let Some(t) = toplevel(cx, xdg) {
        let fullscreen = t.wants_fullscreen && new.fullscreen != (0, 0);
        t.shape = Shape {
            size: if fullscreen {
                new.fullscreen
            } else {
                new.tiled
            },
            fullscreen,
            ..Shape::default()
        };
    }
}

fn limit(cx: &mut Cx<'_>, id: u32, xdg: XdgId, size: (i32, i32), max: bool) -> Result<(), Fault> {
    if size.0 < 0 || size.1 < 0 {
        return Err(Fault::protocol(id, error::INVALID_SIZE, "negative limit"));
    }
    if let Some(t) = toplevel(cx, xdg) {
        match max {
            true => t.max = size,
            false => t.min = size,
        }
    }
    Ok(())
}

fn fullscreen(cx: &mut Cx<'_>, xdg: XdgId, on: bool) -> Result<(), Fault> {
    if let Some(t) = toplevel(cx, xdg) {
        t.wants_fullscreen = on;
    }
    let mapped = cx.resources.shell.get(xdg).is_some_and(|x| x.mapped);
    if mapped {
        let window = WindowRef {
            client: cx.client,
            xdg,
        };
        cx.shared.wishes.push(Wish::Fullscreen { window, on });
    } else {
        // Nothing arranges it yet: what it will get is ours to say.
        expect_shape(cx, xdg);
    }
    answer(cx, xdg)
}

fn destroy(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    if let Some(decoration) = toplevel(cx, xdg).and_then(|t| t.decoration) {
        return Err(Fault::protocol(
            decoration,
            zxdg_toplevel_decoration_v1::error::ORPHANED,
            "the toplevel went first",
        ));
    }
    unmap(cx, xdg)?;
    if let Some(x) = cx.resources.shell.get_mut(xdg) {
        x.reset();
        x.kind = Kind::Bare;
    }
    Ok(())
}

/// The window leaves the screen: its popups go, and whatever arranges windows
/// hears of it.
pub(super) fn unmap(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    let Some(x) = cx.resources.shell.get(xdg) else {
        return Ok(());
    };
    let (mapped, surface) = (x.mapped, x.surface);
    if mapped {
        cx.keep_window(xdg);
    }
    if let Some(s) = cx.resources.surfaces.get_mut(surface) {
        s.shown = false;
    }
    dismiss_popups(cx, Parent::Xdg(xdg))?;
    if mapped {
        let window = WindowRef {
            client: cx.client,
            xdg,
        };
        cx.shared.wishes.push(Wish::Unmapped(window));
    }
    Ok(())
}

pub(crate) fn dismiss_popups(cx: &mut Cx<'_>, parent: Parent) -> Result<(), Fault> {
    for index in 0..cx.resources.shell.capacity() {
        let child = cx.resources.shell.at(index).filter(|&c| {
            let x = cx.resources.shell.get(c);
            x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.parent == parent))
        });
        if let Some(child) = child {
            cx.dismiss(child)?;
        }
    }
    Ok(())
}
