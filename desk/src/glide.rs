//! Nothing jumps in our programs. What is seen of a figure or a row is on its way to what it is, and
//! a light goes from row to row. All go the same part of the way in the same time: so a sum of some
//! stays one.

/// How much of the way a figure goes in so many seconds.
pub fn part(seconds: f32) -> f32 {
    1.0 - (-seconds.max(0.0) * 7.0).exp()
}

/// The same for what is under somebody's hand.
pub fn quick(seconds: f32) -> f32 {
    1.0 - (-seconds.max(0.0) * 20.0).exp()
}

/// Goes that part of the way, and the last `near` of it at once. Answers whether it still goes.
pub fn go(seen: &mut f32, to: f32, part: f32, near: f32) -> bool {
    let left = to - *seen;
    *seen = if left.abs() <= near { to } else { *seen + left * part };
    *seen != to
}

/// 0 below `from`, 1 above `to`, and a soft way between them.
pub fn between(at: f32, from: f32, to: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// The light on a row of a list.
#[derive(Clone, Copy, Debug, Default)]
pub struct Light {
    /// In rows from the first.
    pub at: f32,
    /// How much of it there is, 0 to 1.
    pub bright: f32,
}

impl Light {
    /// Goes to a row, or out where there is none. Answers whether it still goes.
    pub fn follow(&mut self, to: Option<f32>, seconds: f32) -> bool {
        if let Some(to) = to {
            // one that is lit anew comes up where it is wanted, and not from far away
            let moved = if self.bright < 0.02 { 1.0 } else { quick(seconds) };
            go(&mut self.at, to, moved, 0.01);
        }
        let bright = if to.is_some() { 1.0 } else { 0.0 };
        let fades = go(&mut self.bright, bright, 1.0 - (-seconds.max(0.0) * 13.0).exp(), 0.01);
        fades || to.is_some_and(|to| to != self.at)
    }

    /// How much of it falls on the row at `place`.
    pub fn on(&self, place: f32) -> f32 {
        self.bright * (1.0 - (self.at - place).abs()).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_gets_there_and_a_sum_stays_one_on_the_way() {
        let (mut all, mut one, mut other) = (50.0, 0.0, 0.0);
        for _ in 0..30 {
            let part = part(1.0 / 60.0);
            go(&mut all, 90.0, part, 1e-3);
            go(&mut one, 30.0, part, 1e-3);
            go(&mut other, 10.0, part, 1e-3);
            assert!((50.0 + one + other - all).abs() < 0.01);
        }
        assert!((88.0..90.0).contains(&all), "{all}");
        assert!(go(&mut all, 90.0, 0.5, 1e-3) && !go(&mut all, 90.0, 0.5, 1.0));
    }

    #[test]
    fn a_light_glides_from_row_to_row_and_comes_up_where_it_is_wanted() {
        let mut light = Light::default();
        light.follow(Some(7.0), 0.02);
        assert!(light.at == 7.0 && light.bright < 0.5);
        while light.follow(Some(7.0), 0.02) {}
        assert_eq!((light.on(7.0), light.on(8.0), light.on(7.25)), (1.0, 0.0, 0.75));
        assert!(light.follow(Some(8.0), 0.02) && (7.1..7.9).contains(&light.at));
        while light.follow(None, 0.02) {}
        assert_eq!(light.bright, 0.0);
    }
}
