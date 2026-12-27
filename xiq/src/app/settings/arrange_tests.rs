use super::super::shell::Drawn;
use super::super::tests::{fonts, one_monitor, view};
use super::*;

/// Past the pictures of the styles.
const SCROLL: u32 = bar::ABOVE - 60;

/// The Bar page of the only monitor, which has the notch, as laid out, scrolled
/// to the parts.
fn open() -> AppState {
    let mut app = one_monitor();
    app.bar_prefs.monitors.insert("A".into(), crate::app::scale::BarMon { style: STYLE_NOTCH, ..Default::default() });
    app.settings_scroll = SCROLL;
    app.settings = Some(0);
    app.settings_page = PAGE_BAR;
    app
}

fn drawn(app: &AppState) -> Drawn {
    super::super::layout(&app.settings_view(0), None, &fonts(), &SetAnim::default(), app.settings_scroll)
}

fn row(app: &AppState, part: Part) -> Rect {
    let target = Act::PartMove(part as u8).target();
    drawn(app).hits.iter().find(|h| h.target == target).expect("its row is there").area
}

fn on(app: &AppState, side: Side) -> Vec<Part> {
    column(&app.bar_prefs.of("A").arranged(), side, app.bar_prefs.of("A").style)
}

/// Takes the row by its grip and moves the pointer that far.
fn take(app: &mut AppState, part: Part, by: (f64, f64)) {
    let area = row(app, part);
    let (x, y) = (area.x as f64 + 12.0, area.y as f64 + 12.0);
    let margin = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 } as f64;
    app.settings_pointer_press(Hit { area, track: area, target: Act::PartMove(part as u8).target() }, x + margin, y + margin, true);
    app.settings_drag_motion(x + margin + by.0, y + margin + by.1);
}

fn drag(app: &mut AppState, part: Part, by: (f64, f64)) {
    take(app, part, by);
    app.settings_drag_release();
}

const DOWN: f64 = PART_H as f64;

#[test]
fn a_part_is_dragged_within_its_side_and_to_the_other() {
    use Part::*;
    let mut app = open();
    assert_eq!((on(&app, Side::Left), on(&app, Side::Right)), (vec![Launcher, Workspaces], vec![Tray, NewWindows, Sound, Volume, Brightness, Net, Bluetooth, Battery, System]));
    drag(&mut app, System, (0.0, -8.0 * DOWN));
    assert_eq!(on(&app, Side::Right), [System, Tray, NewWindows, Sound, Volume, Brightness, Net, Bluetooth, Battery]);
    drag(&mut app, Tray, (0.0, 3.0 * DOWN));
    assert_eq!(on(&app, Side::Right), [System, NewWindows, Sound, Volume, Tray, Brightness, Net, Bluetooth, Battery]);
    let across = -((Columns::below(0).w + APART) as f64);
    drag(&mut app, Sound, (across, -2.0 * DOWN));
    assert_eq!((on(&app, Side::Left), on(&app, Side::Right).len()), (vec![Sound, Launcher, Workspaces], 8));
    // Far below the last of a side: at its end.
    drag(&mut app, Net, (across, 50.0 * DOWN));
    assert_eq!(on(&app, Side::Left), [Sound, Launcher, Workspaces, Net]);
    app.settings_press(Act::PartsUsual.target());
    assert_eq!(app.bar_prefs.of("A").parts, None);
}

#[test]
fn a_part_let_go_where_it_was_or_only_clicked_stays() {
    let mut app = open();
    drag(&mut app, Part::Net, (0.0, 0.3 * DOWN));
    assert_eq!(app.bar_prefs.of("A").parts, None, "nearer to its own row than to the next");
    drag(&mut app, Part::Net, (1.0, 1.0));
    assert!(app.bar_prefs.of("A").parts.is_none() && app.settings_carry.is_none());
}

/// It stays under the pointer, and goes where it is seen to go.
#[test]
fn a_part_is_dragged_on_a_scrolled_page_too() {
    let mut app = open();
    app.settings_scroll = 60;
    let before = row(&app, Part::Sound);
    take(&mut app, Part::Sound, (0.0, 2.0 * DOWN));
    assert_eq!(row(&app, Part::Sound).y, before.y + 2 * PART_H);
    app.settings_drag_release();
    assert_eq!(row(&app, Part::Sound).y, before.y + 2 * PART_H);
    assert_eq!(on(&app, Side::Right)[4], Part::Sound);
}

#[test]
fn a_part_is_switched_off_and_its_text_on() {
    let mut app = open();
    app.settings_press(Act::PartShown(Part::Net as u8).target());
    app.settings_press(Act::PartText(Part::Sound as u8).target());
    let parts = app.bar_prefs.of("A").arranged();
    assert!(!parts.shows(Part::Net) && parts.of(Part::Sound).text);
    app.settings_press(Act::PartShown(Part::Net as u8).target());
    app.settings_press(Act::PartText(Part::Sound as u8).target());
    assert_eq!(app.bar_prefs.of("A").parts, None, "as it usually is again");
    app.settings_press(Act::PartShown(99).target());
    assert_eq!(app.bar_prefs.of("A").parts, None, "no such part");
}

#[test]
fn only_what_a_bar_can_show_is_offered() {
    let mut v = view(1);
    v.page = PAGE_BAR;
    let has = |v: &View, act: Act| super::super::layout(v, None, &fonts(), &SetAnim::default(), SCROLL).hits.iter().any(|h| h.target == act.target());
    assert!(!has(&v, Act::PartMove(Part::Title as u8)), "the notch has the song there");
    v.mons[0].bar.style = STYLE_FULL;
    assert!(has(&v, Act::PartMove(Part::Title as u8)));
    assert!(has(&v, Act::PartText(Part::Net as u8)) && !has(&v, Act::PartText(Part::Volume as u8)));
}

#[test]
fn the_size_is_chosen_from_what_fits_the_style() {
    let mut app = open();
    for act in [Act::BarWidth(3), Act::BarHeight(0), Act::BarZoom(2)] {
        app.settings_press(act.target());
    }
    let size = app.bar_prefs.of("A").size;
    assert_eq!((size.width, size.height, size.zoom), (140, 36, 120));
    app.settings_press(Act::BarStyle(STYLE_FLOAT).target());
    app.settings_press(Act::BarWidth(0).target());
    assert_eq!(app.bar_prefs.of("A").size.width, 40);
    app.settings_press(Act::BarStyle(STYLE_FULL).target());
    app.settings_press(Act::BarWidth(2).target());
    assert_eq!(app.bar_prefs.of("A").size.width, 40, "a full one has the screen's");
}
