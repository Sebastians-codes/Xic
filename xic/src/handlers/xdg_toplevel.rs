//! `xdg_toplevel`: a window. Interactive moving, resizing, maximizing and
//! minimizing mean nothing on the strip; they are accepted and answered.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::take;

use wire::proto::xdg_toplevel::{Request, error};
use wire::proto::zxdg_toplevel_decoration_v1;

use crate::rules::{Facts, Matched};
use crate::server::{About, Cx, Data, Fault, Object, WindowRef, Wish};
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
            let came =
                toplevel(cx, xdg).is_some_and(|t| !title.is_empty() && take(&mut t.missing.1));
            renamed(cx, xdg, came)
        }
        Request::SetAppId { app_id } => {
            if cx.resources.shell.get(xdg).is_some_and(|x| x.mapped) {
                let window = WindowRef {
                    client: cx.client,
                    xdg,
                };
                let app = app_hash(app_id);
                cx.shared.wishes.push(Wish::App { window, app });
            }
            if let Some(t) = toplevel(cx, xdg) {
                app_id.clone_into(&mut t.app_id);
                cx.shared.ipc.touch();
                // Some apps are drawn otherwise.
                cx.shared.changed = true;
            }
            let came =
                toplevel(cx, xdg).is_some_and(|t| !app_id.is_empty() && take(&mut t.missing.0));
            renamed(cx, xdg, came)
        }
        Request::SetParent { parent } => {
            let named = match parent.map(|p| cx.resources.data(p)) {
                None => None,
                Some(Data::Toplevel(other)) if *other != xdg => Some(*other),
                Some(_) => {
                    return Err(Fault::protocol(id, error::INVALID_PARENT, "not a parent"));
                }
            };
            if let Some(t) = toplevel(cx, xdg) {
                t.parent = named;
            }
            Ok(())
        }
        Request::SetMaxSize { width, height } => limit(cx, id, xdg, (width, height), true),
        Request::SetMinSize { width, height } => limit(cx, id, xdg, (width, height), false),
        Request::SetFullscreen { .. } => fullscreen(cx, xdg, true),
        Request::UnsetFullscreen => fullscreen(cx, xdg, false),
        Request::SetMaximized | Request::UnsetMaximized => answer(cx, xdg),
        Request::Move { serial, .. } => {
            grab(cx, xdg, serial, None);
            Ok(())
        }
        Request::Resize { serial, edges, .. } => match edges {
            // Top or bottom and left or right, not both of a pair.
            0 => Ok(()),
            1 | 2 | 4..=6 | 8..=10 => {
                grab(cx, xdg, serial, Some(edges));
                Ok(())
            }
            _ => Err(Fault::protocol(id, error::INVALID_RESIZE_EDGE, "no edge")),
        },
        Request::ShowWindowMenu { .. } | Request::SetMinimized => Ok(()),
    }
}

/// Passes on a drag the client's own decorations begin, if it names the
/// press whose button is still down.
fn grab(cx: &mut Cx<'_>, xdg: XdgId, serial: u32, edges: Option<u32>) {
    let seat = &cx.shared.seat;
    let mapped = cx.resources.shell.get(xdg).is_some_and(|x| x.mapped);
    let pressed = seat.press == Some((cx.client, serial));
    let button = seat.pressed;
    if mapped && pressed && seat.buttons.contains(&button) {
        let window = WindowRef {
            client: cx.client,
            xdg,
        };
        cx.shared.wishes.push(Wish::Grab {
            window,
            button,
            edges,
        });
    }
}

/// Gives a window not yet mapped the shape it will likely get: the screen's
/// if it asks for that. A game may draw its first picture, and set its
/// resolution, by what it is told here.
pub(super) fn expect_shape(cx: &mut Cx<'_>, xdg: XdgId) {
    let new = cx.shared.new_window;
    let set = matched(cx, xdg).set;
    if let Some(t) = toplevel(cx, xdg) {
        let wants = set.fullscreen.unwrap_or(t.wants_fullscreen);
        let fullscreen = wants && new.fullscreen != (0, 0);
        let floating = !fullscreen && set.floats(t.is_dialog());
        t.shape = Shape {
            size: match (fullscreen, floating) {
                (true, _) => new.fullscreen,
                // A dialog knows its own size, unless a rule does.
                (false, true) => set.size.unwrap_or((0, 0)),
                (false, false) => new.tiled,
            },
            fullscreen,
            floating,
            ..Shape::default()
        };
    }
}

fn limit(cx: &mut Cx<'_>, id: u32, xdg: XdgId, size: (i32, i32), max: bool) -> Result<(), Fault> {
    if size.0 < 0 || size.1 < 0 {
        return Err(Fault::protocol(id, error::INVALID_SIZE, "negative limit"));
    }
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let mapped = cx.resources.shell.get(xdg).is_some_and(|x| x.mapped);
    if let Some(t) = toplevel(cx, xdg) {
        let before = (t.min, t.max);
        match max {
            true => t.max = size,
            false => t.min = size,
        }
        let (min, max) = (t.min, t.max);
        if mapped && before != (min, max) {
            cx.shared.wishes.push(Wish::Limits { window, min, max });
        }
    }
    Ok(())
}

