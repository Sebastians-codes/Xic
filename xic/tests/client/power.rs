//! The test client switching displays off and on.

use wire::codec::Args;
use wire::proto::{Iface, zwlr_output_power_manager_v1 as manager, zwlr_output_power_v1 as power};

use super::{Seen, TestClient};

/// On or off as a `Hold`, a control that is no use any more as a `HeadGone`.
pub fn parse(object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    Some(match power::Event::parse(opcode, args).unwrap() {
        power::Event::Mode { mode } => Seen::Hold(object, mode == power::mode::ON),
        power::Event::Failed => Seen::HeadGone(object),
    })
}

impl TestClient {
    pub fn output_power(&mut self, output: u32) -> u32 {
        let from = self.bound("zwlr_output_power_manager_v1");
        let id = self.new_object(Iface::ZwlrOutputPowerV1);
        self.send(|out| manager::req::get_output_power(out, from, id, output));
        id
    }

    pub fn switch(&mut self, control: u32, on: bool) {
        self.send(|out| power::req::set_mode(out, control, u32::from(on)));
    }
}
