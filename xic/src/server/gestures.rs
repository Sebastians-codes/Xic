//! Swipes and pinches for the client under the pointer
//! (`zwp_pointer_gestures_v1`): whoever hears one begin hears it through.

use wire::codec::Fixed;
use wire::proto::{zwp_pointer_gesture_pinch_v1 as pinch, zwp_pointer_gesture_swipe_v1 as swipe};

use super::{Data, Server};
use crate::input::touchpad::Gesture;

fn fixed(value: f64) -> Fixed {
    Fixed((value * 256.0).round() as i32)
}

impl Server {
    /// A gesture's next event, its distances in surface pixels.
    pub(super) fn gesture(&mut self, gesture: Gesture) {
        let time = self.shared.now.as_millis() as u32;
        let under = match gesture {
            Gesture::SwipeBegin { .. } | Gesture::PinchBegin => {
                let under = self.shared.seat.pointer.map(|u| u.hit);
                self.shared.seat.gesture = under.map(|hit| (hit.client, hit.surface));
                self.shared.seat.gesture
            }
            Gesture::SwipeEnd { .. } | Gesture::PinchEnd { .. } => self.shared.seat.gesture.take(),
            _ => self.shared.seat.gesture,
        };
        let Some((client, surface)) = under else {
            return;
        };
        self.on_client(client, |cx| {
            if cx.resources.surface(surface).is_none() {
                return Ok(());
            }
            let serial = match gesture {
                Gesture::SwipeUpdate(_) | Gesture::PinchUpdate { .. } => 0,
                _ => cx.input_serial(),
            };
            let pinching = matches!(
                gesture,
                Gesture::PinchBegin | Gesture::PinchUpdate { .. } | Gesture::PinchEnd { .. }
            );
            let wanted: fn(&Data) -> bool = match pinching {
                true => |d| matches!(d, Data::PinchGesture),
                false => |d| matches!(d, Data::SwipeGesture),
            };
            cx.each(wanted, |cx, object, _| {
                cx.send(object, |out| match gesture {
                    Gesture::SwipeBegin { fingers, .. } => {
                        swipe::ev::begin(out, object, serial, time, surface, fingers)
                    }
                    Gesture::SwipeUpdate([x, y]) => {
                        swipe::ev::update(out, object, time, fixed(x), fixed(y))
                    }
                    Gesture::SwipeEnd { cancelled, .. } => {
                        swipe::ev::end(out, object, serial, time, cancelled.into())
                    }
                    Gesture::PinchBegin => pinch::ev::begin(out, object, serial, time, surface, 2),
                    Gesture::PinchUpdate {
                        delta: [x, y],
                        scale,
                        rotation,
                    } => {
                        let (x, y) = (fixed(x), fixed(y));
                        pinch::ev::update(out, object, time, x, y, fixed(scale), fixed(rotation))
                    }
                    Gesture::PinchEnd { cancelled } => {
                        pinch::ev::end(out, object, serial, time, cancelled.into())
                    }
                })
            })
        });
    }
}
