use super::super::screens::tests::{value, xic as an_xic};
use super::super::tests::{fonts, one_monitor, told, view};
use super::*;

const LIST: &str = "\
! model
  pc105           Generic 105-key PC

! layout
  gb              English (UK)
  us              English (US)
  de              German
  at              German (Austria)
  se              Swedish
  custom          A user-defined custom Layout

! variant
  dvorak          us: English (Dvorak)
  nodeadkeys      de: German (no dead keys)
  dvorak          de: German (Dvorak)
  us_dvorak       se: Swedish (Dvorak, intl.)

! option
  grp             Switching to another layout
  caps:escape     Make Caps Lock an additional Esc
";

/// Those languages, and that typed.
pub fn state(typed: Option<String>) -> State {
    State { nested: false, all: read(LIST).into(), typed }
}

fn found(typed: &str, chosen: &[&str]) -> Vec<String> {
    state(Some(typed.into())).found(chosen).iter().map(|l| l.code.clone()).collect()
}

#[test]
fn the_list_is_read_with_its_variants_and_nothing_else_of_it() {
    let all = read(LIST);
    let codes: Vec<&str> = all.iter().map(|l| l.code.as_str()).collect();
    assert_eq!(codes, ["gb", "us", "de", "at", "se", "us(dvorak)", "de(nodeadkeys)", "de(dvorak)", "se(us_dvorak)"]);
    assert_eq!(state(None).name("se(us_dvorak)"), "Swedish (Dvorak, intl.)");
    assert_eq!(state(None).name("xx"), "xx", "one that is not there is called what xkb calls it");
    assert_eq!(read(""), []);
    assert_eq!(read("! layout\nus\n\n! variant\n  a  no layout"), [], "lines that say too little");
}

#[test]
fn a_language_is_found_by_its_name_and_its_code() {
    assert_eq!(found("german", &[]), ["de", "at", "de(nodeadkeys)", "de(dvorak)"], "the plain ones first");
    assert_eq!(found("GERMAN dvo", &[]), ["de(dvorak)"]);
    assert_eq!(found("se", &["us"])[0], "se");
    assert_eq!(found("dvorak", &["us(dvorak)"]), ["de(dvorak)", "se(us_dvorak)"], "not what is chosen already");
    assert_eq!(found("", &["gb", "us"]).len(), 7);
    assert!(found("klingon", &[]).is_empty());
}

/// The page on an xic with those languages.
fn chosen(languages: &str) -> AppState {
    let mut app = one_monitor();
    let mut told = told();
    told.iter_mut().filter(|s| s.name == LAYOUTS).for_each(|s| s.value = languages.into());
    app.backend = Some(an_xic(told, Default::default(), Vec::new(), false));
    (app.settings, app.settings_page) = (Some(0), PAGE_KEYBOARD);
    app.settings_keyboard = state(None);
    app
}

fn typed(app: &mut AppState, text: &str) {
    text.chars().for_each(|c| app.settings_key(Key::Text(c.into())));
}

#[test]
fn accepts_a_language_typed_and_puts_it_last() {
    let mut app = chosen("us,se");
    app.settings_press(Act::LanguageAdd.target());
    typed(&mut app, "quit german");
    (0..2).for_each(|_| app.settings_key(Key::BackWord));
    assert_eq!(app.settings_keyboard.typed.as_deref(), Some(""));
    typed(&mut app, "german d");
    app.settings_key(Key::Backspace);
    app.settings_key(Key::Enter);
    assert_eq!(value(&app, LAYOUTS), "us,se,de");
    assert_eq!(app.settings_keyboard.typed, None);
    app.settings_press(Act::LanguageAdd.target());
    app.settings_press(Act::LanguageTake(2).target());
    assert_eq!(value(&app, LAYOUTS), "us,se,de,us(dvorak)");
}

