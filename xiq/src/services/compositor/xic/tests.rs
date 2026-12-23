//! Against a fake xic: the other end of a socket pair, speaking the wire
//! format by hand.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use wayland_client::globals::{registry_queue_init, Global};
use wayland_client::EventQueue;

use super::*;

/// The objects as the client numbers them: its registry, and the shell bound
/// after the first roundtrip's callback.
const REGISTRY: u32 = 2;
const CALLBACK: u32 = 3;
const SHELL: u32 = 4;

enum Arg<'a> {
    Uint(u32),
    Text(&'a str),
}
use Arg::{Text, Uint};

fn message(object: u32, opcode: u16, args: &[Arg]) -> Vec<u8> {
    let mut body = Vec::new();
    for arg in args {
        match arg {
            Uint(v) => body.extend_from_slice(&v.to_ne_bytes()),
            Text(t) => {
                body.extend_from_slice(&(t.len() as u32 + 1).to_ne_bytes());
                body.extend_from_slice(t.as_bytes());
                body.resize(body.len() + 4 - t.len() % 4, 0);
            }
        }
    }
    let mut out = object.to_ne_bytes().to_vec();
    out.extend_from_slice(&((8 + body.len() as u32) << 16 | u32::from(opcode)).to_ne_bytes());
    out.extend(body);
    out
}

// Event opcodes of `xic_shell_v1`.
fn workspace(number: u32, state: u32) -> Vec<u8> {
    let name = number.to_string();
    message(SHELL, 0, &[Uint(number), Text(&name), Text("nested"), Uint(state)])
}

fn window(number: u32, at: u32, state: u32, app: &str, title: &str) -> Vec<u8> {
    message(SHELL, 1, &[Uint(number), Uint(at), Uint(state), Text(app), Text(title)])
}

fn closed(number: u32) -> Vec<u8> {
    message(SHELL, 2, &[Uint(number)])
}

fn output() -> Vec<u8> {
    message(SHELL, 3, &[Text("nested")])
}

fn setting(name: &str, value: &str, shape: &str) -> Vec<u8> {
    message(SHELL, 6, &[Text(name), Text(value), Text("anything"), Text(shape)])
}

fn done() -> Vec<u8> {
    message(SHELL, 4, &[])
}

fn locked(is: u32) -> Vec<u8> {
    message(SHELL, 5, &[Uint(is)])
}

struct Fake {
    xic: UnixStream,
    conn: Connection,
    queue: EventQueue<AppState>,
    app: AppState,
    /// What was asked of the shell on binding it.
    sent: Vec<(u16, Option<u32>)>,
}

impl Fake {
    /// xiq connected to an xic that offers the shell, and has bound it.
    fn start() -> Self {
        Self::offering(VERSION)
    }

    /// The same with an xic that has the shell at `version`.
    fn offering(version: u32) -> Self {
        Self::saving(version, None)
    }

    /// And by a xiq that saves what is changed on its xic page at `store`.
    fn saving(version: u32, store: Option<std::path::PathBuf>) -> Self {
        let (ours, mut xic) = UnixStream::pair().unwrap();
        let mut hello = message(REGISTRY, 0, &[Uint(7), Text(GLOBAL), Uint(version)]);
        hello.extend(message(CALLBACK, 0, &[Uint(0)]));
        xic.write_all(&hello).unwrap();
        let conn = Connection::from_socket(ours).unwrap();
        let (globals, queue) = registry_queue_init::<AppState>(&conn).unwrap();
        let mut app = AppState::default();
        app.runner = None;
        app.xic_store = store;
        for Global { name, interface, version } in globals.contents().clone_list() {
            app.on_global(globals.registry(), name, &interface, version, &queue.handle());
        }
        xic.set_nonblocking(true).unwrap();
        let mut fake = Fake { xic, conn, queue, app, sent: Vec::new() };
        fake.sent = fake.asked();
        fake
    }

