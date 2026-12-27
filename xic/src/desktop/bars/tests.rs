use std::time::Duration;

use layout::Point;

use super::look::{buttons, title};
use super::*;
use crate::backend::Event;
use crate::desktop::grab::LEFT;
use crate::desktop::settings::Change;
use crate::desktop::{Options, scene};
use crate::render::scene::{Content, Element, Mark, Piece, Plane, Scene, Shown, SurfaceKey};
use crate::rules::Set;
use crate::server::{About, ClientId, Order, Picture, Wish};
use crate::shell::XdgId;
use crate::surface::SurfaceId;

const FLOAT: Set = Set {
    float: Some(true),
    ..Set::NONE
};

fn client(n: u32) -> WindowRef {
    WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    }
}

struct Desk {
    desktop: Desktop,
    now: Duration,
}

impl Desk {
    fn new(bars: bool) -> Self {
        let mut desktop = Desktop::new(Options {
            demo: 0,
            alt_is_mod: false,
        });
        let size = Size { w: 1000, h: 600 };
        desktop.handle(Event::Resized(size), Duration::ZERO);
        desktop.change(Change::Titlebars(bars));
        let now = Duration::from_secs(1);
        Desk { desktop, now }
    }

    fn open(&mut self, n: u32, set: Set) -> WindowId {
        let wish = Wish::Mapped {
            window: client(n),
            fullscreen: false,
            settle: false,
            about: About {
                size: (400, 300),
                set,
                ..About::default()
            },
        };
        self.desktop.wish(wish, self.now);
        self.desktop.clients.window(client(n)).expect("open")
    }

    fn send(&mut self, event: Event) {
        self.desktop.handle(event, self.now);
    }

    /// Whatever moves has come to rest.
    fn settle(&mut self) {
        for _ in 0..3 {
            self.now += Duration::from_secs(1);
            self.send(Event::Frame);
            self.pieces();
        }
    }

    fn point(&mut self, Point { x, y }: Point) {
        self.send(Event::Pointer { x, y });
    }

    fn left(&mut self, pressed: bool) {
        let code = LEFT;
        self.send(Event::Button { code, pressed });
    }

    fn click(&mut self) {
        self.left(true);
        self.left(false);
    }

    fn orders(&mut self) -> Vec<Order> {
        let mut orders = Vec::new();
        self.desktop.take_orders(&mut orders);
        orders
    }

    /// The size a client was last told since this was last asked.
    fn told(&mut self, n: u32) -> Option<(i32, i32)> {
        let of = |o: Order| match o {
            Order::Configure { window, size, .. } if window == client(n) => Some(size),
            _ => None,
        };
        self.orders().into_iter().filter_map(of).next_back()
    }

    fn rect(&self, window: WindowId) -> Rect {
        self.desktop.layout.placement(window).expect("placed").rect
    }

    fn bar(&self, window: WindowId) -> Rect {
        let Rect { loc, size } = self.rect(window);
        Rect::new(loc.x, loc.y, size.w, TITLEBAR)
    }

    /// The middle of a button of a window's bar.
    fn button(&self, window: WindowId, which: Button) -> Point {
        let (_, r) = buttons(self.bar(window)).find(|b| b.0 == which).unwrap();
        middle(r)
    }

    /// What is asked of the shell for the picture now.
    fn pieces(&mut self) -> Vec<Piece> {
        let mut asked = Vec::new();
        let mut scene = Scene::default();
        let layers = |plane, _: &mut Vec<Element>| {
            if let Plane::Piece(piece) = plane {
                asked.push(piece);
            }
        };
        self.desktop.compose_with(
            super::super::OWN,
            &mut scene,
            |_, _, _, _| {},
            layers,
            |_| scene::Own::default(),
            |_, _, _| {},
        );
        asked
    }
}

fn middle(r: Rect) -> Point {
    Point {
        x: r.loc.x + r.size.w / 2,
        y: r.loc.y + r.size.h / 2,
    }
}

#[test]
fn a_tiles_client_draws_what_the_bar_leaves_of_its_place() {
    for bars in [false, true] {
        let mut desk = Desk::new(bars);
        let window = desk.open(1, Set::NONE);
        let rect = desk.rect(window);
        let high = if bars { TITLEBAR } else { 0 };
        assert_eq!(desk.told(1), Some((rect.size.w, rect.size.h - high)));
        let (_, at, _) = desk.desktop.client_windows().next().unwrap();
        assert_eq!(at, beneath(rect, high));
        assert_eq!(at.bottom(), rect.bottom());
        let new = desk.desktop.clients.bars.new_tile(rect.size);
        assert_eq!(new.h, rect.size.h - high);
    }
}

