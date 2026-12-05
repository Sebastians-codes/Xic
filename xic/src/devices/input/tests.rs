//! Capabilities as read from real devices.

use super::*;

fn of(ev: &str, key: &str, rel: &str, abs: &str, prop: &str) -> What {
    let bits = |text| Bits::parse(text).expect("hex");
    classify(&Capabilities {
        events: bits(ev),
        keys: bits(key),
        relative: bits(rel),
        absolute: bits(abs),
        properties: bits(prop),
    })
}

const KEYBOARD_KEYS: &str = "402000007 ff803078f800d001 feffffdfffcfffff fffffffffffffffe";
/// BTN_LEFT, right and middle.
const BUTTONS: &str = "70000 0 0 0 0";
/// BTN_TOOL_FINGER and BTN_TOUCH.
const FINGER: &str = "420 0 0 0 0 0";

#[test]
fn accepts_a_keyboard_a_mouse_a_touchpad_and_a_lid() {
    let keyboard = of("120013", KEYBOARD_KEYS, "0", "0", "0");
    assert_eq!(keyboard.to_string(), "keyboard");
    let mouse = of("17", BUTTONS, "1943", "0", "0");
    assert_eq!(mouse.to_string(), "pointer");
    let pad = of("1b", FINGER, "0", "2e0800000000003", "5");
    assert_eq!(pad.to_string(), "touchpad");
    let screen = of("b", FINGER, "0", "3", "2");
    assert_eq!(screen.to_string(), "touchscreen");
    assert_eq!(of("21", "0", "0", "0", "0").to_string(), "switch");
}

#[test]
fn rejects_a_power_button_as_a_keyboard_and_a_sound_jack_as_anything_typed_on() {
    // KEY_POWER alone.
    let power = of("3", "10000000000000 0", "0", "0", "0");
    assert_eq!(power.to_string(), "keys");
    let jack = of("21", "0", "0", "0", "0");
    assert!(!jack.keys && !jack.keyboard);
    assert!(of("1", "0", "0", "0", "0").is_nothing());
    assert!(Bits::parse("12 zz").is_none());
}
