use super::*;

fn kernel() -> Vec<u8> {
    b"change@/devices/pci/drm/card2\0ACTION=change\0DEVPATH=/devices/pci/drm/card2\0\
      SUBSYSTEM=drm\0HOTPLUG=1\0DEVNAME=dri/card2\0MAJOR=226\0MINOR=2\0SEQNUM=1\0"
        .to_vec()
}

/// As udevd sends it: its header, then the properties where it says.
fn udevd(properties: &[u8]) -> Vec<u8> {
    let mut message = UDEV.to_vec();
    let words = [MAGIC.to_be(), 40, 40, properties.len() as u32, 0, 0, 0, 0];
    for word in words {
        message.extend_from_slice(&word.to_ne_bytes());
    }
    message.extend_from_slice(properties);
    message
}

const ADDED: &[u8] = b"ACTION=add\0DEVPATH=/devices/x/input/event9\0SUBSYSTEM=input\0\
    DEVNAME=/dev/input/event9\0MAJOR=13\0MINOR=73\0ID_SEAT=seat0\0";

#[test]
fn accepts_the_kernels_messages_and_udevds() {
    let card = parse(&kernel()).unwrap();
    assert_eq!((card.action, card.hotplug), (Action::Change, true));
    assert_eq!(card.node, "dri/card2");
    assert_eq!(
        card.device,
        Some(Device {
            major: 226,
            minor: 2
        })
    );
    let mouse = parse(&udevd(ADDED)).unwrap();
    assert_eq!(
        (mouse.action, mouse.subsystem.as_str()),
        (Action::Add, "input")
    );
    assert_eq!(mouse.node, "input/event9");
    assert!(!mouse.hotplug);
}

#[test]
fn rejects_other_senders_and_never_panics_on_damaged_messages() {
    assert_eq!(parse(b"hello"), None);
    assert_eq!(parse(b"no header\0ACTION=add\0"), None);
    let mut wrong = udevd(ADDED);
    wrong[8] ^= 1;
    assert_eq!(parse(&wrong), None);
    let good = [kernel(), udevd(ADDED)];
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for round in 0..20_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut bad = good[round % 2].clone();
        let at = (seed % bad.len() as u64) as usize;
        bad[at] ^= 1 << ((seed >> 32) % 8);
        if seed.is_multiple_of(3) {
            bad.truncate(at);
        }
        let _ = parse(&bad);
    }
}
