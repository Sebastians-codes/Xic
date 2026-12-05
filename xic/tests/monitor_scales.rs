//! Output management and scales over two headless monitors: a head for each,
//! which comes and goes with it, and what scaling one of them moves.

mod client;

use client::{Seen, TestClient};
use layout::{MonitorId, Point, Size};
use wire::codec::Fixed;
use wire::proto::{
    Iface, zwlr_output_configuration_head_v1 as chosen,
    zwlr_output_configuration_v1 as configuration, zwlr_output_manager_v1 as manager,
};
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const LEFT: Size = Size { w: 1000, h: 600 };
const RIGHT: Size = Size { w: 600, h: 300 };

fn beside() -> Plug {
    let (make, model, serial) = config::ASUS;
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: RIGHT,
        origin: Point { x: LEFT.w, y: 0 },
        scale: 120,
        refresh: 144_000,
    }
}

struct Tool {
    server: EventLoop,
    c: TestClient,
    id: u32,
    serial: u32,
    /// The heads of the panel and of the one beside it.
    heads: [u32; 2],
}

impl Tool {
    /// What it heard of its heads and judgements since last asked.
    fn heard(&mut self) -> Vec<Seen> {
        self.c.roundtrip(&mut self.server);
        let all = std::mem::take(&mut self.c.seen);
        for seen in &all {
            if let Seen::Arranged(serial) = seen {
                self.serial = *serial;
            }
        }
        let told = |s: &Seen| {
            matches!(
                s,
                Seen::Head(..) | Seen::HeadGone(_) | Seen::Judged(_) | Seen::Arranged(_)
            )
        };
        all.into_iter().filter(told).collect()
    }

    /// A configuration naming each of `heads`, with a scale for those that
    /// are to change; what came of applying it.
    fn apply(&mut self, heads: &[(u32, Option<i32>)]) -> Vec<Seen> {
        self.ask(heads);
        self.heard()
    }

    /// Asks for it only.
    fn ask(&mut self, heads: &[(u32, Option<i32>)]) {
        let made = self.c.new_object(Iface::ZwlrOutputConfigurationV1);
        let (id, serial) = (self.id, self.serial);
        self.c
            .send(|out| manager::req::create_configuration(out, id, made, serial));
        for &(of, scale) in heads {
            let head = self.c.new_object(Iface::ZwlrOutputConfigurationHeadV1);
            self.c
                .send(|out| configuration::req::enable_head(out, made, head, of));
            if let Some(scale) = scale {
                self.c
                    .send(|out| chosen::req::set_scale(out, head, Fixed(scale)));
            }
        }
        self.c.apply(made);
    }

    fn refused(mut self, heads: &[(u32, Option<i32>)]) -> Option<u32> {
        self.ask(heads);
        self.c.pump(&mut self.server);
        self.c.error().map(|(_, code)| code)
    }

    fn scales(&self) -> Vec<u32> {
        self.server
            .desktop()
            .monitors()
            .map(|m| m.scale())
            .collect()
    }

    fn origins(&self) -> Vec<i32> {
        let monitors = self.server.desktop().monitors();
        monitors.map(|m| m.origin().x).collect()
    }
}

