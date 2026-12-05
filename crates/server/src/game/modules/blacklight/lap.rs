//! The lap flown round the crowd: a ring through the ship in open space, else a line back and
//! forth, while Invoke gathers its clearing stint or an Impulse crowd closes in.

use super::{Blacklight, Boss, EDGE, IMPULSE, RING_STEP, drop_range};
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::geometry::{bearing, distance, point};
use crate::game::modules::quest::bare;
use crate::game::pathfinder::{Area, closest_distance};
use crate::game::world::{Ms, World, due, secs};

/// The lap is flown while the target is within its range and this much more; the Impulse
/// crowding the ship counted that far too (`U() + 400`).
const LAP_REACH: f64 = 400.0;
/// The lap: a line's bearings tried, sampled every so far, an end turned at this near
/// (`END_SLACK`), a line this long at least.
const LINE_BEARINGS: u32 = 12;
const LINE_SAMPLE: f64 = 100.0;
const END_SLACK: f64 = 150.0;
const LINE_MIN: f64 = 200.0;

/// The lap flown round the crowd: a ring through the ship in open space, else a line back and forth
/// where no ring fits.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) enum Lap {
    #[default]
    None,
    Ring((i32, i32)),
    Line {
        a: (i32, i32),
        b: (i32, i32),
        toward_b: bool,
    },
}

impl Lap {
    /// The lap from `here` (`plan`): a ring of `radius` through the ship that's free all round its
    /// centre tried at 12 bearings from the map's middle; else the longest free line through the
    /// ship, out to twice the radius each way, if it's long enough.
    fn plan(
        here: (i32, i32),
        radius: f64,
        size: (i32, i32),
        free: &dyn Fn((i32, i32)) -> bool,
    ) -> Self {
        if radius <= 0.0 {
            return Self::None;
        }
        let middle = (size.0 / 2, size.1 / 2);
        let inward = bearing(here, middle);
        for k in 0..12 {
            // 0, +30, -30, +60, … off the way in.
            let turn = f64::from((k + 1) / 2) * RING_STEP * if k % 2 == 0 { 1.0 } else { -1.0 };
            let centre = point(here, inward + turn, radius);
            let fits = (0..12).all(|i| free(point(centre, f64::from(i) * RING_STEP, radius)));
            if fits {
                return Self::Ring(centre);
            }
        }
        let reach = |angle: f64| {
            let mut d = 0.0;
            while d + LINE_SAMPLE <= 2.0 * radius && free(point(here, angle, d + LINE_SAMPLE)) {
                d += LINE_SAMPLE;
            }
            d
        };
        let best = (0..LINE_BEARINGS)
            .map(|k| f64::from(k) * std::f64::consts::PI / f64::from(LINE_BEARINGS))
            .map(|angle| (angle, reach(angle), reach(angle + std::f64::consts::PI)))
            .max_by(|x, y| (x.1 + x.2).total_cmp(&(y.1 + y.2)));
        match best {
            Some((angle, ahead, behind)) if ahead + behind > LINE_MIN => Self::Line {
                a: point(here, angle + std::f64::consts::PI, behind),
                b: point(here, angle, ahead),
                toward_b: true,
            },
            _ => Self::None,
        }
    }

    /// The next place on it (`next`): a step round the ring ahead of the ship, or the line's
    /// end it's flying to, turned at the end; none once it's no longer free.
    fn next(
        &mut self,
        here: (i32, i32),
        radius: f64,
        free: &dyn Fn((i32, i32)) -> bool,
    ) -> Option<(i32, i32)> {
        match self {
            Self::None => None,
            Self::Ring(centre) => {
                let at = bearing(*centre, here);
                let p = point(*centre, at + RING_STEP, radius);
                free(p).then_some(p)
            }
            Self::Line { a, b, toward_b } => {
                if distance(here, if *toward_b { *b } else { *a }) < END_SLACK {
                    *toward_b = !*toward_b;
                }
                let p = if *toward_b { *b } else { *a };
                free(p).then_some(p)
            }
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::None => "nothing".into(),
            Self::Ring(c) => format!("ring round ({}, {})", c.0, c.1),
            Self::Line { a, b, .. } => format!("line ({}, {}) - ({}, {})", a.0, a.1, b.0, b.1),
        }
    }
}

/// The lap round the crowd, and the Invoke clearing stint's start.
#[derive(Debug, Default)]
pub(super) struct Gather {
    lap: Lap,
    stint: Option<Ms>,
}

