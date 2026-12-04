use super::*;

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn read<'a, T>(
    body: &'a [u8],
    with: impl FnOnce(&mut Args<'a, '_>) -> Result<T, Error>,
) -> Result<T, Error> {
    with(&mut Args::new(body, &mut VecDeque::new()))
}

fn some_fd() -> OwnedFd {
    std::fs::File::open("/dev/null").unwrap().into()
}

#[test]
fn string_is_length_with_nul_then_padding() {
    let mut out = Out::default();
    out.message(3, 1, |b| b.string("hello")).unwrap();
    let mut expected = words(&[3, (20 << 16) | 1, 6]);
    expected.extend_from_slice(b"hello\0\0\0");
    assert_eq!(out.bytes, expected);
    assert_eq!(read(&out.bytes[8..], |a| a.string()), Ok("hello"));
}

#[test]
fn accepts_null_only_where_allowed() {
    assert_eq!(read(&words(&[0]), |a| a.string_opt()), Ok(None));
    assert_eq!(read(&words(&[0]), |a| a.object_opt()), Ok(None));
    assert_eq!(read(&words(&[7]), |a| a.object()), Ok(7));
}

#[test]
fn rejects_null_where_required() {
    assert_eq!(read(&words(&[0]), |a| a.string()), Err(Error::Null));
    assert_eq!(read(&words(&[0]), |a| a.object()), Err(Error::Null));
    assert_eq!(read(&words(&[0]), |a| a.new_id()), Err(Error::Null));
    let mut out = Out::default();
    assert_eq!(out.message(1, 0, |b| b.object(0)), Err(Error::Null));
}

#[test]
fn rejects_strings_without_a_single_final_nul_or_utf8() {
    for text in [*b"abcd", *b"a\0c\0", [0xff, 0xfe, 0, 0]] {
        let length = if text[0] == 0xff { 3 } else { 4 };
        let mut body = words(&[length]);
        body.extend_from_slice(&text);
        assert_eq!(read(&body, |a| a.string()), Err(Error::BadString));
    }
    let mut out = Out::default();
    assert_eq!(
        out.message(1, 0, |b| b.string("a\0")),
        Err(Error::BadString)
    );
}

#[test]
fn rejects_short_and_oversized_lengths() {
    assert_eq!(read(&[1, 2, 3], |a| a.uint()), Err(Error::Truncated));
    for length in [5, 4000, u32::MAX - 1, u32::MAX] {
        let body = words(&[length, 0]);
        assert_eq!(read(&body, |a| a.array()), Err(Error::Truncated));
    }
}

#[test]
fn finish_rejects_unread_bytes() {
    assert_eq!(read(&[], |a| a.finish()), Ok(()));
    assert_eq!(
        read(&words(&[1]), |a| a.finish()),
        Err(Error::TrailingBytes)
    );
}

#[test]
fn fds_are_claimed_in_order_and_missing_ones_are_errors() {
    let mut fds = VecDeque::from([some_fd()]);
    let mut args = Args::new(&[], &mut fds);
    assert!(args.fd().is_ok());
    assert_eq!(args.fd().err(), Some(Error::MissingFd));
}

#[test]
fn accepts_a_message_of_exactly_the_maximum_length() {
    let mut out = Out::default();
    let data = vec![1; MAX_MESSAGE_LEN - HEADER_LEN - 4];
    out.message(1, 0, |b| b.array(&data)).unwrap();
    assert_eq!(out.bytes.len(), MAX_MESSAGE_LEN);
}

#[test]
fn rejects_a_longer_message_and_appends_nothing() {
    let mut out = Out::default();
    out.message(1, 0, |_| Ok(())).unwrap();
    for length in [MAX_MESSAGE_LEN - HEADER_LEN - 3, 1 << 20] {
        let data = vec![1; length];
        let result = out.message(1, 0, |b| {
            b.fd(some_fd())?;
            b.array(&data)
        });
        assert_eq!(result, Err(Error::TooLong));
        assert_eq!((out.bytes.len(), out.fds.len()), (HEADER_LEN, 0));
    }
}
