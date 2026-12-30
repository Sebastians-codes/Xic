use std::cell::RefCell;

use super::super::tests::{fonts, one_monitor, told, view, whole};
use super::keys::{Move, Who};
use super::*;
use crate::launcher::Key;
use crate::services::commands::{Command, Run};
use crate::services::compositor::{Backend, Caught, CompState, Setting, WinAction};

fn row(does: &str) -> Id {
    let groups = &list::list().groups;
    let at = groups.iter().enumerate().find_map(|(g, group)| Some((g, group.rows.iter().position(|r| r.does == does)?)));
    let (group, row) = at.unwrap();
    Id::Row(group, row, None)
}

fn app(name: &str) -> App {
    App { id: format!("{}.desktop", name.to_lowercase()), name: name.into(), exec_name: name.to_lowercase(), argv: vec![name.to_lowercase()], ..Default::default() }
}

/// The page with something being changed, for a picture of it.
pub(in crate::app::settings) fn state(what: Option<String>) -> State {
    let open = |about, step| Some(Open { about, step });
    let form = |typed: &str| Some(Form { typed: typed.into(), apps: ["Firefox", "Files", "Steam"].map(app).to_vec().into() });
    let ask = || Step::Asks { moves: Vec::new(), swap: true, says: vec!["Super+V is \u{201c}Float, or tile again\u{201d}.".into(), "Use it anyway?".into()] };
    match what.as_deref() {
        Some("wait") => State { open: open(About::Line(row("Close"), 0), Step::Waits(vec!["H alone is for typing: hold Super, Ctrl or Alt too.".into()])), ..Default::default() },
        Some("ask") => State { open: open(About::Line(row("Close"), 0), ask()), ..Default::default() },
        Some("two") => State { open: open(About::Line(row("Focus left, right"), 1), Step::Waits(Vec::new())), note: "\u{201c}Float, or tile again\u{201d} has no key now".into(), ..Default::default() },
        Some("new") => State { open: open(About::New(New::App { id: "firefox.desktop".into(), name: "Firefox".into() }), ask()), form: form("fire"), ..Default::default() },
        Some("find") => State { form: form("fi"), ..Default::default() },
        _ => State::default(),
    }
}

/// xic, which takes what it is asked for and tells of it.
#[derive(Default)]
struct Xic {
    settings: Vec<Setting>,
    /// What it was asked, in order.
    asked: Rc<RefCell<Vec<String>>>,
    state: CompState,
}

impl Backend for Xic {
    fn name(&self) -> &'static str {
        "xic"
    }
    fn fd(&self) -> std::os::fd::RawFd {
        -1
    }
    fn on_readable(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn state(&self) -> &CompState {
        &self.state
    }
    fn focus_workspace(&self, _: i64) {}
    fn focus_window(&self, _: &str) {}
    fn window_action(&self, _: &str, _: WinAction) {}
    fn settings(&self) -> &[Setting] {
        &self.settings
    }
    fn catch_key(&self, on: bool) {
        self.asked.borrow_mut().push(if on { "catch".into() } else { "enough".into() });
    }
    fn keep_setting(&mut self, name: &str, value: &str) {
        self.asked.borrow_mut().push(format!("{name}: {value}"));
        self.settings.iter_mut().filter(|s| s.name == name).for_each(|s| s.value = value.into());
    }
}

fn setting(name: &str, value: &str, default: &str) -> Setting {
    Setting { name: name.into(), value: value.into(), takes: String::new(), shape: "text".into(), default: Some(default.into()), kept: false }
}

/// The page open on such an xic, and what that is asked.
fn page(binds: &str) -> (AppState, Rc<RefCell<Vec<String>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let settings = vec![setting("binds", binds, "none"), setting("clips", "on", "off"), setting("clip-key", "Mod+Shift+P", "Mod+Shift+P"), setting("record-key", "Mod+Shift+R", "Mod+Shift+R")];
    let mut app = one_monitor();
    app.backend = Some(Box::new(Xic { settings, asked: asked.clone(), ..Default::default() }));
    (app.settings, app.settings_page, app.fonts) = (Some(0), PAGE_SHORTCUTS, Some(fonts()));
    (app, asked)
}

