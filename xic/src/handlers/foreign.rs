//! What both versions of `xdg-foreign` do; the handlers named after their
//! interfaces only read the requests.

use wire::proto::{Iface, wl_display, zxdg_exported_v1, zxdg_exported_v2};
use wire::proto::{zxdg_imported_v1, zxdg_imported_v2};

use crate::server::{Cx, DISPLAY, Data, Fault, WindowRef};
use crate::shell::{Above, Kind, XdgId};

fn too_many() -> Fault {
    Fault::protocol(DISPLAY, wl_display::error::NO_MEMORY, "too many handles")
}

/// The toplevel a `wl_surface` is.
fn toplevel_of(cx: &Cx<'_>, surface: u32) -> Option<XdgId> {
    let shell = &cx.resources.shell;
    let xdg = shell.of_surface(cx.resources.surface(surface)?)?;
    let toplevel = matches!(shell.get(xdg)?.kind, Kind::Toplevel(_));
    toplevel.then_some(xdg)
}

/// Exports `surface` as the new object `id`; `refused` if it is no toplevel.
pub(super) fn export(
    cx: &mut Cx<'_>,
    (id, iface): (u32, Iface),
    surface: u32,
    refused: Fault,
) -> Result<(), Fault> {
    let xdg = toplevel_of(cx, surface).ok_or(refused)?;
    cx.create(id, iface, 1)?;
    let window = WindowRef {
        client: cx.client,
        xdg,
    };
    let entropy = cx.shared.tokens.entropy();
    let exported = cx.shared.foreign.export(window, entropy);
    let (number, handle) = exported.ok_or_else(too_many)?;
    cx.resources.set(id, Data::Exported(number));
    cx.send(id, |out| match iface {
        Iface::ZxdgExportedV1 => zxdg_exported_v1::ev::handle(out, id, &handle),
        _ => zxdg_exported_v2::ev::handle(out, id, &handle),
    })
}

/// The only request of an exported object: its destruction.
pub(super) fn unexport(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let &Data::Exported(number) = cx.resources.data(id) else {
        return Err(Fault::invalid_object(id, "nothing exported"));
    };
    cx.shared.foreign.unexport(number);
    Ok(())
}

pub(super) fn import(
    cx: &mut Cx<'_>,
    (id, iface): (u32, Iface),
    handle: &str,
) -> Result<(), Fault> {
    cx.create(id, iface, 1)?;
    let number = cx.shared.foreign.import(cx.client, id, handle);
    let number = number.ok_or_else(too_many)?;
    cx.resources.set(id, Data::Foreign(number));
    Ok(())
}

pub(super) fn forget(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let number = imported(cx, id)?;
    cx.shared.foreign.forget_import(number);
    Ok(())
}

fn imported(cx: &Cx<'_>, id: u32) -> Result<u64, Fault> {
    match cx.resources.data(id) {
        Data::Foreign(number) => Ok(*number),
        _ => Err(Fault::invalid_object(id, "nothing imported")),
    }
}

/// Makes the imported window the parent of the client's own `surface`;
/// `refused` if that is no toplevel. Of one that is gone, none.
pub(super) fn set_parent_of(
    cx: &mut Cx<'_>,
    id: u32,
    surface: u32,
    refused: Fault,
) -> Result<(), Fault> {
    let number = imported(cx, id)?;
    let xdg = toplevel_of(cx, surface).ok_or(refused)?;
    if let Some(t) = super::xdg_toplevel::toplevel(cx, xdg) {
        t.parent = Some(Above::Foreign(number));
    }
    super::xdg_toplevel::told_anew(cx, xdg);
    super::xdg_toplevel::expect_anew(cx, xdg)
}

/// Tells an importer that what it imported is no more.
pub(crate) fn destroyed(cx: &mut Cx<'_>, id: u32) -> Result<(), Fault> {
    let first = matches!(cx.objects.get(id), Some(o) if o.iface == Iface::ZxdgImportedV1);
    cx.send(id, |out| match first {
        true => zxdg_imported_v1::ev::destroyed(out, id),
        false => zxdg_imported_v2::ev::destroyed(out, id),
    })
}
