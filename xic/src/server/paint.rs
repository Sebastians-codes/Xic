//! What a client's window shows: its surfaces and popups as scene elements,
//! and the surface a point is on.

use layout::{Point, Rect};

use super::remains::Shownness;
use super::{Client, ClientId, Hit, Resources, Server, WindowRef};
use crate::config;
use crate::render::blur::Blur;
use crate::render::scene::{Backdrop, Content, Element, Own, Shown, SurfaceKey, intersection};
use crate::shell::{self, Kind, Parent, XdgId};
use crate::surface::region;
use crate::surface::shm::{Memory, XRGB8888};
use crate::surface::{HISTORY, Surface, SurfaceId};

impl Shownness {
    pub(super) fn of(resources: &Resources, xdg: XdgId) -> Self {
        let Some(x) = resources.shell.get(xdg) else {
            return Shownness::default();
        };
        let Kind::Toplevel(t) = &x.kind else {
            return Shownness::default();
        };
        let ruled = t.ruled.set.opacity.map(|o| f32::from(o.min(100)) / 100.0);
        Shownness {
            own: Own {
                opacity: ruled.or_else(|| always_opaque(&t.app_id).then_some(1.0)),
                see_through: !solid(resources, x),
            },
            hidden_from_shares: t.ruled.set.hidden_from_shares == Some(true),
        }
    }
}

/// Whether windows of this app are never seen through.
fn always_opaque(app_id: &str) -> bool {
    let family = |f: &&str| app_id.starts_with(f);
    config::ALWAYS_OPAQUE.contains(&app_id) || config::ALWAYS_OPAQUE_FAMILIES.iter().any(family)
}

/// Whether nothing shows through what a window draws, as far as its own
/// surface tells: by the format of its buffer, or the region it says is
/// opaque.
fn solid(resources: &Resources, x: &shell::XSurface) -> bool {
    let Some(surface) = resources.surfaces.get(x.surface) else {
        return false;
    };
    let now = &surface.current;
    let buffer = now.buffer.and_then(|b| resources.shm.buffer(b.buffer));
    let (Some(buffer), Some((w, h))) = (buffer, now.size()) else {
        return false;
    };
    let whole = region::Rect::new(0, 0, w, h);
    let place = x.geometry.unwrap_or(whole);
    let opaque = match buffer.memory {
        Memory::Pixel(pixel) => pixel.opacity >= 1.0,
        _ => buffer.layout.format == XRGB8888,
    };
    now.opacity >= 1.0
        && whole.overlap(&place) == Some(place)
        && (opaque || now.opaque.holds(place))
}

/// A surface and where its top left corner is.
type Visit<'a> = dyn FnMut(SurfaceId, &Surface, (i32, i32)) + 'a;

/// What draws a surface at `place`: its buffer, or the colour a buffer of one
/// pixel is, which needs no texture, as faint as the client asks; nothing of one that can't be seen.
fn drawn(client: &Resources, shown: Shown, surface: &Surface, place: Rect) -> Option<Element> {
    let attached = surface.current.buffer?;
    let mut element = match client.shm.buffer(attached.buffer)?.memory {
        Memory::Pixel(pixel) => Element {
            opacity: pixel.opacity,
            ..Element::new(Content::Fill, place, pixel.colour)
        },
        _ => Element::new(Content::Surface(shown), place, 0),
    };
    element.opacity *= surface.current.opacity;
    (element.opacity > 0.0).then_some(element)
}

/// Its size on the monitor; `None` without content.
fn extent(client: &Resources, surface: &Surface) -> Option<(i32, i32)> {
    let attached = surface.current.buffer?;
    client.shm.buffer(attached.buffer)?;
    surface.current.size()
}

/// Whether a surface placed at `origin` takes input at `point`.
fn takes(client: &Resources, surface: &Surface, origin: (i32, i32), point: Point) -> bool {
    let (x, y) = (
        point.x.saturating_sub(origin.0),
        point.y.saturating_sub(origin.1),
    );
    let inside =
        extent(client, surface).is_some_and(|(w, h)| (0..w).contains(&x) && (0..h).contains(&y));
    inside && surface.current.input.contains(x, y)
}

/// A surface and its subsurfaces, bottom first. The tree is shallow.
fn tree(client: &Resources, id: SurfaceId, origin: (i32, i32), visit: &mut Visit<'_>) {
    let Some(surface) = client.surfaces.get(id) else {
        return;
    };
    if surface.current.buffer.is_none() {
        return;
    }
    for &layer in &surface.stack {
        if layer == id {
            visit(id, surface, origin);
            continue;
        }
        let child = client.surfaces.get(layer);
        if let Some(link) = child.and_then(|c| c.link) {
            let at = (
                origin.0.saturating_add(link.position.0),
                origin.1.saturating_add(link.position.1),
            );
            tree(client, layer, at, visit);
        }
    }
}