/// What the page has on it, in words.
fn words(app: &AppState) -> Vec<String> {
    let texts = whole(&app.settings_view(0), PAGE_SHORTCUTS, &fonts()).0;
    texts.into_iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text) } else { None }).collect()
}

fn says(app: &AppState, text: &str) -> bool {
    words(app).iter().any(|w| w.contains(text))
}

/// Presses what is under or at the left of the words `text`, as the pointer
/// would.
fn click(app: &mut AppState, text: &str) {
    let (items, hits, _) = whole(&app.settings_view(0), PAGE_SHORTCUTS, &fonts());
    let at = items.iter().find_map(|i| if let Item::Text { text: t, rect, .. } = i { (t == text).then_some(*rect) } else { None });
    let at = at.unwrap_or_else(|| panic!("no {text:?} in {:?}", words(app)));
    let (x, y) = (at.x + 2, at.y + at.h / 2);
    let hit = hits.iter().rev().find(|h| x >= h.area.x && x < h.area.right() && y >= h.area.y && y < h.area.bottom()).unwrap_or_else(|| panic!("{text:?} cannot be pressed"));
    app.settings_press(hit.target);
}

/// The keys of the line that says that.
fn keys_of(app: &AppState, does: &str) -> String {
    let v = app.settings_view(0);
    let told = v.xic.as_deref().unwrap();
    let all = lines(&Keys::new(told, &v.sounds, &v.commands), told, None);
    let line = all.iter().flat_map(|(_, l)| l).find(|l| l.does == does).unwrap_or_else(|| panic!("no {does:?}"));
    line.words()
}

fn sent(asked: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
    asked.borrow_mut().drain(..).collect()
}

#[test]
fn a_line_that_is_pressed_gets_the_next_keys() {
    let (mut app, asked) = page("none");
    click(&mut app, "Close");
    assert_eq!(sent(&asked), ["catch"]);
    assert!(says(&app, WAITS) && !says(&app, "Reset"));
    app.key_caught("Mod+X", "", Caught::Fits);
    assert_eq!(sent(&asked), ["binds: Mod+X=close Mod+Q=none"]);
    assert_eq!(keys_of(&app, "Close"), "Super X");
    assert!(!says(&app, WAITS));
    // And back.
    click(&mut app, "Close");
    click(&mut app, "Reset");
    assert_eq!(sent(&asked), ["catch", "enough", "binds: none"]);
    // What xic says after it was asked to stop is nobody's.
    app.key_caught("", "", Caught::GivenUp);
    assert_eq!((keys_of(&app, "Close").as_str(), app.settings_shortcuts.open.is_none()), ("Super Q", true));
}

#[test]
fn a_key_that_is_something_elses_is_asked_about() {
    let (mut app, asked) = page("none");
    let ask = |app: &mut AppState| {
        click(app, "Close");
        app.key_caught("Mod+V", "float", Caught::Fits);
        assert!(says(app, "Super+V is \u{201c}Float, or tile again\u{201d}.") && says(app, "Use it anyway?"));
        sent(&asked);
    };
    ask(&mut app);
    click(&mut app, "Cancel");
    assert!(sent(&asked).is_empty(), "nobody waits for a key by then");
    ask(&mut app);
    // Escape goes back to the page before it closes the panel.
    app.settings_key(Key::Escape);
    assert!(!says(&app, "Use it anyway?") && !app.settings_anim.closing);
    ask(&mut app);
    click(&mut app, "Swap them");
    assert_eq!(sent(&asked), ["binds: Mod+V=close Mod+Q=float"]);
    assert_eq!([keys_of(&app, "Close"), keys_of(&app, "Float, or tile again")], ["Super V", "Super Q"]);
    click(&mut app, "Reset all");
    assert!(sent(&asked).is_empty() && says(&app, "Reset all, really"), "not by one press");
    click(&mut app, "Reset all, really");
    assert_eq!(sent(&asked), ["binds: none"]);
    ask(&mut app);
    click(&mut app, "Use it");
    assert!(says(&app, "\u{201c}Float, or tile again\u{201d} has no key now") && says(&app, "No key"));
    assert_eq!(keys_of(&app, "Float, or tile again"), "");
}

