//! Against a fake xic: the other end of a socket pair, speaking the wire
//! format by hand.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use wayland_client::globals::{registry_queue_init, Global};
use wayland_client::EventQueue;

use super::protocol::xic_shell_v1::LabelKind;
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

fn place(number: u32, [x, y, w, h]: [i32; 4]) -> Vec<u8> {
    let at = [x, y, w, h].map(|v| Uint(v.cast_unsigned()));
    let [x, y, w, h] = at;
    message(SHELL, 12, &[Uint(number), x, y, w, h])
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

fn cards(output: &str, chosen: u32) -> Vec<u8> {
    message(SHELL, 10, &[Text(output), Uint(chosen)])
}

fn card(number: u32, [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    message(SHELL, 11, &[Uint(number), Uint(x), Uint(y), Uint(w), Uint(h)])
}

fn choice(output: &str) -> Vec<u8> {
    message(SHELL, 15, &[Text(output)])
}

fn label(kind: LabelKind, name: &str, [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    message(SHELL, 16, &[Uint(kind.into()), Uint(0), Text(name), Uint(x), Uint(y), Uint(w), Uint(h)])
}

fn done() -> Vec<u8> {
    message(SHELL, 4, &[])
}

fn locked(is: u32) -> Vec<u8> {
    message(SHELL, 5, &[Uint(is)])
}

fn quiet(is: u32) -> Vec<u8> {
    message(SHELL, 13, &[Uint(is)])
}

fn modes(output: &str) -> Vec<u8> {
    message(SHELL, 18, &[Text(output)])
}

fn mode([w, h, rate]: [u32; 3], state: u32) -> Vec<u8> {
    message(SHELL, 19, &[Uint(w), Uint(h), Uint(rate), Uint(state)])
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
fn a_minimized_window_is_on_no_workspace() {
    const MINIMIZED: u32 = 8;
    let mut fake = two_windows();
    let of = |fake: &Fake, id: &str| fake.app.model.comp.windows.iter().find(|w| w.id == id).map(|w| (w.ws_id, w.minimized));
    fake.tell(&[window(1, 1, MINIMIZED, "foot", "one"), done()]);
    assert_eq!((of(&fake, "1"), of(&fake, "2")), (Some((None, true)), Some((Some(1), false))));
    fake.tell(&[window(1, 1, 1, "foot", "one"), window(2, 1, 0, "brave", "two"), done()]);
    assert_eq!(of(&fake, "1"), Some((Some(1), false)));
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
fn a_game_played_is_heard_and_over_again() {
    let mut fake = two_windows();
    for is in [true, false] {
        fake.tell(&[quiet(u32::from(is)), done()]);
        fake.app.on_backend_readable();
        assert_eq!(fake.app.backend.as_ref().unwrap().quiet(), is);
    }
}

#[test]
fn asked_what_to_share_the_question_has_the_app_that_asks() {
    let mut fake = two_windows();
    let at = [10, 20, 300, 44];
    fake.tell(&[choice("DP-1"), label(LabelKind::Share, "com.discordapp.Discord", at), label(LabelKind::Screen, "DP-1", at), done()]);
    let cards = fake.app.backend.as_ref().unwrap().cards();
    let said: Vec<_> = cards.titles.iter().map(|t| (t.title.as_str(), t.app_id.as_str())).collect();
    assert_eq!(said, [("What do you want to share?", "com.discordapp.Discord"), ("Whole screen", "")]);
    fake.tell(&[choice(""), done()]);
    assert_eq!(fake.app.backend.as_ref().unwrap().cards().titles, []);
}

#[test]
fn sound_alone_is_among_what_can_be_recorded() {
    // Asked for in an older version, xic would leave out what is new.
    assert_eq!(super::VERSION, <super::protocol::xic_shell_v1::XicShellV1 as Proxy>::interface().version);
    let mut fake = two_windows();
    let at = [10, 20, 300, 44];
    let mut said = |kinds: &[LabelKind]| {
        let labels = kinds.iter().map(|k| label(*k, "", at));
        fake.tell(&[vec![choice("DP-1")], labels.collect(), vec![done()]].concat());
        let cards = fake.app.backend.as_ref().unwrap().cards();
        cards.titles.iter().map(|t| t.title.clone()).collect::<Vec<_>>()
    };
    assert_eq!(said(&[LabelKind::Screens, LabelKind::Area, LabelKind::Sound]), ["Screen or sound", "Select an area", "Only sound"]);
    assert_eq!(said(&[LabelKind::Screens, LabelKind::Area]), ["Screen", "Select an area"]);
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

/// The length of each name the theme sets, its NUL counted.
const THEMED: [(u16, Option<u32>); 9] = [(9, Some(15)), (9, Some(11)), (9, Some(15)), (9, Some(17)), (9, Some(19)), (9, Some(12)), (9, Some(18)), (9, Some(14)), (9, Some(16))];

const TURNS: Duration = Duration::from_millis(350);

fn with_accent(accent: [u8; 4]) -> Theme {
    Theme { border: None, marks: [accent; 3], each: Vec::new(), accents: Vec::new(), background: [0x1c, 0x1c, 0x24, 0xff] }
}

#[test]
fn the_theme_is_set_once_and_again_when_it_changes() {
    let mut fake = two_windows();
    let backend = fake.app.backend.take().unwrap();
    let (ink, rose) = ([0x1c, 0x1c, 0x24, 0xff], [0xd8, 0x64, 0x7e, 0xff]);
    backend.theme(with_accent(rose), TURNS);
    assert_eq!(fake.asked(), [], "before xic has told its settings");
    fake.app.backend = Some(backend);
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), done()]);
    fake.asked();
    let backend = fake.app.backend.take().unwrap();
    backend.theme(with_accent(ink), TURNS);
    assert_eq!(fake.asked(), THEMED);
    backend.theme(with_accent(ink), TURNS);
    assert_eq!(fake.asked(), []);
    backend.theme(with_accent(rose), TURNS);
    assert_eq!(fake.asked(), THEMED);
    // Picked again by hand: over whatever was set on xic since.
    backend.theme_again();
    backend.theme(with_accent(rose), TURNS);
    assert_eq!(fake.asked(), THEMED);
}

const SET: u16 = 9;

/// The titles the app is to draw: what they say, where, and if chosen.
fn titles(fake: &Fake) -> Vec<(String, i32, bool)> {
    let cards = fake.app.backend.as_ref().unwrap().cards();
    cards.titles.iter().map(|t| (t.title.clone(), t.at[0], t.chosen)).collect()
}

#[test]
fn alt_tabs_cards_have_their_windows_titles_until_they_go() {
    let mut fake = two_windows();
    assert_eq!(titles(&fake), []);
    let at = |x| [x, 300, 90, 36];
    fake.tell(&[cards("nested", 1), card(2, at(10)), card(1, at(120)), done()]);
    assert_eq!(titles(&fake), [("two".into(), 10, false), ("one".into(), 120, true)]);
    // A title that changes meanwhile, and one of no window xic has told of.
    fake.tell(&[window(1, 1, 0, "foot", "new"), done()]);
    assert_eq!(titles(&fake)[1].0, "new");
    fake.tell(&[cards("nested", 2), card(2, at(10)), card(9, at(120)), done()]);
    assert_eq!(titles(&fake), [("two".into(), 10, true)]);
    fake.tell(&[cards("", 0), done()]);
    assert_eq!(titles(&fake), []);
    assert_eq!(fake.app.backend.as_ref().unwrap().cards().output, "");
}

fn titlebar(number: u32, wide: u32, high: u32) -> Vec<u8> {
    message(SHELL, 20, &[Uint(number), Uint(wide), Uint(high)])
}

#[test]
fn windows_with_titlebars_are_told_apart_and_by_their_monitor() {
    let mut fake = two_windows();
    let titles = |fake: &Fake| fake.app.backend.as_ref().unwrap().bar_titles().to_vec();
    assert_eq!(titles(&fake), []);
    fake.tell(&[titlebar(2, 300, 32), done()]);
    let has = BarTitle { window: 2, title: "two".into(), app_id: titles(&fake)[0].app_id.clone(), output: "nested".into(), room: (300, 32) };
    assert_eq!(titles(&fake), [has]);
    // A new title leaves it its bar.
    fake.tell(&[window(2, 1, 0, "foot", "new"), done()]);
    assert_eq!((&*titles(&fake)[0].title, titles(&fake)[0].room), ("new", (300, 32)));
    fake.tell(&[titlebar(2, 0, 0), titlebar(9, 300, 32), done()]);
    assert_eq!(titles(&fake), []);
}

mod keeping;

/// Whether each window floats, and where, in the order of their ids.
fn floats(fake: &Fake) -> Vec<(bool, Option<[i32; 4]>)> {
    let mut windows: Vec<_> = fake.app.model.comp.windows.iter().collect();
    windows.sort_by(|a, b| a.id.cmp(&b.id));
    windows.iter().map(|w| (w.floating, w.rect)).collect()
}

#[test]
fn a_float_is_where_xic_says_until_it_is_tiled() {
    let mut fake = two_windows();
    let at = [-20, 300, 640, 480];
    fake.tell(&[window(2, 1, 5, "brave", "two"), place(2, at), done()]);
    assert_eq!(floats(&fake), [(false, None), (true, Some(at))]);
    // A new title says nothing of the place, which stands.
    fake.tell(&[window(2, 1, 5, "brave", "other"), done()]);
    assert_eq!(floats(&fake)[1], (true, Some(at)));
    fake.tell(&[window(2, 1, 1, "brave", "other"), done()]);
    assert_eq!(floats(&fake)[1], (false, None));
    // Afloat again, the old place is not taken for the new one.
    fake.tell(&[window(2, 1, 5, "brave", "other"), done()]);
    assert_eq!(floats(&fake)[1], (true, None));
}

#[test]
fn a_float_of_an_older_xic_has_no_place() {
    for version in [6, 7] {
        let mut fake = Fake::offering(version);
        fake.tell(&[workspace(1, 3), window(1, 1, 5, "foot", "one"), output(), done()]);
        assert_eq!(floats(&fake), [(true, None)], "{version}");
    }
}

/// A window dragged about moves every picture: that alone is no reason to
/// redraw, as nothing xiq draws says where a window is.
#[test]
fn a_window_that_only_moved_is_told_as_that() {
    let mut fake = two_windows();
    let moved = |fake: &Fake| fake.app.backend.as_ref().is_some_and(|b| b.only_moved());
    fake.tell(&[window(2, 1, 5, "brave", "two"), place(2, [0, 0, 10, 10]), done()]);
    assert!(!moved(&fake), "it floats now");
    fake.tell(&[place(2, [5, 0, 10, 10]), done()]);
    assert!(moved(&fake));
    assert_eq!(floats(&fake)[1], (true, Some([5, 0, 10, 10])));
    fake.tell(&[window(2, 1, 5, "brave", "other"), place(2, [9, 0, 10, 10]), done()]);
    assert!(!moved(&fake), "and its title");
}

/// An unlock holds nothing of where windows are, and is not to be passed over
/// as the news before it was.
#[test]
fn an_unlock_after_a_window_only_moved_is_not_told_as_that() {
    let mut fake = two_windows();
    let moved = |fake: &Fake| fake.app.backend.as_ref().is_some_and(|b| b.only_moved());
    fake.tell(&[window(2, 1, 5, "brave", "two"), place(2, [0, 0, 10, 10]), done()]);
    fake.tell(&[place(2, [5, 0, 10, 10]), done()]);
    assert!(moved(&fake));
    fake.tell(&[locked(0)]);
    assert!(!moved(&fake));
}

#[test]
fn an_output_offers_what_xic_said_last() {
    let mut fake = Fake::start();
    let offered = |fake: &Fake, output: &str| fake.app.backend.as_ref().unwrap().modes(output).to_vec();
    fake.tell(&[modes("DP-1"), mode([1920, 1080, 143_981], 0), mode([1920, 1080, 60_000], 3), modes("nested"), done()]);
    let all = offered(&fake, "DP-1");
    assert_eq!((all.len(), all[0].size, all[0].rate), (2, (1920, 1080), 143_981));
    assert_eq!((all[0].current, all[1].current, all[1].usual), (false, true, true));
    assert!(offered(&fake, "nested").is_empty() && offered(&fake, "DP-2").is_empty());
    fake.tell(&[modes("DP-1"), mode([1280, 720, 60_000], 3), done()]);
    assert_eq!(offered(&fake, "DP-1").len(), 1);
}
