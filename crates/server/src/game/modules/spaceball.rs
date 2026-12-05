//! The Spaceball module: on 4-4 the ball is followed at the follow distance and shot to push it;
//! the cargo destroyed ships drop (`FROM_SHIP` boxes, whatever the box table says) is collected
//! within the cargo radius first, shooting on; without a ball, it waits at the ball's home. Pure,
//! like every module.

use super::collect::forced;
use super::npc_killer::Fight;
use super::{Collect, NpcKiller};
use crate::api::{BoxSettings, Profile};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::distance;
use crate::game::pathfinder::obstacles;
use crate::game::world::{Ms, Ship, World};

/// 4-4, where the ball is played.
pub const MAP: u32 = 16;
/// The ball is followed again once this much beyond the follow distance (`FOLLOW_SLACK`).
const FOLLOW_SLACK: f64 = 150.0;
/// Without a ball, the hero waits within this of its home.
const HOME_NEAR: f64 = 600.0;
/// The box the cargo of a destroyed ship comes in.
const CARGO: &str = "FROM_SHIP";

pub struct Spaceball {
    killer: NpcKiller,
    collect: Collect,
    /// Flying in to the follow distance (`closing`).
    closing: bool,
    status: String,
}

impl Spaceball {
    pub fn new(seed: u64) -> Self {
        let mut collect = Collect::new(seed.rotate_left(7));
        collect.boxes = Some(Box::new(cargo_boxes));
        Self {
            killer: NpcKiller::new(seed),
            collect,
            closing: false,
            status: String::new(),
        }
    }
}

/// The ball: an NPC ship of type 442 or named `SpaceBall`.
pub fn is_ball(ship: &Ship) -> bool {
    ship.npc && (ship.ship_type == "442" || ship.name == "SpaceBall")
}

/// The collector's rows: only the cargo boxes; the cargo radius is a veto of its own, as the
/// collector's radius only orders.
fn cargo_boxes(_: &Profile, kind: &str, table: Option<&BoxSettings>) -> Option<BoxSettings> {
    (kind == CARGO).then(|| forced(table))
}

impl Module for Spaceball {
    fn travel(&mut self, _: &World, profile: &Profile, _: &Atlas, _: Ms) -> Option<u32> {
        profile.spaceball.travel_to_map.then_some(MAP)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.spaceball;
        let Some(hero) = &world.hero else { return };
        if world.map_id != Some(MAP) {
            self.killer.aim(None);
            self.status = if s.travel_to_map {
                "Travelling to 4-4"
            } else {
                "Not on 4-4 (travel is off)"
            }
            .into();
            return;
        }
        let ball = world.ships.values().find(|s| is_ball(s));
        let here = hero.motion.at(now);
        let radius = f64::from(s.collect_radius);
        let areas = obstacles(world, profile);
        self.collect.skip = (world.entities.values())
            .filter(|e| distance(here, (e.x, e.y)) > radius)
            .map(|e| e.hash.clone())
            .collect();
        if s.collect_cargo
            && (self.collect.waiting(world, now)
                || self.collect.find(world, profile, &areas, now).is_some())
        {
            self.status = "Collecting cargo".into();
            self.collect
                .step(world, profile, &areas, false, now, orders);
            if let Some(ball) = ball {
                self.killer.aim(Some(ball.user_id));
                self.killer
                    .fight(world, profile, &areas, now, Fight::Still, orders);
            }
            return;
        }
        let Some(ball) = ball else {
            self.killer.aim(None);
            self.status = "Waiting for the Spaceball".into();
            let home = world.middle();
            if distance(here, home) > HOME_NEAR {
                orders.move_to = Some(home);
            }
            return;
        };
        self.killer.aim(Some(ball.user_id));
        let at = ball.motion.at(now);
        let away = distance(here, at);
        let follow = f64::from(s.follow_distance);
        let go = if self.closing {
            away > follow
        } else {
            away > follow + FOLLOW_SLACK
        };
        self.closing = go;
        if go {
            // To the follow distance short of the ball, on the line to it.
            let share = (away - follow) / away;
            let step = |a: i32, b: i32| a + (f64::from(b - a) * share).round() as i32;
            orders.move_to = Some((step(here.0, at.0), step(here.1, at.1)));
        }
        self.killer
            .fight(world, profile, &areas, now, Fight::Still, orders);
        self.status = format!("Pushing the Spaceball ({}u)", away.round());
    }