/// The tree of an `xdg_surface` whose window geometry starts at `corner`.
pub(super) fn window(client: &Resources, xdg: XdgId, corner: (i32, i32), visit: &mut Visit<'_>) {
    let Some(x) = client.shell.get(xdg).filter(|x| x.mapped) else {
        return;
    };
    let inset = x.geometry.map_or((0, 0), |g| (g.x, g.y));
    let origin = (
        corner.0.saturating_sub(inset.0),
        corner.1.saturating_sub(inset.1),
    );
    tree(client, x.surface, origin, visit);
}

/// The popups on an `xdg_surface`, and theirs, each above what opened it.
fn popups(client: &Resources, parent: Parent, corner: (i32, i32), visit: &mut Visit<'_>) {
    for (id, x) in client.shell.iter() {
        let Kind::Popup(popup) = &x.kind else {
            continue;
        };
        if popup.parent == parent && x.mapped {
            let at = (
                corner.0.saturating_add(popup.place.x),
                corner.1.saturating_add(popup.place.y),
            );
            window(client, id, at, visit);
            popups(client, Parent::Xdg(id), at, visit);
        }
    }
}

fn layers(client: &Resources, at: WindowRef, rect: Rect, popup: bool, visit: &mut Visit<'_>) {
    let corner = (rect.loc.x, rect.loc.y);
    match popup {
        true => popups(client, Parent::Xdg(at.xdg), corner, visit),
        false => window(client, at.xdg, corner, visit),
    }
}

/// The rectangle around two.
fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.loc.x.min(b.loc.x), a.loc.y.min(b.loc.y));
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

fn shown(client: ClientId, id: SurfaceId, surface: &Surface) -> Shown {
    let recent = surface.current.recent;
    Shown {
        key: SurfaceKey {
            client,
            surface: id,
        },
        source: surface.current.crop().unwrap_or_default(),
        transform: surface.current.turn(),
        version: surface.current.version,
        recent: std::array::from_fn::<_, HISTORY, _>(|i| {
            let r = recent[i];
            Rect::new(r.x, r.y, r.width, r.height)
        }),
    }
}

/// Appends the blur asked for behind a surface shown at `place`: the pieces of
/// its region on it, all cut from one picture around them.
fn behind(
    key: SurfaceKey,
    surface: &Surface,
    place: Rect,
    clip: Option<Rect>,
    out: &mut Vec<Element>,
) {
    let current = &surface.current;
    // Faded out altogether, it has nothing to be behind of.
    if current.opacity <= 0.0 || current.blur.is_empty() {
        return;
    }
    let seen = clip.map_or(place, |clip| intersection(place, clip));
    let pieces = || {
        current.blur.iter().filter_map(move |r| {
            let (x, y) = (
                place.loc.x.saturating_add(r.x),
                place.loc.y.saturating_add(r.y),
            );
            let piece = intersection(Rect::new(x, y, r.width, r.height), seen);
            (piece.size.w > 0 && piece.size.h > 0).then_some(piece)
        })
    };
    let Some(area) = pieces().reduce(around) else {
        return;
    };
    // The scene's look gives it its strength.
    let blur = Blur::default();
    let content = Content::Backdrop(Backdrop { key, area, blur });
    // Rounded, if the surface is, by what the surface is rounded of.
    let shape = clip.unwrap_or(place);
    out.extend(pieces().map(|piece| {
        let mut element = Element::new(content, piece, 0);
        element.clip = Some(shape);
        // It comes and goes with the surface.
        element.opacity = current.opacity;
        element
    }));
}

/// Appends a client's surface, its corner at `origin`, over the `blur` it
/// asked for behind it, if there is any.
pub(super) fn append(
    resources: &Resources,
    (client, id, surface): (ClientId, SurfaceId, &Surface),
    origin: (i32, i32),
    clip: Option<Rect>,
    blur: bool,
    out: &mut Vec<Element>,
) {
    let Some((w, h)) = extent(resources, surface) else {
        return;
    };
    let shown = shown(client, id, surface);
    let place = Rect::new(origin.0, origin.1, w, h);
    if blur {
        behind(shown.key, surface, place, clip, out);
    }
    let element = drawn(resources, shown, surface, place);
    out.extend(element.map(|e| Element { clip, ..e }));
}

impl Server {
    /// What the window has of its own whatever windows have: its strength, a
    /// rule's, else all for an app that is never seen through; and whether
    /// what it draws is.
    pub fn own(&self, at: WindowRef) -> Own {
        self.shown_as(at).own
    }

