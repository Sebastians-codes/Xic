//! One large view of a file over the window: the file on a calm ground, its name above it, and
//! the files beside it one step away.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::view::IN_VIEW;
use qxtui::anim::{AnimId, Easing, Transition};
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::keymap::Keymap;
use qxtui::core::{App, Cx, Flags, Id, Overlay, OverlayKind, View, Widget, WidgetId};
use qxtui::render::{Shape, TextStyle};
use qxtui::terminal::pictures::Colors;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect, Size};

use super::strip::{self, Strip};
use super::tones::Tones;
use super::view::NOTCH;
use super::{Preview, PreviewEvent};

/// The rows over the content: a free one, the name's, and one more.
const TOP: i32 = 3;
/// The columns at each side of it.
const SIDE: i32 = 3;
/// The smallest box that has rows to spare for the small pictures.
const LEAST: (i32, i32) = (56, 22);

/// Its signs that say what they are for.
const PROGRAM: u64 = 0;
const FOLDER: u64 = 1;

/// Its timers.
const GLIDING: u32 = 1;
const AGAIN: u32 = 2;
const WHEELED: u32 = 3;
const KEEPING: u32 = 4;
/// How long the small pictures take to the next file.
const GLIDE: Duration = Duration::from_millis(180);
/// The most files they glide past: from farther away they begin here.
const PAST: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ViewerEvent {
    /// This one of its files is asked for now.
    Went(usize),
    /// The file on the screen can't be read.
    Unreadable,
    /// The file on the screen is asked for in the program [`Viewer::set_program`] named.
    Elsewhere,
    /// The file on the screen is asked for among the others of its folder.
    Folder,
    /// The viewer is gone: how far the file it showed last had played, and how loud, of 100, and
    /// whether heard at all.
    Closed { standing: Option<(PathBuf, f64)>, volume: (i32, bool) },
}

/// Opened with [`Ui::open`](qxtui::core::Ui::open). Escape, q, Space and a press beside it
/// close it.
pub struct Viewer {
    /// Whether the files are shown small under the one on the screen.
    pub has_strip: bool,
    keys: Option<Arc<Keymap>>,
    paths: Vec<PathBuf>,
    at: usize,
    whole: bool,
    /// How much of the row above the content is to be seen.
    light: f32,
    over_close: bool,
    /// There is no window around it: it has all of the screen, and leads to the folder.
    is_alone: bool,
    over_folder: bool,
    /// The program the file on the screen can be handed to.
    program: Option<String>,
    over_program: bool,
    /// The preview until it is on the screen.
    new: Option<Preview>,
    preview: Option<Id<Preview>>,
    /// What the file on the screen says of itself.
    facts: Vec<String>,
    strip: Strip,
    gliding: Option<AnimId>,
    wheeled: Option<AnimId>,
}

/// Where everything is on the screen.
struct Places {
    stage: Rect,
    content: Rect,
    /// The small pictures; empty where there is no room for them.
    strip: Rect,
}

impl Viewer {
    /// Shows `paths[at]` in `preview`; the others are the ones to go to.
    pub fn new(mut preview: Preview, paths: Vec<PathBuf>, at: usize) -> Self {
        preview.viewer = true;
        preview.caption = false;
        preview.many = paths.len() > 1;
        let (types, thumbs) = preview.sources();
        let at = at.min(paths.len().saturating_sub(1));
        let mut strip = Strip::new(types, thumbs);
        strip.at = at as f32;
        Self {
            has_strip: true,
            keys: preview.keys.clone(),
            at,
            paths,
            whole: false,
            light: 1.0,
            over_close: false,
            is_alone: false,
            over_folder: false,
            program: None,
            over_program: false,
            new: Some(preview),
            preview: None,
            facts: Vec::new(),
            strip,
            gliding: None,
            wheeled: None,
        }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn path(&self) -> &Path {
        self.paths.get(self.at).map_or(Path::new(""), |path| path)
    }

    /// Goes through `paths` from here on; `at` is the file on the screen among them.
    pub fn set_way<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, ViewerEvent>,
        paths: Vec<PathBuf>,
        at: usize,
    ) where
        A::Msg: Send,
    {
        self.paths = paths;
        self.at = at;
        self.strip.go(at as f32);
        self.look_ahead(cx);
        cx.ui.repaint();
    }

