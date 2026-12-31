use qxtui::core::theme::Theme;
use qxtui::render::CellBuffer;
use qxtui::text::syntax;

use super::*;

/// What `code` looks like in `w` by `h` cells.
fn painted(code: &mut Code, w: i32, h: i32) -> CellBuffer {
    let mut buffer = CellBuffer::new(w, h);
    let whole = Rect::new(0, 0, w, h);
    let theme = Theme::NIGHT_RGB;
    let mut canvas = Canvas::new(&mut buffer, whole, whole, &theme);
    canvas.fill(theme.panel_bg);
    code.paint(&mut canvas, whole, theme.panel_bg);
    buffer
}

fn shown(code: &mut Code, w: i32, h: i32) -> Vec<String> {
    let buffer = painted(code, w, h);
    let row = |y| (0..w).map(|x| buffer.get(x, y).unwrap().ch()).collect::<String>();
    // without the bar and the blank before it
    (0..h)
        .map(|y| row(y).chars().take(w as usize - 2).collect::<String>().trim_end().to_owned())
        .collect()
}

fn plain(text: &str) -> Code {
    let mut code = Code::new(Arc::new(Text::new(text.into())), None);
    code.numbers = false;
    code
}

fn mouse(kind: MouseKind, x: i32, y: i32) -> MouseEvent {
    MouseEvent { x, y, button: 0, kind, px: -1, py: -1, shift: false, ctrl: false, alt: false }
}

#[test]
fn lines_have_numbers_and_colours() {
    let text = Text::new("fn main() {\n\tlet x = 1;\n}".into());
    let mut code = Code::new(Arc::new(text), syntax::for_name("rust"));
    assert_eq!(shown(&mut code, 30, 4), ["  1  fn main() {", "  2      let x = 1;", "  3  }", ""]);
    let buffer = painted(&mut code, 30, 4);
    let ink = |x, y| buffer.get(x, y).unwrap().fg;
    let keyword = Theme::NIGHT_RGB.syntax_color(syntax::TokenKind::Keyword);
    assert_eq!((ink(5, 0), ink(9, 1)), (keyword, keyword));
    assert_ne!(ink(8, 0), keyword);
}

#[test]
fn a_long_line_is_slid_or_wrapped() {
    let mut code = plain("one two three four five\nend");
    assert_eq!(shown(&mut code, 13, 4), ["", " one two th", " end", "", ""][1..]);
    assert!(code.key(&KeyEvent { shift: true, ..KeyEvent::of(Key::Right) }, false));
    assert_eq!(shown(&mut code, 13, 2), [" three four", ""]);
    // a plain arrow is somebody else's
    assert!(!code.key(&KeyEvent::of(Key::Right), false));

    code.set_wrap(true);
    assert_eq!(shown(&mut code, 13, 5), [" one two", " three four", " five", " end", ""]);
    assert_eq!(breaks("abcdefgh", 3), [3, 6]);
    assert_eq!(breaks("漢字漢", 3), [3, 6]);
    assert_eq!(breaks("漢字", 1), [3]);
}

#[test]
fn what_is_wrapped_stays_under_its_beginning() {
    let mut code = plain("    let one = two;\n -x  says a word or two\nno  gap\nplain words here");
    code.set_wrap(true);
    let rows = shown(&mut code, 17, 9);
    let wanted = ["     let one =", "     two;", "  -x  says a", "      word or", "      two"];
    assert_eq!(rows[..5], wanted);
    assert_eq!(rows[5..], [" no  gap", " plain words", " here", ""]);
    // the pointer finds what it is on
    code.select_word(Point::new(6, 1));
    assert_eq!(code.selected_text().as_deref(), Some("two"));
    // where little room would be left it isn't kept
    assert_eq!((hang("        deep", 14), hang("        deep", 16)), (0, 8));
    assert_eq!(hang("", 10), 0);
}

#[test]
fn a_text_that_several_threads_wrap_is_wrapped_as_by_one() {
    let line = |i: usize| format!("{i} {}", "words and ".repeat(i % 40));
    let all: String = (0..30_000).map(|i| line(i) + "\n").collect();
    assert!(all.len() > 5 * SHARE);
    let text = Text::new(all);
    let starts = starts(&text, 50);
    assert_eq!((starts.len(), starts[0]), (30_001, 0));
    for i in 0..30_000 {
        assert_eq!(starts[i + 1] - starts[i], 1 + breaks(text.line(i), 50).len() as u32, "{i}");
    }
    assert_eq!(super::starts(&Text::new(String::new()), 50), [0]);

    // but not one with a line that is as long as others are whole
    for (long, is_wrapped) in [(LONGEST as usize, true), (LONGEST as usize + 1, false)] {
        let mut code = plain(&"x".repeat(long));
        code.set_wrap(true);
        assert_eq!(shown(&mut code, 23, 3)[2].is_empty(), !is_wrapped);
    }
}

