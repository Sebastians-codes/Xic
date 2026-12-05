//! A sysfs made up in a directory.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::*;
use crate::scratch::Scratch;

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn accepts_cards_with_their_connectors_and_inputs_with_their_kinds() {
    let sys = Scratch::beside_the_tests("sys");
    write(&sys, "class/drm/card2/dev", "226:2\n");
    write(&sys, "class/drm/card2/device/boot_vga", "1\n");
    symlink(
        "../drivers/nvidia",
        sys.join("class/drm/card2/device/driver"),
    )
    .unwrap();
    write(&sys, "class/drm/card2-eDP-2/status", "connected\n");
    write(&sys, "class/drm/card2-eDP-2/modes", "2560x1600\n");
    write(&sys, "class/drm/card2-Writeback-1/status", "unknown\n");
    write(&sys, "class/drm/renderD129/dev", "226:129\n");
    let mouse = "class/input/event3";
    write(&sys, &format!("{mouse}/dev"), "13:67\n");
    let device = [
        ("name", "A Mouse\n"),
        ("capabilities/ev", "17\n"),
        ("capabilities/key", "70000 0 0 0 0\n"),
        ("capabilities/rel", "903\n"),
        ("capabilities/abs", "0\n"),
        ("properties", "0\n"),
    ];
    for (file, text) in device {
        write(&sys, &format!("{mouse}/device/{file}"), text);
    }
    write(&sys, "class/input/mice/dev", "13:63\n");
    let [card] = &cards(&sys)[..] else {
        panic!("{:?}", cards(&sys));
    };
    assert_eq!((card.driver.as_str(), card.boot), ("nvidia", true));
    let [panel] = &card.connectors[..] else {
        panic!("{:?}", card.connectors);
    };
    assert_eq!((panel.name.as_str(), panel.connected), ("eDP-2", true));
    let [found] = &inputs(&sys)[..] else {
        panic!("{:?}", inputs(&sys));
    };
    assert_eq!(
        (found.node.as_str(), found.name.as_str()),
        ("event3", "A Mouse")
    );
    assert_eq!(found.what.to_string(), "pointer");
}

#[test]
fn rejects_a_missing_tree_and_devices_without_a_number() {
    let sys = Scratch::beside_the_tests("nosys");
    assert!(cards(&sys).is_empty() && inputs(&sys).is_empty());
    write(&sys, "class/drm/card0/dev", "nonsense\n");
    assert!(cards(&sys).is_empty());
}