    fn tell(&mut self, events: &[Vec<u8>]) {
        self.xic.write_all(&events.concat()).unwrap();
        // All of it is there already: one read, never a wait.
        if let Some(guard) = self.queue.prepare_read() {
            guard.read().unwrap();
        }
        self.queue.dispatch_pending(&mut self.app).unwrap();
    }

    /// The requests made of the shell object since last asked, as opcode and
    /// first argument.
    fn asked(&mut self) -> Vec<(u16, Option<u32>)> {
        self.conn.flush().unwrap();
        let mut bytes = vec![0; 4096];
        let mut length = 0;
        while let Ok(n @ 1..) = self.xic.read(&mut bytes[length..]) {
            length += n;
        }
        let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        let (mut at, mut found) = (0, Vec::new());
        while at < length {
            let size = (word(at + 4) >> 16) as usize;
            if word(at) == SHELL {
                found.push((word(at + 4) as u16, (size > 8).then(|| word(at + 8))));
            }
            at += size;
        }
        found
    }
}

fn two_windows() -> Fake {
    let mut fake = Fake::start();
    fake.tell(&[
        workspace(1, 3),
        workspace(2, 0),
        window(1, 1, 0, "foot", "one"),
        window(2, 1, 1, "brave", "two"),
        output(),
        done(),
    ]);
    fake
}

#[test]
fn the_bar_shows_xics_workspaces_and_windows() {
    let fake = two_windows();
    assert_eq!(fake.app.backend.as_ref().map(|b| b.name()), Some("xic"));
    let comp = &fake.app.model.comp;
    let shown: Vec<_> = comp.on_output("nested").map(|w| (w.id, w.name.as_str(), w.active)).collect();
    assert_eq!(shown, [(1, "1", true), (2, "2", false)]);
    assert_eq!(comp.title, "two");
    assert_eq!(comp.focused_output, "nested");
    let windows: Vec<_> = comp.windows.iter().map(|w| (w.id.as_str(), w.app_id.as_str(), w.focused)).collect();
    assert_eq!(windows, [("2", "brave", true), ("1", "foot", false)]);
    assert_eq!(comp.windows[0].workspace, "1");
    assert_eq!(comp.windows[0].ws_id, Some(1));
}

#[test]
fn it_follows_what_changes_once_a_batch_is_whole() {
    let mut fake = two_windows();
    fake.tell(&[window(1, 1, 1, "foot", "one"), window(2, 1, 0, "brave", "two")]);
    assert_eq!(fake.app.model.comp.title, "two", "not before done");
    fake.tell(&[done()]);
    assert_eq!(fake.app.model.comp.title, "one");
    // A third, then the focus back: the order is of who had it last.
    fake.tell(&[window(3, 2, 1, "mpv", "three"), window(1, 1, 0, "foot", "one"), workspace(1, 0), workspace(2, 3), done()]);
    fake.tell(&[window(2, 1, 1, "brave", "two"), window(3, 2, 0, "mpv", "three"), done()]);
    let order: Vec<_> = fake.app.model.comp.windows.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(order, ["2", "3", "1"]);
    let active: Vec<_> = fake.app.model.comp.workspaces.iter().map(|w| w.active).collect();
    assert_eq!(active, [false, true]);
    fake.tell(&[closed(2), done()]);
    assert_eq!(fake.app.model.comp.title, "");
    assert_eq!(fake.app.model.comp.windows.len(), 2);
}

#[test]
fn clicks_ask_xic() {
    let mut fake = two_windows();
    let backend = fake.app.backend.take().unwrap();
    backend.focus_workspace(2);
    backend.focus_window("1");
    backend.window_action("2", WinAction::Close);
    backend.window_action("2", WinAction::Fullscreen);
    backend.window_action("2", WinAction::ToggleFloating);
    backend.window_action("2", WinAction::MoveToMonitor("x".into()));
    backend.focus_window("not a number");
    assert!(!backend.floats());
    assert!(backend.session(SessionAct::Quit));
    assert!(backend.session(SessionAct::Lock));
    assert_eq!(fake.asked(), [(1, Some(2)), (2, Some(1)), (3, Some(2)), (4, Some(2)), (7, None), (8, None)]);
}