    /// Offers to open the file on the screen in the program of this name.
    pub fn set_program<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, ViewerEvent>,
        program: Option<String>,
    ) {
        self.program = program;
        self.over_program = false;
        cx.ui.repaint();
    }

    /// From here on there is nothing behind it that one could go back to.
    pub fn stand_alone<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>) {
        self.is_alone = true;
        cx.ui.repaint();
    }

    /// Its box: nearly the whole screen, and all of a small one.
    fn boxed(&self, whole: bool, screen: Rect) -> Rect {
        if whole || self.is_alone || screen.w < 60 || screen.h < 18 {
            return screen;
        }
        Rect::new(screen.x + 2, screen.y + 1, screen.w - 4, screen.h - 2)
    }

    fn places(&self, screen: Rect, colors: Colors) -> Places {
        self.places_if(self.whole, screen, colors)
    }

    /// Where everything would be if the picture had the whole window, or hadn't.
    fn places_if(&self, whole: bool, screen: Rect, colors: Colors) -> Places {
        let stage = self.boxed(whole, screen);
        if whole {
            return Places { stage, content: stage, strip: Rect::default() };
        }
        let w = (stage.w - 2 * SIDE).max(0);
        let has_strip = self.has_strip
            && self.paths.len() > 1
            && colors != Colors::None
            && stage.w >= LEAST.0
            && stage.h >= LEAST.1;
        let high = if has_strip { strip::HIGH } else { 0 };
        let strip = Rect::new(stage.x + SIDE, stage.bottom() - 1 - high, w, high);
        // a free row over it
        let end = if has_strip { strip.y - 1 } else { stage.bottom() - 1 };
        let top = stage.y + TOP;
        let content = Rect::new(stage.x + SIDE, top, w, (end - top).max(0));
        Places { stage, content, strip }
    }

    /// The cells of the sign that closes it.
    fn close_sign(stage: Rect) -> Rect {
        Rect::new(stage.right() - 6, stage.y + 1, 3, 1)
    }

    /// The cells of the sign that opens the file elsewhere, where there is a program for it.
    fn program_sign(&self, stage: Rect) -> Option<Rect> {
        // it comes last, as the program is only known after a while
        let beside = self.folder_sign(stage).unwrap_or(Self::close_sign(stage));
        self.program.as_ref().map(|_| Rect::new(beside.x - 4, beside.y, 3, 1))
    }

    /// The cells of the sign that leads to the file's folder.
    fn folder_sign(&self, stage: Rect) -> Option<Rect> {
        let close = Self::close_sign(stage);
        self.is_alone.then(|| Rect::new(close.x - 4, close.y, 3, 1))
    }

    fn go<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, to: usize)
    where
        A::Msg: Send,
    {
        if to == self.at || to >= self.paths.len() {
            return;
        }
        self.at = to;
        self.light = 1.0;
        self.show(cx);
        if let Some(gliding) = self.gliding.take() {
            cx.ui.cancel(gliding);
        }
        self.strip.point(None);
        let row = to as f32;
        // where nobody sees it there is nothing to glide
        if cx.ui.theme().shapes.glide > 0 && !self.whole {
            let from = self.strip.at.clamp(row - PAST, row + PAST);
            let glide =
                Transition { duration: GLIDE, easing: Easing::OutCubic, ..Transition::default() };
            self.gliding = Some(cx.ui.animate(GLIDING, from, row, glide));
        } else {
            self.strip.go(row);
        }
        cx.ui.emit(ViewerEvent::Went(to));
        cx.ui.repaint();
    }

    fn step<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, by: i32)
    where
        A::Msg: Send,
    {
        if let Some(to) = self.at.checked_add_signed(by as isize) {
            self.go(cx, to);
        }
    }

    fn show<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>)
    where
        A::Msg: Send,
    {
        if let Some(preview) = self.preview {
            let path = self.path().to_owned();
            cx.ui.with(cx.app, preview, |preview, cx| preview.show(cx, &path));
        }
    }

    /// Reads the file on the screen anew, if it is this one.
    pub fn look_again<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, path: &Path)
    where
        A::Msg: Send,
    {
        if let Some(preview) = self.preview.filter(|_| path == self.path()) {
            cx.ui.with(cx.app, preview, |preview, cx| preview.look_again(cx));
        }
    }

    /// The neighbours are made ready, so that the next step has one at once.
    fn look_ahead<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>)
    where
        A::Msg: Send,
    {
        let near = [Some(self.at + 1), self.at.checked_sub(1), Some(self.at + 2)];
        let near = near.into_iter().flatten().filter_map(|at| self.paths.get(at).cloned());
        let near: Vec<PathBuf> = near.collect();
        if let Some(preview) = self.preview {
            cx.ui.with(cx.app, preview, |preview, cx| preview.ahead(cx, &near));
        }
    }

    /// Whether the file on the screen is read: the wheel is then for its lines alone.
    fn is_reading<A: App>(&self, cx: &Cx<'_, A, ViewerEvent>) -> bool
    where
        A::Msg: Send,
    {
        self.preview.and_then(|preview| cx.ui.get(preview)).is_some_and(Preview::is_read)
    }

    fn close<A: App>(&mut self, cx: &mut Cx<'_, A, ViewerEvent>) {
        let me = cx.ui.me();
        cx.ui.close(me);
    }

    fn paint_top(&self, canvas: &mut Canvas<'_>, stage: Rect, tones: &Tones) {
        let y = stage.y + 1;
        let faint = |ink: Color| tones.stage.mix(ink, self.light);
        let style = |fg| TextStyle { fg, bg: tones.stage, bold: false };
        let close = Self::close_sign(stage);
        let name = self.path().file_name().unwrap_or_default().to_string_lossy();
        let mut rest = Vec::new();
        if self.paths.len() > 1 {
            rest.push(format!("{} of {}", self.at + 1, self.paths.len()));
        }
        rest.extend(self.facts.iter().cloned());
        let x = stage.x + SIDE;
        let (sign, folder) = (self.program_sign(stage), self.folder_sign(stage));
        let end = sign.or(folder).unwrap_or(close).x - 2;
        let room = end - x;
        // the name is cut before all of the rest is gone
        let kept = rest.first().map_or(0, |first| first.chars().count() as i32 + 3);
        let wide = canvas.text_fit(x, y, (room - kept).max(0), &name, style(faint(tones.text)));
        let after = x + wide + 3;
        canvas.text_fit(after, y, end - after, &rest.join(" · "), style(faint(tones.dim)));
        // a letter is small beside a drawn sign, and has to be found all the same
        let quiet = if canvas.has_shapes() { tones.dim } else { tones.text };
        let danger = canvas.theme().danger;
        let on_danger = canvas.ink_on(danger);
        let mut paint = |area, look, over, (ground, ink): (Color, Color)| {
            let (ground, ink) = if over { (ground, ink) } else { (tones.stage, quiet) };
            paint_sign(canvas, area, look, (faint(ground.to_rgb()), faint(ink.to_rgb())), over);
        };
        let lit = (tones.track, tones.text);
        if let Some(sign) = sign {
            paint(sign, (Sign::ArrowUpRight, "↗"), self.over_program, lit);
        }
        if let Some(folder) = folder {
            paint(folder, (Sign::Folder, "■"), self.over_folder, lit);
        }
        paint(close, (Sign::Close, "x"), self.over_close, (danger, on_danger));
    }
}

