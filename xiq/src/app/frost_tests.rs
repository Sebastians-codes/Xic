//! The bar frosts where the compositor blurs: the background it is drawn with,
//! against a fake compositor on the other end of a socket pair, speaking the
//! wire format by hand.

use std::io::Write;
use std::os::unix::net::UnixStream;

use wayland_client::globals::{registry_queue_init, Global};
use wayland_client::{Connection, EventQueue};

use super::AppState;
use crate::config as N;

const GLOBAL: &str = "ext_background_effect_manager_v1";
/// The objects as the client numbers them: its registry, the first
/// roundtrip's callback, then the effect manager.
const REGISTRY: u32 = 2;
const CALLBACK: u32 = 3;
const MANAGER: u32 = 4;
const BLUR: u32 = 1;

fn message(object: u32, opcode: u16, body: &[u8]) -> Vec<u8> {
    let mut out = object.to_ne_bytes().to_vec();
    out.extend_from_slice(&((8 + body.len() as u32) << 16 | u32::from(opcode)).to_ne_bytes());
    out.extend_from_slice(body);
    out
}

fn global(name: &str) -> Vec<u8> {
    let mut body = 7u32.to_ne_bytes().to_vec();
    body.extend_from_slice(&(name.len() as u32 + 1).to_ne_bytes());
    body.extend_from_slice(name.as_bytes());
    body.resize(body.len() + 4 - name.len() % 4, 0);
    body.extend_from_slice(&1u32.to_ne_bytes());
    message(REGISTRY, 0, &body)
}

struct Fake {
    server: UnixStream,
    queue: EventQueue<AppState>,
    app: AppState,
}

impl Fake {
    /// xiq connected to a compositor that offers `interface`, bound.
    fn offering(interface: &str) -> Self {
        N::set_blur_offered(false);
        let (ours, mut server) = UnixStream::pair().unwrap();
        let mut hello = global(interface);
        hello.extend(message(CALLBACK, 0, &0u32.to_ne_bytes()));
        server.write_all(&hello).unwrap();
        let conn = Connection::from_socket(ours).unwrap();
        let (globals, queue) = registry_queue_init::<AppState>(&conn).unwrap();
        let mut app = AppState { runner: None, ..Default::default() };
        for Global { name, interface, version } in globals.contents().clone_list() {
            app.on_global(globals.registry(), name, &interface, version, &queue.handle());
        }
        Fake { server, queue, app }
    }

    /// The compositor says what it can do.
    fn capabilities(&mut self, flags: u32) {
        self.server.write_all(&message(MANAGER, 0, &flags.to_ne_bytes())).unwrap();
        // All of it is there already: one read, never a wait.
        if let Some(guard) = self.queue.prepare_read() {
            guard.read().unwrap();
        }
        self.queue.dispatch_pending(&mut self.app).unwrap();
    }
}

/// Whether the bar is drawn and blurred as the theme alone has it.
fn as_the_theme_has_it() -> bool {
    let theme = N::blurred_alpha(N::bar_look(), N::bg()[3], false);
    N::bar_bg()[3] == theme && muted() == strength(N::MUTED) && !AppState::frost_theme()
}

/// Secondary text's alpha, and what a share of the text colour's is.
fn muted() -> u8 {
    N::dim()[3]
}

fn strength(share: f32) -> u8 {
    (f32::from(N::fg()[3]) * share) as u8
}

#[test]
fn the_bar_frosts_while_the_compositor_offers_blur() {
    let mut fake = Fake::offering(GLOBAL);
    assert!(as_the_theme_has_it(), "nothing said yet");
    fake.capabilities(BLUR);
    assert!(fake.app.blur().is_some());
    assert!(AppState::frost_theme());
    assert_eq!(N::bar_bg()[3], N::BLUR_ALPHA);
    assert_eq!(N::bar_bg()[..3], N::bg()[..3], "the theme's colour");
    assert_eq!(N::menu_bg()[3], N::BLUR_ALPHA);
    assert_eq!(muted(), strength(N::MUTED_FROSTED));
    {
        let _applet = N::ThemeFrostOff::new();
        assert_eq!(muted(), strength(N::MUTED), "an applet is not frosted");
    }
    // (Only this test turns the setting: it is every thread's.)
    N::set_frost_on_blur(false);
    assert!(as_the_theme_has_it(), "the setting off");
    N::set_frost_on_blur(true);
    fake.capabilities(0);
    assert!(as_the_theme_has_it(), "blur withdrawn");
}

#[test]
fn without_the_blur_global_the_bar_is_as_the_theme_has_it() {
    let fake = Fake::offering("wl_nothing_v1");
    assert!(fake.app.blur().is_none());
    assert!(as_the_theme_has_it());
}
