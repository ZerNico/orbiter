//! Logging out, which takes over from the module: the safety
//! first, then to the nearest base, stopped there, and the logout asked for; again when the
//! server breaks it off, and the connection dropped when no answer comes in time, or on a map
//! where the server refuses logging out.
//!
//! Pure, like the module: the world and the time in, orders out.

use crate::game::behaviours::safety;
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, distance};
use crate::game::world::{Ms, World, due};

/// After this the logout goes out wherever the ship is, safe place or not.
const SAFETY_TIMEOUT: Ms = 60_000;
/// The server's countdown to the logout…
const STANDARD_COUNTDOWN: Ms = 20_000;
/// …a premium account's…
const PREMIUM_COUNTDOWN: Ms = 5_000;
/// …and how long after it the answer may take.
const ANSWER_MARGIN: Ms = 5_000;
/// A base's safe circle (its diameter, 500, halved).
const BASE_RADIUS: f64 = 250.0;
/// Without a base, it logs out at a portal: this near…
const PORTAL_ARRIVAL: f64 = 60.0;
/// …after this long without being fired at or moving…
const PEACE: Ms = 3000;
/// …and fired at there, it jumps through to log out on the other side, from this near
/// (`PORTAL_JUMP_RANGE`), at most this often.
const JUMP_RANGE: f64 = 200.0;
const JUMP_GAP: Ms = 3000;

/// A logout under way.
#[derive(Default)]
pub struct Logout {
    started: Option<Ms>,
    /// When the logout last went out, until the server breaks it off.
    sent: Option<Ms>,
    /// Quiet (not fired at, not moving) since then.
    peace_since: Option<Ms>,
    jumped_at: Option<Ms>,
    map: Option<u32>,
    /// Where the ship stands: no base or portal flown to first (a hangar switch).
    here: bool,
}

impl Logout {
    /// A logout; `here`, where the ship stands.
    pub fn new(here: bool) -> Self {
        Self {
            here,
            ..Self::default()
        }
    }

    /// One tick; `escaping` says the safety has the ship. True
    /// once there's no logging out: the map refuses it, or the server didn't answer in time; the
    /// connection is to go.
    pub fn tick(&mut self, world: &World, escaping: bool, now: Ms, orders: &mut Orders) -> bool {
        let started = *self.started.get_or_insert(now);
        if self.sent.is_none() && world.in_galaxy_gate() {
            return true;
        }
        let Some(hero) = &world.hero else {
            // No ship to bring anywhere: just ask.
            if self.sent.is_none() {
                orders.logout = true;
                self.sent = Some(now);
            }
            return self
                .sent
                .is_some_and(|sent| now > sent + STANDARD_COUNTDOWN + ANSWER_MARGIN);
        };
        let here = hero.motion.at(now);
        let moving = hero.motion.moving(now);
        if world.map_id != self.map {
            self.map = world.map_id;
            self.peace_since = None;
        }
        // Fired at by anything: NPCs break a logout off too.
        let attacked = world.under_fire();
        let place = if self.here {
            None
        } else {
            Place::nearest(world, here)
        };
        if let Some(sent) = self.sent {
            if world.logout_broken_at.is_some_and(|at| at >= sent) {
                // Broken off: asked again below, once the ship may.
                self.sent = None;
            } else if (escaping && moving) || (attacked && place.is_some_and(|p| p.portal)) {
                // The safety flies off, or fired at by a portal: through it instead.
                orders.cancel_logout = true;
                self.sent = None;
            } else {
                let countdown = if hero.premium {
                    PREMIUM_COUNTDOWN
                } else {
                    STANDARD_COUNTDOWN
                };
                return now > sent + countdown + ANSWER_MARGIN;
            }
        }
        // At a safe place: in a peace area, docked, by the base or the portal.
        let safe = self.here
            || hero.in_peace_area
            || hero.in_station
            || place.is_some_and(|p| distance(here, p.at) < p.reach());
        let timed_out = now.saturating_sub(started) >= SAFETY_TIMEOUT;
        // The safety flies or waits somewhere: left to it, unless that's safe or it takes long.
        if escaping && (moving || (!safe && !timed_out)) {
            return false;
        }
        if attacked || moving {
            self.peace_since = None;
        }
        if timed_out {
            orders.stop = moving;
            orders.logout = true;
            self.sent = Some(now);
            return false;
        }
        // Fired at by a portal: through it, to log out on the other side
        // ("Under attack - jumping to escape").
        if attacked && let Some(portal) = place.filter(|p| p.portal) {
            if distance(here, portal.at) > JUMP_RANGE {
                orders.move_to = Some(portal.at);
            } else if due(self.jumped_at, JUMP_GAP, now) {
                orders.jump = true;
                self.jumped_at = Some(now);
            }
            return false;
        }
        if !safe && let Some(place) = place {
            orders.move_to = Some(place.at);
            return false;
        }
        if moving {
            orders.stop = true;
            return false;
        }
        // Quiet a while: the logout.
        let quiet = *self.peace_since.get_or_insert(now);
        if now >= quiet + PEACE {
            orders.logout = true;
            self.sent = Some(now);
        }
        false
    }
}

