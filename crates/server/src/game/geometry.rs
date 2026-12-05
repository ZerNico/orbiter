//! Plane geometry on map coordinates: whole game units as the server sends them, or `f64` where
//! the maths needs fractions.

/// A point in fractional game units.
pub type P = (f64, f64);

pub fn distance(a: (i32, i32), b: (i32, i32)) -> f64 {
    f64::from(a.0 - b.0).hypot(f64::from(a.1 - b.1))
}

pub fn dist(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The angle from `from` toward `to`, in radians from east.
pub fn bearing(from: (i32, i32), to: (i32, i32)) -> f64 {
    f64::from(to.1 - from.1).atan2(f64::from(to.0 - from.0))
}

/// `reach` from `from` at `angle`, each axis cut toward 0.
pub fn point(from: (i32, i32), angle: f64, reach: f64) -> (i32, i32) {
    (
        from.0 + (angle.cos() * reach) as i32,
        from.1 + (angle.sin() * reach) as i32,
    )
}

/// The point `length` from `from` on the way to `toward` (a negative length: away from it).
pub fn along(from: (i32, i32), toward: (i32, i32), length: f64) -> (i32, i32) {
    point(from, bearing(from, toward), length)
}

/// Nearest by distance, on any iterator.
pub trait Nearest: Iterator + Sized {
    /// The item nearest `from`, placed by `at` (the first of equals, as `min_by`).
    fn nearest(
        self,
        from: (i32, i32),
        at: impl Fn(&Self::Item) -> (i32, i32),
    ) -> Option<Self::Item> {
        self.min_by(|a, b| distance(from, at(a)).total_cmp(&distance(from, at(b))))
    }

    /// As [`Nearest::nearest`], on float points.
    fn nearest_f(self, from: P, at: impl Fn(&Self::Item) -> P) -> Option<Self::Item> {
        self.min_by(|a, b| dist(from, at(a)).total_cmp(&dist(from, at(b))))
    }
}

impl<I: Iterator> Nearest for I {}
