use super::*;
use crate::zip::tests::zipped;

const CONTAINER: &str = r#"<?xml version="1.0"?><container><rootfiles>
    <rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;

pub(super) fn chapter(title: &str, body: &str) -> String {
    format!("<html><head><title>{title}</title></head><body><h1>{title}</h1>{body}</body></html>")
}

/// A book of these chapters, with a list of contents, and `more` files besides.
pub(super) fn book(chapters: &[(&str, String)], more: &[(&str, &[u8])]) -> Vec<u8> {
    let items = |one: &dyn Fn(usize, &str) -> String| -> String {
        chapters.iter().enumerate().map(|(i, (title, _))| one(i, title)).collect()
    };
    let opf = format!(
        r#"<package><metadata><dc:title>The Small Book</dc:title><dc:creator>A Writer</dc:creator>
        </metadata><manifest><item id="nav" href="nav.xhtml" properties="nav"
        media-type="application/xhtml+xml"/>{}</manifest><spine>{}</spine></package>"#,
        items(&|i, _| format!(
            r#"<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>"#
        )),
        items(&|i, _| format!(r#"<itemref idref="c{i}"/>"#)),
    );
    let nav = format!(
        r#"<html><body><nav epub:type="toc"><ol>{}</ol></nav></body></html>"#,
        items(&|i, title| format!(r#"<li><a href="c{i}.xhtml">{title}</a></li>"#)),
    );
    let names: Vec<String> = (0..chapters.len()).map(|i| format!("OPS/c{i}.xhtml")).collect();
    let mut files: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OPS/book.opf", opf.as_bytes()),
        ("OPS/nav.xhtml", nav.as_bytes()),
    ];
    let texts = names.iter().zip(chapters);
    files.extend(texts.map(|(name, (_, text))| (name.as_str(), text.as_bytes())));
    files.extend(more);
    zipped(&files)
}

pub(super) fn small() -> Vec<u8> {
    let long: String =
        (1..=60).map(|i| format!("<p>Paragraph {i} of the second chapter.</p>")).collect();
    let first = r#"<p>It was a <em>quiet</em> day. <a href="c1.xhtml">Read on</a></p>
        <table><tr><th>Name</th><th>Age</th></tr><tr><td>Ada</td><td>36</td></tr></table>
        <p><img src="https://example.com/x.png" alt="a far picture"/></p>"#;
    let first = chapter("One", first);
    let second = chapter("Two", &format!("{long}<p>The needle lies here.</p>"));
    book(&[("One", first), ("Two", second)], &[])
}

pub(super) fn put(rig: &Rig, name: &str, bytes: &[u8]) -> PathBuf {
    let path = rig.folder.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn open(rig: &mut Rig, name: &str, bytes: &[u8]) -> PathBuf {
    let path = put(rig, name, bytes);
    rig.show(&path);
    rig.pass(SETTLE);
    rig.settle();
    path
}

#[test]
fn a_book_is_read_searched_and_copied_and_reopens_where_it_was_left() {
    let mut rig = Rig::new("view-book");
    let path = open(&mut rig, "small.epub", &small());
    let all = rig.all();
    for words in ["The Small Book", "It was a quiet day. Read on", "Ada", "36", "a far picture"] {
        assert!(all.contains(words), "{words}:\n{all}");
    }
    // the contents beside the text, and a link inside the book
    assert!(all.contains("Two"), "{all}");
    rig.with(|preview, cx| preview.select_all(cx));
    let Content::Book(read) = &rig.widget().content else { panic!("a book") };
    let text = read.selected_text().unwrap().into_owned();
    assert!(text.contains("It was a quiet day.") && text.contains("needle lies here"), "{text}");
    // Escape lets go of the selection first, and leaves the book open
    rig.press(KeyEvent::of(Key::Escape));
    let Content::Book(read) = &rig.widget().content else { panic!("a book") };
    assert_eq!(read.selected_text(), None);
    assert!(!rig.shell.said.contains(&PreviewEvent::Close));
    rig.write("/needle");
    rig.pass(Duration::from_secs(1));
    rig.settle();
    assert!(rig.all().contains("The needle lies here."), "{}", rig.all());
    rig.press(KeyEvent::of(Key::Escape));
    let left = rig.all();
    // put aside for another file, and taken up again
    let other = rig.file("other", "something else");
    rig.show(&other);
    rig.settle();
    rig.show(&path);
    rig.pass(SETTLE);
    rig.settle();
    assert!(rig.all().contains("The needle lies here."), "{left}\n{}", rig.all());
}

#[test]
fn a_damaged_or_hostile_book_says_so_and_does_no_harm() {
    let mut rig = Rig::new("view-bad-book");
    let good = small();
    let mimetype: (&str, &[u8]) = ("mimetype", b"application/epub+zip");
    let locked = br#"<encryption><CipherReference URI="OPS/c0.xhtml"/></encryption>"#;
    let locked =
        book(&[("One", chapter("One", "<p>secret</p>"))], &[("META-INF/encryption.xml", locked)]);
    let deep = "<div><b><table><tr><td>".repeat(20_000) + "the bottom";
    let deep = book(&[("Deep", deep)], &[]);
    let out = r#"<a href="../../../etc/passwd">out</a><img src="/etc/passwd" alt="not mine"/>"#;
    let out = book(&[("Out", chapter("Out", out))], &[]);
    let cases: [(&str, Vec<u8>, &str); 5] = [
        ("cut.epub", good[..good.len() / 2].to_vec(), "cut.epub"),
        ("bare.epub", zipped(&[mimetype]), "can't be read"),
        ("locked.epub", locked, "locked (DRM)"),
        ("deep.epub", deep, "the bottom"),
        ("out.epub", out, "not mine"),
    ];
    for (name, bytes, says) in cases {
        open(&mut rig, name, &bytes);
        assert!(rig.all().contains(says), "{name}:\n{}", rig.all());
        assert!(!rig.all().contains("secret") && !rig.all().contains("root:"), "{}", rig.all());
    }
}

#[test]
fn a_web_page_shows_as_a_page_and_by_a_key_as_its_source() {
    let mut rig = Rig::new("view-page");
    let page = b"<meta charset=iso-8859-1><h1>Caf\xe9</h1><ul><li>first<li>second</ul>\
        <pre>let x = 1;</pre><script>alert(1)</script><p><b>unclosed";
    open(&mut rig, "page.html", page);
    let all = rig.all();
    for words in ["Café", "first", "second", "let x = 1;", "unclosed"] {
        assert!(all.contains(words), "{words}:\n{all}");
    }
    assert!(!all.contains("alert") && !all.contains("<h1>"), "{all}");
    rig.write("s");
    assert!(rig.all().contains("<h1>"), "{}", rig.all());
    rig.write("s");
    assert!(rig.all().contains("second") && !rig.all().contains("<h1>"), "{}", rig.all());
}

#[test]
fn a_picture_in_a_page_shows_also_where_the_terminal_keeps_none() {
    let mut rig = Rig::new("view-page-picture");
    rig.ffmpeg("red.png", &["color=c=red:s=96x96", "-frames:v", "1"]);
    let page =
        b"<p>above</p><img src=red.png alt='a red square'><img src=gone.png alt='not there'>";
    open(&mut rig, "page.html", page);
    rig.settle();
    let all = rig.all();
    assert!(all.contains("not there") && !all.contains("a red square"), "{all}");
    assert!(all.contains("████"), "{all}");
    assert!(rig.ui.pictures_can().colors == Colors::Blocks);
}

#[test]
fn a_picture_drawn_while_the_source_shows_is_there_on_the_page() {
    let mut rig = Rig::new("view-page-picture-aside");
    rig.ffmpeg("red.png", &["color=c=red:s=96x96", "-frames:v", "1"]);
    let path = put(&rig, "page.html", b"<img src=red.png alt='a red square'>");
    rig.show(&path);
    rig.pass(SETTLE);
    while !matches!(rig.widget().content, Content::Book(_)) {
        rig.ui.run_held_jobs();
        rig.frame();
    }
    assert!(!rig.all().contains("████"), "drawn too early:\n{}", rig.all());
    rig.write("s");
    rig.settle();
    rig.write("s");
    rig.settle();
    assert!(rig.all().contains("████"), "{}", rig.all());
}
