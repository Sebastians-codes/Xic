use qxtui::core::{App, Ui};

use super::*;

const CELL: Size = Size::new(10, 20);
const A4: [f32; 2] = [600.0, 800.0];
const ACCENT: Color = Color::rgb(0xb1, 0x8d, 0x8d);

struct Nobody;

impl App for Nobody {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

/// Ten pages in a room of 60 columns and 20 rows, their area 63 wide.
fn pages(zoom: Zoom) -> Pages {
    let paper = Paper { pages: vec![A4; 10], ..Paper::default() };
    let mut pages = Pages::new(Arc::new(paper), zoom);
    pages.fit(Rect::new(0, 2, 63, 20), CELL);
    pages
}

/// Has every page drawn that is wanted, all white, and says which.
fn draw(pages: &mut Pages, ui: &mut Ui<Nobody>) -> Vec<usize> {
    let mut drawn = Vec::new();
    while let Some((page, print)) = pages.wants() {
        drawn.push(page);
        pages.begun(page, print, Cancel::default());
        let white: Arc<[u8]> = vec![255; (print.size.w * print.size.h) as usize * 4].into();
        let picture = ui.picture(Still::pixels(print.size, Format::Rgba, Arc::clone(&white)));
        pages.drawn(page, print, Some((white, picture)));
    }
    drawn
}

fn mouse(kind: MouseKind, x: i32, y: i32) -> MouseEvent {
    let (shift, ctrl, alt) = (false, false, false);
    MouseEvent { x, y, button: 0, kind, px: x * 10 + 5, py: y * 20 + 10, shift, ctrl, alt }
}

/// A line of three words on each of the first two pages, 100 points down.
fn words() -> Words {
    let word = |at: i32, text: &str| {
        let right = at + 80;
        format!(r#"<word xMin="{at}" yMin="100" xMax="{right}" yMax="120">{text}</word>"#)
    };
    let line = [word(100, "one"), word(200, "two"), word(300, "three")].concat();
    let page = format!(r#"<page width="600"><block><line>{line}</line></block></page>"#);
    Words::parse(&format!("<doc>{page}{page}</doc>"))
}

#[test]
fn a_page_is_as_wide_as_is_good_to_read_or_as_the_room() {
    let place = |page, zoom, room| lay_out(&[page], zoom, room, CELL)[0];
    // 600 points are 86 columns at the comfortable size
    let wide = place(A4, Zoom::Fit, Size::new(200, 30));
    assert_eq!((wide.cells, wide.print.size), (Size::new(86, 58), Size::new(860, 1160)));
    assert_eq!(wide.print.long, 1147);
    let narrow = place(A4, Zoom::Fit, Size::new(60, 30));
    assert_eq!((narrow.cells, narrow.print.long), (Size::new(60, 40), 800));
    // one on its side is seen whole
    let side = place([800.0, 600.0], Zoom::Fit, Size::new(200, 30));
    assert_eq!(side.cells, Size::new(80, 30));
    let whole = place(A4, Zoom::Whole, Size::new(200, 30));
    assert_eq!(whole.cells, Size::new(45, 30));
    assert_eq!(place(A4, Zoom::By(200), Size::new(60, 30)).cells.w, 172);
}

#[test]
fn no_page_is_too_much_to_draw_and_none_is_nothing() {
    let sizes = [[1e5, 1e5], [1.0, 1e5], [1e5, 1.0], [1.0, 1.0], [20.0, 9000.0]];
    for page in sizes {
        for zoom in [Zoom::Fit, Zoom::Whole, Zoom::By(400)] {
            for (room, cell) in [(Size::new(1, 1), Size::new(0, 0)), (Size::new(300, 80), CELL)] {
                let Place { cells, print, .. } = lay_out(&[page], zoom, room, cell)[0];
                let what = format!("{page:?} {zoom:?} {room:?}: {print:?}");
                assert!(cells.w > 0 && cells.h > 0 && print.long > 0, "{what}");
                assert!(print.long <= print.size.h && print.size.h < 8100, "{what}");
                assert!(i64::from(print.size.w) * i64::from(print.long) < 25_000_000, "{what}");
            }
        }
    }
}

#[test]
fn pages_lie_under_one_another_and_one_reads_the_upper_one() {
    let mut pages = pages(Zoom::Fit);
    assert_eq!(pages.places[1].top, 41);
    assert_eq!((pages.page(), pages.rect(0)), (0, Rect::new(1, 2, 60, 40)));
    pages.rows.go(30);
    assert_eq!(pages.page(), 0);
    pages.rows.go(36);
    assert_eq!(pages.page(), 1, "it has most of the room");
    pages.step(false);
    assert_eq!(pages.rows.first(), 0);
    pages.step(true);
    pages.rows.by(5);
    pages.step(false);
    assert_eq!((pages.page(), pages.rows.first()), (1, 41), "to its own beginning first");
    pages.go_to_page(99);
    assert_eq!(pages.page(), 9);
    // the last of many small ones never gets to the upper edge
    pages.set_zoom(Zoom::By(25));
    pages.fit(Rect::new(0, 2, 63, 40), CELL);
    pages.rows.go(i32::MAX);
    assert_eq!(pages.page(), 9);
}

#[test]
fn neighbours_are_kept_ready_until_they_are_too_many_pixels() {
    let mut pages = pages(Zoom::Fit);
    let next = |pages: &mut Pages| {
        let mut wanted = Vec::new();
        while let Some((page, print)) = pages.wants() {
            pages.begun(page, print, Cancel::default());
            wanted.push(page);
        }
        wanted
    };
    pages.go_to_page(5);
    assert_eq!(next(&mut pages), [5, 6, 4]);
    // 24 million each: the next one still is within what may be kept, the one before is not
    pages.fit(Rect::new(0, 2, 63, 20), Size::new(24, 48));
    pages.set_zoom(Zoom::By(400));
    pages.go_to_page(5);
    let size = pages.places[5].print.size;
    assert!(i64::from(size.w) * i64::from(size.h) > KEPT / 3, "{size:?}");
    assert_eq!(next(&mut pages), [5, 6]);
}

#[test]
fn whole_pages_are_turned_and_others_scrolled() {
    let mut whole = pages(Zoom::Whole);
    let down = KeyEvent::of(Key::PageDown);
    assert!(whole.key(&down, false) && whole.key(&down, false));
    assert_eq!((whole.page(), whole.rows.first()), (2, 42));
    let mut fit = pages(Zoom::Fit);
    assert!(fit.key(&down, false));
    assert_eq!(fit.rows.first(), 18);
}

#[test]
fn what_is_read_stays_when_the_room_or_the_size_changes() {
    let mut pages = pages(Zoom::Fit);
    pages.rows.go(4 * 41 + 10);
    // the middle row is half down the fifth page
    pages.fit(Rect::new(0, 2, 33, 20), CELL);
    assert_eq!((pages.places[4].cells.h, pages.rows.first()), (20, 4 * 21));
    // now it is the page's upper edge that is looked at
    pages.fit(Rect::new(0, 2, 63, 20), CELL);
    assert_eq!(pages.rows.first(), 4 * 41);
    pages.rows.by(10);
    pages.toggle_whole();
    assert_eq!((pages.zoom(), pages.rows.first()), (Zoom::Whole, 4 * 21));
    pages.toggle_whole();
    assert_eq!(pages.rows.first(), 4 * 41);
    pages.toggle_whole();
    // from the top nothing moves
    pages.rows.go(0);
    pages.toggle_whole();
    assert_eq!(pages.rows.first(), 0);
}

#[test]
fn larger_and_smaller_go_on_from_what_is_seen() {
    let mut pages = pages(Zoom::Fit);
    // 60 of 86 columns are 69 percent
    pages.zoom_by(true);
    assert_eq!(pages.zoom(), Zoom::By(80));
    pages.zoom_by(false);
    pages.zoom_by(false);
    assert_eq!(pages.zoom(), Zoom::By(50));
    for _ in 0..20 {
        pages.zoom_by(true);
    }
    assert_eq!(pages.zoom(), Zoom::By(400));
    // wider than the room it slides, as far as there is page
    assert!(pages.key(&KeyEvent { shift: true, ..KeyEvent::of(Key::Right) }, false));
    assert_eq!(pages.rect(0).x, 1 - 8);
    pages.slide(9999);
    assert_eq!(pages.rect(0).right(), 61);
    pages.toggle_whole();
    assert_eq!(pages.left, 0);
}

#[test]
fn those_that_show_are_drawn_first_and_then_their_neighbours() {
    let mut ui = Ui::new(80, 24);
    let mut pages = pages(Zoom::Fit);
    pages.rows.go(4 * 41 - 5);
    assert_eq!(draw(&mut pages, &mut ui), [3, 4, 5, 2, 6]);
    assert!(pages.wants().is_none());
    // one page further only what is new is drawn, and what is far is let go
    pages.step(true);
    pages.step(true);
    assert_eq!(draw(&mut pages, &mut ui), [7]);
    assert_eq!(pages.sheets.keys().copied().collect::<Vec<_>>(), [4, 5, 6, 7]);
    // another size, another picture; the old one stands in for it
    pages.toggle_whole();
    assert!(pages.sheets.contains_key(&5));
    assert_eq!(draw(&mut pages, &mut ui)[0], 5);
}

#[test]
fn few_are_drawn_at_a_time_and_those_scrolled_past_are_given_up() {
    let mut pages = pages(Zoom::Fit);
    pages.go_to_page(4);
    let mut jobs = Vec::new();
    while let Some((page, print)) = pages.wants() {
        let cancel = Cancel::default();
        pages.begun(page, print, cancel.clone());
        jobs.push((page, print, cancel));
    }
    assert_eq!(jobs.iter().map(|job| job.0).collect::<Vec<_>>(), [4, 5, 3]);
    pages.go_to_page(6);
    assert_eq!(pages.wants().unwrap().0, 6);
    let given_up: Vec<bool> = jobs.iter().map(|job| job.2.is_cancelled()).collect();
    assert_eq!(given_up, [true, false, true]);
    // one that can't be drawn isn't tried for ever
    let (page, print) = pages.wants().unwrap();
    pages.begun(page, print, Cancel::default());
    pages.drawn(page, print, None);
    assert_ne!(pages.wants().unwrap().0, 6);
    drop(pages);
    assert!(jobs[1].2.is_cancelled());
}

#[test]
fn what_is_found_is_marked_in_the_page_and_the_marks_go_again() {
    let mut ui = Ui::new(80, 24);
    let mut pages = pages(Zoom::Fit);
    draw(&mut pages, &mut ui);
    // a pixel is a point here
    let at = |pages: &Pages, x: usize| {
        pages.sheets[&0]
            .marks
            .iter()
            .any(|(spot, _)| (spot.left..spot.right).contains(&(x as f32)) && spot.top == 100.0)
    };
    pages.set_words(words());
    let found = pages.words().unwrap().find("two", 10);
    assert_eq!(found.len(), 2);
    pages.set_found(found);
    let first = pages.sheets[&0].picture.id();
    let mut mark = |pages: &mut Pages| {
        let new = pages.mark(ACCENT);
        for (page, number, still) in &new {
            pages.marked(*page, *number, ui.picture(still.clone()));
        }
        new.len()
    };
    assert_eq!(mark(&mut pages), 1);
    assert!(at(&pages, 240) && !at(&pages, 140));
    assert_ne!(pages.sheets[&0].picture.id(), first);
    assert_eq!(pages.sheets[&0].marks[0].1, CURRENT);
    // it is only drawn again when something changed
    assert_eq!(mark(&mut pages), 0);
    pages.next_found(1);
    assert_eq!((pages.found(), pages.page()), ((2, 2), 1));
    pages.rows.go(0);
    mark(&mut pages);
    assert_eq!(pages.sheets[&0].marks[0].1, FOUND);
    pages.set_found(Vec::new());
    mark(&mut pages);
    assert!(pages.sheets[&0].marks.is_empty());
}

#[test]
fn a_pen_leaves_the_letters_and_shows_on_dark_paper_too() {
    let size = Size::new(4, 2);
    let spot = Spot { left: 1.8, top: 0.0, right: 2.2, bottom: 1.0 };
    let mut light = [[255, 255, 255, 255]; 8];
    light[2] = [0, 0, 0, 255];
    let mut pixels = light.concat();
    tint(&mut pixels, size, &spot, 1.0, FOUND);
    let pen = [255, 232, 120, 255];
    assert_eq!(pixels[..16], [light[0], pen, [0, 0, 0, 255], light[3]].concat());
    assert_eq!(pixels[16..], light[4..].concat());
    let mut pixels = [[20, 20, 20, 255]; 8].concat();
    tint(&mut pixels, size, &spot, 1.0, FOUND);
    assert!(pixels[4] > 100 && pixels[0] == 20);
    // selected letters are dark on the accent, whatever they were on
    let pen = Pen::picked(ACCENT);
    for (paper, ink) in [(255, 0), (0, 255)] {
        let mut pixels = [[paper, paper, paper, 255]; 8];
        pixels[2] = [ink, ink, ink, 255];
        let mut pixels = pixels.concat();
        tint(&mut pixels, size, &spot, 1.0, pen);
        assert_eq!(pixels[4..12], [0xb1, 0x8d, 0x8d, 255, 8, 8, 8, 255]);
        assert_eq!(pixels[..4], [paper, paper, paper, 255]);
    }
    // a place that isn't on the page
    let off = Spot { left: 50.0, top: 50.0, right: 60.0, bottom: 60.0 };
    tint(&mut pixels, size, &off, 1.0, FOUND);
}

#[test]
fn words_are_selected_from_where_the_pointer_went_down() {
    let mut pages = pages(Zoom::Fit);
    let origin = Point::new(0, 0);
    // ten points a column, twenty a row; the page begins in column 1 and row 2
    let row = 2 + 5;
    let send = |pages: &mut Pages, kind, x| pages.mouse(&mouse(kind, x, row), origin, CELL);
    send(&mut pages, MouseKind::Press, 22);
    assert!(!pages.needs_words());
    send(&mut pages, MouseKind::Motion, 34);
    assert!(pages.needs_words());
    pages.set_words(words());
    assert_eq!(pages.selected_text().as_deref(), Some("two three"));
    send(&mut pages, MouseKind::Motion, 12);
    assert_eq!(pages.selected_text().as_deref(), Some("one two"));
    send(&mut pages, MouseKind::Release, 12);
    send(&mut pages, MouseKind::Motion, 40);
    assert_eq!(pages.selected_text().as_deref(), Some("one two"));
    assert!(pages.key(&KeyEvent::of(Key::Escape), false) && pages.selected_text().is_none());
    assert!(!pages.key(&KeyEvent::of(Key::Escape), false));
    // a click alone selects nothing, a double click the word
    send(&mut pages, MouseKind::Press, 22);
    send(&mut pages, MouseKind::Release, 22);
    assert_eq!(pages.selected_text(), None);
    pages.select_word(Point::new(22, row));
    assert_eq!(pages.selected_text().as_deref(), Some("two"));
    // a click and one with shift the words between
    send(&mut pages, MouseKind::Press, 22);
    send(&mut pages, MouseKind::Release, 22);
    let shifted = MouseEvent { shift: true, ..mouse(MouseKind::Press, 34, row) };
    pages.mouse(&shifted, origin, CELL);
    assert_eq!(pages.selected_text().as_deref(), Some("two three"));
    send(&mut pages, MouseKind::Release, 34);
    assert!(pages.select_all());
    assert_eq!(pages.selected_text().as_deref(), Some("one two three"));
}
