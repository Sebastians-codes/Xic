use super::*;
use crate::Malformed;

fn written(fill: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut writer = Writer::default();
    fill(&mut writer);
    writer.into_bytes()
}

#[test]
fn a_value_has_its_size_its_type_and_its_padding() {
    let words = |words: &[u32]| {
        words
            .iter()
            .flat_map(|w| w.to_ne_bytes())
            .collect::<Vec<u8>>()
    };
    assert_eq!(written(|w| w.int(-2)), words(&[4, 4, -2i32 as u32, 0]));
    assert_eq!(written(|w| w.none()), words(&[0, 1]));
    let text = written(|w| w.string("four"));
    assert_eq!(text[..8], words(&[5, 8]));
    assert_eq!(&text[8..], b"four\0\0\0\0");
    // A struct's size counts what is inside with its padding.
    let made = written(|w| w.structure(|w| w.boolean(true)));
    assert_eq!(made, words(&[16, 14, 4, 2, 1, 0]));
}

#[test]
fn what_is_written_reads_back() {
    let bytes = written(|w| {
        w.structure(|w| {
            w.boolean(true);
            w.id(7);
            w.int(-3);
            w.long(-(1 << 40));
            w.string("node.name");
            w.none();
            w.descriptor(2);
            w.descriptor(-1);
        });
        w.int(9);
    });
    let mut outer = Reader::new(&bytes);
    let mut inner = outer.structure().unwrap();
    assert!(inner.boolean().unwrap());
    assert_eq!(inner.id(), Ok(7));
    assert_eq!(inner.int(), Ok(-3));
    assert_eq!(inner.long(), Ok(-(1 << 40)));
    assert_eq!(inner.string(), Ok(Some("node.name")));
    assert_eq!(inner.string(), Ok(None));
    assert_eq!(inner.descriptor(), Ok(Some(2)));
    assert_eq!(inner.descriptor(), Ok(None));
    assert!(inner.is_empty());
    assert_eq!(outer.int(), Ok(9));
    assert!(outer.is_empty());
}

#[test]
fn an_objects_properties_are_found_by_key() {
    let bytes = written(|w| {
        w.object(0x40003, 4, |w| {
            w.property(1, 0);
            w.id(2);
            w.property(5, 8);
            w.choice_long(choice::ENUM, &[30, 10, 20]);
            w.property(6, 0);
            w.rectangle(2560, 1600);
            w.property(7, 0);
            w.choice_fraction(choice::RANGE, &[(60, 1), (1, 1), (165, 1)]);
            w.property(8, 0);
            w.choice_int(choice::FLAGS, &[8]);
        });
    });
    let object = Reader::new(&bytes).value().unwrap().object().unwrap();
    assert_eq!((object.of, object.id), (0x40003, 4));
    let value = |key| object.property(key).unwrap().unwrap().1;
    assert_eq!(value(1).number(), Ok(2));
    assert_eq!(object.property(5).unwrap().unwrap().0, 8);
    assert_eq!(value(5).long(), Ok(30));
    assert_eq!(value(5).longs(), Ok(vec![30, 10, 20]));
    assert_eq!(value(6).pair(), Ok((2560, 1600)));
    assert_eq!(value(7).pair(), Ok((60, 1)));
    assert_eq!(value(8).number(), Ok(8));
    assert_eq!(object.property(9), Ok(None));
    assert!(value(6).long().is_err());
}

#[test]
fn accepts_a_last_value_without_its_padding() {
    let bytes = written(|w| w.int(5));
    let mut reader = Reader::new(&bytes[..12]);
    assert_eq!(reader.int(), Ok(5));
    assert!(reader.is_empty());
}

#[test]
fn rejects_a_value_longer_than_its_container() {
    let mut bytes = written(|w| w.int(5));
    bytes[..4].copy_from_slice(&u32::MAX.to_ne_bytes());
    let past = Err(Malformed("a value past its end"));
    assert_eq!(Reader::new(&bytes).value(), past);
}

#[test]
fn accepts_a_count_of_what_is_there() {
    let bytes = written(|w| {
        w.int(1);
        w.int(5);
    });
    assert_eq!(Reader::new(&bytes).count(), Ok(1));
}

#[test]
fn rejects_a_count_of_more_than_there_is() {
    let bytes = written(|w| w.int(i32::MAX));
    assert!(Reader::new(&bytes).count().is_err());
    let bytes = written(|w| w.int(-1));
    assert!(Reader::new(&bytes).count().is_err());
}

#[test]
fn text_ends_at_a_zero_byte_and_must_have_one() {
    let bytes = written(|w| w.string("a\0b"));
    assert_eq!(Reader::new(&bytes).string(), Ok(Some("a")));
    let mut cut = written(|w| w.string("abc"));
    cut[..4].copy_from_slice(&3u32.to_ne_bytes());
    assert!(Reader::new(&cut).string().is_err());
}

/// Every reading of `bytes` there is: none may panic.
fn read_all(bytes: &[u8], depth: u32) {
    let mut left = Reader::new(bytes);
    while let Ok(value) = left.value() {
        let _ = (value.number(), value.long(), value.longs(), value.pair());
        if let Ok(object) = value.object() {
            let _ = object.property(3);
        }
        if depth > 0 {
            read_all(value.body, depth - 1);
        }
        if left.is_empty() {
            break;
        }
    }
    let _ = Reader::new(bytes).string();
    let _ = Reader::new(bytes).descriptor();
    let _ = Reader::new(bytes).count();
}

#[test]
fn nonsense_never_panics() {
    let good = written(|w| {
        w.structure(|w| {
            w.string("text");
            w.object(1, 2, |w| {
                w.property(3, 0);
                w.choice_long(choice::ENUM, &[1, 2]);
            });
        });
    });
    for end in 0..good.len() {
        read_all(&good[..end], 3);
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..20_000 {
        let mut bytes = good.clone();
        for _ in 0..4 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = seed as usize % bytes.len();
            bytes[at] = (seed >> 32) as u8;
        }
        read_all(&bytes, 3);
    }
}
