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
    /// The CRTC's `GAMMA_LUT`, if it has one.
    pub colours: Option<u32>,
    /// A plane over the CRTC for the pointer, where there is one.
    pub pointer: Option<Overlay>,
    /// Another, for what lies over a client's buffer scanned out.
    pub above: Option<Overlay>,
}

/// A plane beside the primary one, and the ids of its properties.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overlay {
    pub plane: u32,
    pub props: PlaneProps,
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

/// What a plane beside the primary one is to show: a framebuffer, `size`
/// large, with its corner at `at` on the monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnPlane {
    pub framebuffer: u32,
    pub at: (i32, i32),
    pub size: (u32, u32),
}

/// Properties to set, by object, in the order first named.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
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

    /// Sets nothing on `object` any more.
    pub fn remove(&mut self, object: u32) {
        self.objects.retain(|o| o.0 != object);
    }

    /// Sets `property` of `object` no more.
    pub fn unset(&mut self, object: u32, property: u32) {
        for (_, properties) in self.objects.iter_mut().filter(|o| o.0 == object) {
            properties.retain(|p| p.0 != property);
        }
        self.objects.retain(|o| !o.1.is_empty());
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

    /// Has `request` put every colour through the table of `blob`; 0 is none.
    pub fn tint(&self, request: &mut Request, blob: u32) {
        if let Some(property) = self.colours {
            request.set(self.crtc, property, blob.into());
        }
    }

    /// Has `request` say nothing of that.
    pub fn untinted(&self, request: &mut Request) {
        if let Some(property) = self.colours {
            request.unset(self.crtc, property);
        }
    }

    /// The planes beside the primary one.
    pub fn small_planes(&self) -> impl Iterator<Item = u32> {
        self.pointer.into_iter().chain(self.above).map(|p| p.plane)
    }

    /// Shows on `on`, one of its planes beside the primary one, what `shows`
    /// says, or darkens it.
    pub fn small(&self, on: Option<Overlay>, request: &mut Request, shows: Option<OnPlane>) {
        let Some(Overlay { plane, props }) = on else {
            return;
        };
        let Some(OnPlane {
            framebuffer,
            at: (x, y),
            size: (w, h),
        }) = shows
        else {
            request.set(plane, props.framebuffer, 0);
            request.set(plane, props.crtc, 0);
            return;
        };
        request.set(plane, props.framebuffer, framebuffer.into());
        request.set(plane, props.crtc, self.crtc.into());
        let (w, h) = (u64::from(w), u64::from(h));
        // The source is in 16.16.
        for (property, value) in props.source.into_iter().zip([0, 0, w << 16, h << 16]) {
            request.set(plane, property, value);
        }
        // The kernel reads the place as signed: it may lie off the monitor.
        let signed = |v: i32| i64::from(v).cast_unsigned();
        for (property, value) in props.place.into_iter().zip([signed(x), signed(y), w, h]) {
            request.set(plane, property, value);
        }
    }

    /// Darkens the way: nothing is shown on it any more.
    pub fn off(&self) -> Request {
        let mut request = Request::default();
        self.small(self.pointer, &mut request, None);
        self.small(self.above, &mut request, None);
        let props = &self.plane_props;
        request.set(self.plane, props.framebuffer, 0);
        request.set(self.plane, props.crtc, 0);
        request.set(self.crtc, self.active, 0);
        request.set(self.crtc, self.mode, 0);
        request.set(self.connector, self.connector_crtc, 0);
        self.vary(&mut request, false);
        self.tint(&mut request, 0);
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
mod tests;
