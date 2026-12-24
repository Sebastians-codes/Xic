//! `zwlr_layer_shell_v1`: making layer surfaces.

use wire::proto::Iface;
use wire::proto::zwlr_layer_shell_v1::{Request, error};

use crate::server::{Cx, Data, Fault, Object};
use crate::surface::Role;

pub fn bind(_: &mut Cx<'_>, _: u32) -> Result<(), Fault> {
    Ok(())
}

pub fn request(
    cx: &mut Cx<'_>,
    id: u32,
    object: Object,
    request: Request<'_>,
) -> Result<(), Fault> {
    let Request::GetLayerSurface {
        id: new,
        surface: wl_surface,
        output,
        layer,
        namespace,
        ..
    } = request
    else {
        return Ok(());
    };
    let found = cx.resources.surface(wl_surface);
    let surface = found.ok_or(Fault::invalid_object(id, "not a surface"))?;
    cx.settled(surface)?;
    let output = match output.map(|o| cx.resources.data(o)) {
        Some(&Data::Output(global)) => Some(global),
        Some(_) => return Err(Fault::invalid_object(id, "not an output")),
        None => None,
    };
    if layer > 3 {
        return Err(Fault::protocol(id, error::INVALID_LAYER, "no such layer"));
    }
    let again = cx.resources.layer_of(surface).is_some();
    let state = cx.resources.surfaces.get(surface);
    let taken = state.is_none_or(|s| s.sub_object || !matches!(s.role, Role::None | Role::Layer));
    if taken || again {
        return Err(Fault::protocol(id, error::ROLE, "the surface is taken"));
    }
    if state.is_some_and(|s| s.current.buffer.is_some() || s.pending.attach.flatten().is_some()) {
        let why = "the surface has a buffer";
        return Err(Fault::protocol(id, error::ALREADY_CONSTRUCTED, why));
    }
    cx.create(new, Iface::ZwlrLayerSurfaceV1, object.version)?;
    cx.resources.set(new, Data::LayerSurface);
    if let Some(s) = cx.resources.surfaces.get_mut(surface) {
        s.role = Role::Layer;
    }
    cx.add_layer_surface(new, surface, wl_surface, (layer, namespace), output)
}
