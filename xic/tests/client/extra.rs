//! The protocols of everyday apps: their events, and what a test asks.

use wire::codec::Args;
use wire::proto::{
    Iface, wl_data_device_manager, wp_commit_timer_v1, wp_commit_timing_manager_v1,
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1, wp_fifo_manager_v1, wp_fifo_v1,
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1, wp_presentation,
    wp_presentation_feedback, wp_tearing_control_manager_v1, wp_viewport, wp_viewporter,
    xdg_activation_token_v1, xdg_activation_v1,
    zwp_primary_selection_device_manager_v1 as primary_manager,
    zwp_primary_selection_device_v1 as primary_device,
    zwp_primary_selection_offer_v1 as primary_offer,
    zwp_primary_selection_source_v1 as primary_source, zxdg_exported_v1, zxdg_exported_v2,
};

use super::{Seen, Shell, TestClient};

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::ZwlrLayerSurfaceV1 => super::layer::parse(object, opcode, args),
        Iface::XicShellV1 => super::ipc::parse(opcode, args),
        Iface::ZwlrOutputManagerV1
        | Iface::ZwlrOutputHeadV1
        | Iface::ZwlrOutputModeV1
        | Iface::ZwlrOutputConfigurationV1 => super::outputs::parse(iface, object, opcode, args),
        Iface::ZwlrOutputPowerV1 => super::power::parse(object, opcode, args),
        Iface::ExtIdleNotificationV1 => super::idle::parse(object, opcode, args),
        Iface::ExtSessionLockV1 | Iface::ExtSessionLockSurfaceV1 => {
            super::lock::parse(iface, object, opcode, args)
        }
        Iface::ZwpPrimarySelectionDeviceV1 => {
            Some(match primary_device::Event::parse(opcode, args).unwrap() {
                primary_device::Event::DataOffer { offer } => {
                    Seen::Introduced(offer, Iface::ZwpPrimarySelectionOfferV1)
                }
                primary_device::Event::Selection { id } => Seen::Primary(id),
            })
        }
        Iface::ZwpPrimarySelectionOfferV1 => {
            let primary_offer::Event::Offer { mime_type } =
                primary_offer::Event::parse(opcode, args).unwrap();
            Some(Seen::Offered {
                offer: object,
                kind: mime_type.to_owned(),
            })
        }
        Iface::ZwpPrimarySelectionSourceV1 => {
            match primary_source::Event::parse(opcode, args).unwrap() {
                primary_source::Event::Cancelled => Some(Seen::Cancelled(object)),
                primary_source::Event::Send { .. } => None,
            }
        }
        Iface::ZwpLockedPointerV1
        | Iface::ZwpConfinedPointerV1
        | Iface::ZwpRelativePointerV1
        | Iface::ZwpKeyboardShortcutsInhibitorV1 => {
            super::holds::parse(iface, object, opcode, args)
        }
        _ => timing(iface, object, opcode, args),
    }
}

fn timing(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::WpPresentation => {
            let wp_presentation::Event::ClockId { clk_id } =
                wp_presentation::Event::parse(opcode, args).unwrap();
            Some(Seen::Clock(clk_id))
        }
        Iface::WpPresentationFeedback => {
            match wp_presentation_feedback::Event::parse(opcode, args).unwrap() {
                wp_presentation_feedback::Event::Presented {
                    tv_sec_hi,
                    tv_sec_lo,
                    tv_nsec,
                    refresh,
                    ..
                } => {
                    let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                    let at = std::time::Duration::new(seconds, tv_nsec);
                    Some(Seen::Presented(object, at, refresh))
                }
                wp_presentation_feedback::Event::Discarded => Some(Seen::Discarded(object)),
                wp_presentation_feedback::Event::SyncOutput { .. } => None,
            }
        }
        Iface::WpFractionalScaleV1 => {
            let wp_fractional_scale_v1::Event::PreferredScale { scale } =
                wp_fractional_scale_v1::Event::parse(opcode, args).unwrap();
            Some(Seen::Scale(scale))
        }
        Iface::ZxdgExportedV1 => {
            let zxdg_exported_v1::Event::Handle { handle } =
                zxdg_exported_v1::Event::parse(opcode, args).unwrap();
            Some(Seen::Handle(handle.to_owned()))
        }
        Iface::ZxdgExportedV2 => {
            let zxdg_exported_v2::Event::Handle { handle } =
                zxdg_exported_v2::Event::parse(opcode, args).unwrap();
            Some(Seen::Handle(handle.to_owned()))
        }
        Iface::ZxdgImportedV1 | Iface::ZxdgImportedV2 => Some(Seen::ForeignGone(object)),
        Iface::XdgActivationTokenV1 => {
            let xdg_activation_token_v1::Event::Done { token } =
                xdg_activation_token_v1::Event::parse(opcode, args).unwrap();
            Some(Seen::Token(token.to_owned()))
        }
        // Only what keeps the copies goes by it (`tests/copies_binary.rs`).
        Iface::XicCopiesV1 => {
            wire::proto::xic_copies_v1::Event::parse(opcode, args).unwrap();
            None
        }
        other => panic!("event from {}", other.name()),
    }
}

