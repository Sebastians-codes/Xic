//! Getting a window: find the host's globals, bind them, make the toplevel.

use std::io;

use wire::codec::NewId;
use wire::proto::{
    Iface, wl_compositor, wl_display, wl_registry, wl_surface, xdg_surface, xdg_toplevel,
    xdg_wm_base, zwp_linux_dmabuf_v1, zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};

use super::dmabuf::Feedback;
use super::gpu::Painter;
use super::objects::Role;
use super::{Nested, broken};
use crate::server::Board;

/// The globals we use: interface, the newest version we speak, and whether we
/// can run without it.
const WANTED: [(Iface, u32, bool); 12] = [
    (Iface::WlCompositor, 6, true),
    (Iface::WlShm, 1, true),
    (Iface::XdgWmBase, 3, true),
    (Iface::WlSeat, 5, false),
    (Iface::ZxdgDecorationManagerV1, 1, false),
    (Iface::WpCursorShapeManagerV1, 1, false),
    (Iface::WlDataDeviceManager, 3, false),
    (Iface::ZwpPrimarySelectionDeviceManagerV1, 1, false),
    (Iface::ZwpLinuxDmabufV1, FEEDBACK_SINCE, false),
    (Iface::WpPresentation, 1, false),
    (Iface::ZwpPointerConstraintsV1, 1, false),
    (Iface::ZwpRelativePointerManagerV1, 1, false),
];

/// The version of `zwp_linux_dmabuf_v1` that has feedback.
const FEEDBACK_SINCE: u32 = 4;

/// `damage_buffer` arrived in this version of `wl_compositor`.
const OLDEST_COMPOSITOR: u32 = 4;

#[derive(Default)]
pub struct Setup {
    pub registry: u32,
    /// What was announced of `WANTED`: registry name and version.
    found: [Option<(u32, u32)>; WANTED.len()],
    pub shm: u32,
    pub compositor: u32,
    pub surface: u32,
    pub cursor_manager: u32,
    pub cursor_device: u32,
    pub keyboard: u32,
    pub pointer: u32,
    /// The size of the last toplevel configure, until acknowledged.
    pub proposed: (i32, i32),
    /// The window has been configured: frames may be attached.
    pub configured: bool,
    pub dmabuf: u32,
    /// The host's `wp_presentation`, while its times are ones we can pass on.
    pub presentation: u32,
    /// What the host says of the dmabufs it takes.
    pub feedback: Feedback,
}

impl Setup {
    pub fn announce(&mut self, name: u32, interface: &str, version: u32) {
        let wanted = WANTED.iter().position(|w| w.0.name() == interface);
        if let Some(index) = wanted {
            self.found[index].get_or_insert((name, version));
        }
    }

    /// The name and version to bind each global with.
    fn choose(&self) -> io::Result<[Option<(u32, u32)>; WANTED.len()]> {
        let mut chosen = [None; WANTED.len()];
        for (index, &(iface, newest, needed)) in WANTED.iter().enumerate() {
            chosen[index] = self.found[index].map(|(name, v)| (name, v.min(newest)));
            if needed && chosen[index].is_none() {
                return Err(broken(&format!("the host has no {}", iface.name())));
            }
        }
        if chosen[0].is_some_and(|(_, v)| v < OLDEST_COMPOSITOR) {
            return Err(broken("the host's wl_compositor is too old"));
        }
        Ok(chosen)
    }
}

impl Nested {
    pub(super) fn start(&mut self) -> io::Result<()> {
        let registry = self.objects.add(Role::Registry)?;
        let announced = self.objects.add(Role::Announced)?;
        self.setup.registry = registry;
        self.send(|out| {
            wl_display::req::get_registry(out, 1, registry)?;
            wl_display::req::sync(out, 1, announced)
        })?;
        self.flush()
    }

    fn bind(&mut self, index: usize, role: Role, name: u32, version: u32) -> io::Result<u32> {
        let id = self.objects.add(role)?;
        let registry = self.setup.registry;
        let new = NewId {
            interface: WANTED[index].0.name(),
            version,
            id,
        };
        self.send(|out| wl_registry::req::bind(out, registry, name, new))?;
        Ok(id)
    }

    fn ask_feedback(&mut self, dmabuf: u32) -> io::Result<()> {
        let feedback = self.objects.add(Role::Feedback)?;
        let asked = self.objects.add(Role::FeedbackAsked)?;
        self.send(|out| {
            zwp_linux_dmabuf_v1::req::get_default_feedback(out, dmabuf, feedback)?;
            wl_display::req::sync(out, 1, asked)
        })
    }

