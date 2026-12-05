//! A client of a server that offers dmabufs, as a renderer's would.
#![allow(dead_code)] // each test crate uses its own part

use std::os::fd::OwnedFd;

use wire::proto::{Iface, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};
use xic::backend::drm_node::DrmNode;
use xic::event_loop::EventLoop;
use xic::server::Settings;
use xic::surface::dmabuf::{ARGB, Offered, XRGB};

use crate::client::{Graphics, TestClient, pool_file};

pub const TILED: u64 = 0x0300_0000_0000_0010;
pub const NODE: DrmNode = DrmNode {
    major: 226,
    minor: 129,
};

pub fn offered() -> Vec<Offered> {
    let offered = |fourcc, modifier, planes| Offered {
        fourcc,
        modifier,
        planes,
        drawable: false,
    };
    vec![offered(XRGB, 0, 1), offered(ARGB, TILED, 1)]
}

pub struct Sharing {
    pub server: EventLoop,
    pub client: TestClient,
    pub graphics: Graphics,
    pub dmabuf: u32,
}

pub fn sharing(version: u32) -> Sharing {
    let mut server = EventLoop::headless(Settings::default());
    server.offer_dmabuf(NODE, offered());
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let graphics = client.graphics();
    let (name, _) = client.global("zwp_linux_dmabuf_v1").expect("offered");
    let dmabuf = client.bind(name, "zwp_linux_dmabuf_v1", version);
    client.roundtrip(&mut server);
    Sharing {
        server,
        client,
        graphics,
        dmabuf,
    }
}

impl Sharing {
    pub fn params(&mut self) -> u32 {
        let params = self.client.new_object(Iface::ZwpLinuxBufferParamsV1);
        let dmabuf = self.dmabuf;
        self.client
            .send(|out| zwp_linux_dmabuf_v1::req::create_params(out, dmabuf, params));
        params
    }

    pub fn add(&mut self, params: u32, index: u32, stride: u32, modifier: u64) {
        self.plane(params, index, pool_file(1024), stride, modifier);
    }

    pub fn plane(&mut self, params: u32, index: u32, fd: OwnedFd, stride: u32, modifier: u64) {
        let (high, low) = ((modifier >> 32) as u32, modifier as u32);
        self.client.send(|out| {
            zwp_linux_buffer_params_v1::req::add(out, params, fd, index, 0, stride, high, low)
        });
    }

    pub fn immediately(&mut self, params: u32, size: (i32, i32), format: u32, flags: u32) -> u32 {
        let buffer = self.client.new_object(Iface::WlBuffer);
        self.client.send(|out| {
            zwp_linux_buffer_params_v1::req::create_immed(
                out, params, buffer, size.0, size.1, format, flags,
            )
        });
        buffer
    }

    pub fn roundtrip(&mut self) {
        self.client.roundtrip(&mut self.server);
    }

    pub fn refused_with(mut self, code: u32) {
        self.client.pump(&mut self.server);
        let error = self.client.error().map(|(_, code)| code);
        assert_eq!(error, Some(code), "{:?}", self.client.seen);
    }
}
