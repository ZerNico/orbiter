//! What's asked for on the live map by hand that takes more than one request, the bot stopped or
//! not:
//! - a jump through a gate, in the module's place until the gate is gone (the jump done, or
//!   another map); then the module goes on. It has no time limit.
//! - a flight to a place (a click on the map, the menu's Attack and Collect): the destination the
//!   movement's ticks follow around what the pathfinder avoids. Not in the module's place: any
//!   other move the bot asks for replaces it, as does a stop; another map drops it.
//! - a stay at the dock to change the fit (the Equipment page's Fly to dock): off to the home
//!   station's equippable zone as Auto Loadout flies there, in the module's place, then held
//!   there a minute from docking or from the last change; given up when not docked in time.

use super::atlas::Atlas;
use super::behaviours::auto_loadout::head_to_dock;
use super::bot::Orders;
use super::travel::{GATE_REACH, Travel, jump_when_ready};
use super::world::{Ms, World};
use crate::api::Profile;
use crate::game::geometry::distance;

/// The map menu offers no jump this soon after the login ("Jump blocked (…s)").
pub const JUMP_AFTER_LOGIN: Ms = 15_000;

/// What was asked for on the map by hand and isn't done yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ByHand {
    /// Jump through this gate.
    Jump(i32),
    /// Fly here.
    Move((i32, i32)),
    /// Fly to the dock and stay, to change the fit: asked at, held until (once docked).
    Dock { asked: Ms, until: Option<Ms> },
}

/// Docked, the stay at the dock lasts this long, from docking or the last change.
pub const DOCK_HOLD: Ms = 60_000;
/// Not docked this long after asking: the stay is given up.
const DOCK_REACH: Ms = 240_000;

impl ByHand {
    /// A stay at the dock asked for now, or (docked) held on from now.
    pub fn dock(now: Ms, docked: bool) -> Self {
        Self::Dock {
            asked: now,
            until: docked.then_some(now + DOCK_HOLD),
        }
    }
}

/// Close enough to the end of the way.
const ARRIVED: f64 = 60.0;
/// The bot's move to about the same place goes on with the flight.
const SAME_PLACE: f64 = 50.0;

#[derive(Default)]
pub struct Manual {
    /// When it last asked to jump.
    jumped_at: Option<Ms>,
}

impl Manual {
    /// One tick: `true` while a jump asked for by hand has the ship (fly to the gate, then jump,
    /// at most every [`JUMP_GAP`]).
    pub fn jump(&mut self, world: &mut World, now: Ms, orders: &mut Orders) -> bool {
        let Some(ByHand::Jump(id)) = world.by_hand else {
            self.jumped_at = None;
            return false;
        };
        let (Some(gate), Some(hero)) = (world.portals.get(&id), &world.hero) else {
            world.by_hand = None;
            self.jumped_at = None;
            return false;
        };
        let gate = (gate.x, gate.y);
        if hero.motion.moving(now) || distance(hero.motion.at(now), gate) > GATE_REACH {
            if distance(hero.motion.to, gate) > GATE_REACH {
                orders.move_to = Some(gate);
            }
            return true;
        }
        jump_when_ready(world, &mut self.jumped_at, now, orders);
        true
    }

    /// One tick: `true` while a flight asked for by hand goes on (the move there, which
    /// [`super::bot::send`] steers around obstacles); done once the ship is at the end of its
    /// way.
    pub fn fly(world: &mut World, now: Ms, orders: &mut Orders) -> bool {
        let Some(ByHand::Move(to)) = world.by_hand else {
            return false;
        };
        let Some(hero) = &world.hero else {
            world.by_hand = None;
            return false;
        };
        let here = hero.motion.at(now);
        let at_end = |end| distance(here, end) <= ARRIVED;
        let way_done = (world.route.as_ref()).is_some_and(|route| {
            distance(route.to, to) <= SAME_PLACE
                && route.waypoints.len() <= 1
                && route.waypoints.first().is_none_or(|&end| at_end(end))
        });
        if !hero.motion.moving(now) && (at_end(to) || way_done) {
            world.by_hand = None;
            return false;
        }
        orders.move_to = Some(to);
        true
    }

    /// One tick: `true` while a stay at the dock asked for by hand has the ship: off to the
    /// equippable zone, then still there until the hold's over (the bot moves nothing).
    pub fn dock(
        travel: &mut Travel,
        world: &mut World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(ByHand::Dock { asked, until }) = world.by_hand else {
            return false;
        };
        let Some(hero) = world.hero.as_ref() else {
            world.by_hand = None;
            return false;
        };
        let faction = hero.faction;
        let until = match until {
            Some(until) => Some(until),
            None if world.equip_ready => Some(now + DOCK_HOLD),
            None if now >= asked + DOCK_REACH => {
                tracing::info!("equipment: not docked in time, the stay is given up");
                world.by_hand = None;
                return false;
            }
            None => None,
        };
        if until.is_some_and(|until| now >= until) {
            world.by_hand = None;
            return false;
        }
        world.by_hand = Some(ByHand::Dock { asked, until });
        head_to_dock(travel, world, profile, atlas, faction, now, orders);
        true
    }

