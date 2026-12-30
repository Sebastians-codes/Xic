use super::event::MOST_PIXELS;
use super::*;
use crate::desktop::Plug;
use crate::input::touchpad::Gesture;
use crate::modes::Mode;
use crate::server::HostDrag;
use crate::server::{Answer, Motion};
use crate::surface::dmabuf::Offered;
use layout::{MonitorId, Size};

const OPTIONS: desktop::Options = desktop::Options {
    demo: 3,
    alt_is_mod: true,
};

fn every_record() -> Vec<Record<'static>> {
    let events = [
        Event::Resized(Size { w: 800, h: 600 }),
        Event::Modifiers(u32::MAX),
        Event::FocusLost,
        Event::Key {
            code: 35,
            pressed: true,
        },
        Event::Wheel { down: false },
        Event::Frame,
        Event::Flipped {
            at: Duration::from_micros(16_667),
        },
        Event::Covered,
        Event::Darkened,
        Event::Dark,
        Event::Closed,
        Event::Pointer { x: -4, y: i32::MAX },
        Event::PointerLeft,
        Event::RepeatInfo {
            rate: 25,
            delay: Duration::from_millis(600),
        },
    ];
    let mut records = vec![
        Record::Connect {
            number: 1,
            trust: Trust::Trusted,
        },
        Record::Connect {
            number: u64::MAX,
            trust: Trust::Untrusted,
        },
        Record::Read {
            number: 1,
            bytes: &[1, 2, 3, 4, 5],
            fds: vec![0, 4096],
        },
        Record::Read {
            number: 1,
            bytes: &[],
            fds: vec![],
        },
        Record::Gone { number: 7 },
        Record::Set {
            key: "gaps".into(),
            value: "12".into(),
        },
        Record::Reopen("x".repeat(MOST_BYTES + 1)),
        Record::Started {
            number: 3,
            start: 9,
        },
        Record::Frame,
        Record::Event(Event::Relative(Motion {
            time: u64::MAX - 1,
            by: [-256, 5],
            raw: [i32::MIN, 0],
        })),
        Record::Shown {
            number: 1,
            surface: 9,
            shown: true,
        },
        Record::Clock(Duration::from_nanos(123_456_789_012)),
        Record::Due,
        Record::Keymap(100),
        Record::Entropy([7; 16]),
        Record::HostSelection {
            board: 1,
            types: None,
        },
        Record::HostSelection {
            board: 0,
            types: Some(vec!["text/plain".into(), String::new()]),
        },
        Record::HostWants {
            board: 0,
            kind: "text/plain".into(),
        },
    ];
    let entered = HostDrag::Entered {
        x: -1,
        y: 7,
        types: vec!["text/uri-list".into()],
        actions: 3,
    };
    let drags = [
        entered,
        HostDrag::Moved { x: 0, y: i32::MIN },
        HostDrag::Allowed(1),
        HostDrag::Left,
        HostDrag::Dropped,
        HostDrag::Agreed(2),
        HostDrag::Target(None),
        HostDrag::Target(Some("text/plain".into())),
        HostDrag::Action(4),
        HostDrag::Send {
            kind: "text/plain".into(),
            into: (),
        },
        HostDrag::Cancelled,
        HostDrag::Performed,
        HostDrag::Finished,
    ];
    records.extend(drags.map(Record::HostDrag));
    let format = Offered {
        fourcc: 7,
        modifier: u64::MAX,
        planes: 4,
        drawable: true,
    };
    records.extend([
        Record::Offer {
            device: 57_985,
            formats: vec![format],
        },
        Record::Timelines,
        Record::Blurs(true),
        Record::Answer(Answer::Length(None)),
        Record::Answer(Answer::Length(Some(4096))),
        Record::Answer(Answer::Busy(false)),
        Record::Answer(Answer::Busy(true)),
        Record::Answer(Answer::Descends(false)),
        Record::Answer(Answer::Descends(true)),
    ]);
    records.extend(events.map(Record::Event));
    records.extend(gestures().map(|g| Record::Event(Event::Gesture(g))));
    records.extend([
        Record::Monitor {
            monitor: 3,
            event: Event::Frame,
        },
        Record::Plug(Box::new(plugged())),
        Record::Unplug(3),
        offered(),
        Record::Cover,
        Record::Proxy { number: 1 },
    ]);
    records
}

fn gestures() -> [Gesture; 6] {
    let pair = [-1.5, 1000.25];
    [
        Gesture::SwipeBegin {
            fingers: 3,
            toward: pair,
        },
        Gesture::SwipeUpdate(pair),
        Gesture::SwipeEnd {
            velocity: pair,
            cancelled: true,
        },
        Gesture::PinchBegin,
        Gesture::PinchUpdate {
            delta: pair,
            scale: 1.25,
            rotation: -3.0,
        },
        Gesture::PinchEnd { cancelled: false },
    ]
}