#[test]
fn rejects_a_fifth_language_and_one_that_is_not_there() {
    let mut app = chosen("us,se,de,gb");
    app.settings_press(Act::LanguageAdd.target());
    assert_eq!(app.settings_keyboard.typed, None);
    app.settings_keyboard.typed = Some("german".into());
    app.settings_key(Key::Enter);
    assert_eq!(value(&app, LAYOUTS), "us,se,de,gb");
    let mut app = chosen("us");
    app.settings_press(Act::LanguageAdd.target());
    typed(&mut app, "klingon");
    app.settings_key(Key::Enter);
    app.settings_press(Act::LanguageTake(0).target());
    assert_eq!((value(&app, LAYOUTS).as_str(), app.settings_keyboard.typed.as_deref()), ("us", Some("klingon")));
}

#[test]
fn a_language_goes_up_and_away_but_the_last_one_stays() {
    let mut app = chosen("us,se,de");
    app.settings_press(Act::LanguageUp(2).target());
    assert_eq!(value(&app, LAYOUTS), "us,de,se");
    app.settings_press(Act::LanguageUp(1).target());
    assert_eq!(value(&app, LAYOUTS), "de,us,se");
    for none in [Act::LanguageUp(0), Act::LanguageUp(3), Act::LanguageRemove(3)] {
        app.settings_press(none.target());
        assert_eq!(value(&app, LAYOUTS), "de,us,se", "{none:?}");
    }
    for left in ["us,se", "se", "se"] {
        app.settings_press(Act::LanguageRemove(0).target());
        assert_eq!(value(&app, LAYOUTS), left);
    }
}

#[test]
fn caps_lock_is_chosen_by_the_same_row_as_xics_other_settings() {
    let mut app = chosen("us,se");
    let row = told().iter().position(|s| s.name == "caps-lock").unwrap() as u8;
    app.settings_press(Act::XicChoose(row, 2).target());
    assert_eq!(value(&app, "caps-lock"), "ctrl");
}

#[test]
fn letters_look_for_a_setting_again_once_no_language_is_looked_for() {
    let mut app = chosen("us,se");
    app.settings_press(Act::LanguageAdd.target());
    typed(&mut app, "q");
    assert!(!app.settings_find.on && !app.settings_anim.closing);
    app.settings_press(Act::LanguageAdd.target());
    typed(&mut app, "f");
    assert!(app.settings_find.on);
}

/// What is on the page, and the names on it.
fn page(keyboard: State, xic: Vec<crate::services::compositor::Setting>) -> (Vec<Target>, Vec<String>) {
    let (f, anim) = (fonts(), SetAnim::default());
    let v = View { page: PAGE_KEYBOARD, keyboard, xic: Some(xic), ..view(1) };
    let mut c = Ctx::new(&v, PAGE_KEYBOARD, None, (&f, &anim), Rect::new(SIDE_W, 100, W - SIDE_W, 9000), 0);
    layout(&mut c, &v, &v.mons[0]);
    c.end();
    assert!(c.hits.iter().all(|h| h.area.x >= X0 - CARD_X && h.area.right() <= X1 + CARD_X));
    (c.hits.iter().map(|h| h.target).collect(), c.names.iter().map(|n| n.name.clone()).collect())
}

#[test]
fn the_page_has_what_can_be_done_and_says_where_it_does_nothing() {
    let has = |hits: &[Target], act: Act| hits.contains(&act.target());
    let (hits, names) = page(state(Some("german".into())), told());
    assert_eq!(names, ["English (US)", "Swedish", "Add a language", "Caps Lock is", "Super alone opens the launcher"]);
    for act in [Act::LanguageRemove(0), Act::LanguageUp(1), Act::LanguageAdd, Act::LanguageField, Act::LanguageTake(3)] {
        assert!(has(&hits, act), "{act:?}");
    }
    assert!(!has(&hits, Act::LanguageUp(0)) && !has(&hits, Act::LanguageTake(4)));

    let (hits, _) = page(state(None), told());
    assert!(!has(&hits, Act::LanguageField) && !has(&hits, Act::LanguageTake(0)));
    let (_, names) = page(State { nested: true, ..state(None) }, told());
    assert_eq!(names[0], "This changes nothing here");
    let (hits, names) = page(state(None), Vec::new());
    assert_eq!((hits, names), (vec![], vec!["Nothing to choose yet".to_string()]), "an older xic");
}
