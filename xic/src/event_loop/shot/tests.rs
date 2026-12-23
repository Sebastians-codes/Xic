//! What the pictures hold, and what is left of them after; how the picker
//! looks and what it starts is in `tests/screenshot.rs`.

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::event_loop::Input;
use crate::input::bindings::key;
use crate::server::Settings;

/// With one demo window and the picker open.
fn picking() -> EventLoop {
    let options = Options {
        demo: 1,
        alt_is_mod: false,
    };
    let mut server = EventLoop::headless_with(Settings::default(), options);
    let size = Size { w: 400, h: 300 };
    server.input(Input::Backend(Event::Resized(size)));
    let round = server.desktop.read_setting("corner-radius", "12");
    server.desktop.change(round.unwrap());
    server.advance(Duration::from_secs(2));
    server.turn(Some(Duration::ZERO)).unwrap();
    press(&mut server, key::PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    server
}

fn press(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
}

fn words(server: &EventLoop, got: &Got) -> Vec<u32> {
    let kept = &server.server.shared.kept_pictures;
    kept.of(got.frozen.shown.key)
        .unwrap()
        .memory
        .words()
        .to_vec()
}

#[test]
fn a_window_is_taken_alone_with_its_corners_clear() {
    let server = picking();
    let [_, window] = &server.shooting.got[..] else {
        panic!("{} pictures", server.shooting.got.len());
    };
    assert!(matches!(window.of, Subject::Window { .. }));
    let words = words(&server, window);
    let Size { w, h } = window.frozen.size;
    let at = |x: i32, y: i32| words[(y * w + x) as usize] >> 24;
    assert_eq!([at(0, 0), at(w - 1, h - 1)], [0, 0]);
    assert_eq!([at(w / 2, 0), at(w / 2, h / 2)], [255, 255]);
}

#[test]
fn nothing_is_kept_once_the_picker_closed() {
    let mut server = picking();
    assert!(!server.server.shared.kept_pictures.is_empty());
    press(&mut server, key::ESC);
    server.turn(Some(Duration::ZERO)).unwrap();
    let shooting = &server.shooting;
    assert!(server.server.shared.kept_pictures.is_empty());
    assert!(shooting.idle() && shooting.got.is_empty() && shooting.digits.is_empty());
    assert_eq!(shooting.canvas.capacity(), 0);
}

/// What is lit is what will be saved: the tile, not the float over it.
#[test]
fn a_marked_window_shows_its_own_picture_where_another_covers_it() {
    let options = Options {
        demo: 2,
        alt_is_mod: false,
    };
    let mut server = EventLoop::headless_with(Settings::default(), options);
    let send = |server: &mut EventLoop, event| server.input(Input::Backend(event));
    send(&mut server, Event::Resized(Size { w: 400, h: 300 }));
    send(&mut server, Event::Modifiers(0x40));
    press(&mut server, 47);
    send(&mut server, Event::Modifiers(0));
    server.advance(Duration::from_secs(2));
    server.turn(Some(Duration::ZERO)).unwrap();
    press(&mut server, key::PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    let [float, tile] = server.desktop.targets() else {
        panic!("{:?}", server.desktop.targets());
    };
    let (float, tile) = (*float, *tile);
    let both = intersection(float.rect, tile.rect);
    assert!(both.size.w > 20 && both.size.h > 20, "{both:?}");
    // On the tile, beside the float.
    let mut free = (tile.rect.loc.x..tile.rect.right())
        .flat_map(|x| (tile.rect.loc.y..tile.rect.bottom()).map(move |y| Point { x, y }));
    let free = free
        .find(|&p| !float.rect.intersects(&Rect::new(p.x, p.y, 1, 1)))
        .unwrap();
    let (x, y) = (free.x, free.y);
    send(&mut server, Event::Pointer { x, y });
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    let own = server.shooting.window(tile.window).unwrap();
    let (size, own) = (own.frozen.size, words(&server, own));
    let (whole, shown) = server.picture();
    let differs = |x: i32, y: i32| {
        let (left, top) = (x - tile.rect.loc.x, y - tile.rect.loc.y);
        let wanted = own[(top * size.w + left) as usize];
        (shown[(y * whole.w + x) as usize] ^ wanted) & 0x00ff_ffff != 0
    };
    let rows = both.loc.y..both.bottom();
    let all = rows.flat_map(|y| (both.loc.x..both.right()).map(move |x| (x, y)));
    assert_eq!(all.filter(|&(x, y)| differs(x, y)).count(), 0);
}