#[test]
fn what_cannot_be_a_shortcut_is_said_and_another_is_waited_for() {
    let (mut app, asked) = page("none");
    click(&mut app, "Focus left, right");
    for (key, does, how, why) in [
        ("H", "", Caught::Types, "H alone is for typing"),
        ("", "", Caught::Nameless, "no name"),
        ("Mod+Left", "focus-left", Caught::Fits, "Super+\u{2190} does that already"),
    ] {
        sent(&asked);
        app.key_caught(key, does, how);
        assert_eq!(sent(&asked), ["catch"], "{why}");
        assert!(says(&app, why) && says(&app, WAITS), "{why}: {:?}", words(&app));
    }
    // Escape or no key for long: nothing is changed, and nobody waits.
    app.key_caught("", "", Caught::GivenUp);
    assert!(sent(&asked).is_empty() && !says(&app, WAITS));
}

#[test]
fn a_row_of_two_keys_takes_one_after_the_other() {
    let (mut app, asked) = page("none");
    click(&mut app, "Focus left, right");
    assert!(says(&app, "Focus left") && says(&app, "Focus right"));
    app.key_caught("Mod+Y", "", Caught::Fits);
    assert_eq!(sent(&asked), ["catch", "binds: Mod+Y=focus-left Mod+H=none", "catch"]);
    app.key_caught("Mod+O", "", Caught::Fits);
    assert_eq!(sent(&asked), ["binds: Mod+Y=focus-left Mod+H=none Mod+O=focus-right Mod+L=none"]);
    assert_eq!(keys_of(&app, "Focus left, right"), "Super Y O");
    // The second alone, with something else held: each has a line then.
    click(&mut app, "Focus left, right");
    click(&mut app, "Focus right");
    app.key_caught("Alt+O", "", Caught::Fits);
    assert_eq!([keys_of(&app, "Focus left"), keys_of(&app, "Focus right")], ["Super Y", "Alt O"]);
    // Off is only the one.
    click(&mut app, "Focus right");
    click(&mut app, "Turn off");
    assert_eq!([keys_of(&app, "Focus left"), keys_of(&app, "Focus right")], ["Super Y", ""]);
    assert!(!says(&app, "has no key now"), "that was meant");
}

#[test]
fn ten_workspaces_change_as_one_row() {
    let (mut app, asked) = page("none");
    click(&mut app, "Go to one");
    app.key_caught("Ctrl+Alt+B", "", Caught::Fits);
    assert!(says(&app, "one of the digits") && says(&app, WAITS));
    sent(&asked);
    app.key_caught("Ctrl+Alt+4", "", Caught::Fits);
    let now = sent(&asked).remove(0);
    assert!(now.contains("Ctrl+Alt+1=workspace-1 ") && now.contains("Ctrl+Alt+0=workspace-10") && now.contains("Mod+0=none"), "{now}");
    assert_eq!(keys_of(&app, "Go to one"), "Ctrl Alt 1  0");
    click(&mut app, "Go to one");
    app.key_caught("Mod+Shift+4", "move-to-workspace-4", Caught::Fits);
    assert!(says(&app, "Super+Shift+1\u{2013}0 is \u{201c}Move to workspace 1\u{2013}10\u{201d}."), "{:?}", words(&app));
    click(&mut app, "Swap them");
    assert_eq!([keys_of(&app, "Go to one"), keys_of(&app, "Move the column to one")], ["Super Shift 1  0", "Ctrl Alt 1  0"]);
    // One of them is something else's.
    let (app, _) = page("Mod+3=close Mod+Q=workspace-3 Mod+4=none");
    assert_eq!([keys_of(&app, "Go to one (not 3, 4)"), keys_of(&app, "Go to workspace 3")], ["Super 1  0", "Super Q"]);
}