fn head_named(seen: &[Seen], connector: &str) -> u32 {
    let found = seen.iter().find_map(|s| match s {
        Seen::Head(head, "name", name) if name == connector => Some(*head),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no head {connector}: {seen:?}"))
}

fn tool() -> Tool {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    server.plug_monitor(beside());
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let id = c.bound("zwlr_output_manager_v1");
    let mut t = Tool {
        server,
        c,
        id,
        serial: 0,
        heads: [0; 2],
    };
    let all = t.heard();
    t.heads = [head_named(&all, "nested"), head_named(&all, "HDMI-A-1")];
    t
}

fn said(head: u32, what: &'static str, value: &str) -> Seen {
    Seen::Head(head, what, value.into())
}

#[test]
fn each_monitor_has_a_head_and_one_scaled_leaves_the_other_as_it_is() {
    let mut t = tool();
    let [panel, other] = t.heads;
    let after = t.apply(&[(panel, None), (other, Some(384))]);
    assert_eq!(after[0], Seen::Judged("succeeded"));
    assert!(after.contains(&said(other, "scale", "384")), "{after:?}");
    assert!(
        !after
            .iter()
            .any(|s| matches!(s, Seen::Head(h, ..) if *h == panel))
    );
    assert_eq!(t.scales(), [120, 180]);
    assert_eq!(t.origins(), [0, 1000]);
}

#[test]
fn the_monitor_right_of_a_scaled_one_follows_its_edge_and_back() {
    let mut t = tool();
    let [panel, other] = t.heads;
    let after = t.apply(&[(panel, Some(320)), (other, None)]);
    assert_eq!(t.scales(), [150, 120]);
    assert_eq!(t.origins(), [0, 800], "no gap to cross");
    assert!(
        after.contains(&said(other, "position", "800,0")),
        "{after:?}"
    );
    t.apply(&[(panel, Some(256)), (other, None)]);
    assert_eq!(t.origins(), [0, 1000]);
}

#[test]
fn a_monitor_that_goes_takes_its_head_and_comes_back_with_its_scale() {
    let mut t = tool();
    let [panel, other] = t.heads;
    t.apply(&[(panel, None), (other, Some(512))]);
    t.server.input(Input::Unplug(1));
    let after = t.heard();
    assert!(after.contains(&Seen::HeadGone(other)), "{after:?}");
    t.server.plug_monitor(beside());
    let after = t.heard();
    let again = head_named(&after, "HDMI-A-1");
    assert!(after.contains(&said(again, "scale", "512")), "{after:?}");
    assert_eq!(t.scales(), [120, 240]);
    assert_eq!(
        t.apply(&[(panel, None), (again, None)])[0],
        Seen::Judged("succeeded")
    );
}

fn set(t: &mut Tool, value: &str) {
    t.server.input(Input::Set {
        key: "scale".into(),
        value: value.into(),
    });
}

#[test]
fn the_scale_setting_scales_the_monitors_with_none_of_their_own() {
    let mut t = tool();
    set(&mut t, "1.5");
    assert_eq!(t.scales(), [180, 180]);
    assert_eq!(t.origins(), [0, 667]);
    t.server.input(Input::Unplug(1));
    t.server.plug_monitor(beside());
    assert_eq!(t.scales(), [180, 180]);
}

#[test]
fn a_scale_named_for_a_connector_stays_through_one_for_every_monitor() {
    let mut t = tool();
    set(&mut t, "HDMI-A-1 2");
    assert_eq!(t.scales(), [120, 240]);
    set(&mut t, "1.5");
    assert_eq!(t.scales(), [180, 240]);
    t.server.input(Input::Unplug(1));
    t.server.plug_monitor(beside());
    assert_eq!(t.scales(), [180, 240]);
    // The list says what was chosen for every monitor.
    assert!(t.server.desktop().settings().contains("scale 1.5 "));
}

#[test]
fn a_monitor_moved_to_another_port_keeps_its_own_scale() {
    let mut t = tool();
    set(&mut t, "HDMI-A-1 2");
    t.server.input(Input::Unplug(1));
    let mut moved = beside();
    moved.connector = "DP-3".to_owned();
    t.server.plug_monitor(moved);
    assert_eq!(t.scales(), [120, 240]);
}

/// A tool says of every head what it is to be, changed or not: what is not
/// changed is no choice of the user's.
#[test]
fn a_scale_asked_to_stay_as_it_is_is_not_the_monitors_own() {
    let mut t = tool();
    let [panel, other] = t.heads;
    t.apply(&[(panel, Some(256)), (other, Some(512))]);
    set(&mut t, "1.5");
    assert_eq!(t.scales(), [180, 240]);
}

#[test]
fn the_setting_says_which_connector_there_is_none_of() {
    let mut t = tool();
    let refused = t.server.desktop().read_setting("scale", "DP-9 2");
    assert!(refused.is_err_and(|why| why.contains("no monitor on \"DP-9\"")));
    set(&mut t, "DP-9 2");
    assert_eq!(t.scales(), [120, 120]);
}

#[test]
fn a_configuration_leaving_a_monitor_out_is_a_protocol_error() {
    let t = tool();
    let panel = t.heads[0];
    let code = t.refused(&[(panel, Some(512))]);
    assert_eq!(code, Some(configuration::error::UNCONFIGURED_HEAD));
}

#[test]
fn a_head_chosen_for_twice_is_a_protocol_error() {
    let t = tool();
    let panel = t.heads[0];
    let code = t.refused(&[(panel, None), (panel, None)]);
    assert_eq!(code, Some(configuration::error::ALREADY_CONFIGURED_HEAD));
}
