//! What must hold after every input. Checked in debug builds, so it allocates
//! nothing.

use wire::proto::Iface;

use super::{DISPLAY, Server};

pub fn check(server: &Server) {
    if server.locked() || server.shared.keyboard.is_some() {
        assert_eq!(server.shared.focus, None, "two have the keyboard");
    }
    if let Some((client, _)) = server.shared.menu {
        let focused = server.shared.focus.map(|f| f.client);
        assert_eq!(focused, Some(client), "a menu without its window");
    }
    for (id, client) in server.clients() {
        let display = client.objects.get(DISPLAY).map(|o| o.iface);
        assert_eq!(
            display,
            Some(Iface::WlDisplay),
            "client {id:?} lost its display"
        );
        assert_eq!(client.objects.get(0), None, "client {id:?} has an object 0");
        for (object, found) in client.objects.iter() {
            let versions = 1..=found.iface.version();
            assert!(
                versions.contains(&found.version),
                "client {id:?}: @{object} has impossible version {}",
                found.version
            );
            let is_display = found.iface == Iface::WlDisplay;
            assert_eq!(is_display, object == DISPLAY, "client {id:?}: @{object}");
        }
        client.resources.surfaces.check_tree();
        for (xdg, x) in client.resources.shell.iter() {
            let object = client.objects.get(x.object).map(|o| o.iface);
            assert_eq!(object, Some(Iface::XdgSurface), "client {id:?}: {xdg:?}");
            let surface = client.resources.surfaces.get(x.surface);
            assert!(surface.is_some(), "client {id:?}: {xdg:?} has no surface");
        }
    }
}
