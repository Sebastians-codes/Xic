//! The test client waiting for the user to be idle.

use wire::codec::Args;
use wire::proto::{
    Iface, ext_idle_notification_v1 as notification, ext_idle_notifier_v1 as notifier,
    zwp_idle_inhibit_manager_v1 as inhibits, zwp_idle_inhibitor_v1 as inhibitor,
};

use super::{Seen, TestClient};

pub fn parse(object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    Some(match notification::Event::parse(opcode, args).unwrap() {
        notification::Event::Idled => Seen::Hold(object, true),
        notification::Event::Resumed => Seen::Hold(object, false),
    })
}

impl TestClient {
    /// A notification after `millis`; with `input_only`, deaf to inhibitors.
    pub fn idle_after(&mut self, seat: u32, millis: u32, input_only: bool) -> u32 {
        let manager = self.bound("ext_idle_notifier_v1");
        let id = self.new_object(Iface::ExtIdleNotificationV1);
        self.send(|out| match input_only {
            true => notifier::req::get_input_idle_notification(out, manager, id, millis, seat),
            false => notifier::req::get_idle_notification(out, manager, id, millis, seat),
        });
        id
    }

    pub fn inhibit_idling(&mut self, surface: u32) -> u32 {
        let manager = self.bound("zwp_idle_inhibit_manager_v1");
        let id = self.new_object(Iface::ZwpIdleInhibitorV1);
        self.send(|out| inhibits::req::create_inhibitor(out, manager, id, surface));
        id
    }

    pub fn allow_idling(&mut self, held: u32) {
        self.send(|out| inhibitor::req::destroy(out, held));
    }
}