/// A sign over the file, as the one that closes a dialog: all the cells that take a click are
/// lit with it.
fn paint_sign(
    canvas: &mut Canvas<'_>,
    area: Rect,
    (sign, letter): (Sign, &str),
    (ground, ink): (Color, Color),
    lit: bool,
) {
    let state = PartState { hover: lit, ..PartState::default() };
    canvas.part(Part::Row(ground), area, state);
    canvas.part(Part::Mark { sign, ink, ground }, area, state);
    canvas.fill_rect(area, ground);
    let style = TextStyle { fg: ink, bg: ground, bold: lit || !canvas.has_shapes() };
    canvas.text(area.x + area.w / 2, area.y, letter, style);
}

impl<A: App> Widget<A> for Viewer
where
    A::Msg: Send,
{
    type Event = ViewerEvent;

    fn flags(&self) -> Flags {
        Flags { clickable: true, captures_mouse: true, as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay {
            kind: OverlayKind::Modal,
            dims: true,
            outside_closes: true,
            // its pictures would not grow with it
            animates: false,
            ..Overlay::default()
        }
    }

    fn overlay_box(&self, _cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.boxed(self.whole, screen))
    }

    fn body_rect(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.places(screen, cx.graphics().colors).content)
    }

    /// The small pictures are drawn before a frame, not in it: they are a picture themselves,
    /// which takes a way of its own to the terminal and may be there after the cells. So they are
    /// kept as they are to be while the file has the whole window too.
    fn prepare(&mut self, cx: &mut Cx<'_, A, ViewerEvent>) {
        let colors = cx.ui.pictures_can().colors;
        let Places { strip, .. } = self.places_if(false, cx.ui.rect(), colors);
        if strip.is_empty() {
            return;
        }
        if !self.strip.draw(cx, strip, &self.paths, self.at, !self.whole) {
            cx.ui.after(AGAIN, strip::AGAIN);
        }
    }

    fn animate(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, _key: u32, value: f32) {
        self.strip.go(value);
        cx.ui.repaint();
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, key: u32, _cycle: i64) {
        match key {
            AGAIN => cx.ui.repaint(),
            WHEELED => self.wheeled = None,
            _ => self.strip.keep(),
        }
    }

    fn received(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, what: Box<dyn Any + Send>) {
        if self.strip.received(what) {
            cx.ui.repaint();
        }
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, ViewerEvent>) {
        if let Some(preview) = self.new.take() {
            let me = cx.ui.me();
            self.preview = Some(cx.ui.add(me, preview));
            self.show(cx);
        }
        if let Some(preview) = self.preview {
            cx.ui.focus(preview);
        }
        cx.ui.every(KEEPING, Duration::from_secs(1));
    }

    fn detached(&mut self, _cx: &mut Cx<'_, A, ViewerEvent>) {
        self.strip.stop();
    }

    /// The window under it gets none of what is typed, but for the key that copies: it takes the
    /// file shown.
    fn key(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, key: &KeyEvent) -> bool {
        let meant = self.keys.as_ref().map_or(*key, |keys| keys.translate(IN_VIEW, key));
        let asks = meant.key == Key::Char && meant.ch == 'o' && !meant.ctrl && !meant.alt;
        if asks && self.program.is_some() {
            cx.ui.emit(ViewerEvent::Elsewhere);
        }
        let folder = meant.key == Key::Char && meant.ch == 'L' && !meant.ctrl && !meant.alt;
        if folder && self.is_alone {
            cx.ui.emit(ViewerEvent::Folder);
        }
        // the window's way back; in a field the preview has taken it before it comes here
        if key.key == Key::Left && key.alt && !key.ctrl && !key.shift {
            self.close(cx);
        }
        !key.is_ctrl('c')
    }

    fn hover_item(&self, cx: &View<'_, A>, x: i32, y: i32) -> Option<u64> {
        let Places { stage, .. } = self.places(cx.rect(), cx.graphics().colors);
        let over = |sign: Option<Rect>| sign.is_some_and(|sign| sign.contains(x, y));
        if self.whole {
            return None;
        }
        let program = over(self.program_sign(stage)).then_some(PROGRAM);
        program.or(over(self.folder_sign(stage)).then_some(FOLDER))
    }

    fn tooltip(&self, _cx: &View<'_, A>, item: u64) -> Option<String> {
        let key = |name: &str| {
            let commands = self.keys.as_ref()?.commands();
            let command = commands.iter().find(|command| command.name == name)?;
            command.keys().first().map(|key| format!(" ({key})"))
        };
        if item == FOLDER {
            let key = key("view_folder").unwrap_or_default();
            return Some(format!("Show in its folder{key}"));
        }
        let key = key("view_open").unwrap_or_default();
        self.program.as_ref().map(|name| format!("Open in {name}{key}"))
    }

    // the sign that closes it and the small pictures of the other files
    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let Places { stage, strip, .. } = self.places(cx.rect(), cx.graphics().colors);
        let signs = [self.program_sign(stage), self.folder_sign(stage)];
        let sign = signs.into_iter().flatten().any(|sign| sign.contains(at.x, at.y));
        let close = !self.whole && (sign || Self::close_sign(stage).contains(at.x, at.y));
        let over = self.strip.hit(at, self.paths.len()).filter(|_| !strip.is_empty());
        (close || over.is_some_and(|n| n != self.at)).then_some(PointerShape::Hand)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, event: &MouseEvent) -> bool {
        let colors = cx.ui.pictures_can().colors;
        let Places { stage, strip, .. } = self.places(cx.ui.rect(), colors);
        let at = Point::new(event.x, event.y);
        let over_close = !self.whole && Self::close_sign(stage).contains(at.x, at.y);
        let over = self.strip.hit(at, self.paths.len()).filter(|_| !strip.is_empty());
        let is_over =
            |sign: Option<Rect>| !self.whole && sign.is_some_and(|sign| sign.contains(at.x, at.y));
        let over_program = is_over(self.program_sign(stage));
        let over_folder = is_over(self.folder_sign(stage));
        let now = (over_close, over_program, over_folder);
        let signs = now != (self.over_close, self.over_program, self.over_folder);
        if signs | self.strip.point(over.filter(|&n| n != self.at)) {
            (self.over_close, self.over_program, self.over_folder) = now;
            cx.ui.repaint();
        }
        match event.kind {
            MouseKind::Press if event.button == 0 && over_close => {
                self.close(cx);
                return true;
            }
            MouseKind::Press if event.button == 0 && over_program => {
                cx.ui.emit(ViewerEvent::Elsewhere);
                return true;
            }
            MouseKind::Press if event.button == 0 && over_folder => {
                cx.ui.emit(ViewerEvent::Folder);
                return true;
            }
            MouseKind::Press if event.button == 0 => {
                if let Some(to) = over {
                    self.go(cx, to);
                }
            }
            // hyq's size of letters
            MouseKind::WheelUp | MouseKind::WheelDown if event.ctrl => return false,
            MouseKind::WheelUp | MouseKind::WheelDown
                if self.wheeled.is_none() && !self.is_reading(cx) =>
            {
                self.wheeled = Some(cx.ui.after(WHEELED, NOTCH));
                let by = if event.kind == MouseKind::WheelDown { 1 } else { -1 };
                self.step(cx, by);
            }
            _ => {}
        }
        if let Some(preview) = self.preview {
            cx.ui.with(cx.app, preview, |preview, cx| preview.wake(cx));
        }
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, _to: WidgetId) {
        let signs = [&mut self.over_close, &mut self.over_program, &mut self.over_folder];
        let signs = signs.map(std::mem::take).contains(&true);
        if signs | self.strip.point(None) {
            cx.ui.repaint();
        }
    }

    fn child(&mut self, cx: &mut Cx<'_, A, ViewerEvent>, _from: WidgetId, event: &dyn Any) -> bool {
        let Some(event) = event.downcast_ref::<PreviewEvent>() else { return false };
        match event {
            PreviewEvent::Shown(facts) => {
                self.facts = facts.content.clone();
                self.look_ahead(cx);
            }
            PreviewEvent::Failed => {
                self.facts.clear();
                cx.ui.emit(ViewerEvent::Unreadable);
            }
            PreviewEvent::Step(by) => self.step(cx, *by),
            PreviewEvent::Close | PreviewEvent::Quit => self.close(cx),
            PreviewEvent::Whole => {
                let (whole, colors) = (!self.whole, cx.ui.pictures_can().colors);
                let Rect { w, h, .. } = self.places_if(whole, cx.ui.rect(), colors).content;
                if let Some(preview) = self.preview {
                    let size = Size::new(w, h);
                    cx.ui.with(cx.app, preview, |preview, cx| preview.fill(cx, whole, size));
                }
            }
            PreviewEvent::Filled(whole) => self.whole = *whole,
            PreviewEvent::Light(light) => self.light = *light,
            // whoever closed the viewer, what it shows goes with it
            PreviewEvent::Left { standing, volume } => {
                let standing = standing.clone().filter(|(path, _)| path == self.path());
                cx.ui.emit(ViewerEvent::Closed { standing, volume: *volume });
                return true;
            }
        }
        cx.ui.repaint();
        true
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let Places { stage, strip, .. } = self.places(cx.rect(), cx.graphics().colors);
        let tones = Tones::of(canvas.theme());
        canvas.shape(Shape {
            area: stage,
            radius: if self.whole || self.is_alone {
                0
            } else {
                canvas.theme().shapes.popup_radius
            },
            fill: tones.stage,
            stands: Some(tones.stage),
            ..Shape::default()
        });
        canvas.fill_rect(stage, tones.stage);
        if !self.whole {
            self.paint_top(canvas, stage, &tones);
        }
        if !strip.is_empty() {
            self.strip.paint(canvas, &self.paths);
        }
    }
}

#[cfg(test)]
mod tests;
