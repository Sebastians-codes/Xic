//! Tests of the build script's XML parser.

#[path = "../build/xml.rs"]
mod xml;

use xml::{Element, MAX_DEPTH, parse};

fn element(name: &str, attributes: &[(&str, &str)], children: Vec<Element>) -> Element {
    let owned = |&(k, v): &(&str, &str)| (k.to_owned(), v.to_owned());
    Element {
        name: name.to_owned(),
        attributes: attributes.iter().map(owned).collect(),
        children,
    }
}

#[test]
fn accepts_elements_and_attributes() {
    let root = parse("<a x=\"1\" y = '2'>\n <b-c.d:e/><f ></f >\n</a>\n").unwrap();
    let children = vec![element("b-c.d:e", &[], vec![]), element("f", &[], vec![])];
    assert_eq!(root, element("a", &[("x", "1"), ("y", "2")], children));
    assert_eq!(root.attribute("y"), Some("2"));
    assert_eq!(root.attribute("z"), None);
}

#[test]
fn accepts_and_skips_declarations_comments_cdata_and_text() {
    let source = "<?xml version=\"1.0\"?><!-- <x> --><a>text > here\
                  <![CDATA[<y>]]><!-- </a> --><b/>more</a><!-- after -->";
    assert_eq!(
        parse(source).unwrap(),
        element("a", &[], vec![element("b", &[], vec![])])
    );
}

#[test]
fn unescapes_the_five_entities_in_attributes() {
    let root = parse("<a s=\"&lt;&gt;&amp;&quot;&apos; &amp;lt; é\"/>").unwrap();
    assert_eq!(root.attribute("s"), Some("<>&\"' &lt; é"));
}

#[test]
fn rejects_malformed_input() {
    for source in [
        "",
        "  ",
        "text",
        "<a/>text",
        "<a/><b/>",
        "<a>",
        "<a></b>",
        "</a>",
        "<a",
        "<a x/>",
        "<a x=1/>",
        "<a x=\"1/>",
        "<a x=\"1\"y=\"2\"/>",
        "<a x=\"1\" x=\"2\"/>",
        "<a x=\"<\"/>",
        "<a x=\"&nbsp;\"/>",
        "<a x=\"&\"/>",
        "<a x=\"&#38;\"/>",
        "< a/>",
        "<>",
        "<a></a",
        "<!DOCTYPE a><a/>",
        "<!-- <a/>",
        "<?xml <a/>",
        "<a><![CDATA[</a>",
    ] {
        assert!(parse(source).is_err(), "{source:?}");
    }
}

#[test]
fn errors_name_the_line() {
    assert_eq!(parse("<a>\n\n</b>\n").unwrap_err().line, 3);
}

#[test]
fn accepts_nesting_up_to_the_limit() {
    let source = "<a>".repeat(MAX_DEPTH) + &"</a>".repeat(MAX_DEPTH);
    assert!(parse(&source).is_ok());
}

#[test]
fn rejects_nesting_past_the_limit() {
    assert!(parse(&"<a>".repeat(100_000)).is_err());
}

/// Cut and damaged copies of a real spec: any result will do, a panic won't.
#[test]
fn damaged_input_never_panics() {
    let source = include_str!("../../protocols/cursor-shape-v1.xml");
    for end in (0..source.len()).filter(|&i| source.is_char_boundary(i)) {
        let _ = parse(&source[..end]);
    }
    let mut seed = 0x2545_f491_u32;
    let mut random = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % bound
    };
    const PIECES: &[u8] = b"<>/=\"'&;![]-? a\n\xc3";
    for _ in 0..500 {
        let mut bytes = source.as_bytes().to_vec();
        for _ in 0..1 + random(8) {
            let at = random(bytes.len());
            bytes[at] = PIECES[random(PIECES.len())];
        }
        let _ = parse(&String::from_utf8_lossy(&bytes));
    }
}

/// Messages go by their place in the file: a new one before older ones would
/// have a client of another age read those as something else.
#[test]
fn what_is_new_in_a_protocol_comes_after_what_was_there() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../protocols");
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|entry| entry.unwrap().path());
    for path in files.filter(|path| path.extension().is_some_and(|e| e == "xml")) {
        let protocol = parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for interface in protocol.children.iter().filter(|c| c.name == "interface") {
            for kind in ["request", "event"] {
                let messages = interface.children.iter().filter(|c| c.name == kind);
                let since = messages.filter_map(|m| m.attribute("since"));
                let since: Vec<u32> = since.map(|s| s.parse().unwrap()).collect();
                let name = interface.attribute("name");
                assert!(since.is_sorted(), "{name:?}: {kind}s are since {since:?}");
            }
        }
    }
}