#[test]
fn a_float_is_as_much_larger_than_what_its_client_draws() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, FLOAT);
    let (w, h) = (400, 300 + TITLEBAR);
    assert_eq!(desk.rect(window).size, Size { w, h });
    let wish = Wish::Resized {
        window: client(1),
        size: (500, 200),
        answer: false,
    };
    desk.desktop.wish(wish, desk.now);
    let (w, h) = (500, 200 + TITLEBAR);
    assert_eq!(desk.rect(window).size, Size { w, h });
}

#[test]
fn the_setting_gives_the_windows_there_are_bars_and_takes_them() {
    let mut desk = Desk::new(false);
    let (tile, float) = (desk.open(1, Set::NONE), desk.open(2, FLOAT));
    let had = (desk.rect(tile), desk.rect(float));
    desk.orders();
    desk.desktop.change(Change::Titlebars(true));
    assert_eq!(desk.rect(tile), had.0);
    assert_eq!(desk.rect(float).size.h, had.1.size.h + TITLEBAR);
    let (w, h) = (had.0.size.w, had.0.size.h - TITLEBAR);
    assert_eq!(desk.told(1), Some((w, h)));
    desk.desktop.change(Change::Titlebars(false));
    assert_eq!(
        (desk.rect(tile), desk.rect(float).size),
        (had.0, had.1.size)
    );
    assert_eq!(desk.told(1), Some((w, had.0.size.h)));
}

#[test]
fn a_rule_leaves_a_window_without_one() {
    for (rule, high) in [(None, TITLEBAR), (Some(true), TITLEBAR), (Some(false), 0)] {
        let mut desk = Desk::new(true);
        let titlebar = rule;
        let window = desk.open(1, Set { titlebar, ..FLOAT });
        assert_eq!(desk.rect(window).size.h, 300 + high, "{rule:?}");
        let at = desk.rect(window).loc;
        assert_eq!(desk.desktop.on_bar(at), high > 0, "{rule:?}");
    }
}

#[test]
fn a_fullscreen_window_and_an_overviews_have_none() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, Set::NONE);
    let at = desk.rect(window).loc;
    assert!(desk.desktop.on_bar(at));
    assert_eq!(desk.pieces().len(), 4);
    desk.desktop.apply(Action::ToggleFullscreen);
    let whole = desk.rect(window);
    assert!(!desk.desktop.on_bar(whole.loc));
    assert_eq!(desk.told(1), Some((whole.size.w, whole.size.h)));
    assert_eq!(desk.pieces(), []);
    desk.desktop.apply(Action::ToggleFullscreen);
    desk.desktop.apply(Action::Overview(true));
    assert!(!desk.desktop.on_bar(at), "drawn elsewhere");
}

#[test]
fn a_locked_screen_has_none_to_press() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, Set::NONE);
    let at = desk.button(window, Button::Close);
    desk.desktop.set_locked(true);
    assert!(!desk.desktop.on_bar(at));
    desk.point(at);
    desk.click();
    let close = |o: &Order| matches!(o, Order::Close(_));
    assert!(!desk.orders().iter().any(close));
}

#[test]
fn a_button_acts_as_it_is_let_go_of_with_the_pointer_on_it() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, Set::NONE);
    let close = desk.button(window, Button::Close);
    let closed = |desk: &mut Desk| {
        let of = |o: &Order| matches!(o, Order::Close(w) if *w == client(1));
        desk.orders().iter().any(of)
    };
    desk.point(close);
    desk.left(true);
    assert!(!closed(&mut desk), "not yet");
    desk.point(desk.button(window, Button::Minimize));
    desk.left(false);
    assert!(!closed(&mut desk), "let go of elsewhere");
    assert!(desk.desktop.layout.placement(window).is_some());
    desk.point(close);
    desk.click();
    assert!(closed(&mut desk));
}

#[test]
fn the_others_minimize_and_maximize() {
    let mut desk = Desk::new(true);
    let (_, window) = (desk.open(1, Set::NONE), desk.open(2, Set::NONE));
    let restores = |desk: &mut Desk| desk.pieces().contains(&Piece::Mark(Mark::Restore));
    assert!(!restores(&mut desk));
    desk.point(desk.button(window, Button::Maximize));
    desk.click();
    assert!(desk.desktop.layout.is_maximized(window));
    assert!(restores(&mut desk));
    desk.settle();
    desk.point(desk.button(window, Button::Maximize));
    desk.click();
    assert!(!desk.desktop.layout.is_maximized(window));
    desk.settle();
    desk.point(desk.button(window, Button::Minimize));
    desk.click();
    let mut minimized = desk.desktop.layout.minimized();
    assert_eq!(minimized.next().map(|m| m.0), Some(window));
}