#[test]
fn an_app_and_a_command_get_keys_and_are_started_by_them() {
    let (mut app, asked) = page("none");
    let type_in = |app: &mut AppState, text: &str| text.chars().for_each(|c| app.settings_key(Key::Text(c.into())));
    click(&mut app, "Add a shortcut");
    app.settings_shortcuts.form.as_mut().unwrap().apps = ["Files", "Firefox"].map(super::tests::app).to_vec().into();
    type_in(&mut app, "fox");
    assert!(says(&app, "Firefox") && says(&app, "Run \u{201c}fox\u{201d}") && !says(&app, "Files"));
    assert!(!app.settings_find.on, "it is no search for a setting");
    app.settings_key(Key::Enter);
    app.key_caught("Mod+B", "", Caught::Fits);
    assert_eq!(sent(&asked), ["catch", "binds: Mod+B=shell"]);
    assert_eq!(keys_of(&app, "Firefox"), "Super B");
    // A command, on a key of xic's.
    click(&mut app, "Add a shortcut");
    type_in(&mut app, "foot -e htop");
    click(&mut app, "Run \u{201c}foot -e htop\u{201d}");
    app.key_caught("Mod+Q", "close", Caught::Fits);
    assert!(says(&app, "Use it anyway?") && !says(&app, "Swap them"), "it has no key to give for it");
    click(&mut app, "Use it");
    assert_eq!(sent(&asked), ["catch", "binds: Mod+B=shell Mod+Q=shell"]);
    let kept: Vec<Command> = app.commands.all.clone();
    assert_eq!(kept, [
        Command { id: 1, name: "Firefox".into(), run: Run::App("firefox.desktop".into()), key: Some("Mod+B".into()) },
        Command { id: 2, name: "foot -e htop".into(), run: Run::Line("foot -e htop".into()), key: Some("Mod+Q".into()) },
    ]);
    app.shell_key("Mod+Q");
    assert_eq!(app.started.pop().unwrap(), ["sh", "-c", "foot -e htop"]);
    app.shell_key("Num1");
    assert!(app.started.is_empty(), "that is for the soundboard");
    // Gone, its key does again what it did.
    click(&mut app, "foot -e htop");
    click(&mut app, "Remove");
    assert_eq!(sent(&asked), ["catch", "enough", "binds: Mod+B=shell"]);
    assert_eq!((app.commands.all.len(), keys_of(&app, "Close").as_str()), (1, "Super Q"));
}

#[test]
fn something_of_xics_can_have_a_second_key() {
    let (mut app, asked) = page("none");
    app.settings_shortcuts.form = Some(Form { typed: "close".into(), apps: Vec::new().into() });
    assert_eq!(app.settings_shortcuts.form.as_ref().unwrap().found()[0], New::Does("close".into()));
    app.settings_key(Key::Enter);
    app.key_caught("Mod+Q", "close", Caught::Fits);
    assert!(says(&app, "Super+Q does that already"));
    app.key_caught("Mod+X", "", Caught::Fits);
    assert_eq!(sent(&asked).last().unwrap(), "binds: Mod+X=close");
    assert_eq!([keys_of(&app, "Close"), keys_of(&app, "Close the window")], ["Super Q", "Super X"]);
    click(&mut app, "Close the window");
    click(&mut app, "Remove");
    assert_eq!(sent(&asked).last().unwrap(), "binds: none");
}

#[test]
fn a_clips_key_takes_one_of_xics() {
    let (mut app, asked) = page("none");
    click(&mut app, "Save a game's last seconds");
    app.key_caught("Mod+Q", "close", Caught::Fits);
    click(&mut app, "Swap them");
    // The bind first: xic refuses a key that does something.
    assert_eq!(sent(&asked), ["catch", "binds: Mod+Q=none Mod+Shift+P=close", "clip-key: Mod+Q"]);
    click(&mut app, "Save a game's last seconds");
    click(&mut app, "Turn off");
    assert_eq!(sent(&asked).last().unwrap(), "clip-key: none");
    assert_eq!(keys_of(&app, "Save a game's last seconds"), "");
}

