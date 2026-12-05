use super::*;

#[test]
fn reads_devices_events_and_the_layout_bind() {
    let at = Device {
        major: 13,
        minor: 66,
    };
    assert_eq!(
        parse_line("13:66 1.000020 EV_KEY 42 1  # shift"),
        Some(Line::Event(
            at,
            Raw {
                time: Duration::from_micros(1_000_020),
                kind: EV_KEY,
                code: 42,
                value: 1,
            }
        ))
    );
    let pad = parse_line("device 13:75 touchpad 0 0 4000 2500 40 40");
    let Some(Line::Device(_, what, Some(geometry))) = pad else {
        panic!("{pad:?}")
    };
    assert!(what.touchpad && geometry.max == [4000, 2500]);
    assert_eq!(parse_line("next-group"), Some(Line::NextGroup));
    assert_eq!(parse_line("# nothing"), None);
}

#[test]
fn rejects_what_it_cannot_read() {
    for line in [
        "13:66 1.0 EV_FOO 1 1",
        "device 13 keyboard",
        "13:66 x EV_KEY 1 1",
    ] {
        assert_eq!(parse_line(line), None, "{line}");
    }
}

#[test]
fn what_it_writes_it_reads_back() {
    let at = Device {
        major: 13,
        minor: 67,
    };
    let raw = Raw {
        time: Duration::from_micros(12_000_345),
        kind: EV_REL,
        code: REL_X,
        value: -3,
    };
    let mut line = String::new();
    write_event(&mut line, at, &raw);
    assert_eq!(line, "13:67 12.000345 EV_REL 0 -3\n");
    assert_eq!(parse_line(&line), Some(Line::Event(at, raw)));
}