impl TestClient {
    pub fn bound(&mut self, interface: &str) -> u32 {
        let (name, version) = self.global(interface).expect(interface);
        self.bind(name, interface, version)
    }

    /// The primary selection's manager and a device.
    pub fn primary(&mut self, s: Shell) -> [u32; 2] {
        let manager = self.bound("zwp_primary_selection_device_manager_v1");
        let device = self.new_object(Iface::ZwpPrimarySelectionDeviceV1);
        self.send(|out| primary_manager::req::get_device(out, manager, device, s.seat));
        [manager, device]
    }

    pub fn primary_source(&mut self, manager: u32, kind: &str) -> u32 {
        let id = self.new_object(Iface::ZwpPrimarySelectionSourceV1);
        self.send(|out| {
            primary_manager::req::create_source(out, manager, id)?;
            primary_source::req::offer(out, id, kind)
        });
        id
    }

    pub fn viewport(&mut self, viewporter: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpViewport);
        self.send(|out| wp_viewporter::req::get_viewport(out, viewporter, id, surface));
        id
    }

    /// The crop, in whole buffer units.
    pub fn crop(&mut self, viewport: u32, [x, y, w, h]: [i32; 4]) {
        let fixed = |v: i32| wire::codec::Fixed(v * 256);
        self.send(|out| {
            wp_viewport::req::set_source(out, viewport, fixed(x), fixed(y), fixed(w), fixed(h))
        });
    }

    pub fn fraction(&mut self, manager: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpFractionalScaleV1);
        self.send(|out| {
            wp_fractional_scale_manager_v1::req::get_fractional_scale(out, manager, id, surface)
        });
        id
    }

    pub fn feedback(&mut self, presentation: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpPresentationFeedback);
        self.send(|out| wp_presentation::req::feedback(out, presentation, surface, id));
        id
    }

    pub fn fifo(&mut self, manager: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpFifoV1);
        self.send(|out| wp_fifo_manager_v1::req::get_fifo(out, manager, id, surface));
        id
    }

    /// The next commit sets a barrier, and with `wait` waits for the one
    /// before.
    pub fn barrier(&mut self, fifo: u32, wait: bool) {
        self.send(|out| {
            if wait {
                wp_fifo_v1::req::wait_barrier(out, fifo)?;
            }
            wp_fifo_v1::req::set_barrier(out, fifo)
        });
    }

    pub fn timer(&mut self, manager: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpCommitTimerV1);
        self.send(|out| wp_commit_timing_manager_v1::req::get_timer(out, manager, id, surface));
        id
    }

    /// The next commit is not to be shown before `time`.
    pub fn timestamp(&mut self, timer: u32, time: std::time::Duration) {
        let (seconds, nanoseconds) = (time.as_secs(), time.subsec_nanos());
        self.send(|out| {
            let high = (seconds >> 32) as u32;
            wp_commit_timer_v1::req::set_timestamp(out, timer, high, seconds as u32, nanoseconds)
        });
    }

    pub fn tearing(&mut self, manager: u32, surface: u32) -> u32 {
        let id = self.new_object(Iface::WpTearingControlV1);
        self.send(|out| {
            wp_tearing_control_manager_v1::req::get_tearing_control(out, manager, id, surface)
        });
        id
    }

    /// Asks for an activation token naming `serial`; returns the request.
    pub fn ask_token(&mut self, activation: u32, seat: u32, serial: u32) -> u32 {
        let id = self.new_object(Iface::XdgActivationTokenV1);
        self.send(|out| {
            xdg_activation_v1::req::get_activation_token(out, activation, id)?;
            xdg_activation_token_v1::req::set_serial(out, id, serial, seat)?;
            xdg_activation_token_v1::req::commit(out, id)
        });
        id
    }

    pub fn token(&self) -> String {
        let found = self.seen.iter().rev().find_map(|e| match e {
            Seen::Token(token) => Some(token.clone()),
            _ => None,
        });
        found.expect("a token")
    }

    pub fn activate(&mut self, activation: u32, token: &str, surface: u32) {
        self.send(|out| xdg_activation_v1::req::activate(out, activation, token, surface));
    }

    pub fn shape_device(&mut self, pointer: u32) -> u32 {
        let manager = self.bound("wp_cursor_shape_manager_v1");
        let id = self.new_object(Iface::WpCursorShapeDeviceV1);
        self.send(|out| wp_cursor_shape_manager_v1::req::get_pointer(out, manager, id, pointer));
        id
    }

    pub fn set_shape(&mut self, device: u32, serial: u32, shape: u32) {
        self.send(|out| wp_cursor_shape_device_v1::req::set_shape(out, device, serial, shape));
    }

    /// A source for a drag, offering `kind` for copying and moving.
    pub fn drag_source(&mut self, manager: u32, kind: &str) -> u32 {
        let id = self.source(manager, &[kind]);
        let both =
            wl_data_device_manager::dnd_action::COPY | wl_data_device_manager::dnd_action::MOVE;
        self.send(|out| wire::proto::wl_data_source::req::set_actions(out, id, both));
        id
    }
}