#[test]
fn alt_tab_can_only_be_given_up() {
    let (mut app, asked) = page("none");
    click(&mut app, "Switch window");
    assert!(says(&app, "No other key can do that.") && !says(&app, WAITS) && sent(&asked).is_empty());
    click(&mut app, "Turn off");
    assert_eq!(sent(&asked), ["binds: Alt+Tab=none"]);
    // One whose key is wanted cannot take another for it.
    let (mut app, _) = page("none");
    click(&mut app, "Close");
    app.key_caught("Alt+Tab", "switch-window", Caught::Fits);
    assert!(says(&app, "Super+Tab").eq(&false) && says(&app, "Alt+Tab is \u{201c}Switch window\u{201d}.") && !says(&app, "Swap them"));
}

/// Near the end of what is seen, it is opened into sight, and the other cards
/// stay on their sides.
#[test]
fn what_is_open_is_seen_whole() {
    let (mut app, _) = page("none");
    let lines = app.shortcut_changes().len() as u8;
    for k in 0..lines {
        for from in [0, 9999] {
            app.settings_scroll = from;
            app.settings_press(Act::KeyLine(k).target());
            let v = app.settings_view(0);
            let d = super::super::layout(&v, None, &fonts(), &SetAnim::default(), app.settings_scroll);
            let there = d.hits.iter().find(|h| h.target == Do::Stay.act().target()).unwrap_or_else(|| panic!("line {k} is out of sight"));
            assert_eq!(there.area.h, SEG_H - 2, "line {k} is cut");
            app.settings_press(Do::Stay.act().target());
        }
    }
    let side = |app: &AppState, text: &str| whole(&app.settings_view(0), PAGE_SHORTCUTS, &fonts()).0.iter().find_map(|i| if let Item::Text { text: t, rect, .. } = i { (t == text).then_some(rect.x) } else { None }).unwrap();
    let before = side(&app, "Go to one");
    click(&mut app, "Focus left, right");
    assert_eq!(side(&app, "Go to one"), before);
}

#[test]
fn leaving_the_page_gives_the_keys_back() {
    type Leave = fn(&mut AppState);
    let ways: [Leave; 4] = [|app| app.settings_press(Act::Nav(0, PAGE_BAR).target()), |app| app.settings_press(Act::Find.target()), |app| app.toggle_settings(), |app| app.finish_settings_close()];
    for leave in ways {
        let (mut app, asked) = page("none");
        click(&mut app, "Close");
        sent(&asked);
        leave(&mut app);
        assert_eq!(sent(&asked), ["enough"]);
        app.key_caught("Mod+X", "", Caught::Fits);
        assert!(sent(&asked).is_empty(), "nothing is changed any more");
    }
}

#[test]
fn an_older_xic_shows_them_and_changes_none() {
    let (mut app, asked) = page("none");
    let old: Vec<Setting> = app.backend.as_ref().unwrap().settings().iter().filter(|s| s.name != BINDS).cloned().collect();
    app.backend = Some(Box::new(Xic { settings: old, asked: asked.clone(), ..Default::default() }));
    let (_, hits, _) = whole(&app.settings_view(0), PAGE_SHORTCUTS, &fonts());
    assert!(hits.is_empty() && says(&app, "older one") && says(&app, "Close"));
    app.settings_press(Act::KeyLine(0).target());
    app.settings_press(Do::Add.act().target());
    assert!(app.settings_shortcuts == State::default() && asked.borrow().is_empty());
}

