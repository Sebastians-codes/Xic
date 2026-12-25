//! Giving a clip to another program: dragged onto its window, or copied.

use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};

use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{self, ExtDataControlDeviceV1};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::ExtDataControlOfferV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{self, ExtDataControlSourceV1};

use super::*;

const URIS: &str = "text/uri-list";
const ICON: (u32, u32) = (160, 100);

/// A clip under way: where it is, and the picture at the pointer.
pub struct Dragged {
    source: WlDataSource,
    icon: Option<(WlSurface, ShmBuffers)>,
    /// Not let go of yet.
    pub held: bool,
}

impl std::ops::Drop for Dragged {
    fn drop(&mut self) {
        self.source.destroy();
        if let Some((surface, _)) = &self.icon {
            surface.destroy();
        }
    }
}

/// A clip on the clipboard, until something else is.
pub struct Copied {
    pub path: PathBuf,
    device: ExtDataControlDeviceV1,
    source: ExtDataControlSourceV1,
}

impl std::ops::Drop for Copied {
    fn drop(&mut self) {
        self.source.destroy();
        self.device.destroy();
    }
}

/// Writes the link into `fd`. One short line into an empty pipe: whoever does
/// not read it must not hold the shell up.
fn hand_over(uri: &str, fd: OwnedFd) {
    // SAFETY: sets a flag of a descriptor we were just given.
    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let _ = std::fs::File::from(fd).write_all(format!("{uri}\r\n").as_bytes());
}

/// `path` as a link other programs open.
pub fn uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => uri.push(b as char),
            _ => uri += &format!("%{b:02X}"),
        }
    }
    uri
}

impl AppState {
    /// The pointer takes `path` along until the button is let go. xlip is out
    /// of the way of what it is to be dropped on until then.
    pub(super) fn drag_out(&mut self, path: &Path, still: Option<Pixels>, qh: &QueueHandle<AppState>) -> bool {
        let (Some(manager), Some(seat)) = (&self.xlip.manager, &self.seat) else { return false };
        let device = self.xlip.device.get_or_insert_with(|| manager.get_data_device(seat, qh, ())).clone();
        let source = manager.create_data_source(qh, uri(path));
        source.offer(URIS.into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        let Some(origin) = self.xlip.panel.as_ref().and_then(|p| self.outs[p.out].drop(Kind::Xlip).surf.surface.clone()) else {
            source.destroy();
            return false;
        };
        let icon = still.and_then(|px| self.drag_icon(&px, qh));
        device.start_drag(Some(&source), &origin, icon.as_ref().map(|i| &i.0), self.press_serial);
        if let Some((surface, buffers)) = &icon {
            surface.attach(Some(buffers.buffer(0)), 0, 0);
            surface.damage_buffer(0, 0, ICON.0 as i32, ICON.1 as i32);
            surface.commit();
        }
        self.xlip.dragged = Some(Dragged { source, icon, held: true });
        self.dirty_xlip();
        true
    }

    /// Puts `path` on the clipboard, whoever has the keyboard: a long copy may
    /// be done once the user works elsewhere. False where that cannot be.
    pub(super) fn offer_file(&mut self, path: &Path) -> bool {
        let (Some(qh), Some(manager), Some(seat)) = (self.qh.clone(), &self.xlip.clipboard, &self.seat) else { return false };
        let source = manager.create_data_source(&qh, uri(path));
        source.offer(URIS.into());
        let device = manager.get_data_device(seat, &qh, ());
        device.set_selection(Some(&source));
        self.xlip.copied = Some(Copied { path: path.into(), device, source });
        true
    }

    fn drag_icon(&self, px: &[u32], qh: &QueueHandle<AppState>) -> Option<(WlSurface, ShmBuffers)> {
        // Of no monitor: nobody waits for its buffer to come back.
        let id = sid(1 << 20, Kind::Xlip);
        let mut buffers = ShmBuffers::alloc_n(self.shm.as_ref()?, ICON.0, ICON.1, qh, id, 1, true).ok()?;
        let mut view = buffers.view(0);
        view.fill(0);
        view.blit_cover(Rect::new(0, 0, ICON.0, ICON.1), 10.0, px, STILL.0, STILL.1, 0.0, 1.0, None);
        Some((self.comp.as_ref()?.create_surface(qh, id), buffers))
    }
}

impl Dispatch<WlDataSource, String> for AppState {
    fn event(state: &mut Self, source: &WlDataSource, event: wl_data_source::Event, uri: &String, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd, .. } => hand_over(uri, fd),
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                if state.xlip.dragged.as_ref().is_some_and(|d| d.source == *source) {
                    state.xlip.dragged = None;
                }
            }
            // The picture goes as it is let go; the source once it was read.
            wl_data_source::Event::DndDropPerformed => {
                let Some(dragged) = state.xlip.dragged.as_mut() else { return };
                dragged.held = false;
                if let Some((surface, _)) = dragged.icon.take() {
                    surface.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, String> for AppState {
    fn event(state: &mut Self, source: &ExtDataControlSourceV1, event: ext_data_control_source_v1::Event, uri: &String, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_data_control_source_v1::Event::Send { fd, .. } => hand_over(uri, fd),
            // Something else was copied.
            ext_data_control_source_v1::Event::Cancelled if state.xlip.copied.as_ref().is_some_and(|c| c.source == *source) => state.xlip.copied = None,
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for AppState {
    fn event(_: &mut Self, _: &ExtDataControlDeviceV1, event: ext_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // What others copy is none of our business: each offer goes at once.
        match event {
            ext_data_control_device_v1::Event::Selection { id: Some(offer) } | ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(AppState, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for AppState {
    fn event(_: &mut Self, _: &ExtDataControlOfferV1, _: <ExtDataControlOfferV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ExtDataControlManagerV1, ()> for AppState {
    fn event(_: &mut Self, _: &ExtDataControlManagerV1, _: <ExtDataControlManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDevice, ()> for AppState {
    fn event(_: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Nothing is taken in here: each offer is let go of at once.
        match event {
            wl_data_device::Event::Selection { id: Some(offer) } | wl_data_device::Event::Enter { id: Some(offer), .. } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(AppState, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for AppState {
    fn event(_: &mut Self, _: &WlDataOffer, _: <WlDataOffer as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDeviceManager, ()> for AppState {
    fn event(_: &mut Self, _: &WlDataDeviceManager, _: <WlDataDeviceManager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
