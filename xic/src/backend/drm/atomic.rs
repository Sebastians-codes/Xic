//! Atomic requests: which properties of which objects to set, as the kernel
//! takes them. Pure.

use std::fmt;

/// The objects of one output and the ids of the properties we set on them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pipe {
    pub connector: u32,
    pub crtc: u32,
    pub plane: u32,
    /// The connector's `CRTC_ID`.
    pub connector_crtc: u32,
    pub active: u32,
    pub mode: u32,
    pub plane_props: PlaneProps,
    /// The plane's `IN_FENCE_FD`, where it has one.
    pub in_fence: Option<u32>,
    /// The CRTC's `VRR_ENABLED`, where it has one.
    pub vrr: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaneProps {
    pub framebuffer: u32,
    pub crtc: u32,
    /// `SRC_X`, `SRC_Y`, `SRC_W`, `SRC_H`.
    pub source: [u32; 4],
    /// `CRTC_X`, `CRTC_Y`, `CRTC_W`, `CRTC_H`.
    pub place: [u32; 4],
}

/// What else is lit on the card and has to go dark with a mode set: what the
/// last master left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    /// A connector and its `CRTC_ID`.
    Connector(u32, u32),
    /// A CRTC, its `ACTIVE` and `MODE_ID`.
    Crtc(u32, u32, u32),
    /// A plane, its `FB_ID` and `CRTC_ID`.
    Plane(u32, u32, u32),
}

/// Properties to set, by object, in the order first named.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    objects: Vec<(u32, Vec<(u32, u64)>)>,
}

/// `object{property=value ...}` for each, as a log names a request.
impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (object, properties)) in self.objects.iter().enumerate() {
            let space = if at == 0 { "" } else { " " };
            write!(f, "{space}{object}{{")?;
            for (at, (property, value)) in properties.iter().enumerate() {
                let space = if at == 0 { "" } else { " " };
                write!(f, "{space}{property}={value}")?;
            }
            write!(f, "}}")?;
        }
        Ok(())
    }
}

/// A request laid out as the ioctl takes it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arrays {
    pub objects: Vec<u32>,
    pub counts: Vec<u32>,
    pub properties: Vec<u32>,
    pub values: Vec<u64>,
}

impl Request {
    /// Darkens `others`.
    pub fn dark(others: &[Other]) -> Request {
        let mut request = Request::default();
        for &other in others {
            match other {
                Other::Connector(id, crtc) => request.set(id, crtc, 0),
                Other::Crtc(id, active, mode) => {
                    request.set(id, active, 0);
                    request.set(id, mode, 0);
                }
                Other::Plane(id, framebuffer, crtc) => {
                    request.set(id, framebuffer, 0);
                    request.set(id, crtc, 0);
                }
            }
        }
        request
    }

