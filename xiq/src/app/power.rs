//! Screens on and off: through the compositor's own protocol where it has
//! one (`zwlr_output_power_v1`: xic), else by its command. The compositor
//! lights them again at any input, so a xiq that dies leaves none dark.

use std::process::{Command, Stdio};
use std::sync::Mutex;

use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1;
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_v1::{self, Mode, ZwlrOutputPowerV1};

use super::AppState;

#[derive(Default)]
struct Controls {
    manager: Option<ZwlrOutputPowerManagerV1>,
    /// Of which monitor, by its global's name, each is.
    each: Vec<(u32, ZwlrOutputPowerV1)>,
}

/// Shared with the thread that hears of the machine waking.
#[derive(Default)]
pub struct Power(Mutex<Controls>);

impl Power {
    fn with<R>(&self, act: impl FnOnce(&mut Controls) -> R) -> R {
        act(&mut self.0.lock().unwrap_or_else(|broken| broken.into_inner()))
    }

    /// The compositor has the protocol; `outputs` are the monitors it told
    /// of before.
    pub(crate) fn found<'a>(&self, manager: ZwlrOutputPowerManagerV1, outputs: impl Iterator<Item = (u32, &'a WlOutput)>, qh: &QueueHandle<AppState>) {
        self.with(|c| c.manager = Some(manager));
        outputs.for_each(|(name, output)| self.add(name, output, qh));
    }

    /// A monitor came.
    pub(crate) fn add(&self, name: u32, output: &WlOutput, qh: &QueueHandle<AppState>) {
        self.with(|c| {
            if let Some(manager) = &c.manager {
                c.each.push((name, manager.get_output_power(output, qh, ())));
            }
        });
    }

    /// One went.
    pub(crate) fn remove(&self, name: u32) {
        self.drop_those(|(of, _)| *of == name);
    }

    fn drop_those(&self, which: impl Fn(&(u32, ZwlrOutputPowerV1)) -> bool) {
        self.with(|c| c.each.extract_if(.., |e| which(e)).for_each(|(_, control)| control.destroy()));
    }

    /// Every screen on or off. Any thread may ask.
    pub fn screens(&self, on: bool) {
        let asked = self.with(|c| {
            let mode = if on { Mode::On } else { Mode::Off };
            c.each.iter().for_each(|(_, control)| control.set_mode(mode));
            // Sent now: the loop that would may be asleep.
            let conn = c.manager.as_ref().and_then(|m| m.backend().upgrade()).map(Connection::from_backend);
            conn.map(|conn| conn.flush()).is_some()
        });
        if !asked {
            by_command(on);
        }
    }
}

/// For a compositor without the protocol.
fn by_command(on: bool) {
    let argv: &[&str] = if std::env::var_os("NIRI_SOCKET").is_some() {
        if on { &["niri", "msg", "action", "power-on-monitors"] } else { &["niri", "msg", "action", "power-off-monitors"] }
    } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if on { &["hyprctl", "dispatch", "dpms", "on"] } else { &["hyprctl", "dispatch", "dpms", "off"] }
    } else {
        return;
    };
    let _ = Command::new(argv[0]).args(&argv[1..]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|mut c| {
        std::thread::spawn(move || c.wait());
    });
}

wayland_client::delegate_noop!(AppState: ZwlrOutputPowerManagerV1);

impl Dispatch<ZwlrOutputPowerV1, ()> for AppState {
    fn event(state: &mut Self, control: &ZwlrOutputPowerV1, ev: zwlr_output_power_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Its monitor is gone, or cannot be switched off.
        if let zwlr_output_power_v1::Event::Failed = ev {
            state.power.drop_those(|(_, c)| c == control);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use wayland_client::globals::registry_queue_init;

    use super::*;

    fn message(object: u32, opcode: u16, body: &[u8]) -> Vec<u8> {
        let word = (8 + body.len() as u32) << 16 | u32::from(opcode);
        [&object.to_ne_bytes()[..], &word.to_ne_bytes(), body].concat()
    }

    fn global(name: u32, interface: &str, version: u32) -> Vec<u8> {
        let mut text = interface.as_bytes().to_vec();
        text.resize(text.len() + 4 - text.len() % 4, 0);
        let length = interface.len() as u32 + 1;
        message(2, 0, &[&name.to_ne_bytes()[..], &length.to_ne_bytes(), &text, &version.to_ne_bytes()].concat())
    }

    /// xiq at a compositor with these globals, and its end of the socket.
    fn at(globals: &[(u32, &str)]) -> (AppState, UnixStream, Connection) {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut hello: Vec<u8> = globals.iter().flat_map(|(name, interface)| global(*name, interface, 1)).collect();
        hello.extend(message(3, 0, &[0; 4]));
        theirs.write_all(&hello).unwrap();
        let conn = Connection::from_socket(ours).unwrap();
        let (found, queue) = registry_queue_init::<AppState>(&conn).unwrap();
        let mut app = AppState::default();
        app.runner = None;
        for g in found.contents().clone_list() {
            app.on_global(found.registry(), g.name, &g.interface, g.version, &queue.handle());
        }
        conn.flush().unwrap();
        theirs.set_nonblocking(true).unwrap();
        read(&mut theirs);
        (app, theirs, conn)
    }

    /// The messages sent: whose, which and the first word of each.
    fn read(theirs: &mut UnixStream) -> Vec<(u32, u16, Option<u32>)> {
        let mut bytes = Vec::new();
        let _ = theirs.read_to_end(&mut bytes);
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_ne_bytes(b.try_into().unwrap()));
        let (mut at, mut out) = (0, Vec::new());
        while let (Some(object), Some(head)) = (word(at), word(at + 4)) {
            let length = (head >> 16) as usize;
            out.push((object, head as u16, word(at + 8).filter(|_| length > 8)));
            at += length;
        }
        out
    }

    const SCREENS: [(u32, &str); 2] = [(1, "wl_output"), (3, "wl_output")];
    const MANAGER: (u32, &str) = (2, "zwlr_output_power_manager_v1");

    #[test]
    fn every_screen_is_switched_by_the_protocol_whichever_came_first() {
        for globals in [[SCREENS[0], MANAGER, SCREENS[1]], [MANAGER, SCREENS[0], SCREENS[1]]] {
            let (app, mut theirs, _conn) = at(&globals);
            for (on, mode) in [(false, 0), (true, 1)] {
                app.power.screens(on);
                let sent = read(&mut theirs);
                assert_eq!(sent.len(), 2, "{sent:?}");
                assert!(sent.iter().all(|m| (m.1, m.2) == (0, Some(mode))), "{sent:?}");
            }
        }
    }

    #[test]
    fn a_screen_unplugged_is_switched_no_more() {
        let (mut app, mut theirs, conn) = at(&[SCREENS[0], MANAGER, SCREENS[1]]);
        app.on_output_removed(3);
        conn.flush().unwrap();
        read(&mut theirs);
        app.power.screens(false);
        assert_eq!(read(&mut theirs).len(), 1);
    }
}
