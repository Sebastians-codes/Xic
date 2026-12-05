//! The Scenario DSL: a headless server and named clients, driven by a chain
//! of steps. Steps apply to the client last named.

use wire::proto::Iface;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

use super::{Seen, TestClient};

pub struct Scenario {
    pub server: EventLoop,
    clients: Vec<(&'static str, TestClient)>,
    current: usize,
}

impl Default for Scenario {
    fn default() -> Self {
        Self::new()
    }
}

impl Scenario {
    pub fn new() -> Self {
        Self::with(Settings::default())
    }

    /// With one demo window, so that `Mod+Return` opens more of them.
    pub fn demo() -> Self {
        let options = Options {
            demo: 1,
            alt_is_mod: false,
        };
        let mut scenario = Self::new();
        scenario.server = EventLoop::headless_with(Settings::default(), options);
        scenario
    }

    pub fn with(settings: Settings) -> Self {
        Scenario {
            server: EventLoop::headless(settings),
            clients: Vec::new(),
            current: 0,
        }
    }

    /// Turns to the named client, connecting it with a registry if new.
    pub fn client(self, name: &'static str) -> Self {
        self.turn_to(name, TestClient::connect)
    }

    /// The same for a client on a socket xic made for it.
    pub fn trusted_client(self, name: &'static str) -> Self {
        self.turn_to(name, TestClient::connect_trusted)
    }

    fn turn_to(mut self, name: &'static str, connect: fn(&mut EventLoop) -> TestClient) -> Self {
        match self.clients.iter().position(|(n, _)| *n == name) {
            Some(found) => self.current = found,
            None => {
                let mut client = connect(&mut self.server);
                client.get_registry();
                client.roundtrip(&mut self.server);
                self.current = self.clients.len();
                self.clients.push((name, client));
            }
        }
        self
    }

    /// Does something with the current client and runs until quiet.
    pub fn run(mut self, step: impl FnOnce(&mut TestClient)) -> Self {
        let client = &mut self.clients[self.current].1;
        step(client);
        client.pump(&mut self.server);
        self
    }

    /// Does something with the current client and the server together, and
    /// hands back what it made.
    pub fn make<T>(&mut self, step: impl FnOnce(&mut EventLoop, &mut TestClient) -> T) -> T {
        let made = step(&mut self.server, &mut self.clients[self.current].1);
        self.settle_all();
        made
    }

    /// Feeds the server an input, such as the user's.
    pub fn input(mut self, input: Input) -> Self {
        self.server.input(input);
        self.settle_all();
        self
    }

    fn settle_all(&mut self) {
        for (_, client) in &mut self.clients {
            client.pump(&mut self.server);
        }
    }

    /// The keyboard `enter`s (true) and `leave`s of surfaces the current
    /// client was sent since this was last asked.
    pub fn expect_keyboard(mut self, wanted: &[(bool, u32)]) -> Self {
        let client = &mut self.clients[self.current].1;
        let mut got = Vec::new();
        client.seen.retain(|seen| match *seen {
            Seen::Entered { surface, .. } => {
                got.push((true, surface));
                false
            }
            Seen::Left { surface, .. } => {
                got.push((false, surface));
                false
            }
            _ => true,
        });
        assert_eq!(got, wanted, "{:?}", client.seen);
        self
    }

    /// Looks at the current client.
    pub fn check(self, look: impl FnOnce(&TestClient)) -> Self {
        look(&self.clients[self.current].1);
        self
    }

    pub fn bind(self, interface: &'static str) -> Self {
        self.run(|client| {
            let (name, version) = client.global(interface).expect(interface);
            client.bind(name, interface, version);
        })
    }

    pub fn expect_global(self, interface: &str) -> Self {
        self.check(|c| assert!(c.global(interface).is_some(), "no {interface}"))
    }

    pub fn expect_no_global(self, interface: &str) -> Self {
        self.check(|c| assert!(c.global(interface).is_none(), "sees {interface}"))
    }

    /// The client still gets answers.
    pub fn expect_alive(mut self) -> Self {
        let client = &mut self.clients[self.current].1;
        client.roundtrip(&mut self.server);
        assert!(
            !client.closed && client.error().is_none(),
            "{:?}",
            client.seen
        );
        self
    }

    /// The client was sent this protocol error and disconnected.
    pub fn expect_error(self, code: u32) -> Self {
        self.check(|client| {
            let error = client.error().map(|(_, code)| code);
            assert_eq!(error, Some(code), "{:?}", client.seen);
            assert!(client.closed, "still connected after the error");
        })
    }

    pub fn expect_deleted(self, id: u32) -> Self {
        self.check(|c| assert!(c.seen.contains(&Seen::Deleted(id)), "{:?}", c.seen))
    }

    /// The id the client's next object of this kind gets.
    pub fn next_id(&mut self, iface: Iface) -> u32 {
        self.clients[self.current].1.new_object(iface)
    }

    /// The current client.
    pub fn current(&mut self) -> &mut TestClient {
        &mut self.clients[self.current].1
    }

    pub fn connected(&self) -> usize {
        self.server.server().clients().count()
    }
}
