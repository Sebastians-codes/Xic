use super::super::tests::{fonts, view, whole};
use super::*;
use crate::services::compositor::{Backend, CompState, ScreenMode, Setting, WinAction, Workspace};
use crate::ui::render::fb::Rect;
use std::cell::RefCell;
use std::rc::Rc;

/// So many screens as the page shows them, in a row, the first the primary.
pub(in crate::app::settings) fn sample(n: usize) -> PageView {
    let sizes = [((2560, 1600), 165_040), ((1920, 1080), 60_000), ((3840, 2160), 59_940), ((1280, 1024), 75_025)];
    let mut x = 0;
    let outs = sizes[..n].iter().enumerate().map(|(k, &(px, rate))| {
        let at = MonRect { x, y: 0, w: px.0, h: px.1 };
        x += px.0 as i32;
        One { named: Named { connector: format!("OUT-{k}"), key: format!("Make {k}") }, px, rate, at, scale: 120, primary: k == 0, modes: many(k, px, rate), shot: None }
    });
    let trial = Some(modes::Tried { screen: 0, size: sizes[0].0, rate: sizes[0].1, left: 15, there: true });
    PageView {
        outs: outs.collect(),
        able: true,
        moded: true,
        trial,
        changed: true,
        free: Some(std::env::var_os("XIQ_FREE").is_some()),
        workspaces: (0..10).map(|k| ((k + 1).to_string(), Some(k * n / 10))).collect(),
        held: None,
    }
}

/// As much as a monitor offers: the first more sizes than go on one line, the
/// second more rates, the third its own alone, and the last nothing.
fn many(k: usize, own: (u32, u32), rate: i32) -> Vec<ScreenMode> {
    let mode = |size, rate, first| ScreenMode { size, rate, current: first, usual: first };
    let more: Vec<_> = match k {
        0 => [(1920, 1200), (1920, 1080), (1680, 1050), (1600, 900), (1440, 900), (1280, 1024), (1280, 960), (1280, 720), (1024, 768), (800, 600), (720, 576), (640, 480)]
            .map(|size| mode(size, 60_000, false))
            .to_vec(),
        1 => [239_760, 165_000, 143_981, 120_000, 119_880, 100_000, 74_973, 59_940, 50_000, 30_000, 29_970, 25_000, 24_000, 23_976].map(|rate| mode(own, rate, false)).to_vec(),
        2 => Vec::new(),
        _ => return Vec::new(),
    };
    std::iter::once(mode(own, rate, true)).chain(more).collect()
}

fn drawn(v: &View, anim: &SetAnim) -> (Vec<Item>, Vec<Hit>) {
    let f = fonts();
    let d = super::super::layout(v, None, &f, anim, 0);
    (d.items, d.hits)
}

fn picture(hits: &[Hit], i: u8) -> Rect {
    hits.iter().find(|h| h.target == Act::ScreenDrag(i).target()).unwrap().area
}

#[test]
fn every_screen_is_on_the_canvas_beside_its_neighbour() {
    for n in 1..=4 {
        let v = View { page: PAGE_SCREENS, screens: sample(n), xic: Some(Vec::new()), ..view(n) };
        let (_, hits) = drawn(&v, &SetAnim::default());
        let all: Vec<Rect> = (0..n as u8).map(|i| picture(&hits, i)).collect();
        assert!(all.windows(2).all(|p| p[0].right() == p[1].x && p[0].y == p[1].y), "{all:?}");
        assert!(all.iter().all(|r| r.x >= X0 && r.right() <= X1 && r.h <= CANVAS.h));
    }
}

#[test]
fn a_dragged_screen_goes_with_the_pointer_and_glides_to_its_place() {
    let anim = SetAnim::default();
    let still = View { page: PAGE_SCREENS, screens: sample(2), xic: Some(Vec::new()), ..view(2) };
    let was = picture(&drawn(&still, &anim).1, 1);
    let mut held = still.clone();
    let at = held.screens.outs[1].at;
    let now = MonRect { x: at.x - 400, y: at.y + 700, ..at };
    held.screens.held = Some((1, now, at));
    let moved = picture(&drawn(&held, &anim).1, 1);
    assert!(moved.x < was.x && moved.y > was.y, "at once: {moved:?} from {was:?}");
    // Let go, it is not there yet, and then it is.
    let let_go = picture(&drawn(&still, &anim).1, 1);
    assert_eq!(let_go, moved);
    let mut anim = anim;
    for _ in 0..60 {
        anim.step(0.01);
    }
    assert_eq!(picture(&drawn(&still, &anim).1, 1), was);
}

