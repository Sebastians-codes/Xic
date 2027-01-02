use std::fs;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use qxtui::anim::Clock;
use qxtui::core::Ui;
use qxtui::core::theme::Theme;
use qxtui::geom::Size;
use qxtui::render::Style;
use qxtui::terminal::{HeadlessTerminal, Key};
use qxtui::widgets::Label;

use super::*;
use crate::preview::bar::Does;
use crate::preview::stage::Stage;
use crate::preview::view::HOLDS;
use crate::preview::{Thumbs, Types};

struct Window;

impl App for Window {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Rig {
    ui: Ui<Window>,
    viewer: Id<Viewer>,
}

impl Rig {
    /// The viewer on a file that ffmpeg makes, twice, so that there is a strip.
    fn new(test: &str, name: &str, mime: &'static str, source: &str) -> Self {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders");
        let folder = tests.join(test);
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (one, two) = (folder.join(name), folder.join(format!("2{name}")));
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", source]);
        assert!(command.arg(&one).status().unwrap().success());
        fs::copy(&one, &two).unwrap();
        let types: Types = Arc::new(move |_| mime.to_owned());
        let preview = Preview::new(types, Thumbs::new(&folder.join("cache")));
        let mut ui = Ui::new(100, 30);
        ui.root(Label::new(""));
        let viewer = ui.open(Viewer::new(preview, vec![one, two], 0));
        Self { ui, viewer }
    }

