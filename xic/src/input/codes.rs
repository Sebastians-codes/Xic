//! The evdev event types and codes xic reads (`linux/input-event-codes.h`),
//! and one event as a device gives it.

use std::time::Duration;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;
pub const EV_LED: u16 = 0x11;

pub const SYN_REPORT: u16 = 0;
/// The device's buffer overflowed: what it holds now is to be read anew.
pub const SYN_DROPPED: u16 = 3;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;
/// A wheel's step in its high-resolution units.
pub const WHEEL_STEP: i32 = 120;

pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TOOL_TYPE: u16 = 0x37;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;
pub const MT_TOOL_PALM: i32 = 2;

pub const LED_NUML: u16 = 0x00;
pub const LED_CAPSL: u16 = 0x01;

pub const KEY_ESC: u16 = 1;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_CAPSLOCK: u16 = 58;
pub const KEY_LEFTMETA: u16 = 125;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
/// The last of the mouse buttons (`BTN_TASK`).
pub const BTN_LAST_MOUSE: u16 = 0x117;
pub const BTN_TOOL_FINGER: u16 = 0x145;
pub const BTN_TOUCH: u16 = 0x14a;
pub const BTN_TOOL_DOUBLETAP: u16 = 0x14d;
pub const BTN_TOOL_TRIPLETAP: u16 = 0x14e;
pub const BTN_TOOL_QUADTAP: u16 = 0x14f;

/// Key codes from here to `KEY_OK` are buttons of pointers, joysticks and
/// tablets.
const BTN_MISC: u16 = 0x100;
const KEY_OK: u16 = 0x160;

/// Whether a key code is a keyboard's key rather than a button.
pub fn is_key(code: u16) -> bool {
    !(BTN_MISC..KEY_OK).contains(&code)
}

/// An evdev `input_event`, its time on `CLOCK_MONOTONIC`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub time: Duration,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl Raw {
    pub fn is_report(&self) -> bool {
        self.kind == EV_SYN && self.code == SYN_REPORT
    }
}
