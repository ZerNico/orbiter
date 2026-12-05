//! Dock & switch, asked for on the Hangar page: off to the home station's hangar (as Auto
//! Loadout flies there), the ship switched there (`HangarShipActivateShipRequest`), then the
//! module goes on. Called off by asking again or stopping the bot; given up when not docked
//! in 10 min or not answered in 15 s.

use super::auto_loadout::{EquipOrder, dock_spot};
use crate::api::Profile;
use crate::game::atlas::Atlas;
use crate::game::bot::Orders;
use crate::game::company::home_map;
use crate::game::fmt::item_name;
use crate::game::geometry::distance;
use crate::game::travel::Travel;
use crate::game::world::{Ms, World};

/// Not docked in this long: given up.
const DOCK_BUDGET: Ms = 600_000;
/// The switch not answered in this long: given up.
const ANSWER: Ms = 15_000;

#[derive(Default)]
pub struct DockSwitch {
    /// The ship whose switch is under way (the world's ask), and when the switch was asked.
    ship: Option<i64>,
    asked: Option<Ms>,
}

impl DockSwitch {
    /// `true` while it doesn't need the ship; `world.detail` says what it's at.
    pub fn tick(
        &mut self,
        travel: &mut Travel,
        world: &mut World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(order) = world.dock_switch.clone() else {
            *self = Self::default();
            return true;
        };
        if self.ship != Some(order.ship) {
            *self = Self {
                ship: Some(order.ship),
                asked: None,
            };
        }
        let name = item_name(&order.loot);
        if world.flown_ship() == Some(order.ship) {
            return self.end(world, format!("flying {name}"), now);
        }
        let Some(hero) = &world.hero else { return true };
        if !world.equip_ready {
            if let Some(asked) = self.asked.take() {
                // Undocked while it was asked: flown back.
                tracing::info!(
                    "dock & switch: left the dock {} s after asking",
                    (now - asked) / 1000
                );
            }
            if now >= order.since + DOCK_BUDGET {
                let why = format!("not docked in {} min", DOCK_BUDGET / 60_000);
                return self.end(world, why, now);
            }
            world.detail = Some(format!("flying to the dock to switch to {name}"));
            // The company not known yet: waited for.
            let Some(home) = home_map(hero.faction) else {
                return false;
            };
            let here = hero.motion.at(now);
            let to = hero.motion.to;
            if !travel.tick_to(Some(home), world, profile, atlas, now, orders) {
                return false;
            }
            if let Some((at, _)) = dock_spot(world, hero.faction, here)
                && distance(to, at) > 50.0
                && distance(here, at) > 50.0
            {
                orders.move_to = Some(at);
            }
            return false;
        }
        orders.stop = hero.motion.moving(now);
        world.detail = Some(format!("docked, switching to {name}"));
        let Some(asked) = self.asked else {
            tracing::info!("dock & switch: docked, switching to {name}");
            orders.equip.push(EquipOrder::Activate(order.ship));
            self.asked = Some(now);
            return false;
        };
        match &world.ship_activated {
            Some((false, _, at)) if *at >= asked => {
                self.end(world, "refused here: Log out & switch".into(), now)
            }
            // Done: the roster says so above.
            _ if now >= asked + ANSWER => self.end(world, "no answer".into(), now),
            _ => false,
        }
    }

    /// Over, as said.
    fn end(&mut self, world: &mut World, how: String, now: Ms) -> bool {
        tracing::info!("dock & switch: {how}");
        world.dock_switch = None;
        world.dock_switch_end = Some((how, now));
        *self = Self::default();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ZoneShape;
    use crate::game::testing::{hero, with_hero};
    use crate::game::world::{DockSwitch as Ask, Zone};

    /// The hero at (1000, 1000) on its home map 1-1, an equippable zone at (3000, 3000); its
    /// Liberator flown, the Vengeance asked for.
    fn world() -> World {
        let mut world = with_hero(hero(1));
        world.hangar_ships = vec![
            (3, "ship_liberator".into(), true),
            (7, "ship_vengeance".into(), false),
        ];
        world.dock_switch = Some(Ask {
            ship: 7,
            loot: "ship_vengeance".into(),
            since: 0,
        });
        let zone = Zone {
            kind: "equippable_zone".into(),
            shape: ZoneShape::Circle {
                x: 3000,
                y: 3000,
                radius: 500,
            },
            active: true,
            inverted: false,
        };
        world.zones.insert("dock".into(), zone);
        world
    }

    fn tick(d: &mut DockSwitch, world: &mut World, now: Ms) -> (bool, Orders) {
        let mut orders = Orders::default();
        let mut travel = Travel::new(1);
        let done = d.tick(
            &mut travel,
            world,
            &Profile::default(),
            &Atlas::known(),
            now,
            &mut orders,
        );
        (done, orders)
    }

    #[test]
    fn it_flies_to_the_dock_switches_there_and_lets_the_module_go_on() {
        let (mut d, mut world) = (DockSwitch::default(), world());
        let (done, orders) = tick(&mut d, &mut world, 1000);
        assert!(!done);
        assert_eq!(orders.move_to, Some((3000, 3000)));
        assert_eq!(
            world.detail.as_deref(),
            Some("flying to the dock to switch to VENGEANCE")
        );
        world.equip_ready = true;
        let (done, orders) = tick(&mut d, &mut world, 2000);
        assert!(!done);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(7)]);
        // Asked once.
        let (_, orders) = tick(&mut d, &mut world, 3000);
        assert!(orders.equip.is_empty());
        world.apply(
            &orbiter_protocol::Message::HangarShipActivateShipCommand(
                orbiter_protocol::HangarShipActivateShipCommand {
                    result: 1,
                    currentShipLootId: "ship_vengeance".into(),
                    ..Default::default()
                },
            ),
            4000,
        );
        let (done, _) = tick(&mut d, &mut world, 5000);
        assert!(done);
        assert_eq!(world.dock_switch, None);
        assert_eq!(
            world.dock_switch_end,
            Some(("flying VENGEANCE".into(), 5000))
        );
    }

    #[test]
    fn a_refusal_or_no_dock_in_time_ends_it() {
        let (mut d, mut world) = (DockSwitch::default(), world());
        world.equip_ready = true;
        tick(&mut d, &mut world, 1000);
        world.ship_activated = Some((false, "ship_liberator".into(), 1500));
        assert!(tick(&mut d, &mut world, 2000).0);
        let end = world.dock_switch_end.as_ref().map(|(how, _)| how.as_str());
        assert_eq!(end, Some("refused here: Log out & switch"));

        let (mut d, mut world) = (DockSwitch::default(), self::world());
        assert!(!tick(&mut d, &mut world, 1000).0);
        assert!(tick(&mut d, &mut world, DOCK_BUDGET).0);
        assert_eq!(world.dock_switch, None);
        // Nothing asked: nothing done.
        assert!(tick(&mut d, &mut world, DOCK_BUDGET + 1000).0);
    }
}