    /// Whether screen shares and screenshots see black in its place.
    pub fn hidden_from_shares(&self, at: WindowRef) -> bool {
        self.shown_as(at).hidden_from_shares
    }

    /// Of a window that closed, what it was; else what its toplevel says.
    fn shown_as(&self, at: WindowRef) -> Shownness {
        let kept = self.shared.remains.shown_as(at);
        kept.unwrap_or_else(|| match self.client(at.client) {
            Some(client) => Shownness::of(&client.resources, at.xdg),
            None => Shownness::default(),
        })
    }

    /// The surface a window draws in that lies over its others, and the number
    /// of what it shows. Under Wine a game's is a subsurface, and the window's
    /// own never changes.
    pub fn topmost(&self, at: WindowRef) -> Option<(SurfaceKey, u64)> {
        let resources = &self.client(at.client)?.resources;
        let mut top = None;
        window(resources, at.xdg, (0, 0), &mut |surface, state, _| {
            let client = at.client;
            top = Some((SurfaceKey { client, surface }, state.current.version));
        });
        top
    }

    /// Appends what a window placed at `rect` shows, or the popups on it.
    pub fn compose(&self, at: WindowRef, rect: Rect, popup: bool, out: &mut Vec<Element>) {
        let Some(client) = self.client(at.client) else {
            return;
        };
        let corner = (rect.loc.x, rect.loc.y);
        if popup {
            return self.compose_popups(at.client, client, Parent::Xdg(at.xdg), corner, out);
        }
        let (resources, blur) = (&client.resources, self.offers_blur());
        window(resources, at.xdg, corner, &mut |id, surface, origin| {
            let piece = (at.client, id, surface);
            append(resources, piece, origin, Some(rect), blur, out);
        });
    }

    /// Appends a surface and its subsurfaces, at `origin`.
    pub(super) fn compose_tree(
        &self,
        id: ClientId,
        client: &Client,
        surface: SurfaceId,
        origin: (i32, i32),
        out: &mut Vec<Element>,
    ) {
        let blur = self.offers_blur();
        surface_elements(&client.resources, (id, surface), origin, blur, out);
    }

    /// The topmost of a surface at `origin` and its subsurfaces that takes
    /// input at `point`.
    pub(super) fn hit_tree(
        &self,
        id: ClientId,
        client: &Client,
        surface: SurfaceId,
        origin: (i32, i32),
        point: Point,
    ) -> Option<Hit> {
        let mut found = None;
        tree(
            &client.resources,
            surface,
            origin,
            &mut |_, state, origin| {
                if takes(&client.resources, state, origin, point) {
                    found = Some(Hit {
                        client: id,
                        surface: state.object,
                        origin,
                        popup: false,
                    });
                }
            },
        );
        found
    }

    /// The topmost popup surface on something that takes input at `point`.
    pub(super) fn hit_popups(
        &self,
        id: ClientId,
        client: &Client,
        parent: Parent,
        corner: (i32, i32),
        point: Point,
    ) -> Option<Hit> {
        let mut found = None;
        popups(
            &client.resources,
            parent,
            corner,
            &mut |_, state, origin| {
                if takes(&client.resources, state, origin, point) {
                    found = Some(Hit {
                        client: id,
                        surface: state.object,
                        origin,
                        popup: true,
                    });
                }
            },
        );
        found
    }

    /// The topmost surface of a window, or of its popups, that takes input
    /// at `point`.
    pub fn hit(&self, at: WindowRef, rect: Rect, popup: bool, point: Point) -> Option<Hit> {
        let client = self.client(at.client)?;
        let mut found = None;
        layers(
            &client.resources,
            at,
            rect,
            popup,
            &mut |_, surface, origin| {
                if takes(&client.resources, surface, origin, point) {
                    found = Some(Hit {
                        client: at.client,
                        surface: surface.object,
                        origin,
                        popup,
                    });
                }
            },
        );
        found
    }
}

/// Appends a client's surface and its subsurfaces, at `origin`, over the
/// `blur` behind them.
pub(super) fn surface_elements(
    resources: &Resources,
    (client, surface): (ClientId, SurfaceId),
    origin: (i32, i32),
    blur: bool,
    out: &mut Vec<Element>,
) {
    tree(resources, surface, origin, &mut |id, surface, origin| {
        append(resources, (client, id, surface), origin, None, blur, out);
    });
}

/// Appends the surfaces of a client's window, its corner at `(0, 0)`, over the
/// `blur` behind them.
pub(super) fn window_elements(
    resources: &Resources,
    client: ClientId,
    xdg: XdgId,
    blur: bool,
    out: &mut Vec<Element>,
) {
    window(resources, xdg, (0, 0), &mut |id, surface, origin| {
        append(resources, (client, id, surface), origin, None, blur, out);
    });
}
