//! The test client as a tool that arranges monitors.

use wire::codec::{Args, Fixed};
use wire::proto::{
    Iface, zwlr_output_configuration_head_v1 as chosen, zwlr_output_configuration_v1 as config,
    zwlr_output_head_v1 as head, zwlr_output_manager_v1 as manager, zwlr_output_mode_v1 as mode,
};

use super::{Seen, TestClient};

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::ZwlrOutputManagerV1 => Some(match manager::Event::parse(opcode, args).unwrap() {
            manager::Event::Head { head } => Seen::Introduced(head, Iface::ZwlrOutputHeadV1),
            manager::Event::Done { serial } => Seen::Arranged(serial),
            manager::Event::Finished => Seen::Finished(object),
        }),
        Iface::ZwlrOutputHeadV1 => Some(match head::Event::parse(opcode, args).unwrap() {
            head::Event::Name { name } => Seen::Head(object, "name", name.to_owned()),
            head::Event::Mode { mode } => Seen::Introduced(mode, Iface::ZwlrOutputModeV1),
            head::Event::CurrentMode { mode } => Seen::CurrentMode(mode),
            head::Event::Enabled { enabled } => Seen::Head(object, "enabled", enabled.to_string()),
            head::Event::Position { x, y } => Seen::Head(object, "position", format!("{x},{y}")),
            head::Event::Transform { transform } => {
                Seen::Head(object, "transform", transform.to_string())
            }
            head::Event::Scale { scale } => Seen::Head(object, "scale", scale.0.to_string()),
            head::Event::Finished => Seen::HeadGone(object),
            _ => return None,
        }),
        Iface::ZwlrOutputModeV1 => Some(match mode::Event::parse(opcode, args).unwrap() {
            mode::Event::Size { width, height } => Seen::ModeSize(object, (width, height)),
            mode::Event::Finished => Seen::Finished(object),
            _ => return None,
        }),
        Iface::ZwlrOutputConfigurationV1 => Some(Seen::Judged(
            match config::Event::parse(opcode, args).unwrap() {
                config::Event::Succeeded => "succeeded",
                config::Event::Failed => "failed",
                config::Event::Cancelled => "cancelled",
            },
        )),
        _ => None,
    }
}

impl TestClient {
    /// A configuration made for `serial` that enables `head`: its id and the
    /// head's.
    pub fn configure_head(&mut self, outputs: u32, serial: u32, of: u32) -> (u32, u32) {
        let made = self.new_object(Iface::ZwlrOutputConfigurationV1);
        self.send(|out| manager::req::create_configuration(out, outputs, made, serial));
        let head = self.new_object(Iface::ZwlrOutputConfigurationHeadV1);
        self.send(|out| config::req::enable_head(out, made, head, of));
        (made, head)
    }

    pub fn set_head_scale(&mut self, head: u32, value: i32) {
        self.send(|out| chosen::req::set_scale(out, head, Fixed(value)));
    }

    pub fn apply(&mut self, made: u32) {
        self.send(|out| config::req::apply(out, made));
    }

    pub fn release_mode(&mut self, of: u32) {
        self.send(|out| mode::req::release(out, of));
    }
}
