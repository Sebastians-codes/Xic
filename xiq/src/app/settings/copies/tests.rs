use super::super::screens::tests::{value, xic as an_xic};
use super::super::tests::{fonts, one_monitor, told, view};
use super::*;
use crate::services::compositor::Window;

/// Some that are open, and one that is not.
pub fn state() -> State {
    let apps = [("com.brave.Browser", "Brave"), ("com.mitchellh.ghostty", "Ghostty"), ("steam", "steam"), ("Bitwarden", "Bitwarden")];
    let mut programs: Vec<Program> = apps.map(|(app_id, name)| Program { app_id: app_id.into(), name: name.into() }).into();
    programs.sort_by_key(|p| p.name.to_lowercase());
    State { programs: programs.into() }
}

fn app(except: &str, open: &[&str]) -> AppState {
    let mut app = one_monitor();
    let mut told = told();
    told.iter_mut().filter(|s| s.name == EXCEPT).for_each(|s| s.value = except.into());
    app.backend = Some(an_xic(told, Default::default(), Vec::new(), false));
    app.model.comp.windows = open.iter().map(|id| Window { app_id: id.to_string(), ..Default::default() }).collect();
    app.settings = Some(0);
    app.settings_show(PAGE_COPIES);
    app
}

fn programs(app: &AppState) -> Vec<&str> {
    app.settings_copies.programs.iter().map(|p| p.app_id.as_str()).collect()
}

#[test]
fn what_is_left_out_and_what_is_open_is_listed_once() {
    assert!(programs(&app("none", &[])).is_empty());
    let app = app("KeePassXC,vault", &["org.example.Zeta", "", "org.keepassxc.KeePassXC", "a,b", "org.example.Zeta", "alpha"]);
    assert_eq!(programs(&app), ["alpha", "KeePassXC", "org.example.Zeta", "vault"]);
}

#[test]
fn a_program_is_left_out_by_its_switch_and_let_in_by_it() {
    let mut app = app("vault", &["org.example.Zeta"]);
    for (k, then) in [(0, "vault,org.example.Zeta"), (1, "org.example.Zeta"), (0, "none"), (1, "vault")] {
        app.settings_press(Act::CopiesFrom(k).target());
        assert_eq!(value(&app, EXCEPT), then);
        assert_eq!(programs(&app).len(), 2, "both stay listed");
    }
    assert!(!press(&mut app, Act::CopiesFrom(9), 0, ""));
    assert_eq!(switched("Zeta,a", "org.example.zeta").as_deref(), Some("a"), "by its end, and in any case");
    let full = vec!["x"; MOST].join(",");
    assert_eq!(switched(&full, "y"), None);
}

#[test]
fn the_rest_of_the_page_is_xics_settings_and_an_older_xic_has_none() {
    let names = |xic| {
        let v = View { page: PAGE_COPIES, xic: Some(xic), copies: state(), ..view(1) };
        let page = shell::page(&v, PAGE_COPIES, None, (&fonts(), &SetAnim::default()), 0);
        page.names.into_iter().map(|n| n.name).collect::<Vec<_>>()
    };
    let all = names(told());
    assert_eq!(all[..3], ["Keep what you copy", "Forget a copy after", "How many"]);
    assert_eq!(all[3..], ["Bitwarden", "Brave", "Ghostty", "steam", "Another program"]);
    assert_eq!(names(Vec::new()), ["Nothing to choose yet"]);
}