#[test]
fn those_the_user_chose_are_said_as_they_are_and_none_that_does_nothing() {
    let (mut app, _) = page("none");
    let mut set = |name: &str, value: &str| {
        let mut settings = app.backend.as_ref().unwrap().settings().to_vec();
        settings.retain(|s| s.name != name);
        settings.push(setting(name, value, value));
        app.backend = Some(Box::new(Xic { settings, ..Default::default() }));
        let v = app.settings_view(0);
        let told = v.xic.unwrap();
        let sounds = [(Some(1), "Num1".to_string(), "Wow".to_string())];
        let all = lines(&Keys::new(&told, &sounds, &[]), &told, None);
        all.into_iter().flat_map(|(_, l)| l).map(|l| format!("{}: {}", l.does, l.words())).collect::<Vec<_>>()
    };
    let has = |all: &[String], line: &str| all.iter().any(|l| l == line);
    let some = set("clip-key", "Mod+Alt+F9");
    for line in ["Save a game's last seconds: Super Alt F9", "Launcher: Super", "Launcher: Super Backspace", "Wow: Num1"] {
        assert!(has(&some, line), "{line}: {some:?}");
    }
    assert!(!set("clips", "off").iter().any(|l| l.starts_with("Save a game")));
    let fewer = set("super-launcher", "off");
    assert!(!has(&fewer, "Launcher: Super") && has(&fewer, "Launcher: Super Backspace"));
}

/// In every state of the page.
#[test]
fn every_one_of_them_is_there_and_none_on_another() {
    let f = fonts();
    let commands = vec![Command { id: 1, name: "Firefox".into(), run: Run::Line("firefox".into()), key: Some("Mod+B".into()) }];
    for what in ["", "wait", "ask", "two", "new", "find"] {
        let mut v = View { xic: Some(told()), sounds: vec![(Some(1), "Num1".into(), "Wow".into())], commands: commands.clone(), shortcuts: state(Some(what.into())), ..view(1) };
        v.xic.as_mut().unwrap().iter_mut().filter(|s| s.name == BINDS).for_each(|s| s.value = "Mod+B=shell Mod+X=close Mod+V=none Mod+3=none Alt+O=focus-right Mod+L=none".into());
        let (items, hits, names) = whole(&v, PAGE_SHORTCUTS, &f);
        let told = v.xic.as_deref().unwrap();
        let all: Vec<Line> = lines(&Keys::new(told, &v.sounds, &v.commands), told, v.shortcuts.line()).into_iter().flat_map(|(_, l)| l).collect();
        assert_eq!(names.len(), all.len() + 1, "and what adds one");
        let changing = all.iter().filter(|l| !l.slots.is_empty()).count();
        let pressed = hits.iter().filter(|h| Act::KeyLine(0).code().0 == if let Target::Setting(k, ..) = h.target { k } else { 0 }).count();
        assert_eq!(pressed, changing, "{what}");
        let words: Vec<(Rect, &String)> = items.iter().filter_map(|i| if let Item::Text { rect, text, .. } = i { Some((*rect, text)) } else { None }).collect();
        for (k, (a, one)) in words.iter().enumerate() {
            for (b, other) in &words[k + 1..] {
                let both = Rect::intersect(*a, *b);
                assert!(both.w == 0 || both.h == 0, "{what}: {one:?} at {a:?} is on {other:?} at {b:?}");
            }
        }
    }
}

#[test]
fn what_is_kept_of_a_move_is_what_was_asked_about() {
    let step = Step::Asks { moves: vec![Move { who: Who::Does("close".into()), from: None, to: "Mod+V".into() }], swap: false, says: Vec::new() };
    let labels = |step: &Step| below(step, Some("Turn off"), true).into_iter().flat_map(|b| if let Bit::Buttons(all) = b { all } else { Vec::new() }).map(|(label, _)| label).collect::<Vec<_>>();
    assert_eq!(labels(&step), ["Use it", "Cancel"]);
    assert_eq!(labels(&Step::Waits(Vec::new())), ["Turn off", "Reset", "Cancel"]);
}

#[test]
fn a_question_mark_opens_them_and_goes_back() {
    let (mut app, _) = page("none");
    app.settings_show(PAGE_BAR);
    let ask = |app: &mut AppState| app.settings_key(Key::Text("?".into()));
    ask(&mut app);
    assert_eq!((app.settings_page, app.settings_find.on), (PAGE_SHORTCUTS, false));
    ask(&mut app);
    assert_eq!(app.settings_page, PAGE_BAR);
    app.settings_press(Act::Keys.target());
    assert_eq!(app.settings_page, PAGE_SHORTCUTS);
}