    /// All globals are known: bind them and make the window.
    pub(super) fn open_window(&mut self) -> io::Result<()> {
        const ROLES: [Role; WANTED.len()] = [
            Role::Compositor,
            Role::Shm,
            Role::WmBase,
            Role::Seat,
            Role::DecorationManager,
            Role::CursorManager,
            Role::DataManager(Board::Clipboard),
            Role::DataManager(Board::Primary),
            Role::Dmabuf,
            Role::Presentation,
            Role::Constraints,
            Role::RelativeManager,
        ];
        let chosen = self.setup.choose()?;
        // The data device manager is the seventh we want, the compositor the
        // first.
        self.drags.versions = [6, 0].map(|at: usize| chosen[at].map_or(0, |(_, v)| v));
        let mut ids = [0; WANTED.len()];
        let vulkan = matches!(self.painter, Painter::Awaiting(_));
        for (index, choice) in chosen.into_iter().enumerate() {
            let used = ROLES[index] != Role::Dmabuf
                || vulkan && choice.is_some_and(|(_, v)| v >= FEEDBACK_SINCE);
            if let Some((name, version)) = choice.filter(|_| used) {
                ids[index] = self.bind(index, ROLES[index], name, version)?;
            }
        }
        let [
            compositor,
            shm,
            wm_base,
            seat,
            decorations,
            cursor,
            data,
            primary,
            dmabuf,
            presentation,
            constraints,
            relatives,
        ] = ids;
        self.setup.presentation = presentation;
        self.holds.managers = [constraints, relatives];
        self.setup.compositor = compositor;
        self.clipboards.managers = [data, primary];
        self.start_clipboards(seat)?;
        self.setup.dmabuf = dmabuf;
        if dmabuf != 0 {
            self.ask_feedback(dmabuf)?;
        } else if vulkan {
            self.without_vulkan("the host offers no dmabuf feedback");
        }
        self.setup.shm = shm;
        self.setup.cursor_manager = cursor;
        let surface = self.objects.add(Role::Surface)?;
        let shell = self.objects.add(Role::XdgSurface)?;
        let toplevel = self.objects.add(Role::Toplevel)?;
        self.setup.surface = surface;
        self.send(|out| {
            wl_compositor::req::create_surface(out, compositor, surface)?;
            xdg_wm_base::req::get_xdg_surface(out, wm_base, shell, surface)?;
            xdg_surface::req::get_toplevel(out, shell, toplevel)?;
            xdg_toplevel::req::set_title(out, toplevel, "xic")?;
            xdg_toplevel::req::set_app_id(out, toplevel, "xic")
        })?;
        if decorations != 0 {
            let decoration = self.objects.add(Role::Decoration)?;
            let server_side = zxdg_toplevel_decoration_v1::mode::SERVER_SIDE;
            self.send(|out| {
                zxdg_decoration_manager_v1::req::get_toplevel_decoration(
                    out,
                    decorations,
                    decoration,
                    toplevel,
                )?;
                zxdg_toplevel_decoration_v1::req::set_mode(out, decoration, server_side)
            })?;
        }
        // The first commit, without a buffer, asks for a configure.
        self.send(|out| wl_surface::req::commit(out, surface))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(globals: &[(&str, u32)]) -> Setup {
        let mut setup = Setup::default();
        for (name, &(interface, version)) in (1..).zip(globals) {
            setup.announce(name, interface, version);
        }
        setup
    }

    const NEEDED: [(&str, u32); 3] = [("wl_compositor", 6), ("wl_shm", 2), ("xdg_wm_base", 7)];

    #[test]
    fn accepts_a_host_with_what_is_needed_at_the_versions_we_speak() {
        let chosen = offered(&NEEDED).choose().unwrap();
        assert_eq!(chosen[..3], [Some((1, 6)), Some((2, 1)), Some((3, 3))]);
        assert_eq!(chosen[3..], [None; 9]);
    }

    #[test]
    fn rejects_a_host_without_a_needed_global_or_too_old() {
        assert!(offered(&NEEDED[..2]).choose().is_err());
        let mut old = NEEDED;
        old[0].1 = 3;
        assert!(offered(&old).choose().is_err());
    }
}
