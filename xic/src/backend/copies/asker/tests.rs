use super::super::store::Store;
use super::*;

fn asked(said: &[u8]) -> (Vec<Ask>, bool) {
    let mut said = said.to_vec();
    let mut asks = Vec::new();
    loop {
        match next(&mut said) {
            Ok(Some(ask)) => asks.push(ask),
            Ok(None) => return (asks, true),
            Err(Unknown) => return (asks, false),
        }
    }
}

#[test]
fn accepts_questions_as_they_arrive() {
    let png = Form {
        kind: "image/png".to_owned(),
        bytes: Arc::new(b"a\nb".to_vec()),
    };
    let said = b"follow\nput image/png 3\na\nbtake 7\nwhole 8\nforget 9\nclear\nfol";
    let all = [
        Ask::Follow,
        Ask::Put(png),
        Ask::Take(7),
        Ask::Whole(8),
        Ask::Forget(9),
        Ask::Clear,
    ];
    assert_eq!(asked(said), (all.into(), true));
    // Cut anywhere, what is whole is understood and the rest awaited.
    for end in 0..said.len() {
        assert!(asked(&said[..end]).1, "{end}");
    }
}

#[test]
fn rejects_what_it_does_not_know() {
    for said in [
        "what\n",
        "take\n",
        "take x\n",
        "take -1\n",
        "put text/html 3\nabc",
        "put image/png 999999999999\n",
        "\n",
        "follow \n",
        &"x".repeat(LINE),
    ] {
        assert_eq!(asked(said.as_bytes()), (vec![], false), "{said:?}");
    }
    assert!(!asked(b"\xff\n").1);
}

#[test]
fn a_long_text_is_told_by_its_beginning_with_no_letter_cut() {
    let mut store = Store::default();
    let text = format!("{}åäö", "x".repeat(BEGINNING - 1));
    let form = Form {
        kind: "UTF8_STRING".to_owned(),
        bytes: Arc::new(text.clone().into_bytes()),
    };
    let id = store.add(vec![form], 12).unwrap().id;
    let told = told(store.get(id).unwrap());
    let end = told.iter().position(|&b| b == b'\n').unwrap();
    let begins = BEGINNING - 1;
    let line = format!("copy {id} text 12 {} 0 0 {begins}", text.len());
    assert_eq!(std::str::from_utf8(&told[..end]).unwrap(), line);
    assert_eq!(&told[end + 1..], &text.as_bytes()[..begins]);
}