    fn status(&self, _: &Profile) -> Option<String> {
        (!self.status.is_empty()).then(|| self.status.clone())
    }

    fn joined(&mut self) {
        self.closing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{AddBoxCommand, Message, ShipCreateCommand, ShipInitializationCommand};

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: 1,
            x: 1000,
            y: 1000,
            ..Default::default()
        })
    }

    fn tick(module: &mut Spaceball, world: &World, profile: &Profile) -> Orders {
        let mut orders = Orders::default();
        module.tick(world, profile, 0, &mut orders);
        orders
    }

    #[test]
    fn travels_to_4_4_and_waits_at_the_home_without_a_ball() {
        let mut profile = Profile::default();
        let mut module = Spaceball::new(1);
        let w = world(15);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(MAP));
        tick(&mut module, &w, &profile);
        assert_eq!(module.status.as_str(), "Travelling to 4-4");
        profile.spaceball.travel_to_map = false;
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), None);
        let w = world(16);
        let orders = tick(&mut module, &w, &profile);
        assert_eq!(module.status.as_str(), "Waiting for the Spaceball");
        let (width, height) = w.size();
        assert_eq!(orders.move_to, Some((width / 2, height / 2)));
    }

    #[test]
    fn follows_the_ball_to_the_follow_distance_and_shoots_it() {
        let profile = Profile::default();
        let mut module = Spaceball::new(1);
        let mut w = world(16);
        spawn(
            &mut w,
            ShipCreateCommand {
                userId: 9,
                userName: "SpaceBall".into(),
                typeId: "442".into(),
                npc: true,
                x: 2000,
                y: 1000,
                ..Default::default()
            },
        );
        // 1000 away: beyond 450 + 150, flown to 450 short of it.
        let orders = tick(&mut module, &w, &profile);
        assert_eq!(orders.move_to, Some((1550, 1000)));
        assert_eq!(module.status.as_str(), "Pushing the Spaceball (1000u)");
        // 500 away: closing on, until 450.
        w.ships.get_mut(&9).unwrap().motion = crate::game::world::Motion::still(1500, 1000);
        let orders = tick(&mut module, &w, &profile);
        assert_eq!(orders.move_to, Some((1050, 1000)));
        assert!(orders.fire.is_some());
        module.closing = false;
        let orders = tick(&mut module, &w, &profile);
        assert_eq!(orders.move_to, None);
    }

    #[test]
    fn collects_ship_cargo_in_the_radius_only() {
        let mut profile = Profile::default();
        let mut module = Spaceball::new(1);
        let mut w = world(16);
        for (hash, kind, x) in [("a", "BONUS_BOX", 1100), ("b", CARGO, 3000)] {
            w.apply(
                &Message::AddBoxCommand(AddBoxCommand {
                    hash: hash.into(),
                    boxType: kind.into(),
                    x,
                    y: 1000,
                }),
                0,
            );
        }
        // The bonus box isn't cargo; the cargo 2000 away is beyond the radius.
        tick(&mut module, &w, &profile);
        assert_eq!(module.status.as_str(), "Waiting for the Spaceball");
        profile.spaceball.collect_radius = 2500;
        let orders = tick(&mut module, &w, &profile);
        assert_eq!(module.status.as_str(), "Collecting cargo");
        assert_eq!(orders.move_to, Some((3000, 1000)));
        profile.spaceball.collect_cargo = false;
        tick(&mut module, &w, &profile);
        assert_eq!(module.status.as_str(), "Waiting for the Spaceball");
    }
}