impl Blacklight {
    /// The lap round the crowd: flown over the orbit at the gather circle's radius while the target
    /// is within its range and 400 more: for Invoke from the start of a clearing stint for the
    /// gather seconds, or the whole stint; for either whenever an Impulse is shot with so many
    /// Impulse around the ship.
    pub(super) fn lap_step(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        target: Option<i32>,
        now: Ms,
        orders: &mut Orders,
    ) {
        let i = &profile.blacklight.invoke;
        let radius = f64::from(i.gather_circle_radius);
        let Some(hero) = world
            .hero
            .as_ref()
            .filter(|_| self.boss != Boss::Strokelight)
        else {
            self.gather = Gather::default();
            return;
        };
        let here = hero.motion.at(now);
        let size = world.size();
        let free = move |p: (i32, i32)| {
            p.0 >= EDGE
                && p.1 >= EDGE
                && p.0 <= size.0 - EDGE
                && p.1 <= size.1 - EDGE
                && closest_distance(areas, p, size) < 1.0
        };
        let label = self.boss.label();
        // Invoke's clearing stint: the lap planned as it starts.
        let stint = if self.boss == Boss::Invoke && self.field.clearing.is_some() {
            if self.gather.stint.is_none() {
                self.gather.stint = Some(now);
                self.gather.lap = Lap::plan(here, radius, size, &free);
                let how = if radius <= 0.0 {
                    "no gathering".to_owned()
                } else if self.gather.lap == Lap::None {
                    format!("no open ring or line of {radius}u near here, clearing where we stand")
                } else if i.kite_whole_stint {
                    format!(
                        "kiting the crowd for the whole stint on a {}",
                        self.gather.lap.describe()
                    )
                } else {
                    format!(
                        "gathering for {}s on a {}",
                        i.gather_s,
                        self.gather.lap.describe()
                    )
                };
                tracing::info!("{label}: Clearing stint: {how}");
            }
            let gathering = !due(self.gather.stint, secs(i.gather_s), now);
            radius > 0.0 && self.gather.lap != Lap::None && (i.kite_whole_stint || gathering)
        } else {
            self.gather.stint = None;
            false
        };
        let target = target.and_then(|id| world.ships.get(&id));
        let reach = target.map(|n| drop_range(profile, n) + LAP_REACH);
        let near = target
            .zip(reach)
            .is_none_or(|(n, r)| distance(here, n.motion.at(now)) < r);
        let crowd = target.zip(reach).is_some_and(|(n, r)| {
            let around = (world.ships.values())
                .filter(|m| m.npc && bare(&m.name) == IMPULSE)
                .filter(|m| distance(here, m.motion.at(now)) <= r)
                .count();
            i.kite_impulse
                && radius > 0.0
                && bare(&n.name) == IMPULSE
                && around >= i.kite_impulse_crowd as usize
        });
        if !(stint || crowd) || !near {
            if !stint {
                self.gather.lap = Lap::None;
            }
            return;
        }
        if self.gather.lap == Lap::None {
            self.gather.lap = Lap::plan(here, radius, size, &free);
            if self.gather.lap != Lap::None {
                tracing::info!("{label}: Lap planned: {}", self.gather.lap.describe());
            }
        }
        match self.gather.lap.next(here, radius, &free) {
            Some(at) => {
                orders.move_to = Some(at);
                self.status.push_str(" - kiting");
            }
            None => self.gather.lap = Lap::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use super::*;
    use crate::game::testing::orders_of;

    #[test]
    fn a_lap_is_a_ring_in_open_space_else_a_line() {
        let size = (21_000, 13_100);
        let open = |p: (i32, i32)| p.0 > 0 && p.1 > 0 && p.0 < size.0 && p.1 < size.1;
        let here = (10_000, 6_000);
        let mut lap = Lap::plan(here, 1200.0, size, &open);
        let Lap::Ring(centre) = lap else {
            panic!("a ring: {lap:?}")
        };
        assert!(
            (distance(here, centre) - 1200.0).abs() < 2.0,
            "through the ship"
        );
        let next = lap.next(here, 1200.0, &open).expect("on round");
        assert!((distance(next, centre) - 1200.0).abs() < 2.0);
        assert!((distance(here, next) - 2.0 * 1200.0 * (RING_STEP / 2.0).sin()).abs() < 3.0);
        // A corridor along x: a line, turned at its end.
        let corridor = |p: (i32, i32)| (p.1 - here.1).abs() < 50 && (p.0 - here.0).abs() <= 1500;
        let mut lap = Lap::plan(here, 1200.0, size, &corridor);
        let Lap::Line { a, b, .. } = lap else {
            panic!("a line: {lap:?}")
        };
        assert_eq!((a.1, b.1), (here.1, here.1));
        assert!(distance(a, b) >= 2800.0);
        assert_eq!(lap.next(here, 1200.0, &corridor), Some(b));
        assert_eq!(lap.next(b, 1200.0, &corridor), Some(a));
        // Nowhere free, or no radius: none.
        assert_eq!(Lap::plan(here, 1200.0, size, &|_| false), Lap::None);
        assert_eq!(Lap::plan(here, 0.0, size, &open), Lap::None);
    }

    #[test]
    fn invoke_gathers_on_a_lap_then_kites_only_a_crowd() {
        let mut profile = Profile::default();
        flooded(&mut profile);
        profile.blacklight.invoke.kite_whole_stint = false;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            70,
            "-=[ Impulse II ]=-",
            true,
            CENTRE.0 + 200,
            CENTRE.1,
        );
        ship(
            &mut w,
            71,
            "-=[ Impulse II ]=-",
            true,
            CENTRE.0 + 300,
            CENTRE.1,
        );
        let o = orders_of(&mut module, &w, &profile, 0);
        let Lap::Ring(centre) = module.gather.lap else {
            panic!("a ring: {:?}", module.gather.lap)
        };
        assert!((distance(o.move_to.expect("laps"), centre) - 1200.0).abs() < 2.0);
        assert!(module.status.ends_with("kiting"));
        // The gather's 12 s up, two Impulse round the ship (under 4): the orbit.
        orders_of(&mut module, &w, &profile, 13_000);
        assert_eq!(module.gather.lap, Lap::None);
        // Four: the lap again.
        for i in 0..2 {
            ship(
                &mut w,
                72 + i,
                "-=[ Impulse II ]=-",
                true,
                CENTRE.0 + 250,
                CENTRE.1 + 100,
            );
        }
        orders_of(&mut module, &w, &profile, 14_000);
        assert_ne!(module.gather.lap, Lap::None);
        // Whole stint: kept from the start.
        profile.blacklight.invoke.kite_whole_stint = true;
        profile.blacklight.invoke.kite_impulse = false;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        orders_of(&mut module, &w, &profile, 0);
        orders_of(&mut module, &w, &profile, 60_000);
        assert_ne!(module.gather.lap, Lap::None);
    }
}