    fn wait_for(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let begun = Instant::now();
        loop {
            self.ui.frame(&mut Window, &mut Vec::new());
            if is_so(self) {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn viewer(&self) -> &Viewer {
        self.ui.get(self.viewer).unwrap()
    }

    fn stage(&self) -> Option<&Stage> {
        self.ui.get(self.viewer().preview?)?.stage()
    }

    fn mouse(&mut self, kind: MouseKind, button: i32, at: Point) {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x: at.x, y: at.y, button, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut Window, &event);
        self.ui.frame(&mut Window, &mut Vec::new());
    }

    fn click(&mut self, at: Point) {
        self.mouse(MouseKind::Press, 0, at);
        self.mouse(MouseKind::Release, 0, at);
    }

    /// Holds what is at `from`, and lets it go over the small pictures.
    fn drag_to_strip(&mut self, from: Point) {
        self.mouse(MouseKind::Press, 0, from);
        for at in [Point::new(from.x - 3, from.y), STRIP] {
            self.mouse(MouseKind::Motion, 0, at);
        }
        self.mouse(MouseKind::Release, 0, STRIP);
    }
}

const MIDDLE: Point = Point::new(50, 12);
/// Between the small pictures and the box's edge.
const STRIP: Point = Point::new(8, 27);

#[test]
fn two_clicks_on_a_picture_go_closer_and_it_follows_only_a_held_button() {
    let mut rig = Rig::new("viewer-picture", "a.png", "image/png", "testsrc2=s=2000x1200:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.fit.is_some()));
    let percent = |rig: &Rig| rig.stage().unwrap().loupes().next().unwrap().percent();
    let seen = |rig: &Rig| rig.stage().unwrap().loupes().next().unwrap().middle();
    let fitted = percent(&rig);
    rig.click(MIDDLE);
    assert_eq!(percent(&rig), fitted);
    rig.click(MIDDLE);
    rig.wait_for("its own size", |rig| (percent(rig) - 100.0).abs() < 0.1);

    let before = seen(&rig);
    rig.drag_to_strip(MIDDLE);
    let after = seen(&rig);
    assert_ne!(after, before);
    rig.mouse(MouseKind::Motion, 3, Point::new(40, 10));
    rig.mouse(MouseKind::Motion, 3, Point::new(60, 16));
    assert_eq!((seen(&rig), rig.viewer().at), (after, 0));

    // that was no click: it takes two more
    rig.click(MIDDLE);
    assert!((percent(&rig) - 100.0).abs() < 0.1);
    rig.click(MIDDLE);
    rig.wait_for("all of it", |rig| (percent(rig) - fitted).abs() < 0.1);
}

#[test]
fn a_click_stops_a_video_and_two_give_it_the_window() {
    let source = "testsrc2=s=160x90:r=10:d=60";
    let mut rig = Rig::new("viewer-video", "a.mkv", "video/x-matroska", source);
    let standing = |rig: &Rig| rig.stage()?.run().map(|run| run.standing());
    let at = |rig: &Rig| standing(rig).map_or(0.0, |now| now.at);
    rig.wait_for("it plays", |rig| at(rig) > 0.1);
    rig.click(MIDDLE);
    assert!(standing(&rig).unwrap().paused && !rig.viewer().whole);
    let small = rig.stage().unwrap().placed().picture;
    assert_eq!(small.w, 20);
    rig.click(MIDDLE);
    assert!(!standing(&rig).unwrap().paused && rig.viewer().whole);
    rig.wait_for("all of the window", |rig| rig.stage().unwrap().placed().picture.w == 100);
    let cells = |rig: &Rig, does| {
        let placed = rig.stage().unwrap().placed();
        let own = rig.ui.rect(rig.viewer().preview.unwrap());
        let cells = placed.plan.cells(does, placed.bar).unwrap();
        Rect { x: own.x + cells.x, y: own.y + cells.y, ..cells }
    };
    let sign = cells(&rig, Does::Whole);
    rig.mouse(MouseKind::Motion, 3, Point::new(sign.x + 1, sign.y));
    rig.wait_for("what the sign is for", |rig| rig.stage().unwrap().tip.is_some());
    // the first time only back into the smaller view, where that sign is elsewhere
    let escape = KeyEvent::of(Key::Escape);
    rig.ui.dispatch_key(&mut Window, &escape);
    rig.wait_for("the smaller view", |rig| !rig.viewer().whole);
    rig.wait_for("the bar", |rig| rig.stage().unwrap().placed().picture == small);
    assert!(rig.stage().unwrap().tip.is_none());

    let line = cells(&rig, Does::Line);
    rig.drag_to_strip(Point::new(line.x + line.w / 2, line.y));
    assert!(!standing(&rig).unwrap().paused);
    let before = at(&rig);
    rig.mouse(MouseKind::Motion, 3, Point::new(line.right() - 1, line.y));
    assert!(at(&rig) - before < 5.0, "{before} {}", at(&rig));
    rig.ui.dispatch_key(&mut Window, &escape);
    rig.wait_for("the end", |rig| rig.ui.get(rig.viewer).is_none());
}

/// The sizes a red picture has had on the screen, one after the other, since `does` was done and
/// until nothing has changed for a while.
fn sizes(rig: &mut Rig, does: impl FnOnce(&mut Rig)) -> Vec<(i32, i32)> {
    let mut seen = vec![red(rig)];
    does(rig);
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(300) {
        rig.ui.frame(&mut Window, &mut Vec::new());
        let now = red(rig);
        if seen.last() != Some(&now) {
            seen.push(now);
            since = Instant::now();
        }
        thread::sleep(Duration::from_millis(1));
    }
    seen
}

/// The columns and rows with red in them.
fn red(rig: &Rig) -> (i32, i32) {
    let screen = rig.ui.screen();
    let is_red = |x, y| {
        let cell = screen.get(x, y).unwrap();
        [cell.fg, cell.bg].iter().any(|of| of.r() > 150 && of.g() < 60 && of.b() < 60)
    };
    let Size { w, h } = rig.ui.size();
    let columns = (0..w).filter(|x| (0..h).any(|y| is_red(*x, y))).count();
    let rows = (0..h).filter(|y| (0..w).any(|x| is_red(x, *y))).count();
    (columns as i32, rows as i32)
}

#[test]
fn a_picture_goes_from_one_size_to_the_next_in_one_frame() {
    let mut rig = Rig::new("viewer-sizes", "a.png", "image/png", "color=red:s=2000x1200:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.fit.is_some()));
    // a slow machine isn't to reach the limit
    rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
    // the small ones below may come after it
    sizes(&mut rig, |_| {});
    let press = |rig: &mut Rig| {
        rig.ui.dispatch_key(&mut Window, &KeyEvent::of_char('f'));
    };
    let seen = sizes(&mut rig, press);
    let [small, whole] = seen[..] else { panic!("into the whole window: {seen:?}") };
    assert!(rig.viewer().whole && whole > small, "{seen:?}");
    assert_eq!(sizes(&mut rig, press), [whole, small], "and back");
    assert!(!rig.viewer().whole);
    // what is round it goes with the window at once, the picture keeps its size until the next
    let seen = sizes(&mut rig, |rig| rig.ui.resize(80, 28));
    let columns: Vec<i32> = seen.iter().map(|size| size.0).collect();
    assert!(matches!(columns[..], [one, two, next] if one == two && next < two), "{seen:?}");
}

#[test]
fn the_small_pictures_stay_until_those_in_other_colours_are_there() {
    let mut rig = Rig::new("viewer-strip", "a.png", "image/png", "color=red:s=200x120:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.loupe.is_some()));
    let seen = sizes(&mut rig, |_| {});
    let last = *seen.last().unwrap();
    assert!(last.1 > rig.stage().unwrap().placed().picture.h, "no small pictures: {last:?}");
    assert_eq!(sizes(&mut rig, |rig| rig.ui.set_theme(Theme::NIGHT_RGB)), [last]);
}

#[test]
fn the_pointer_is_a_hand_over_the_viewer_s_buttons() {
    let source = "testsrc2=s=160x90:r=10:d=60";
    let mut rig = Rig::new("viewer-hand", "a.mkv", "video/x-matroska", source);
    let terminal = HeadlessTerminal::new(qxtui::Size::new(100, 30)).unwrap();
    let handle = terminal.handle();
    rig.ui.connect(terminal).unwrap();
    rig.wait_for("the bar", |rig| {
        rig.stage().is_some_and(|stage| {
            stage.placed().plan.cells(Does::Whole, stage.placed().bar).is_some()
        })
    });
    let own = rig.ui.rect(rig.viewer().preview.unwrap());
    let placed = rig.stage().unwrap().placed();
    let sign = placed.plan.cells(Does::Whole, placed.bar).unwrap();
    let sign = Point::new(own.x + sign.x, own.y + sign.y);
    let close = Viewer::close_sign(rig.viewer().boxed(rig.viewer().whole, rig.ui.rect(rig.viewer)));
    let mut shape = String::new();
    let mut over = |rig: &mut Rig, at: Point| {
        handle.input(format!("\x1b[<35;{};{}M", at.x + 1, at.y + 1).as_bytes());
        // the bar fades in
        for _ in 0..5 {
            rig.ui.turn(&mut Window);
            rig.ui.drain();
            let out = String::from_utf8_lossy(&handle.take_output()).into_owned();
            if let Some((_, said)) = out.rsplit_once("\x1b]22;") {
                said.split('\x1b').next().unwrap().clone_into(&mut shape);
            }
            thread::sleep(Duration::from_millis(30));
        }
        shape.clone()
    };
    assert_eq!(over(&mut rig, sign), "pointer", "a button of the video's bar");
    assert_eq!(over(&mut rig, MIDDLE), "", "the video itself");
    assert_eq!(over(&mut rig, Point::new(close.x + 1, close.y)), "pointer", "the closing sign");
}

/// The grounds and inks of the cells of `area`, and what is written there.
fn cells(rig: &Rig, area: Rect) -> (Vec<Color>, TextStyle, String) {
    let row = rig.ui.screen().row_text(area.y);
    let said = row.chars().skip(area.x as usize).take(area.w as usize).collect();
    let cell = |x| rig.ui.screen().get(x, area.y).unwrap();
    let middle = cell(area.x + area.w / 2);
    let bold = middle.style().has(Style::BOLD);
    let style = TextStyle { fg: middle.fg, bg: middle.bg, bold };
    ((area.x..area.right()).map(|x| cell(x).bg).collect(), style, said)
}

#[test]
fn the_viewer_s_signs_are_lit_with_every_cell_that_takes_a_click_and_fade_with_its_name() {
    let mut rig = Rig::new("viewer-signs", "a.png", "image/png", "color=red:s=200x120:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.loupe.is_some()));
    let program = Some("Scribe".to_owned());
    rig.ui.with(&mut Window, rig.viewer, |viewer, cx| viewer.set_program(cx, program));
    let stage = rig.viewer().boxed(false, rig.ui.rect(rig.viewer));
    let (close, elsewhere) = (Viewer::close_sign(stage), rig.viewer().program_sign(stage).unwrap());
    let theme = rig.ui.theme().clone();
    let tones = Tones::of(&theme);
    let away = |rig: &mut Rig| rig.mouse(MouseKind::Motion, 0, MIDDLE);
    let quiet = TextStyle { fg: tones.text, bg: tones.stage, bold: true };
    for (area, said, lit) in
        [(close, " x ", theme.danger.to_rgb()), (elsewhere, " ↗ ", tones.track)]
    {
        away(&mut rig);
        assert_eq!(cells(&rig, area), (vec![tones.stage; 3], quiet, said.to_owned()));
        for x in area.x..area.right() {
            away(&mut rig);
            rig.mouse(MouseKind::Motion, 0, Point::new(x, area.y));
            let (grounds, style, _) = cells(&rig, area);
            assert_eq!((grounds, style.bold), (vec![lit; 3], true), "{said} from {x}");
            assert!(
                (style.fg.to_rgb().luma() - lit.luma()).abs() > 60,
                "{said} is read on its ground"
            );
        }
    }

    away(&mut rig);
    rig.ui.with(&mut Window, rig.viewer, |viewer, cx| {
        viewer.light = 0.0;
        cx.ui.repaint();
    });
    rig.ui.frame(&mut Window, &mut Vec::new());
    for area in [close, elsewhere] {
        assert_eq!(cells(&rig, area).1.fg, tones.stage, "gone with the name");
    }

    for x in [close.x, close.right() - 1] {
        let mut rig = Rig::new("viewer-closed", "a.png", "image/png", "color=red:s=20x12:d=0.04");
        rig.ui.frame(&mut Window, &mut Vec::new());
        rig.click(Point::new(x, close.y));
        assert!(rig.ui.get(rig.viewer).is_none(), "a click at {x} closes it");
    }
}

#[test]
fn a_picture_that_takes_long_does_not_hold_the_window() {
    let mut rig = Rig::new("viewer-limit", "a.png", "image/png", "color=red:s=200x120:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.loupe.is_some()));
    rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
    rig.ui.dispatch_key(&mut Window, &KeyEvent::of_char('f'));
    rig.ui.frame(&mut Window, &mut Vec::new());
    let preview = rig.viewer().preview.unwrap();
    rig.ui.with(&mut Window, preview, |preview, _| preview.lose_coming());
    rig.ui.clock_mut().advance(HOLDS - Duration::from_millis(1));
    rig.ui.frame(&mut Window, &mut Vec::new());
    assert!(!rig.viewer().whole);
    rig.ui.clock_mut().advance(Duration::from_millis(1));
    rig.ui.frame(&mut Window, &mut Vec::new());
    assert!(rig.viewer().whole);
}

#[test]
fn the_small_pictures_go_along_while_nobody_sees_them() {
    let mut rig = Rig::new("viewer-along", "a.png", "image/png", "color=red:s=200x120:d=0.04");
    rig.wait_for("the picture", |rig| rig.stage().is_some_and(|stage| stage.loupe.is_some()));
    rig.ui.dispatch_key(&mut Window, &KeyEvent::of_char('f'));
    rig.wait_for("all of the window", |rig| rig.viewer().whole);
    let (seen, _) = rig.viewer().strip.stands();
    rig.ui.dispatch_key(&mut Window, &KeyEvent::of(Key::Right));
    // the picture is there before the cells that show it, and one the terminal takes at once
    rig.ui.frame(&mut Window, &mut Vec::new());
    let (new, at) = rig.viewer().strip.stands();
    assert_eq!((rig.viewer().at, at), (1, Some(1.0)));
    assert!(seen.is_some() && new != seen);
}

/// Whether what is written on the bar is on the screen, and whether its body is.
fn bar(rig: &Rig) -> (bool, bool) {
    let stage = rig.stage().unwrap();
    let is_written = (0..rig.ui.size().h).any(|y| rig.ui.screen().row_text(y).contains('%'));
    (is_written, stage.loupe.as_ref().is_some_and(|loupe| loupe.has_bar()))
}

#[test]
fn what_is_written_on_a_bar_never_comes_before_its_body() {
    let mut rig = Rig::new("viewer-bar", "a.png", "image/png", "color=red:s=2000x1200:d=0.04");
    rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
    rig.wait_for("the bar", |rig| rig.stage().is_some() && bar(rig) == (true, true));
    let fade = |rig: &mut Rig| {
        let begun = Instant::now();
        while bar(rig) != (false, false) || rig.viewer().light > 0.0 {
            assert!(begun.elapsed() < Duration::from_secs(20), "it stays");
            rig.ui.clock_mut().advance(Duration::from_millis(100));
            rig.ui.frame(&mut Window, &mut Vec::new());
            thread::sleep(Duration::from_millis(1));
        }
    };
    for key in ['r', 'f'] {
        fade(&mut rig);
        rig.ui.dispatch_key(&mut Window, &KeyEvent::of_char(key));
        rig.wait_for("the bar again", |rig| {
            let (is_written, has_body) = bar(rig);
            assert!(has_body || !is_written && rig.viewer().light == 0.0, "{key}");
            is_written && rig.viewer().light == 1.0
        });
    }
    assert!(rig.viewer().whole);

    // a frame that never comes doesn't keep them away
    fade(&mut rig);
    rig.stage().unwrap().loupes().for_each(|loupe| loupe.stop());
    rig.ui.dispatch_key(&mut Window, &KeyEvent::of_char('r'));
    rig.ui.frame(&mut Window, &mut Vec::new());
    assert!(!bar(&rig).0);
    rig.ui.clock_mut().advance(HOLDS);
    rig.ui.frame(&mut Window, &mut Vec::new());
    assert!(bar(&rig).0);
}
