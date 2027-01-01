//! `wl_registry`: `bind`.

use wire::codec::NewId;
use wire::proto::Iface;
use wire::proto::wl_registry::Request;

use crate::server::{Cx, Data, Fault, Global, OUTPUT_VERSION, Object, registry};

pub fn request(cx: &mut Cx<'_>, id: u32, _: Object, request: Request<'_>) -> Result<(), Fault> {
    let Request::Bind { name, id: new } = request;
    if cx.shared.outputs.announced(name) {
        return bind_output(cx, id, name, new);
    }
    let global = find(cx, name).ok_or(Fault::invalid_object(id, "no such global"))?;
    if !admits(global, new) {
        return Err(Fault::invalid_object(
            id,
            "wrong interface or version for the global",
        ));
    }
    cx.create(new.id, global.iface, new.version)?;
    (global.bind)(cx, new.id)
}

fn bind_output(cx: &mut Cx<'_>, id: u32, name: u32, new: NewId<'_>) -> Result<(), Fault> {
    let iface = Iface::WlOutput;
    if new.interface != iface.name() || !(1..=OUTPUT_VERSION).contains(&new.version) {
        return Err(Fault::invalid_object(
            id,
            "wrong interface or version for the global",
        ));
    }
    cx.create(new.id, iface, new.version)?;
    cx.resources.set(new.id, Data::Output(name));
    // One gone since the client was told of it gets an object that says
    // nothing; the removal is on its way.
    if cx.shared.outputs.get(name).is_none() {
        return Ok(());
    }
    cx.describe_output(new.id, name)?;
    cx.enter_output(new.id, name)
}

/// A global this client can see; one it cannot see does not exist for it.
fn find(cx: &Cx<'_>, name: u32) -> Option<&'static Global> {
    registry::visible(cx.shared.globals, cx.trust)
        .filter(|(_, g)| cx.shared.offers(g.iface))
        .find(|&(found, _)| found == name)
        .map(|(_, global)| global)
}

/// Whether a bind asks for the global's interface at a version we serve.
fn admits(global: &Global, new: NewId<'_>) -> bool {
    new.interface == global.iface.name() && (1..=global.version).contains(&new.version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::registry::GLOBALS;

    fn bind(interface: &str, version: u32) -> bool {
        let fixes = GLOBALS.iter().find(|g| g.iface == Iface::WlFixes).unwrap();
        let new = NewId {
            interface,
            version,
            id: 3,
        };
        admits(fixes, new)
    }

    #[test]
    fn accepts_the_interface_at_a_served_version() {
        assert!(bind("wl_fixes", 1));
    }

    #[test]
    fn rejects_another_interface_and_unserved_versions() {
        assert!(!bind("wl_seat", 1));
        assert!(!bind("wl_fixes", 0));
        assert!(!bind("wl_fixes", 2));
    }
}