#[test]
fn a_rate_is_said_as_it_is_known() {
    assert_eq!([165_040, 60_000, 59_940, 143_856].map(hertz), ["165 Hz", "60 Hz", "59.94 Hz", "143.86 Hz"].map(String::from));
}

#[test]
fn sizes_and_rates_are_offered_where_there_are_any() {
    let offers = |v: &View| {
        let f = fonts();
        let rows = super::super::shell::page(v, PAGE_SCREENS, None, (&f, &SetAnim::default()), 300);
        let has = |act: Act| rows.hits.iter().any(|h| h.target == act.target());
        (has(Act::ScreenSize(0)), has(Act::ScreenRate(0)), has(Act::ScreenKeep))
    };
    let on = |sel, moded| {
        let screens = PageView { moded, ..sample(4) };
        View { page: PAGE_SCREENS, sel, room: 4000, screens, xic: Some(Vec::new()), ..view(4) }
    };
    assert_eq!(offers(&on(0, true)), (true, true, true));
    assert_eq!(offers(&on(1, true)), (true, true, false), "the first one is on trial");
    assert_eq!(offers(&on(3, true)), (false, false, false), "it can have no other");
    assert_eq!(offers(&on(0, false)), (false, false, false), "an older xic");
}

#[test]
fn an_xic_that_cannot_be_told_is_not_asked() {
    let v = View { page: PAGE_SCREENS, screens: PageView::default(), xic: Some(Vec::new()), ..view(1) };
    let (_, hits) = drawn(&v, &SetAnim::default());
    assert!(hits.iter().all(|h| h.area.x < SIDE_W || h.area.y < PAD + TITLE_H));
}

/// An xic with that much of itself: it takes what it is told and says so.
#[derive(Default)]
struct Xic {
    settings: Vec<Setting>,
    kept: Vec<String>,
    state: CompState,
    /// What it was sent for now only, and what HDMI-A-1 offers.
    sent: Rc<RefCell<Vec<String>>>,
    modes: Vec<ScreenMode>,
}

/// One that has these settings, `placed` if it keeps where the screens are.
pub(in crate::app::settings) fn xic(settings: Vec<Setting>, sent: Rc<RefCell<Vec<String>>>, modes: Vec<ScreenMode>, placed: bool) -> Box<dyn Backend> {
    let kept = if placed { vec!["screens".into()] } else { Vec::new() };
    Box::new(Xic { settings, kept, sent, modes, ..Default::default() })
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
    fn set_setting(&self, name: &str, value: &str) {
        self.sent.borrow_mut().push(format!("{name}={value}"));
    }
    fn modes(&self, output: &str) -> &[ScreenMode] {
        if output == "HDMI-A-1" { &self.modes } else { &[] }
    }
    fn keeps(&self, name: &str) -> bool {
        self.kept.iter().any(|k| k == name)
    }
    fn keep_setting(&mut self, name: &str, value: &str) {
        self.settings.iter_mut().filter(|s| s.name == name).for_each(|s| s.value = value.into());
        self.kept.push(name.into());
    }
    fn forget_setting(&mut self, name: &str) {
        self.settings.iter_mut().filter(|s| s.name == name).for_each(|s| s.value = "auto".into());
        self.kept.retain(|k| k != name);
    }
}

/// The page on a laptop with a monitor to its left.
fn desk() -> AppState {
    desk_with(Default::default(), Vec::new())
}

/// The same with what that monitor offers, and who hears what xic is sent.
pub(super) fn desk_with(sent: Rc<RefCell<Vec<String>>>, modes: Vec<ScreenMode>) -> AppState {
    let mut app = super::super::tests::one_monitor();
    let two = Out::new(app.outs[0].output.clone());
    app.outs.push(two);
    let all = [("eDP-2", "AU 1 2", (2560, 1600), (1920, 0)), ("HDMI-A-1", "Asus 27 F9", (1920, 1080), (0, 0))];
    for (o, (name, identity, px, lies)) in app.outs.iter_mut().zip(all) {
        (o.name, o.identity) = (name.into(), identity.into());
        (o.geom_w, o.geom_h, o.logical, o.lies, o.rate) = (px.0, px.1, px, lies, 60_000);
    }
    let auto = |name: &str| Setting { name: name.into(), value: "auto".into(), takes: String::new(), shape: "text".into(), default: Some("auto".into()), kept: false };
    app.backend = Some(xic(OURS.map(auto).to_vec(), sent, modes, false));
    app.model.comp.workspaces = [(1, "eDP-2"), (2, "eDP-2"), (6, "HDMI-A-1")]
        .map(|(id, output)| Workspace { id, idx: id, name: id.to_string(), output: output.into(), active: false, urgent: false })
        .to_vec();
    (app.settings, app.settings_page) = (Some(0), PAGE_SCREENS);
    app
}

