//! Which piece of the picture is shown, and how large. Pure.

pub type At = [f32; 2];

/// Two corners, the first above and left of the other.
pub type Area = [At; 2];

/// The corners in their order, however they were drawn.
pub fn ordered([a, b]: Area) -> Area {
    [[a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]]
}

pub fn sides([a, b]: Area) -> At {
    [b[0] - a[0], b[1] - a[1]]
}

/// The area that has all of some in it, if there are any.
pub fn around_all(all: impl IntoIterator<Item = Area>) -> Option<Area> {
    all.into_iter().reduce(|[a, b], [c, d]| {
        [[a[0].min(c[0]), a[1].min(c[1])], [b[0].max(d[0]), b[1].max(d[1])]]
    })
}

pub fn holds([a, b]: Area, at: At) -> bool {
    (a[0]..=b[0]).contains(&at[0]) && (a[1]..=b[1]).contains(&at[1])
}

/// How a picture lies in the room it is shown in, in pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// How many pixels of the screen one of the picture is wide.
    pub scale: f32,
    /// The place of the picture at the first corner of the room.
    pub at: At,
}

impl View {
    /// Pixel for pixel.
    pub const PLAIN: View = View { scale: 1.0, at: [0.0, 0.0] };
    /// How near one can look.
    pub const NEAREST: f32 = 24.0;

    pub fn shown(&self, place: At) -> At {
        [0, 1].map(|side| (place[side] - self.at[side]) * self.scale)
    }

    pub fn place(&self, shown: At) -> At {
        [0, 1].map(|side| shown[side] / self.scale + self.at[side])
    }

    /// `area` in the middle of `room`, as large as it is or as fits. Something tiny is shown
    /// larger.
    pub fn fitting(area: Area, room: At) -> View {
        let long = sides(area).map(|side| side.max(1.0));
        let fits = (room[0] / long[0]).min(room[1] / long[1]);
        let scale = if fits >= 4.0 { 2.0 } else { fits.min(1.0) };
        View::around([0, 1].map(|side| (area[0][side] + area[1][side]) / 2.0), scale, room)
    }

    /// With that place in the middle of the room. Pixel for pixel, it begins on a whole one.
    pub fn around(middle: At, scale: f32, room: At) -> View {
        let view = View::around_free(middle, scale, room);
        View { at: if scale.fract() == 0.0 { view.at.map(f32::round) } else { view.at }, ..view }
    }

    /// The same on its way, wherever it begins.
    pub fn around_free(middle: At, scale: f32, room: At) -> View {
        View { scale, at: [0, 1].map(|side| middle[side] - room[side] / scale / 2.0) }
    }

    /// So much nearer, with what is at `shown` staying there, and some of `area` in sight.
    pub fn nearer(&self, by: f32, shown: At, area: Area, room: At) -> View {
        let least = View::fitting(area, room).scale.min(1.0) * 0.5;
        let scale = (self.scale * by).clamp(least, View::NEAREST);
        let place = self.place(shown);
        let at = [0, 1].map(|side| place[side] - shown[side] / scale);
        View { scale, at }.within(area, room)
    }

    /// The same where some of `area` is in the middle of the room.
    pub fn within(&self, area: Area, room: At) -> View {
        let at = [0, 1].map(|side| {
            let half = room[side] / self.scale / 2.0;
            (self.at[side] + half).clamp(area[0][side], area[1][side].max(area[0][side])) - half
        });
        View { at, ..*self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Area = [[0.0, 0.0], [400.0, 200.0]];

    #[test]
    fn a_picture_is_shown_whole_in_the_middle() {
        let small = View::fitting(ALL, [200.0, 200.0]);
        assert_eq!(small.scale, 0.5);
        assert_eq!(
            (small.shown([0.0, 0.0]), small.shown([400.0, 200.0])),
            ([0.0, 50.0], [200.0, 150.0])
        );
        assert_eq!(View::fitting(ALL, [1000.0, 700.0]).scale, 1.0, "as large as it is");
        assert_eq!(View::fitting([[0.0; 2], [20.0, 9.0]], [1000.0, 700.0]).scale, 2.0);
    }

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let room = [200.0, 200.0];
        let view = View::fitting(ALL, room);
        let place = view.place([60.0, 90.0]);
        let near = view.nearer(4.0, [60.0, 90.0], ALL, room);
        let shown = near.shown(place);
        assert!((shown[0] - 60.0).abs() < 0.01 && (shown[1] - 90.0).abs() < 0.01, "{shown:?}");
        assert_eq!(near.scale, 2.0);
        // but the picture never goes out of sight
        let gone = View { scale: 1.0, at: [9000.0, 9000.0] }.within(ALL, room);
        assert_eq!(gone.at, [300.0, 100.0]);
    }

    #[test]
    fn corners_are_in_order_however_they_were_drawn() {
        assert_eq!(ordered([[5.0, 1.0], [2.0, 9.0]]), [[2.0, 1.0], [5.0, 9.0]]);
        assert!(holds(ALL, [400.0, 0.0]) && !holds(ALL, [401.0, 0.0]));
    }
}
