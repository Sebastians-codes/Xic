//! The test client's layer surfaces.

use wire::codec::Args;
use wire::proto::{Iface, zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layered};

use super::{Seen, TestClient};

pub fn parse(object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    Some(match layered::Event::parse(opcode, args).unwrap() {
        layered::Event::Configure {
            serial,
            width,
            height,
        } => Seen::Cover {
            object,
            serial,
            size: (width as i32, height as i32),
        },
        layered::Event::Closed => Seen::NotLocked(object),
    })
}

impl TestClient {
    pub fn layer_surface(&mut self, shell_id: u32, surface: u32, layer: u32) -> u32 {
        self.named_layer_surface(shell_id, surface, layer, "test")
    }

    pub fn named_layer_surface(
        &mut self,
        shell_id: u32,
        surface: u32,
        layer: u32,
        namespace: &str,
    ) -> u32 {
        let id = self.new_object(Iface::ZwlrLayerSurfaceV1);
        self.send(|out| {
            shell::req::get_layer_surface(out, shell_id, id, surface, None, layer, namespace)
        });
        id
    }

    pub fn anchor(&mut self, layered_id: u32, edges: u32, (w, h): (u32, u32)) {
        self.send(|out| {
            layered::req::set_anchor(out, layered_id, edges)?;
            layered::req::set_size(out, layered_id, w, h)
        });
    }

    pub fn zone(&mut self, layered_id: u32, zone: i32) {
        self.send(|out| layered::req::set_exclusive_zone(out, layered_id, zone));
    }

    pub fn interactivity(&mut self, layered_id: u32, wanted: u32) {
        self.send(|out| layered::req::set_keyboard_interactivity(out, layered_id, wanted));
    }

    pub fn layer(&mut self, layered_id: u32, layer: u32) {
        self.send(|out| layered::req::set_layer(out, layered_id, layer));
    }

    pub fn ack_layer(&mut self, layered_id: u32, serial: u32) {
        self.send(|out| layered::req::ack_configure(out, layered_id, serial));
    }
}