#[test]
fn the_same_line_stays_when_the_width_changes() {
    let text: String = (0..50).map(|i| format!("{i} and some more words\n")).collect();
    let mut code = plain(&text);
    code.set_wrap(true);
    painted(&mut code, 60, 5);
    code.go_to_line(20);
    assert_eq!(shown(&mut code, 60, 5)[0], " 20 and some more words");
    assert_eq!(shown(&mut code, 14, 5)[..2], [" 20 and some", " more words"]);
    assert_eq!(code.top(), 20);
}

#[test]
fn characters_that_would_do_something_are_shown_as_signs() {
    let mut code = plain("a\u{1b}[31mb\u{7}");
    assert_eq!(shown(&mut code, 20, 1), [" a␛[31mb␇"]);
    // the last of ASCII, and those between it and the letters of Latin-1
    let mut code = plain("a\0b\u{7f}c\u{80}d\u{85}e\u{9f}f\u{a0}g");
    assert_eq!(shown(&mut code, 20, 1), [" a␀b␡c␦d␦e␦f\u{a0}g"]);
}

#[test]
fn a_selection_stays_only_in_a_text_that_begins_the_same() {
    let mut code = plain("éa\néb\n");
    painted(&mut code, 30, 4);
    let origin = Point::new(0, 0);
    let select = |code: &mut Code| {
        code.mouse(&mouse(MouseKind::Press, 2, 0), origin, 0);
        code.mouse(&mouse(MouseKind::Motion, 2, 1), origin, 0);
        code.mouse(&mouse(MouseKind::Release, 2, 1), origin, 0);
        code.set_matches(find(code.text(), "b", 9, || false));
    };
    select(&mut code);
    code.grow(Arc::new(Text::new("éa\néb\nand more".into())));
    assert_eq!(code.selected_text().as_deref(), Some("a\né"));
    assert_eq!(code.matches(), (1, 1));
    // read as another encoding the same lines have other letters
    code.grow(Arc::new(Text::new("Ã©a\nÃ©b\nand ü".into())));
    assert_eq!((code.selected_text(), code.matches()), (None, (0, 0)));
    painted(&mut code, 30, 4);
}

#[test]
fn the_pointer_selects() {
    let mut code = plain("first line\nsécond\nthird");
    painted(&mut code, 30, 4);
    let origin = Point::new(10, 5);
    code.mouse(&mouse(MouseKind::Press, 10 + 1 + 6, 5), origin, 0);
    code.mouse(&mouse(MouseKind::Motion, 10 + 1 + 3, 6), origin, 0);
    assert_eq!(code.selected_text().as_deref(), Some("line\nséc"));
    code.mouse(&mouse(MouseKind::Release, 10 + 1 + 3, 6), origin, 0);
    assert_eq!(code.selected_text().as_deref(), Some("line\nséc"));
    let ground = |x, y| painted(&mut code, 30, 4).get(x, y).unwrap().bg;
    let grounds = [(6, 0), (7, 0), (11, 0), (12, 0), (3, 1), (4, 1)].map({
        let mut ground = ground;
        move |(x, y)| ground(x, y) != Theme::NIGHT_RGB.panel_bg
    });
    assert_eq!(grounds, [false, true, true, false, true, false]);

    // a click selects nothing
    code.mouse(&mouse(MouseKind::Press, 12, 5), origin, 0);
    code.mouse(&mouse(MouseKind::Release, 12, 5), origin, 0);
    assert_eq!(code.selected_text(), None);
    code.select_word(Point::new(3, 1));
    assert_eq!(code.selected_text().as_deref(), Some("sécond"));
    assert!(code.select_all());
    assert_eq!(code.selected_text().as_deref(), Some("first line\nsécond\nthird"));
}

#[test]
fn what_is_searched_is_found_and_brought_into_view() {
    let text: String = (0..100).map(|i| format!("line {i} Über\n")).collect();
    let text = Text::new(text);
    let places = |what| find(&text, what, 1000, || false);
    assert_eq!(places("LINE").len(), 0);
    assert_eq!(places("line 9").len(), 11);
    assert_eq!(places("über").len(), 100);
    assert_eq!(places("Über")[0], Match { line: 0, bytes: 7..12 });
    assert_eq!(find(&text, "line", 7, || false).len(), 7);
    assert_eq!(find(&Text::new("aaaa".into()), "aa", 9, || false).len(), 2);

    let mut code = Code::new(Arc::new(text), None);
    painted(&mut code, 40, 10);
    code.set_matches(find(code.text(), "line 7", 1000, || false));
    assert_eq!(code.matches(), (1, 11));
    code.next_match(1);
    assert!(shown(&mut code, 40, 10).iter().any(|line| line.ends_with("line 70 Über")));
    code.next_match(-2);
    assert_eq!(code.matches(), (11, 11));
}
