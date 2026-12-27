//! The test client's windows, and the headless screen they appear on.

use layout::Size;
use wire::proto::zxdg_decoration_manager_v1;
use wire::proto::{Iface, wl_seat, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

use super::{Graphics, Seen, TestClient};

/// The height of a lone row on the 2560x1600 screen.
pub const HEIGHT: i32 = 1592;

/// A headless server with one monitor.
pub fn screen() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let size = Size { w: 2560, h: 1600 };
    server.input(Input::Backend(Event::Resized(size)));
    server
}

/// Everything bound that windows need.
#[derive(Clone, Copy)]
pub struct Shell {
    pub graphics: Graphics,
    pub base: u32,
    pub decorations: u32,
    pub seat: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub surface: u32,
    pub xdg: u32,
    pub toplevel: u32,
}

impl TestClient {
    pub fn shell(&mut self) -> Shell {
        let graphics = self.graphics();
        let mut bind = |name: &str| {
            let (global, version) = self.global(name).expect(name);
            self.bind(global, name, version)
        };
        Shell {
            graphics,
            base: bind("xdg_wm_base"),
            decorations: bind("zxdg_decoration_manager_v1"),
            seat: bind("wl_seat"),
        }
    }

    pub fn xdg_surface(&mut self, s: Shell, surface: u32) -> u32 {
        let id = self.new_object(Iface::XdgSurface);
        self.send(|out| xdg_wm_base::req::get_xdg_surface(out, s.base, id, surface));
        id
    }

    /// A toplevel before its initial commit.
    pub fn unmapped(&mut self, s: Shell) -> Window {
        let surface = self.surface(s.graphics);
        let xdg = self.xdg_surface(s, surface);
        let toplevel = self.new_object(Iface::XdgToplevel);
        self.send(|out| xdg_surface::req::get_toplevel(out, xdg, toplevel));
        Window {
            surface,
            xdg,
            toplevel,
        }
    }

    /// The object that leaves a window's titlebar to xic, until it is asked
    /// for something else.
    pub fn decorated(&mut self, s: Shell, window: Window) -> u32 {
        let id = self.new_object(Iface::ZxdgToplevelDecorationV1);
        let (manager, toplevel) = (s.decorations, window.toplevel);
        self.send(|out| {
            zxdg_decoration_manager_v1::req::get_toplevel_decoration(out, manager, id, toplevel)
        });
        id
    }

    /// The serial of the latest configure of this `xdg_surface`.
    pub fn serial(&self, xdg: u32) -> u32 {
        let found = self.seen.iter().rev().find_map(|s| match s {
            Seen::Configured { object, serial } if *object == xdg => Some(*serial),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("no configure: {:?}", self.seen))
    }

    pub fn acknowledge(&mut self, xdg: u32) {
        let serial = self.serial(xdg);
        self.send(|out| xdg_surface::req::ack_configure(out, xdg, serial));
    }

    /// The whole dance: initial commit, ack, attach and commit. Its titlebar,
    /// where windows have one, it draws itself.
    pub fn open_window(&mut self, server: &mut EventLoop, s: Shell) -> Window {
        let window = self.unmapped(s);
        self.map(server, s, window);
        window
    }

    pub fn map(&mut self, server: &mut EventLoop, s: Shell, window: Window) {
        self.commit(window.surface);
        self.pump(server);
        self.acknowledge(window.xdg);
        let buffer = self.buffer(s.graphics);
        self.attach(window.surface, Some(buffer));
        self.commit(window.surface);
        self.pump(server);
    }

    /// The latest size and states told to a toplevel.
    pub fn told(&self, window: Window) -> ((i32, i32), Vec<u32>) {
        let found = self.seen.iter().rev().find_map(|s| match s {
            Seen::Shape {
                object,
                size,
                states,
            } if *object == window.toplevel => Some((*size, states.clone())),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("never told: {:?}", self.seen))
    }

    pub fn has_state(&self, window: Window, state: u32) -> bool {
        self.told(window).1.contains(&state)
    }

    pub fn keyboard(&mut self, s: Shell) -> u32 {
        let id = self.new_object(Iface::WlKeyboard);
        self.send(|out| wl_seat::req::get_keyboard(out, s.seat, id));
        id
    }

    /// A positioner for a popup `size` large that grows down and right from
    /// the middle of a rectangle of its parent.
    pub fn positioner(&mut self, s: Shell, (w, h): (i32, i32), [x, y, rw, rh]: [i32; 4]) -> u32 {
        let id = self.new_object(Iface::XdgPositioner);
        self.send(|out| {
            xdg_wm_base::req::create_positioner(out, s.base, id)?;
            xdg_positioner::req::set_size(out, id, w, h)?;
            xdg_positioner::req::set_anchor_rect(out, id, x, y, rw, rh)?;
            xdg_positioner::req::set_gravity(out, id, xdg_positioner::gravity::BOTTOM_RIGHT)
        });
        id
    }

    pub fn destroy_toplevel(&mut self, window: Window) {
        self.send(|out| xdg_toplevel::req::destroy(out, window.toplevel));
    }
}
