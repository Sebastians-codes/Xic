use super::super::tests::{fonts, one_monitor, view};
use super::*;
use crate::services::defaults::tests::{at, Home};
use crate::services::defaults::Choice;

/// Some of each, and that list open.
pub fn state(open: Option<usize>) -> State {
    let choice = |(name, says): &(&str, &str)| Choice { id: name.to_lowercase(), name: name.to_string(), says: says.to_string() };
    let row = |now: Option<usize>, all: &[(&str, &str)]| Row { now: now.map(|k| all[k].0.into()), choices: all.iter().map(choice).collect(), on: now };
    let mut rows = vec![
        row(Some(3), &[("Alacritty", "Terminal"), ("Foot", "Terminal"), ("Ghostty", ""), ("hyq", "Terminal")]),
        row(Some(1), &[("Brave", "Web Browser"), ("Firefox", "Web Browser")]),
        row(None, &[("Proton Mail", "Proton official desktop application for Proton Mail and Proton Calendar")]),
        row(Some(0), &[("files", "File Manager"), ("Nautilus", "File Manager")]),
        row(Some(0), &[("GNU Image Manipulation Program with a name that goes on", "Text Editor"), ("Micro", "Text Editor")]),
    ];
    rows.resize(KINDS.len(), Row::default());
    State { rows: rows.into(), open, ..Default::default() }
}

fn page(st: State) -> shell::Page {
    let v = View { defaults: st, ..view(1) };
    shell::page(&v, PAGE_DEFAULTS, None, (&fonts(), &SetAnim::default()), 0)
}

fn acts(page: &shell::Page) -> Vec<Act> {
    let act = |h: &Hit| if let Target::Setting(k, a, b) = h.target { Act::from_code((k, a, b)) } else { None };
    page.hits.iter().filter_map(act).collect()
}

#[test]
fn a_row_with_a_choice_has_a_button_and_its_list_when_open() {
    assert_eq!(acts(&page(state(None))), (0..5).map(Act::DefaultOpen).collect::<Vec<_>>(), "none where nothing is installed");
    let open = page(state(Some(1)));
    assert_eq!(acts(&open)[1..4], [Act::DefaultOpen(1), Act::DefaultTake(1, 0), Act::DefaultTake(1, 1)]);
    assert!(open.open.is_some());
    // Before it is opened too, for the search.
    assert_eq!(page(State::default()).names.len(), KINDS.len());
}

#[test]
fn what_is_pressed_is_kept_and_shown() {
    let home = Home::new("page");
    home.terminal("foot", "");
    home.terminal("hyq", "");
    let mut app = one_monitor();
    app.settings_defaults.places = home.places();
    refresh(&mut app);
    assert_eq!(app.settings_defaults.rows[0].now.as_deref(), Some("hyq"));
    assert!(press(&mut app, Act::DefaultOpen(0), 0, ""));
    assert_eq!(app.settings_defaults.open, Some(0));
    assert!(press(&mut app, Act::DefaultTake(0, 0), 0, ""));
    let st = &app.settings_defaults;
    assert_eq!((st.rows[0].now.as_deref(), st.open, st.note.as_str()), (Some("foot"), None, ""));
    assert_eq!(home.text("config/xdg-terminals.list"), "foot.desktop\n");
    assert!(!press(&mut app, Act::DefaultTake(0, 9), 0, ""), "there is none such");
    assert!(!press(&mut app, Act::DefaultTake(at("Email") as u8, 0), 0, ""));
}

#[test]
fn one_that_is_gone_or_cannot_be_kept_is_said() {
    let home = Home::new("gone");
    home.terminal("foot", "");
    let mut app = one_monitor();
    app.settings_defaults.places = home.places();
    refresh(&mut app);
    std::fs::remove_file(home.0.join("data/applications/foot.desktop")).unwrap();
    press(&mut app, Act::DefaultTake(0, 0), 0, "");
    assert!(!app.settings_defaults.note.is_empty());
    assert!(app.settings_defaults.rows[0].choices.is_empty());
    press(&mut app, Act::DefaultOpen(0), 0, "");
    assert!(app.settings_defaults.note.is_empty());
}
