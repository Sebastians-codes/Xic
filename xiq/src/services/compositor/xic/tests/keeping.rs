//! What is changed on the page: saved, sent again, and put back.

use super::*;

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
    assert!(saved::read(&store.file()).is_ok(), "a first start is no fault");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"gaps":"1"#).unwrap();
    assert!(saved::read(&store.file()).is_err());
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
fn what_a_workspaces_windows_are_is_chosen_from_its_bar_and_saved() {
    let store = Store::new("new-windows");
    let mut fake = store.start();
    let every = setting("new-windows", "tile", "choice tile float");
    let told = |value: &str| setting("workspace-windows", value, "text");
    let default = default_of("workspace-windows", "auto");
    let floats = |fake: &Fake| fake.app.model.comp.floats_on("A");
    // Nobody has told what they are: there is nothing to change.
    fake.app.toggle_new_windows("A");
    assert_eq!((floats(&fake), store.held().as_str()), (None, ""));
    fake.tell(&[every, told("auto"), default, done()]);
    let shows = |id: i64, active| crate::services::compositor::Workspace { id, idx: id, name: id.to_string(), output: "A".into(), active, urgent: false };
    fake.app.model.comp.workspaces = vec![shows(1, false), shows(2, true)];
    assert_eq!(floats(&fake), Some(false));
    fake.app.toggle_new_windows("A");
    assert_eq!(store.held(), r#"{"workspace-windows":"2@float"}"#);
    fake.tell(&[told("2@float"), done()]);
    fake.app.model.comp.workspaces = vec![shows(1, false), shows(2, true)];
    assert_eq!(floats(&fake), Some(true));
    fake.app.toggle_new_windows("A");
    assert_eq!(store.held(), "{}", "tiled is what they are everywhere");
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
}

#[test]
fn a_theme_changed_while_locked_is_set_once_unlocked() {
    let mut fake = two_windows();
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), done(), locked(1)]);
    fake.asked();
    let backend = fake.app.backend.take().unwrap();
    let ink = [0x1c, 0x1c, 0x24, 0xff];
    backend.theme(with_accent(ink), TURNS);
    assert_eq!(fake.asked(), [], "xic takes no settings while locked");
    fake.app.backend = Some(backend);
    fake.tell(&[locked(0)]);
    fake.asked();
    fake.app.backend.take().unwrap().theme(with_accent(ink), TURNS);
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
fn a_saved_shadow_wins_over_the_theme_and_the_theme_is_never_saved() {
    let store = Store::new("themed");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"shadow-colour":"ff0000"}"#).unwrap();
    let mut fake = store.start();
    let ink = [0x1c, 0x1c, 0x24, 0xff];
    fake.tell(&[setting("focus-ring", "8fb0e8", "colour"), setting("shadow-colour", "ff0000", "colour"), done()]);
    // The saved one stands in the theme's place.
    assert_eq!(fake.asked(), THEMED);
    assert_eq!(store.held(), r#"{"shadow-colour":"ff0000"}"#);
    let mut backend = fake.app.backend.take().unwrap();
    backend.forget_setting("shadow-colour");
    backend.theme(with_accent(ink), TURNS);
    assert_eq!(store.held(), "{}");
    assert!(fake.asked().ends_with(&THEMED), "the theme has the shadow again");
}

/// The windows' border was a setting of xic's own once: what is left of that
/// in the file is not to make it another than the bar's.
#[test]
fn an_earlier_border_that_was_saved_for_windows_alone_is_not_sent() {
    let store = Store::new("border");
    std::fs::create_dir_all(store.0.join("xiq")).unwrap();
    std::fs::write(store.file(), r#"{"client-ring-width":"0","focus-ring":"ff0000","gaps":"6"}"#).unwrap();
    let fake = store.start();
    assert_eq!(fake.sent, [(SET, Some(5))], "the gaps alone");
    assert!(!fake.app.backend.as_ref().unwrap().keeps("client-ring-width"));
    assert_eq!(sent_on_connect(&store), [("gaps".to_string(), "6".to_string())]);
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

/// xic is covered before it says so, and drops what it is asked meanwhile.
#[test]
fn what_the_page_set_and_xic_dropped_is_sent_again_once_unlocked() {
    let store = Store::new("dropped");
    let mut fake = store.start();
    fake.tell(&[setting("gaps", "20", "number 0 256 4"), default_of("gaps", "8"), done()]);
    fake.app.backend.as_mut().unwrap().keep_setting("gaps", "24");
    fake.asked();
    fake.tell(&[locked(1)]);
    fake.tell(&[locked(0)]);
    assert_eq!(fake.asked(), [(SET, Some(5))], "a change");
    // Put back to the default, which leaves nothing saved.
    fake.tell(&[setting("gaps", "24", "number 0 256 4"), default_of("gaps", "8"), done()]);
    fake.app.backend.as_mut().unwrap().forget_setting("gaps");
    fake.asked();
    fake.tell(&[locked(1)]);
    fake.tell(&[locked(0)]);
    assert_eq!(fake.asked(), [(SET, Some(5))], "a reset");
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