    /// After the bot's tick: the flight asked for by hand goes on unless the bot asked for
    /// another move, a stop or a jump, which replace it.
    pub fn follow(world: &mut World, now: Ms, orders: &mut Orders) {
        let Some(ByHand::Move(to)) = world.by_hand else {
            return;
        };
        let other = orders.move_to.is_some_and(|m| distance(m, to) > SAME_PLACE);
        if other || orders.out_of_map.is_some() || orders.stop || orders.jump {
            world.by_hand = None;
            return;
        }
        Self::fly(world, now, orders);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{gate, with_hero};
    use crate::game::travel::JUMP_GAP;
    use orbiter_protocol::{HeroMoveCommand, Message, ShipInitializationCommand};

    #[test]
    fn a_stay_at_the_dock_flies_there_holds_a_minute_docked_and_gives_up_undocked() {
        use crate::api::ZoneShape;
        use crate::game::world::Zone;
        // On 1-1 (the MMO's home map), the equippable zone at 2000, 2000.
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 1,
            factionId: 1,
            x: 9000,
            y: 6000,
            speed: 300,
            ..Default::default()
        });
        world.zones.insert(
            "dock".into(),
            Zone {
                kind: "equippable_zone".into(),
                shape: ZoneShape::Circle {
                    x: 2000,
                    y: 2000,
                    radius: 500,
                },
                active: true,
                inverted: false,
            },
        );
        let profile = Profile::default();
        let mut travel = Travel::new(1);
        let mut tick = |world: &mut World, now| {
            let mut orders = Orders::default();
            let busy = Manual::dock(
                &mut travel,
                world,
                &profile,
                &Atlas::known(),
                now,
                &mut orders,
            );
            (busy, orders.move_to)
        };
        assert_eq!(tick(&mut world, 0), (false, None));
        world.by_hand = Some(ByHand::dock(1000, false));
        assert_eq!(tick(&mut world, 1000), (true, Some((2000, 2000))));
        // Docked: held a minute, then the module goes on.
        world.equip_ready = true;
        assert!(tick(&mut world, 5000).0);
        assert!(matches!(
            world.by_hand,
            Some(ByHand::Dock {
                until: Some(65_000),
                ..
            })
        ));
        assert!(tick(&mut world, 64_000).0);
        assert!(!tick(&mut world, 65_000).0);
        assert_eq!(world.by_hand, None);
        // Never docked: given up.
        world.equip_ready = false;
        world.by_hand = Some(ByHand::dock(100_000, false));
        assert!(tick(&mut world, 200_000).0);
        assert!(!tick(&mut world, 340_000).0);
        assert_eq!(world.by_hand, None);
    }

    #[test]
    fn flies_to_the_gate_jumps_and_ends_when_it_is_gone() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 1,
            x: 10000,
            y: 6000,
            speed: 500,
            ..Default::default()
        });
        gate(&mut world, 4, (18500, 11500), 1);
        let mut jump = Manual::default();
        let tick = |jump: &mut Manual, world: &mut World, now| {
            let mut orders = Orders::default();
            let busy = jump.jump(world, now, &mut orders);
            (busy, orders)
        };

        // Nothing asked: the module goes on.
        assert!(!tick(&mut jump, &mut world, 0).0);

        // Asked: it flies to the gate…
        world.by_hand = Some(ByHand::Jump(4));
        let (busy, orders) = tick(&mut jump, &mut world, 0);
        assert!(busy);
        assert_eq!((orders.move_to, orders.jump), (Some((18500, 11500)), false));

        // …and, there, jumps, not again before the gap, nor while the gate cools down.
        world.apply(
            &Message::HeroMoveCommand(HeroMoveCommand { x: 18450, y: 11500 }),
            1000,
        );
        let (busy, orders) = tick(&mut jump, &mut world, 1000);
        assert!(busy && orders.jump && orders.move_to.is_none());
        assert!(!tick(&mut jump, &mut world, 2000).1.jump);
        world.apply(
            &Message::LegacyModule(orbiter_protocol::LegacyModule {
                message: "0|A|STM|jump15".into(),
            }),
            3000,
        );
        assert!(!tick(&mut jump, &mut world, 1000 + JUMP_GAP).1.jump);
        assert!(tick(&mut jump, &mut world, 8000).1.jump);

        // The gate gone (the new map): done, the module back.
        world.portals.clear();
        assert!(!tick(&mut jump, &mut world, 9000).0);
        assert_eq!(world.by_hand, None);
    }

    /// The hero on map 7 at `at`, with an avoided wall down the map's middle, open at the top
    /// and bottom rows unless `closed`.
    fn walled(at: (i32, i32), closed: bool) -> (World, crate::api::Profile) {
        let world = with_hero(ShipInitializationCommand {
            mapId: 7,
            x: at.0,
            y: at.1,
            speed: 500,
            ..Default::default()
        });
        let mut profile = crate::api::Profile::default();
        let mut avoided = crate::api::ZoneGrid::new(10);
        let rows = if closed { (0, 9) } else { (1, 8) };
        avoided.paint((5, rows.0), (5, rows.1), true);
        profile.avoided.insert(7, avoided);
        (world, profile)
    }

    /// Stopped bot ticks for a flight asked for by hand, the hero getting to each place it's
    /// sent: the places, until the bot has nothing more to do.
    fn fly_stopped(world: &mut World, profile: &crate::api::Profile) -> Vec<(i32, i32)> {
        let mut crew = crate::game::bot::Crew::new(1);
        let mut been = Vec::new();
        let mut now = 1000;
        for _ in 0..50 {
            let sent = crate::game::bot::manual_tick(
                &mut crew,
                world,
                profile,
                &Atlas::default(),
                (now, Default::default()),
            );
            if world.by_hand.is_none() {
                assert!(sent.is_empty(), "{sent:?}");
                assert_eq!(world.doing, None);
                return been;
            }
            assert_eq!(world.doing, Some("Moving"));
            let to = world.hero.as_ref().unwrap().motion.to;
            if been.last() != Some(&to) {
                been.push(to);
            }
            now += 100_000;
            world.apply(
                &Message::HeroMoveCommand(HeroMoveCommand { x: to.0, y: to.1 }),
                now,
            );
        }
        panic!("never got there: {been:?}");
    }

    #[test]
    fn a_flight_by_hand_goes_around_what_is_avoided_and_ends_there() {
        let (mut world, profile) = walled((1000, 6500), false);
        let size = world.size();
        assert!(crate::game::pathfinder::reachable(
            &world,
            &profile,
            (20000, 6500),
            0
        ));
        world.by_hand = Some(ByHand::Move((20000, 6500)));
        let been = fly_stopped(&mut world, &profile);
        assert!(been.len() > 1, "around the wall: {been:?}");
        let wall = &profile.avoided[&7];
        assert!(been.iter().all(|&p| !wall.contains(p, size)), "{been:?}");
        assert_eq!(been.last(), Some(&(20000, 6500)));
        assert_eq!(
            world.hero.as_ref().unwrap().motion.at(1_000_000),
            (20000, 6500)
        );

        // No way through a wall from edge to edge.
        let (world, profile) = walled((1000, 6500), true);
        assert!(!crate::game::pathfinder::reachable(
            &world,
            &profile,
            (20000, 6500),
            0
        ));
        assert!(crate::game::pathfinder::reachable(
            &world,
            &profile,
            (3000, 6500),
            0
        ));
    }

    #[test]
    fn a_flight_by_hand_goes_around_an_enemy_station() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 3000,
            y: 5000,
            speed: 500,
            clanId: 1,
            ..Default::default()
        });
        world.stations.insert(
            1,
            crate::game::world::Station {
                kind: "satellite".into(),
                name: "LTM-HR".into(),
                faction: 3,
                clan_id: 2,
                clan_friend: None,
                available: false,
                instant_repairs: None,
                x: 5000,
                y: 5000,
            },
        );
        let profile = crate::api::Profile::default();
        world.by_hand = Some(ByHand::Move((7000, 5000)));
        let been = fly_stopped(&mut world, &profile);
        assert!(been.len() > 1, "around the station: {been:?}");
        assert!(
            been.iter().all(|&p| distance(p, (5000, 5000)) > 700.0),
            "{been:?}"
        );
        assert_eq!(been.last(), Some(&(7000, 5000)));
    }

    #[test]
    fn with_the_bot_running_its_other_moves_replace_the_flight() {
        let (mut world, _) = walled((1000, 6500), false);
        world.by_hand = Some(ByHand::Move((3000, 6500)));
        // Nothing else asked: the flight goes on.
        let mut orders = Orders::default();
        Manual::follow(&mut world, 0, &mut orders);
        assert_eq!(orders.move_to, Some((3000, 6500)));
        // The module's move to about the same place goes on with it.
        let mut orders = Orders {
            move_to: Some((3020, 6500)),
            ..Default::default()
        };
        Manual::follow(&mut world, 0, &mut orders);
        assert_eq!(world.by_hand, Some(ByHand::Move((3000, 6500))));
        // Another one, or a stop, replaces it.
        let mut orders = Orders {
            move_to: Some((9000, 1000)),
            ..Default::default()
        };
        Manual::follow(&mut world, 0, &mut orders);
        assert_eq!((world.by_hand, orders.move_to), (None, Some((9000, 1000))));
        world.by_hand = Some(ByHand::Move((3000, 6500)));
        let mut orders = Orders {
            stop: true,
            ..Default::default()
        };
        Manual::follow(&mut world, 0, &mut orders);
        assert_eq!(world.by_hand, None);
        // A jump asked for isn't a flight: nothing to follow.
        world.by_hand = Some(ByHand::Jump(4));
        let mut orders = Orders::default();
        Manual::follow(&mut world, 0, &mut orders);
        assert_eq!(
            (world.by_hand, orders.move_to),
            (Some(ByHand::Jump(4)), None)
        );
    }
}
