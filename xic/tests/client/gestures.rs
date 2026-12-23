//! The test client's swipes and pinches.

use wire::codec::Args;
use wire::proto::{
    Iface, zwp_pointer_gesture_pinch_v1 as pinch, zwp_pointer_gesture_swipe_v1 as swipe,
    zwp_pointer_gestures_v1 as gestures,
};

use super::{Seen, TestClient};

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    Some(match iface {
        Iface::ZwpPointerGestureSwipeV1 => match swipe::Event::parse(opcode, args).unwrap() {
            swipe::Event::Begin {
                surface, fingers, ..
            } => Seen::GestureBegin {
                object,
                surface,
                fingers,
            },
            swipe::Event::Update { dx, dy, .. } => Seen::GestureUpdate {
                object,
                by: (dx.0, dy.0),
                scale: 0,
            },
            swipe::Event::End { cancelled, .. } => Seen::GestureEnd {
                object,
                cancelled: cancelled != 0,
            },
        },
        _ => match pinch::Event::parse(opcode, args).unwrap() {
            pinch::Event::Begin {
                surface, fingers, ..
            } => Seen::GestureBegin {
                object,
                surface,
                fingers,
            },
            pinch::Event::Update { dx, dy, scale, .. } => Seen::GestureUpdate {
                object,
                by: (dx.0, dy.0),
                scale: scale.0,
            },
            pinch::Event::End { cancelled, .. } => Seen::GestureEnd {
                object,
                cancelled: cancelled != 0,
            },
        },
    })
}

impl TestClient {
    pub fn gestures(&mut self) -> u32 {
        let (name, version) = self.global("zwp_pointer_gestures_v1").unwrap();
        self.bind(name, "zwp_pointer_gestures_v1", version)
    }

    /// Objects hearing the swipes and the pinches of `pointer`.
    pub fn hear_gestures(&mut self, manager: u32, pointer: u32) -> [u32; 2] {
        let swipe = self.new_object(Iface::ZwpPointerGestureSwipeV1);
        self.send(|out| gestures::req::get_swipe_gesture(out, manager, swipe, pointer));
        let pinch = self.new_object(Iface::ZwpPointerGesturePinchV1);
        self.send(|out| gestures::req::get_pinch_gesture(out, manager, pinch, pointer));
        [swipe, pinch]
    }
}