    /// Sets what `other` sets as well.
    pub fn add(&mut self, other: Request) {
        for (object, properties) in other.objects {
            for (property, value) in properties {
                self.set(object, property, value);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn set(&mut self, object: u32, property: u32, value: u64) {
        let found = self.objects.iter().position(|o| o.0 == object);
        let at = found.unwrap_or_else(|| {
            self.objects.push((object, Vec::new()));
            self.objects.len() - 1
        });
        let properties = &mut self.objects[at].1;
        match properties.iter_mut().find(|p| p.0 == property) {
            Some(set) => set.1 = value,
            None => properties.push((property, value)),
        }
    }

    pub fn arrays(&self) -> Arrays {
        let mut out = Arrays::default();
        for (object, properties) in &self.objects {
            out.objects.push(*object);
            out.counts.push(properties.len() as u32);
            for &(property, value) in properties {
                out.properties.push(property);
                out.values.push(value);
            }
        }
        out
    }
}

impl Pipe {
    /// Shows `framebuffer` from the next refresh, once `fence` says it is
    /// drawn.
    pub fn flip(&self, framebuffer: u32, fence: Option<i32>) -> Request {
        let mut request = Request::default();
        let props = &self.plane_props;
        request.set(self.plane, props.framebuffer, framebuffer.into());
        if let Some((property, fence)) = self.in_fence.zip(fence) {
            request.set(self.plane, property, fence as u64);
        }
        request
    }

    /// Has `request` let the refresh rate vary, or keep it fixed.
    pub fn vary(&self, request: &mut Request, on: bool) {
        if let Some(property) = self.vrr {
            request.set(self.crtc, property, on.into());
        }
    }

    /// Darkens the way: nothing is shown on it any more.
    pub fn off(&self) -> Request {
        let mut request = Request::default();
        let props = &self.plane_props;
        request.set(self.plane, props.framebuffer, 0);
        request.set(self.plane, props.crtc, 0);
        request.set(self.crtc, self.active, 0);
        request.set(self.crtc, self.mode, 0);
        request.set(self.connector, self.connector_crtc, 0);
        self.vary(&mut request, false);
        request
    }

    /// Sets the whole way to the display: the mode of blob `mode` and
    /// `framebuffer` over all of `size`, with `others` dark.
    pub fn modeset(
        &self,
        mode: u32,
        size: (u32, u32),
        framebuffer: u32,
        fence: Option<i32>,
        others: &[Other],
    ) -> Request {
        let mut request = Request::dark(others);
        request.set(self.connector, self.connector_crtc, self.crtc.into());
        request.set(self.crtc, self.mode, mode.into());
        request.set(self.crtc, self.active, 1);
        let props = &self.plane_props;
        request.set(self.plane, props.crtc, self.crtc.into());
        let (w, h) = (u64::from(size.0), u64::from(size.1));
        // The source is in 16.16.
        for (property, value) in props.source.into_iter().zip([0, 0, w << 16, h << 16]) {
            request.set(self.plane, property, value);
        }
        for (property, value) in props.place.into_iter().zip([0, 0, w, h]) {
            request.set(self.plane, property, value);
        }
        request.add(self.flip(framebuffer, fence));
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipe() -> Pipe {
        Pipe {
            connector: 1,
            crtc: 2,
            plane: 3,
            connector_crtc: 10,
            active: 20,
            mode: 21,
            plane_props: PlaneProps {
                framebuffer: 30,
                crtc: 31,
                source: [32, 33, 34, 35],
                place: [36, 37, 38, 39],
            },
            in_fence: Some(40),
            vrr: None,
        }
    }

    #[test]
    fn a_flip_sets_the_framebuffer_and_its_fence() {
        let arrays = pipe().flip(7, Some(5)).arrays();
        let wanted = Arrays {
            objects: vec![3],
            counts: vec![2],
            properties: vec![30, 40],
            values: vec![7, 5],
        };
        assert_eq!(arrays, wanted);
    }

    #[test]
    fn a_flip_names_no_fence_without_one_or_without_the_property() {
        assert_eq!(pipe().flip(7, None).arrays().properties, [30]);
        let mut blind = pipe();
        blind.in_fence = None;
        assert_eq!(blind.flip(7, Some(5)).arrays().properties, [30]);
    }

    #[test]
    fn a_modeset_lights_the_whole_way_and_darkens_the_rest() {
        let others = [
            Other::Plane(4, 30, 31),
            Other::Crtc(5, 20, 21),
            Other::Connector(6, 10),
        ];
        let arrays = pipe().modeset(9, (200, 100), 7, None, &others).arrays();
        let wanted = Arrays {
            objects: vec![4, 5, 6, 1, 2, 3],
            counts: vec![2, 2, 1, 1, 2, 10],
            properties: vec![
                30, 31, 20, 21, 10, 10, 21, 20, 31, 32, 33, 34, 35, 36, 37, 38, 39, 30,
            ],
            values: vec![
                0,
                0,
                0,
                0,
                0,
                2,
                9,
                1,
                2,
                0,
                0,
                200 << 16,
                100 << 16,
                0,
                0,
                200,
                100,
                7,
            ],
        };
        assert_eq!(arrays, wanted);
    }

    /// The panel's way and a second display's, on the same card.
    fn second() -> Pipe {
        Pipe {
            connector: 101,
            crtc: 102,
            plane: 103,
            ..pipe()
        }
    }

    #[test]
    fn each_of_two_displays_is_set_by_a_request_of_its_own_objects() {
        let left_lit = [Other::Plane(4, 30, 31)];
        let first = pipe().modeset(9, (200, 100), 7, None, &left_lit).arrays();
        let other = second().modeset(8, (64, 32), 6, None, &left_lit).arrays();
        assert_eq!(first.objects, [4, 1, 2, 3]);
        assert_eq!(other.objects, [4, 101, 102, 103]);
        assert_eq!(other.counts, [2, 1, 2, 10]);
        assert_eq!(other.values[..5], [0, 0, 102, 8, 1]);
        assert_eq!(second().flip(6, None).arrays().objects, [103]);
    }

    #[test]
    fn a_display_unplugged_has_its_whole_way_darkened() {
        let wanted = Arrays {
            objects: vec![103, 102, 101],
            counts: vec![2, 2, 1],
            properties: vec![30, 31, 20, 21, 10],
            values: vec![0; 5],
        };
        assert_eq!(second().off().arrays(), wanted);
    }

    #[test]
    fn the_refresh_rate_varies_by_the_crtcs_property_where_it_has_one() {
        let mut request = pipe().flip(7, None);
        pipe().vary(&mut request, true);
        assert_eq!(request.to_string(), "3{30=7}");
        let able = Pipe {
            vrr: Some(22),
            ..pipe()
        };
        able.vary(&mut request, true);
        assert_eq!(request.to_string(), "3{30=7} 2{22=1}");
        // A display let go keeps its fixed rate for whoever comes next.
        assert_eq!(
            able.off().to_string(),
            "3{30=0 31=0} 2{20=0 21=0 22=0} 1{10=0}"
        );
    }

    #[test]
    fn a_log_names_every_object_and_what_is_set_on_it() {
        let request = pipe().flip(7, Some(5));
        assert_eq!(request.to_string(), "3{30=7 40=5}");
        let others = [Other::Connector(6, 10), Other::Crtc(5, 20, 21)];
        assert_eq!(Request::dark(&others).to_string(), "6{10=0} 5{20=0 21=0}");
    }

    #[test]
    fn a_property_set_twice_holds_the_later_value() {
        let mut request = Request::default();
        request.set(1, 2, 3);
        request.set(1, 2, 4);
        assert_eq!(request.arrays().values, [4]);
        assert_eq!(request.arrays().counts, [1]);
    }
}