pub(in crate::app::settings) fn value(app: &AppState, name: &str) -> String {
    app.backend.as_ref().unwrap().settings().iter().find(|s| s.name == name).unwrap().value.clone()
}

#[test]
fn a_screen_dragged_to_the_other_side_is_put_there_for_good() {
    let mut app = desk();
    let k = f64::from(fit(&[MonRect { x: 0, y: 0, w: 1920, h: 1080 }, MonRect { x: 1920, y: 0, w: 2560, h: 1600 }], CANVAS, CANVAS_PAD).scale);
    let t = Act::ScreenDrag(1).target();
    let go = |app: &mut AppState, by: (f64, f64), dragged| {
        assert!(drag(app, t, DragPhase::Start { x: 0.0, y: 0.0 }));
        drag(app, t, DragPhase::Move { dx: by.0 * k, dy: by.1 * k });
        drag(app, t, DragPhase::End { dragged });
    };
    go(&mut app, (1.0, 0.0), false);
    assert_eq!((value(&app, "screens").as_str(), app.settings_tab), ("auto", Some(1)), "a click only chooses it");
    go(&mut app, (4500.0, 30.0), true);
    assert_eq!(value(&app, "screens"), "AU 1 2@1920,0*1; Asus 27 F9@4480,0*1");
    // It is shown there before xic has said so, and then where xic says.
    let shown = |app: &AppState| app.settings_view(0).screens.outs[1].at.x;
    assert_eq!(shown(&app), 4480);
    app.screen_lies(1, Some((4481, 0)), None);
    assert_eq!(shown(&app), 4481);
    assert!(app.settings_view(0).screens.changed);
    app.settings_press(Act::ScreensReset.target());
    assert_eq!(value(&app, "screens"), "auto");
    assert!(!app.settings_view(0).screens.changed);
}

#[test]
fn a_larger_scale_leaves_no_gap_and_the_rest_is_of_the_chosen_screen() {
    let mut app = desk();
    app.settings_tab = Some(1);
    app.settings_press(Act::ScreenScale(4).target());
    assert_eq!(value(&app, "screens"), "AU 1 2@960,0*1; Asus 27 F9@0,0*2");
    assert!(app.settings_view(0).screens.outs[0].primary, "the laptop's own, until another is chosen");
    app.settings_press(Act::ScreenPrimary.target());
    assert_eq!(value(&app, "primary"), "Asus 27 F9");
    assert!(app.settings_view(0).screens.outs[1].primary);
    app.settings_press(Act::ScreenWs(1).target());
    app.settings_press(Act::ScreenWs(2).target());
    assert_eq!(value(&app, "workspaces"), "Asus 27 F9@2", "the last one is there already");
}

/// The one choice is above the other, which is there only while it means something.
#[test]
fn workspaces_are_given_to_a_screen_only_where_each_has_one() {
    let mut app = desk();
    let offered = |app: &AppState| {
        let (_, hits, _) = whole(&app.settings_view(0), PAGE_SCREENS, &fonts());
        let top = |act: Act| hits.iter().find(|h| h.target == act.target()).map(|h| h.area.y);
        (top(Act::ScreenWsFree(1)), top(Act::ScreenWs(1)))
    };
    let (Some(choice), Some(which)) = offered(&app) else { panic!("{:?}", offered(&app)) };
    assert!(choice < which);
    app.settings_press(Act::ScreenWsFree(1).target());
    assert_eq!(value(&app, "free-workspaces"), "on");
    assert_eq!(offered(&app), (Some(choice), None));
    app.settings_press(Act::ScreenWsFree(0).target());
    assert_eq!((value(&app, "free-workspaces").as_str(), offered(&app)), ("off", (Some(choice), Some(which))));
}

#[test]
fn an_xic_that_knows_no_free_workspaces_is_not_asked_for_them() {
    let offers = |free| {
        let v = View { screens: PageView { free, ..sample(2) }, xic: Some(Vec::new()), ..view(2) };
        let (_, hits, _) = whole(&v, PAGE_SCREENS, &fonts());
        [Act::ScreenWsFree(1), Act::ScreenWs(1)].map(|act| hits.iter().any(|h| h.target == act.target()))
    };
    assert_eq!([offers(None), offers(Some(false)), offers(Some(true))], [[false, true], [true, true], [true, false]]);
}

#[test]
fn an_unplugged_screen_is_not_on_the_page() {
    let mut app = desk();
    app.outs[0].gone = true;
    app.settings = Some(1);
    let v = app.settings_view(1);
    assert_eq!((v.mons.len(), v.screens.outs.len(), v.sel), (1, 1, 0));
    assert_eq!(v.screens.outs[0].named.connector, "HDMI-A-1");
}