#[test]
fn a_waiter_is_woken_once_xic_says_the_screen_is_locked() {
    let mut fake = two_windows();
    // The event decodes, and changes nothing the bar shows.
    let before = fake.app.model.comp.clone();
    fake.tell(&[locked(1), done()]);
    assert_eq!(fake.app.model.comp, before);
    let link = Link::default();
    assert!(!link.wait_locked(Duration::ZERO));
    let waiter = std::thread::spawn({
        let link = link.clone();
        move || link.wait_locked(Duration::from_secs(2))
    });
    link.hear(Event::Locked { locked: 1 });
    assert!(waiter.join().unwrap());
    link.hear(Event::Locked { locked: 0 });
    assert!(!link.wait_locked(Duration::ZERO));
}

#[test]
fn an_older_xic_is_not_sent_what_it_does_not_know() {
    let mut fake = Fake::offering(1);
    let backend = fake.app.backend.take().unwrap();
    assert!(!backend.session(SessionAct::Lock));
    assert!(backend.session(SessionAct::Quit));
    assert_eq!(fake.asked(), [(7, None)]);
    // A newer one is spoken to as far as we know it.
    let mut fake = Fake::offering(VERSION + 1);
    assert!(fake.app.backend.take().unwrap().session(SessionAct::Lock));
    assert_eq!(fake.asked(), [(8, None)]);
}

#[test]
fn xics_settings_are_kept_as_told_and_set_over_the_shell() {
    let mut fake = two_windows();
    fake.tell(&[setting("gaps", "4", "number 0 256 2"), setting("overlay", "off", "choice off on"), done()]);
    fake.tell(&[setting("gaps", "6", "number 0 256 2"), done()]);
    let backend = fake.app.backend.take().unwrap();
    let held: Vec<_> = backend.settings().iter().map(|s| (s.name.as_str(), s.value.as_str())).collect();
    assert_eq!(held, [("gaps", "6"), ("overlay", "off")]);
    backend.set_setting("gaps", "8");
    // Opcode 9, its first word the length of "gaps".
    assert_eq!(fake.asked(), [(9, Some(5))]);
}

/// A state folder of the test's own.
struct Store(std::path::PathBuf);