/// Where to log out: the nearest base (a base asset, or a space station's peace area), else
/// the nearest portal.
#[derive(Clone, Copy)]
struct Place {
    at: (i32, i32),
    portal: bool,
}

impl Place {
    fn nearest(world: &World, here: (i32, i32)) -> Option<Self> {
        if let Some(at) = safety::bases(world).nearest(here, |&p| p) {
            return Some(Self { at, portal: false });
        }
        (world.portals.values())
            .nearest(here, |p| (p.x, p.y))
            .map(|p| Self {
                at: (p.x, p.y),
                portal: true,
            })
    }

    /// How near counts as there.
    fn reach(&self) -> f64 {
        if self.portal {
            PORTAL_ARRIVAL
        } else {
            BASE_RADIUS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use crate::game::world::Motion;
    use orbiter_protocol::*;

    /// A hero at 1000/1000, standing; with a base at 5000/1000 if `base`.
    fn world(base: bool) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: 1000,
            y: 1000,
            speed: 500,
            ..Default::default()
        });
        if base {
            world.apply(
                &Message::AssetCreateCommand(AssetCreateCommand {
                    assetId: 1,
                    r#type: Some(Box::new(AssetTypeModule {
                        typeValue: AssetType::COMPANY_HQ_HOME,
                    })),
                    posX: 5000,
                    posY: 1000,
                    ..Default::default()
                }),
                0,
            );
        }
        world
    }

    fn tick(logout: &mut Logout, world: &World, escaping: bool, now: Ms) -> (Orders, bool) {
        let mut orders = Orders::default();
        let overdue = logout.tick(world, escaping, now, &mut orders);
        (orders, overdue)
    }

    /// A portal at 1000/1000, where the hero stands.
    fn portal(world: &mut World) {
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 1,
                x: 1000,
                y: 1000,
                ..Default::default()
            }),
            0,
        );
    }

    /// NPC 9 firing at the hero.
    fn fired_at(world: &mut World, now: Ms) {
        world.apply(
            &Message::ShipCreateCommand(ShipCreateCommand {
                userId: 9,
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            }),
            now,
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 9,
                targetId: 7,
                ..Default::default()
            }),
            now,
        );
    }

    #[test]
    fn without_a_base_or_portal_it_logs_out_where_it_stands_once_quiet() {
        let world = world(false);
        let mut logout = Logout::default();
        assert!(!tick(&mut logout, &world, false, 0).0.logout);
        let (orders, overdue) = tick(&mut logout, &world, false, 3000);
        assert!(orders.logout && !orders.stop && !overdue);
        // Asked once; the answer has the countdown and a margin to come.
        let (orders, overdue) = tick(&mut logout, &world, false, 28_000);
        assert!(!orders.logout && !overdue);
        assert!(tick(&mut logout, &world, false, 28_001).1);
    }

    #[test]
    fn it_flies_to_the_base_and_logs_out_there() {
        let mut world = world(true);
        let mut logout = Logout::default();
        let (orders, _) = tick(&mut logout, &world, false, 0);
        assert_eq!(orders.move_to, Some((5000, 1000)));
        assert!(!orders.logout);

        // Arrived but still flying: no logout yet.
        world.hero.as_mut().unwrap().motion = Motion::still(4900, 1000);
        world.move_hero(5000, 1000, 400);
        assert!(!tick(&mut logout, &world, false, 500).0.logout);
        // Standing by it, quiet 3 s.
        world.hero.as_mut().unwrap().motion = Motion::still(5000, 1000);
        assert!(!tick(&mut logout, &world, false, 2000).0.logout);
        assert!(tick(&mut logout, &world, false, 5000).0.logout);
    }

    #[test]
    fn here_it_logs_out_where_it_stands_with_a_base_on_the_map() {
        let world = world(true);
        let mut logout = Logout::new(true);
        let (orders, _) = tick(&mut logout, &world, false, 0);
        assert_eq!((orders.move_to, orders.logout), (None, false));
        let (orders, _) = tick(&mut logout, &world, false, 3000);
        assert_eq!((orders.move_to, orders.logout), (None, true));
    }

    #[test]
    fn fired_at_by_a_portal_it_jumps_through_and_logs_out_there() {
        let mut world = world(false);
        portal(&mut world);
        world.map_id = Some(6);
        let mut logout = Logout::default();
        assert!(!tick(&mut logout, &world, false, 0).0.logout);
        assert!(tick(&mut logout, &world, false, 3000).0.logout);
        // An NPC fires while it counts down: cancelled, and through the portal.
        fired_at(&mut world, 4000);
        let (orders, _) = tick(&mut logout, &world, false, 4000);
        assert!(orders.cancel_logout && orders.jump && !orders.logout);
        // Out on the other side, quiet: the logout there.
        let mut there = super::tests::world(false);
        there.map_id = Some(7);
        assert!(!tick(&mut logout, &there, false, 6000).0.logout);
        assert!(tick(&mut logout, &there, false, 9000).0.logout);
    }

    #[test]
    fn broken_off_it_asks_again_and_a_flight_from_danger_cancels_it() {
        let mut world = world(false);
        let mut logout = Logout::default();
        tick(&mut logout, &world, false, 0);
        assert!(tick(&mut logout, &world, false, 3000).0.logout);
        // The server breaks the logout off: it goes out again once quiet.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|t".into(),
            }),
            4000,
        );
        assert!(tick(&mut logout, &world, false, 4100).0.logout);

        // The safety flies off while it counts down: cancelled, and left to the safety.
        world.move_hero(3000, 1000, 4200);
        let (orders, _) = tick(&mut logout, &world, true, 4300);
        assert!(orders.cancel_logout && !orders.logout);
        assert!(!tick(&mut logout, &world, true, 4400).0.logout);
    }

    #[test]
    fn a_space_stations_peace_area_is_a_base_and_docked_is_safe() {
        let mut world = world(false);
        world.apply(
            &Message::SpaceStationCommand(SpaceStationCommand {
                id: 3,
                posX: 1000,
                posY: 6000,
                peaceRadius: 1200,
                ..Default::default()
            }),
            0,
        );
        let mut logout = Logout::default();
        assert_eq!(
            tick(&mut logout, &world, false, 0).0.move_to,
            Some((1000, 6000))
        );
        // Docked where it is: it logs out there, once quiet.
        world.hero.as_mut().unwrap().in_station = true;
        assert!(!tick(&mut logout, &world, false, 100).0.logout);
        assert!(tick(&mut logout, &world, false, 3100).0.logout);
    }

    #[test]
    fn a_galaxy_gate_refuses_logging_out() {
        let mut world = world(true);
        world.map_id = Some(51);
        let (orders, give_up) = tick(&mut Logout::default(), &world, false, 0);
        assert!(give_up && !orders.logout);
    }

    #[test]
    fn after_the_safety_timeout_it_logs_out_wherever_it_is() {
        let mut world = world(true);
        // The safety holds the ship at a portal, away from the base.
        world.hero.as_mut().unwrap().motion = Motion::still(1000, 1000);
        let mut logout = Logout::default();
        assert!(!tick(&mut logout, &world, true, 0).0.logout);
        assert!(!tick(&mut logout, &world, true, 59_999).0.logout);
        assert!(tick(&mut logout, &world, true, 60_000).0.logout);
    }
}