fn file(records: &[Record<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    header(&mut out, &Header { options: OPTIONS });
    records.iter().for_each(|r| record(&mut out, r));
    out
}

#[test]
fn every_record_reads_back_as_written() {
    let bytes = file(&every_record());
    let (header, records) = parse(&bytes).unwrap();
    let options = header.options;
    assert_eq!((options.demo, options.alt_is_mod), (3, true));
    assert_eq!(records, every_record());
}

#[test]
fn accepts_this_version_and_rejects_others() {
    let good = file(&[]);
    assert!(parse(&good).is_ok());
    for other in [0, VERSION + 1, u32::MAX] {
        let mut bad = good.clone();
        bad[6..10].copy_from_slice(&other.to_le_bytes());
        assert_eq!(parse(&bad).err(), Some(Error::Version(other)));
    }
}

#[test]
fn accepts_the_magic_and_rejects_anything_else() {
    assert!(parse(&file(&[])).is_ok());
    for bad in [&b""[..], b"XICRE", b"xicrec\x01\0\0\0", b"{\"a\":1}"] {
        assert_eq!(parse(bad).err(), Some(Error::NotARecording));
    }
}

#[test]
fn rejects_impossible_header_values() {
    let mut demo = file(&[]);
    demo[10..14].copy_from_slice(&1000_u32.to_le_bytes());
    let mut flag = file(&[]);
    flag[14] = 2;
    for bad in [demo, flag] {
        assert_eq!(parse(&bad).err(), Some(Error::Corrupt(0)));
    }
}

#[test]
fn accepts_sizes_a_monitor_can_have_and_rejects_others() {
    let sized = |w, h| file(&[Record::Event(Event::Resized(Size { w, h }))]);
    assert!(parse(&sized(1, MOST_PIXELS)).is_ok());
    for (w, h) in [(0, 5), (-1, 5), (5, MOST_PIXELS + 1)] {
        assert_eq!(parse(&sized(w, h)).err(), Some(Error::Corrupt(1)));
    }
}

#[test]
fn a_file_cut_anywhere_is_an_error_or_ends_at_a_record() {
    let whole = file(&every_record());
    let mut complete = 0;
    for end in 0..whole.len() {
        match parse(&whole[..end]) {
            Ok(_) => complete += 1,
            Err(Error::Truncated(_) | Error::NotARecording) => {}
            Err(other) => panic!("{other} at {end}"),
        }
    }
    assert_eq!(complete, every_record().len());
}

#[test]
fn damaged_files_never_panic() {
    let whole = file(&every_record());
    for at in 0..whole.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bad = whole.clone();
            bad[at] = value;
            let _ = parse(&bad);
        }
    }
}

fn offered() -> Record<'static> {
    let mode = Mode {
        size: Size { w: 1920, h: 1080 },
        refresh: 143_981,
        current: true,
        usual: false,
    };
    let usual = Mode {
        refresh: 60_000,
        current: false,
        usual: true,
        ..mode
    };
    Record::Modes {
        monitor: 3,
        modes: vec![mode, usual],
    }
}

#[test]
fn accepts_modes_a_display_can_have_and_rejects_others() {
    assert!(parse(&file(&[offered()])).is_ok());
    let spoiled: [fn(&mut Mode); 3] =
        [|m| m.size.w = 0, |m| m.size.h = i32::MAX, |m| m.refresh = 0];
    for spoil in spoiled {
        let Record::Modes { monitor, mut modes } = offered() else {
            unreachable!("it is of modes");
        };
        spoil(&mut modes[1]);
        let bad = file(&[Record::Modes { monitor, modes }]);
        assert_eq!(parse(&bad).err(), Some(Error::Corrupt(1)));
    }
}

fn plugged() -> Plug {
    Plug {
        number: 3,
        connector: "HDMI-A-1".into(),
        id: MonitorId::new("make", "model", ""),
        window: Size { w: 1920, h: 1080 },
        origin: layout::Point { x: -1920, y: 40 },
        scale: 150,
        refresh: 144_000,
    }
}

#[test]
fn accepts_a_monitor_a_screen_could_be_and_rejects_others() {
    assert!(parse(&file(&[Record::Plug(Box::new(plugged()))])).is_ok());
    let spoiled: [fn(&mut Plug); 4] = [
        |p| p.window.w = 0,
        |p| p.origin.x = i32::MIN,
        |p| p.scale = 10_000,
        |p| p.refresh = 0,
    ];
    for spoil in spoiled {
        let mut plug = plugged();
        spoil(&mut plug);
        let bad = file(&[Record::Plug(Box::new(plug))]);
        assert_eq!(parse(&bad).err(), Some(Error::Corrupt(1)));
    }
}

/// The other side: every gesture above reads back.
#[test]
fn rejects_a_gesture_of_impossible_numbers() {
    for n in [f64::NAN, f64::INFINITY, 1e9] {
        let event = Event::Gesture(Gesture::SwipeUpdate([n, 0.0]));
        assert!(parse(&file(&[Record::Event(event)])).is_err(), "{n}");
    }
}