#[test]
fn a_double_click_on_the_rest_maximizes_and_a_slow_one_does_not() {
    for (after, maximized) in [(100, true), (900, false)] {
        let mut desk = Desk::new(true);
        let window = desk.open(1, Set::NONE);
        desk.point(middle(title(desk.bar(window))));
        desk.click();
        desk.now += Duration::from_millis(after);
        desk.click();
        assert_eq!(
            desk.desktop.layout.is_maximized(window),
            maximized,
            "{after}"
        );
        assert_eq!(desk.desktop.drag_cursor(), None);
    }
}

#[test]
fn the_rest_of_a_bar_drags_its_window() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, FLOAT);
    let (at, had) = (middle(title(desk.bar(window))), desk.rect(window));
    desk.point(at);
    desk.left(true);
    let to = Point {
        x: at.x + 60,
        y: at.y + 40,
    };
    desk.point(to);
    desk.send(Event::Frame);
    let loc = Point {
        x: had.loc.x + 60,
        y: had.loc.y + 40,
    };
    assert_eq!(desk.rect(window), Rect { loc, ..had });
    desk.left(false);
    assert_eq!(desk.desktop.drag_cursor(), None);
}

#[test]
fn a_press_on_a_window_beside_its_bar_does_nothing_here() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, FLOAT);
    desk.point(middle(desk.rect(window)));
    desk.left(true);
    assert_eq!(desk.desktop.drag_cursor(), None);
    assert_eq!(desk.desktop.clients.bars.pointer.over, None);
    desk.left(false);
}

#[test]
fn a_button_lights_up_with_a_picture_and_goes_dark_with_one() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, Set::NONE);
    desk.point(middle(desk.rect(window)));
    desk.pieces();
    for on in [Some(Button::Close), None] {
        desk.desktop.dirty = false;
        desk.point(match on {
            Some(button) => desk.button(window, button),
            None => middle(desk.rect(window)),
        });
        let over = desk.desktop.clients.bars.pointer.over;
        assert_eq!(over, on.map(|b| (window, b)));
        assert!(desk.desktop.dirty, "{on:?}");
    }
}

#[test]
fn a_narrow_bar_has_fewer_buttons_and_always_some_of_itself() {
    let count = |w| buttons(Rect::new(10, 10, w, TITLEBAR)).count();
    assert_eq!([600, 150, 149, 86, 85, 1].map(count), [3, 3, 1, 1, 0, 0]);
    for w in 1..700 {
        let bar = Rect::new(10, 10, w, TITLEBAR);
        let title = title(bar);
        assert!(title.size.w >= w.min(48), "{w}");
        assert!(buttons(bar).all(|(_, r)| r.loc.x >= title.right()));
        assert!(buttons(bar).all(|(_, r)| r.right() <= bar.right()));
    }
}

#[test]
fn a_closing_windows_picture_stays_under_its_bar() {
    let mut bars = Bars {
        on: true,
        ..Bars::default()
    };
    let rect = Rect::new(0, 0, 400, 300);
    bars.closed(client(1), true);
    bars.closed(client(2), false);
    // Also once the setting has changed.
    bars.on = false;
    assert_eq!(bars.kept(client(1), rect), (beneath(rect, TITLEBAR), true));
    assert_eq!(bars.kept(client(2), rect), (rect, false));
    bars.forgotten(client(1));
    assert_eq!(bars.kept(client(1), rect), (rect, false));
}

/// Also of one minimized, which has no place in the layout.
#[test]
fn a_preview_beside_the_dock_is_of_a_window_without_its_bar() {
    let mut desk = Desk::new(true);
    let window = desk.open(1, FLOAT);
    let key = SurfaceKey {
        client: ClientId::made(9),
        surface: SurfaceId::made(1),
    };
    let on = Content::Surface(Shown {
        key,
        source: Default::default(),
        transform: Default::default(),
        version: 1,
        recent: Default::default(),
    });
    let pictures = [Picture {
        window: desk.desktop.number_of(window),
        at: Rect::new(0, 0, 200, 150),
    }];
    let shown = [(key, &pictures[..])];
    desk.desktop.show_previews(shown.into_iter());
    for minimized in [false, true] {
        if minimized {
            desk.desktop.apply(Action::Minimize(window));
        }
        let mut drawn = Vec::new();
        let mut out = vec![Element::new(on, Rect::new(0, 0, 300, 200), 0)];
        let mut contents = |_, rect: Rect, _, _: &mut Vec<Element>| drawn.push(rect.size);
        desk.desktop.draw_previews(&mut out, &mut contents);
        assert_eq!(drawn, [Size { w: 400, h: 300 }], "{minimized}");
    }
}