/// The size of what a window shows: its geometry's if it named one.
fn shown_size(cx: &Cx<'_>, xdg: XdgId) -> (i32, i32) {
    let Some(x) = cx.resources.shell.get(xdg) else {
        return (0, 0);
    };
    let surface = || cx.resources.surfaces.get(x.surface)?.current.size();
    let geometry = x.geometry.map(|g| (g.width, g.height));
    geometry.or_else(surface).unwrap_or((0, 0))
}

/// What a window that is mapping says of itself.
pub(super) fn about(cx: &mut Cx<'_>, xdg: XdgId) -> About {
    let size = shown_size(cx, xdg);
    let client = cx.client;
    let ruled = matched(cx, xdg);
    let Some(t) = toplevel(cx, xdg) else {
        return About::default();
    };
    t.committed = size;
    t.ruled = ruled;
    t.missing = (t.app_id.is_empty(), t.title.is_empty());
    About {
        size,
        min: t.min,
        max: t.max,
        dialog: t.is_dialog(),
        parent: t.parent.map(|xdg| WindowRef { client, xdg }),
        set: ruled.set,
        app: app_hash(&t.app_id),
    }
}

/// An app id as a number that takes no allocation to pass on; 0 with none.
fn app_hash(app_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    app_id.hash(&mut hasher);
    match app_id.is_empty() {
        true => 0,
        false => hasher.finish().max(1),
    }
}

/// The window rules that match it as it is now.
fn matched(cx: &mut Cx<'_>, xdg: XdgId) -> Matched {
    let (rules, x11) = (cx.shared.rules, cx.shared.proxy == Some(cx.client));
    let Some(t) = toplevel(cx, xdg) else {
        return Matched::default();
    };
    let facts = Facts {
        app_id: &t.app_id,
        title: &t.title,
        dialog: t.is_dialog(),
        x11,
    };
    Matched::of(rules, &facts)
}

/// Looks the rules up once more as a name `came` that a window mapped without.
fn renamed(cx: &mut Cx<'_>, xdg: XdgId, came: bool) -> Result<(), Fault> {
    let mapped = cx.resources.shell.get(xdg).is_some_and(|x| x.mapped);
    if !mapped {
        return reshape(cx, xdg);
    }
    if !came {
        return Ok(());
    }
    let now = matched(cx, xdg);
    let rules = cx.shared.rules;
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let Some(t) = toplevel(cx, xdg) else {
        return Ok(());
    };
    if let Some(set) = t.ruled.and(rules, now) {
        cx.shared.wishes.push(Wish::Ruled { window, set });
        cx.shared.changed = true;
    }
    Ok(())
}

/// A name before the first picture may change what was likely: a window told
/// its shape already is told again, to draw at.
fn reshape(cx: &mut Cx<'_>, xdg: XdgId) -> Result<(), Fault> {
    let shape = |t: &mut Toplevel| {
        let shape = &t.shape;
        (shape.size, shape.fullscreen, shape.floating)
    };
    let Some(before) = toplevel(cx, xdg).filter(|t| t.told.is_some()).map(shape) else {
        return Ok(());
    };
    expect_shape(cx, xdg);
    match toplevel(cx, xdg).map(shape) == Some(before) {
        true => Ok(()),
        false => answer(cx, xdg),
    }
}

/// Takes note of the size a mapped window committed. A floating one that
/// commits another than before, with nothing of ours left to answer, has
/// resized itself: not a frame it began before the last size it was told.
pub(super) fn follow_size(cx: &mut Cx<'_>, xdg: XdgId) {
    let x = cx.resources.shell.get(xdg);
    let Some(settled) = x.filter(|x| x.mapped).map(|x| x.serials.settled()) else {
        return;
    };
    let size = shown_size(cx, xdg);
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let Some(t) = toplevel(cx, xdg) else {
        return;
    };
    let was = std::mem::replace(&mut t.committed, size);
    // A size it has yet to hear of is on its way: what it draws is stale.
    let untold = t.told.is_some_and(|told| told.size != t.shape.size);
    if !settled || untold {
        return;
    }
    if size != t.shape.size && t.late.is_some_and(|late| late.contains(&size)) {
        return;
    }
    t.late = None;
    if !t.shape.floating || was == size || t.shape.size == size {
        return;
    }
    // It has the size already: the next configure is not to take it back.
    t.shape.size = size;
    if let Some(told) = &mut t.told {
        told.size = size;
    }
    cx.shared.wishes.push(Wish::Resized { window, size });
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
