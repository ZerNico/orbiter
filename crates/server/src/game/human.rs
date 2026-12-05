//! Human behavior, for the movement: destinations a little off, and after each arrival a short reaction delay or now and
//! then a pause, slower as the session gets long. Pure, like the module: the world, the settings and the time in, orders changed.

use super::bot::Orders;
use super::world::{Ms, World};
use crate::api::Profile;
use crate::game::geometry::distance;
use crate::game::rng::Rng;

/// A destination nearer than this isn't moved (150)…
const JITTER_MIN: f64 = 150.0;
/// …others by a gaussian of up to this spread (35, full at 3000 away)…
const JITTER_SIGMA: f64 = 35.0;
const JITTER_FULL_AT: f64 = 3000.0;
/// …at most this much either way (90), and kept this far inside the map (100).
const JITTER_MAX: f64 = 90.0;
const EDGE: i32 = 100;
/// After an arrival: a reaction delay of 120 ± 80 ms (gaussian), 50 to 300 ms…
const DELAY_MEAN: f64 = 120.0;
const DELAY_SIGMA: f64 = 80.0;
const DELAY_MIN: f64 = 50.0;
const DELAY_MAX: f64 = 300.0;
/// …or, one time in 33, a pause of 800 to 3000 ms.
const PAUSE_CHANCE: f64 = 0.03;
const PAUSE_MIN: f64 = 800.0;
const PAUSE_SPAN: f64 = 2200.0;
/// Session fatigue: delays grow after this (30 min), up to this much more (35 %) two hours on.
const FATIGUE_AFTER: Ms = 30 * 60_000;
const FATIGUE_SPAN: Ms = 120 * 60_000;
const FATIGUE_MAX: f64 = 0.35;

pub struct Human {
    rng: Rng,
    started: Option<Ms>,
    /// The destination asked for last, and where it was moved to.
    target: Option<((i32, i32), (i32, i32))>,
    /// Moving a tick ago.
    moving: bool,
    /// No move before then.
    hold_until: Ms,
}

impl Human {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            started: None,
            target: None,
            moving: false,
            hold_until: 0,
        }
    }

    /// Changes this tick's move as the engine would, when the profile turns it on.
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let human = profile.misc.human;
        let started = *self.started.get_or_insert(now);
        let Some(hero) = &world.hero else { return };
        let moving = hero.motion.moving(now);
        let arrived = self.moving && !moving;
        self.moving = moving;
        if !human.enabled {
            return;
        }
        if arrived {
            let fatigue = if human.session_fatigue {
                let tired = now.saturating_sub(started).saturating_sub(FATIGUE_AFTER);
                1.0 + FATIGUE_MAX * (tired as f64 / FATIGUE_SPAN as f64).min(1.0)
            } else {
                1.0
            };
            let wait = if human.micro_pauses && self.rng.unit() < PAUSE_CHANCE {
                PAUSE_MIN + self.rng.unit() * PAUSE_SPAN
            } else {
                (DELAY_MEAN + self.gauss() * DELAY_SIGMA).clamp(DELAY_MIN, DELAY_MAX) * fatigue
            };
            // Only reaction delays hold moves back, pauses too.
            if human.reaction_delays {
                self.hold_until = now + wait as Ms;
            }
        }
        if now < self.hold_until {
            orders.move_to = None;
            orders.stop = false;
            return;
        }
        let (Some(to), true) = (orders.move_to, human.movement_jitter) else {
            return;
        };
        // The same destination as before keeps its offset.
        if let Some((asked, moved)) = self.target
            && distance(asked, to) < 20.0
        {
            orders.move_to = Some(moved);
            return;
        }
        let far = distance(hero.motion.at(now), to);
        let moved = if far < JITTER_MIN {
            to
        } else {
            let sigma = JITTER_SIGMA * (far / JITTER_FULL_AT).min(1.0);
            let mut off = || (self.gauss() * sigma).clamp(-JITTER_MAX, JITTER_MAX) as i32;
            let (width, height) = world.size();
            (
                (to.0 + off()).clamp(EDGE, width - EDGE),
                (to.1 + off()).clamp(EDGE, height - EDGE),
            )
        };
        self.target = Some((to, moved));
        orders.move_to = Some(moved);
    }

    /// A standard normal number (Box–Muller).
    fn gauss(&mut self) -> f64 {
        let u = self.rng.unit().max(f64::MIN_POSITIVE);
        let v = self.rng.unit();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::*;

    #[test]
    fn destinations_a_little_off_and_a_delay_after_arriving() {
        let mut profile = Profile::default();
        profile.misc.human.enabled = true;
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 1000,
            speed: 500,
            ..Default::default()
        });
        let mut human = Human::new(7);
        let mut orders = Orders {
            move_to: Some((7000, 1000)),
            ..Orders::default()
        };
        human.tick(&world, &profile, 0, &mut orders);
        let moved = orders.move_to.unwrap();
        assert!(moved != (7000, 1000) && distance(moved, (7000, 1000)) <= 128.0);
        // Asked again: the same offset.
        let mut again = Orders {
            move_to: Some((7000, 1000)),
            ..Orders::default()
        };
        human.tick(&world, &profile, 10, &mut again);
        assert_eq!(again.move_to, Some(moved));

        // Flying, then arrived: the next move waits a moment.
        world.move_hero(1500, 1000, 100);
        human.tick(&world, &profile, 200, &mut Orders::default());
        let mut next = Orders {
            move_to: Some((3000, 3000)),
            ..Orders::default()
        };
        human.tick(&world, &profile, 1200, &mut next);
        assert_eq!(next.move_to, None);
        let mut later = Orders {
            move_to: Some((3000, 3000)),
            ..Orders::default()
        };
        human.tick(&world, &profile, 4300, &mut later);
        assert!(later.move_to.is_some());
    }
}