impl Store {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xiq-xic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store(dir)
    }

    fn file(&self) -> std::path::PathBuf {
        self.0.join("xiq/xic.json")
    }

    fn held(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap_or_default()
    }

    /// A xiq of this folder on an xic just started.
    fn start(&self) -> Fake {
        Fake::saving(VERSION, Some(self.file()))
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SET: u16 = 9;

fn default_of(name: &str, value: &str) -> Vec<u8> {
    message(SHELL, 9, &[Text(name), Text(value)])
}

fn tells_gaps(fake: &mut Fake, value: &str) {
    fake.tell(&[setting("gaps", value, "number 0 256 2"), default_of("gaps", "8"), done()]);
}

/// What the file of `store` will have the next xiq send.
fn sent_on_connect(store: &Store) -> Vec<(String, String)> {
    let saved = super::saved::Saved::load(Some(store.file()));
    saved.all().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

#[test]
fn what_is_changed_on_the_page_is_saved_and_sent_to_the_next_xic() {
    let store = Store::new("restart");
    let mut fake = store.start();
    tells_gaps(&mut fake, "8");
    fake.app.backend.as_mut().unwrap().keep_setting("gaps", "12");
    assert_eq!(fake.asked(), [(SET, Some(5))]);
    assert_eq!(store.held(), r#"{"gaps":"12"}"#);
    drop(fake);
    // Another xiq, another xic: asked at once, before anything is told.
    let next = store.start();
    assert_eq!(next.sent, [(SET, Some(5))]);
    assert!(next.app.backend.as_ref().unwrap().keeps("gaps"));
    assert_eq!(sent_on_connect(&store), [("gaps".to_string(), "12".to_string())]);
}

#[test]
fn a_name_xic_does_not_know_stays_saved_beside_the_rest() {
    let store = Store::new("unknown");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"bell":"on","gaps":"wide","odd":3}"#).unwrap();
    let mut fake = store.start();
    // Each asked on its own, so a refusal stops no other.
    assert_eq!(fake.sent, [(SET, Some(5)), (SET, Some(5))]);
    tells_gaps(&mut fake, "8");
    fake.app.backend.as_mut().unwrap().keep_setting("overlay", "on");
    assert_eq!(store.held(), r#"{"bell":"on","gaps":"wide","odd":3,"overlay":"on"}"#);
}

#[test]
fn a_missing_or_torn_file_means_the_defaults() {
    let store = Store::new("torn");
    assert!(store.start().sent.is_empty());
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"gaps":"1"#).unwrap();
    let mut fake = store.start();
    assert!(fake.sent.is_empty());
    tells_gaps(&mut fake, "8");
    fake.app.backend.as_mut().unwrap().keep_setting("gaps", "12");
    assert_eq!(store.held(), r#"{"gaps":"12"}"#);
}

#[test]
fn back_at_the_default_it_is_forgotten() {
    let store = Store::new("default");
    let mut fake = store.start();
    tells_gaps(&mut fake, "8");
    let backend = fake.app.backend.as_mut().unwrap();
    backend.keep_setting("gaps", "12");
    backend.forget_setting("gaps");
    assert!(!backend.keeps("gaps"));
    assert_eq!(store.held(), "{}");
    // By the reset button, or by stepping back to it.
    backend.keep_setting("gaps", "10");
    backend.keep_setting("gaps", "8");
    assert_eq!(store.held(), "{}");
    assert_eq!(fake.asked().len(), 4);
}

#[test]
fn a_default_stays_as_the_value_is_told_anew() {
    let mut fake = Fake::start();
    tells_gaps(&mut fake, "8");
    fake.tell(&[setting("gaps", "12", "number 0 256 2"), done()]);
    let told = &fake.app.backend.as_ref().unwrap().settings()[0];
    assert_eq!((told.value.as_str(), told.default.as_deref()), ("12", Some("8")));
}

#[test]
fn an_xic_older_than_the_settings_is_sent_none() {
    let store = Store::new("old");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"gaps":"12"}"#).unwrap();
    assert!(Fake::saving(2, Some(store.file())).sent.is_empty());
}

#[test]
fn accepts_a_focused_window_as_fullscreen_and_rejects_one_without_the_focus() {
    let mut fake = two_windows();
    fake.tell(&[window(1, 1, 3, "gamescope", "game"), done()]);
    assert!(fake.app.model.comp.fullscreen);
    fake.tell(&[window(1, 1, 2, "gamescope", "game"), window(2, 1, 1, "brave", "two"), done()]);
    assert!(!fake.app.model.comp.fullscreen);
}

/// The length of each name set, its NUL counted.
const THEMED: [(u16, Option<u32>); 3] = [(9, Some(11)), (9, Some(15)), (9, Some(14))];

#[test]
fn the_theme_is_set_once_and_again_when_it_changes() {
    let mut fake = two_windows();
    let backend = fake.app.backend.take().unwrap();
    let (ink, rose) = ([0x1c, 0x1c, 0x24, 0xff], [0xd8, 0x64, 0x7e, 0xff]);
    backend.theme(rose, ink);
    assert_eq!(fake.asked(), [], "before xic has told its settings");
    fake.app.backend = Some(backend);
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), done()]);
    fake.asked();
    let backend = fake.app.backend.take().unwrap();
    backend.theme(ink, ink);
    assert_eq!(fake.asked(), THEMED);
    backend.theme(ink, ink);
    assert_eq!(fake.asked(), []);
    backend.theme(rose, ink);
    assert_eq!(fake.asked(), THEMED);
}

#[test]
fn a_theme_changed_while_locked_is_set_once_unlocked() {
    let mut fake = two_windows();
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), done(), locked(1)]);
    fake.asked();
    let backend = fake.app.backend.take().unwrap();
    let ink = [0x1c, 0x1c, 0x24, 0xff];
    backend.theme(ink, ink);
    assert_eq!(fake.asked(), [], "xic takes no settings while locked");
    fake.app.backend = Some(backend);
    fake.tell(&[locked(0)]);
    fake.asked();
    fake.app.backend.take().unwrap().theme(ink, ink);
    assert_eq!(fake.asked(), THEMED);
}

