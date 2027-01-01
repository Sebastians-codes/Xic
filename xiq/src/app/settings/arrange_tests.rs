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
    assert_eq!((on(&app, Side::Left), on(&app, Side::Right)), (vec![Launcher, Workspaces], vec![Tray, NewWindows, Sound, Volume, Brightness, Net, Bluetooth, Battery, Pulse, System]));
    drag(&mut app, System, (0.0, -9.0 * DOWN));
    assert_eq!(on(&app, Side::Right), [System, Tray, NewWindows, Sound, Volume, Brightness, Net, Bluetooth, Battery, Pulse]);
    drag(&mut app, Tray, (0.0, 3.0 * DOWN));
    assert_eq!(on(&app, Side::Right), [System, NewWindows, Sound, Volume, Tray, Brightness, Net, Bluetooth, Battery, Pulse]);
    let across = -((Columns::below(0, STYLE_NOTCH).w + APART) as f64);
    drag(&mut app, Sound, (across, -2.0 * DOWN));
    assert_eq!((on(&app, Side::Left), on(&app, Side::Right).len()), (vec![Sound, Launcher, Workspaces], 9));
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

/// The same page for a bar that is as wide as the screen.
fn open_full() -> AppState {
    let mut app = open();
    app.settings_press(Act::BarStyle(STYLE_FULL).target());
    app
}

#[test]
fn the_clock_and_the_date_are_dragged_out_of_the_middle_and_others_into_it() {
    use Part::*;
    let mut app = open_full();
    assert_eq!(on(&app, Side::Middle), [Clock, Date]);
    let across = (Columns::below(0, STYLE_FULL).w + APART) as f64;
    drag(&mut app, Clock, (across, 50.0 * DOWN));
    drag(&mut app, Date, (-across, 0.0));
    assert_eq!((on(&app, Side::Middle), on(&app, Side::Left)[0], on(&app, Side::Right).last()), (vec![], Date, Some(&Clock)));
    drag(&mut app, Workspaces, (across, -2.0 * DOWN));
    assert_eq!((on(&app, Side::Middle), on(&app, Side::Left)), (vec![Workspaces], vec![Date, Launcher, Title]));
    app.settings_press(Act::PartsUsual.target());
    assert_eq!((app.bar_prefs.of("A").parts, on(&app, Side::Middle)), (None, vec![Clock, Date]));
}

#[test]
fn a_classic_bar_s_clock_and_date_are_switched_among_its_parts() {
    let mut app = open_full();
    let has = |app: &AppState, act: Act| drawn(app).hits.iter().any(|h| h.target == act.target());
    assert!(has(&app, Act::PartShown(Part::Clock as u8)) && !has(&app, Act::PartsUsual));
    app.settings_press(Act::PartShown(Part::Clock as u8).target());
    app.settings_press(Act::PartShown(Part::Date as u8).target());
    let bar = app.bar_prefs.of("A");
    assert_eq!((bar.clock, bar.date, bar.parts), (false, false, None));
    assert!(has(&app, Act::PartsUsual));
    app.settings_press(Act::PartsUsual.target());
    let bar = app.bar_prefs.of("A");
    assert!(bar.clock && bar.date);
    // The notch has them in its middle, where they stay.
    app.settings_press(Act::BarStyle(STYLE_NOTCH).target());
    assert!(!has(&app, Act::PartShown(Part::Clock as u8)));
}

#[test]
fn what_is_in_the_middle_is_there_again_after_a_while_with_the_notch() {
    use Part::*;
    let mut app = open_full();
    let across = (Columns::below(0, STYLE_FULL).w + APART) as f64;
    drag(&mut app, Tray, (-across, 0.0));
    assert_eq!(on(&app, Side::Middle), [Tray, Clock, Date]);
    app.settings_press(Act::BarStyle(STYLE_NOTCH).target());
    assert_eq!(on(&app, Side::Right)[..2], [Tray, NewWindows]);
    // Let go where it was, and another one moved.
    drag(&mut app, Tray, (0.0, 0.2 * DOWN));
    drag(&mut app, System, (0.0, -2.0 * DOWN));
    app.settings_press(Act::BarStyle(STYLE_FULL).target());
    assert_eq!(on(&app, Side::Middle), [Tray, Clock, Date]);
    assert_eq!(on(&app, Side::Right).last(), Some(&Pulse));
}
