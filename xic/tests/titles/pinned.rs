//! The title on the pinned preview: the shell's, in its own strip, and out of
//! shares as the others are.

use super::shares::{RULES, secret, shared_at};
use super::*;

const P: u32 = 25;
const F: u32 = 33;
const DIGIT_1: u32 = 2;
const DIGIT_2: u32 = 3;

/// The focused window pinned, the other workspace shown, and where the
/// preview's picture and title are.
fn pinned(server: &mut EventLoop) -> [(i32, i32); 2] {
    // Wide enough a window for its preview to have room for a title.
    keys(server, LOGO, F);
    server.advance(Duration::from_secs(2));
    keys(server, LOGO, P);
    keys(server, LOGO, DIGIT_2);
    server.advance(Duration::from_secs(2));
    server.input(Input::Backend(Event::Frame));
    let (_, at) = server.desktop().pin_rect().expect("a preview");
    let middle = at.loc.x + at.size.w / 2;
    [
        (middle, at.loc.y + at.size.h / 3),
        (middle, at.bottom() - 9),
    ]
}

#[test]
fn a_pinned_preview_has_a_title_that_the_shell_draws() {
    let (mut server, _apps, mut p, id) = choosing(7);
    over(&mut server, &mut p, Some(id));
    let [_, title] = pinned(&mut server);
    let told = heard(&mut server, &mut p.c);
    let (output, _, titles) = told.last().expect("told");
    assert_eq!(
        (output.as_str(), titles.len(), titles[0].0),
        ("nested", 1, 2)
    );
    assert_eq!(pixel(&mut server, title.0, title.1), YELLOW);
    let mut viewer = panel(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, title), YELLOW);
}

#[test]
fn a_share_has_neither_picture_nor_title_of_a_hidden_window_pinned() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let _hidden = secret(&mut server);
    over(&mut server, &mut p, Some(id));
    let [picture, title] = pinned(&mut server);
    assert_eq!(
        pixel(&mut server, title.0, title.1),
        YELLOW,
        "the monitor has it"
    );
    assert_ne!(pixel(&mut server, picture.0, picture.1), 0);
    let mut viewer = panel(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, picture), 0);
    assert_ne!(shared_at(&mut server, &mut viewer, title), YELLOW);
}

/// The titles of cards that have gone, which the shell has yet to take away,
/// lie elsewhere than the preview's and are not drawn with it.
#[test]
fn a_pinned_preview_shows_only_its_own_strip_of_the_titles() {
    let (mut server, _apps, mut p, id) = choosing(7);
    let up = p.asked(&mut server, ask(layer::OVERLAY, CORNER, (40, 40), YELLOW));
    p.c.send(|out| req::titles_surface(out, id, up.surface));
    p.show(&mut server, up, YELLOW);
    pinned(&mut server);
    assert_ne!(pixel(&mut server, 20, 20), YELLOW);
}

#[test]
fn a_share_has_no_old_title_of_a_hidden_window_on_the_next_one_pinned() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let up = over(&mut server, &mut p, Some(id));
    let [_, title] = pinned(&mut server);
    let mut viewer = panel(&mut server);
    assert_ne!(shared_at(&mut server, &mut viewer, title), YELLOW);
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    // Another window pinned, the shell's surface still as it was.
    keys(&mut server, LOGO, DIGIT_1);
    server.advance(Duration::from_secs(2));
    let [_, title] = pinned(&mut server);
    assert_eq!(pixel(&mut server, title.0, title.1), YELLOW, "the old one");
    assert_ne!(shared_at(&mut server, &mut viewer, title), YELLOW);
    p.c.roundtrip(&mut server);
    answer(&mut p, up);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, title), YELLOW);
}