#[test]
fn the_backend_says_once_that_the_screen_was_unlocked() {
    let mut fake = two_windows();
    let mut backend = fake.app.backend.take().unwrap();
    let mut heard = |backend: &mut dyn Backend, event| {
        fake.tell(&[event]);
        backend.on_readable().unwrap();
        (backend.unlocked(), backend.unlocked())
    };
    assert_eq!(heard(backend.as_mut(), locked(1)), (false, false));
    assert_eq!(heard(backend.as_mut(), locked(0)), (true, false));
}

/// xic drops a set as soon as the screen is covered, but says `locked` only
/// once the locker's picture shows: what was sent in between is lost.
#[test]
fn a_theme_sent_before_xic_said_it_is_locked_is_sent_again_once_unlocked() {
    let mut fake = two_windows();
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), done()]);
    assert_eq!(fake.asked(), THEMED, "as the bar starts, covered");
    fake.tell(&[locked(1)]);
    assert_eq!(fake.asked(), [], "nothing is set while locked");
    fake.tell(&[locked(0)]);
    assert_eq!(fake.asked(), THEMED, "at once, though nothing else changed");
}

/// xic drops what is set while the screen is covered, and a rebooted session
/// starts covered: what was saved is sent again once it is unlocked.
#[test]
fn what_is_saved_is_sent_again_once_unlocked() {
    let store = Store::new("unlocked");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"gaps":"24"}"#).unwrap();
    let mut fake = store.start();
    assert_eq!(fake.sent.len(), 1, "as xiq connects");
    fake.tell(&[locked(1)]);
    assert_eq!(fake.asked(), []);
    fake.tell(&[locked(0)]);
    assert_eq!(fake.asked(), fake.sent);
}

#[test]
fn a_saved_colour_wins_over_the_theme_and_the_theme_is_never_saved() {
    let store = Store::new("themed");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"focus-ring":"ff0000"}"#).unwrap();
    let mut fake = store.start();
    let ink = [0x1c, 0x1c, 0x24, 0xff];
    fake.tell(&[setting("focus-ring", "ff0000", "colour"), done()]);
    // The saved ring, which is both ends, and the theme's shadows.
    assert_eq!(fake.asked(), [THEMED[0], THEMED[2]]);
    assert_eq!(store.held(), r#"{"focus-ring":"ff0000"}"#);
    let mut backend = fake.app.backend.take().unwrap();
    backend.forget_setting("focus-ring");
    backend.theme(ink, ink);
    assert_eq!(store.held(), "{}");
    assert!(fake.asked().ends_with(&THEMED), "the theme has the ring again");
}

/// Sent again it would undo what `xic set` tried out since.
#[test]
fn what_xic_has_taken_is_not_sent_again_at_a_later_unlock() {
    let store = Store::new("taken");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"gaps":"24"}"#).unwrap();
    let mut fake = store.start();
    fake.tell(&[setting("gaps", "24", "number 0 256 4"), done()]);
    fake.tell(&[setting("gaps", "20", "number 0 256 4"), done(), locked(1)]);
    fake.tell(&[locked(0)]);
    assert_eq!(fake.asked(), []);
}

#[test]
fn the_night_light_s_settings_are_left_to_it() {
    let store = Store::new("night");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"night-light":"on"}"#).unwrap();
    let mut fake = store.start();
    assert_eq!(fake.sent, [], "not sent from here");
    fake.tell(&[setting("night-temperature", "3000", "number 2500 6500 100"), done()]);
    let mut backend = fake.app.backend.take().unwrap();
    backend.keep_setting("night-temperature", "3100");
    assert!(!backend.keeps("night-temperature") && !backend.keeps("night-light"));
    assert_eq!(store.held(), r#"{"night-light":"on"}"#, "not saved, nothing lost");
}
