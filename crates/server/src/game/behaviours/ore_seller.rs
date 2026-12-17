//! Ore Seller: once the cargo is full enough, and enough of it is
//! ore set to sell, it takes the ship to the refinery on the sell map, opens the trade, sells
//! the ores one by one, and hands the ship back.

use std::collections::BTreeMap;

use crate::api::{Profile, SellMap, SellOre, fraction};
use crate::game::atlas::Atlas;
use crate::game::bot::Orders;
use crate::game::company::{company_map, home_map};
use crate::game::geometry::{Nearest, along, distance};
use crate::game::travel::Travel;
use crate::game::world::{Ms, World, due, secs};

/// Close enough to the refinery to trade, without its zone's radius: 0.75 of 290.
const TRADE_REACH: f64 = 0.75 * 290.0;
/// No way to the sell map: the next try after this long.
const NO_WAY_WAIT: Ms = 600_000;
/// Where to stop: this far out from the refinery, on our side.
const STOP_SHORT: f64 = 100.0;
/// Palladium's `OreType`; it's exchanged on 5-2 in lots of this many.
const PALLADIUM: i32 = 8;
const PALLADIUM_LOT: i64 = 15;
const PIRATE_BASE: u32 = 92;
/// The sell ship back from 5-2 with palladium still aboard: the next trip after this long,
/// and after every third such trip this long.
const SELL_SHIP_RETRY: Ms = 60_000;
const SELL_SHIP_BACK_OFF: Ms = 600_000;

#[derive(Default)]
pub struct OreSeller {
    trip: Option<Trip>,
    /// A cargo already found not worth the trip.
    held: Option<i64>,
    /// No new trip until then.
    grace_until: Ms,
    /// When each ore was last sold.
    sold_at: BTreeMap<i32, Ms>,
    /// "Not going" said for this full hold.
    said_short: bool,
    /// "Off, not sold" said for this full hold.
    said_off: bool,
    /// The Palladium sell ship's trips back with palladium still aboard.
    failed: u32,
}

struct Trip {
    map: u32,
    /// At the refinery, the trade open, since then: the dock timeout runs from it.
    docked: Option<Ms>,
    plan: Vec<i32>,
    next: usize,
    done: bool,
    last_sale: Ms,
    /// The Palladium module's: palladium exchanged first.
    palladium: bool,
    /// The Palladium sell ship's: unsold, tried again after a while, never held.
    sell_ship: bool,
    /// The cargo as it was when the trip began.
    signature: i64,
    /// A quest's: only this ore.
    only: Option<i32>,
}

impl Trip {
    /// Off to `map`, from `now`, with the cargo as `signature` says.
    fn new(map: u32, palladium: bool, signature: i64, now: Ms) -> Self {
        Self {
            map,
            docked: None,
            plan: Vec::new(),
            next: 0,
            done: false,
            last_sale: now,
            palladium,
            sell_ship: false,
            signature,
            only: None,
        }
    }
}

/// The map `option` sells on for a hero of `faction` (an unknown company taken as MMO).
fn sell_map(option: SellMap, faction: i32) -> u32 {
    let faction = faction.clamp(1, 3);
    match option {
        SellMap::HomeBase => home_map(faction),
        SellMap::OutpostBase => company_map(8, faction),
        SellMap::PirateBase => Some(92),
    }
    .unwrap_or(1)
}

impl OreSeller {
    /// `true` while it's not on a trip: the rest of the bot goes on.
    pub fn tick(
        &mut self,
        travel: &mut Travel,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if self.trip.is_none() {
            self.trigger(world, profile, now);
        }
        let Some(trip) = &mut self.trip else {
            return true;
        };
        let settings = &profile.ore_seller;
        if trip.done {
            if now.saturating_sub(trip.last_sale) < Ms::from(settings.wait_after_ms) {
                return false;
            }
            tracing::info!("ore seller: done, back to the module");
            self.grace_until = now + Ms::from(settings.wait_after_ms);
            if trip.sell_ship {
                // The sell ship with palladium still aboard: again in a minute, after every
                // third such trip in ten.
                if crate::game::modules::palladium::lots(world) > 0 {
                    self.failed += 1;
                    let wait = if self.failed >= 3 {
                        self.failed = 0;
                        SELL_SHIP_BACK_OFF
                    } else {
                        SELL_SHIP_RETRY
                    };
                    tracing::info!(
                        "ore seller: sell trip ended with palladium still aboard: retrying in {}s",
                        wait / 1000
                    );
                    self.grace_until = now + wait;
                } else {
                    self.failed = 0;
                }
            } else if signature(world) == trip.signature {
                // Nothing sold (refused, or no refinery): not off again for the same cargo.
                self.held = Some(trip.signature + 7 * i64::from(trip.palladium));
            }
            self.trip = None;
            return true;
        }
        if world.map_id != Some(trip.map) {
            // Travel lets go off the map when it has no way there (no gate known or in sight,
            // the map's level too high): the trip is off.
            if travel.tick_to(Some(trip.map), world, profile, atlas, now, orders) {
                tracing::warn!("ore seller: no way to map {}, not selling", trip.map);
                self.trip = None;
                self.grace_until = now + NO_WAY_WAIT;
                return true;
            }
            return false;
        }
        let Some(hero) = &world.hero else {
            return false;
        };
        // From the trade opened on: the flight there and any safety flee or repair
        // on the way have no limit.
        let timeout = secs(settings.dock_timeout_s);
        if trip
            .docked
            .is_some_and(|at| now.saturating_sub(at) > timeout)
        {
            tracing::warn!(
                "ore seller: no trade after {}s, giving up",
                settings.dock_timeout_s
            );
            trip.done = true;
            trip.last_sale = now;
            return false;
        }
        let here = hero.motion.at(now);
        let refinery = (world.stations.iter())
            .filter(|(_, s)| s.kind.starts_with("ore_trade"))
            .nearest(here, |(_, a)| (a.x, a.y));
        let Some((&id, refinery)) = refinery else {
            return false;
        };
        let at = (refinery.x, refinery.y);
        let far = distance(here, at);
        if far > TRADE_REACH {
            if !hero.motion.moving(now) || distance(hero.motion.to, at) > TRADE_REACH {
                orders.move_to = Some(along(at, here, STOP_SHORT));
            }
            return false;
        }
        if trip.docked.is_none() {
            // Stopped, and the cargo known, before the trade.
            if hero.motion.moving(now) {
                orders.stop = true;
                return false;
            }
            if !world.ores_known {
                return false;
            }
            trip.docked = Some(now);
            orders.trade = Some(id);
            // Palladium first on 5-2, a lot of 15 at least; then the ores set to sell.
            let palladium = world.ores.get(&PALLADIUM).copied().unwrap_or(0);
            let lots = trip.palladium && trip.map == PIRATE_BASE && palladium >= PALLADIUM_LOT;
            trip.plan = match trip.only {
                Some(ore) => vec![ore],
                None => (lots.then_some(PALLADIUM).into_iter())
                    .chain(
                        (SellOre::ALL.iter())
                            .filter(|o| settings.ores.contains(o))
                            .map(|o| o.id()),
                    )
                    .collect(),
            };
            // What the Skylab sends up is for the lab, not for sale.
            let kept = crate::game::tasks::skylab::transported(profile);
            trip.plan
                .retain(|id| !kept.contains(id) && world.ores.get(id).is_some_and(|&n| n > 0));
            trip.last_sale = now;
            trip.done = trip.plan.is_empty();
            tracing::info!("ore seller: docked, selling {:?}", trip.plan);
            return false;
        }
        if now.saturating_sub(trip.last_sale) < Ms::from(settings.sell_interval_ms) {
            return false;
        }
        // The next ore that sells now; one that doesn't is passed over in the same tick.
        let retry = secs(settings.retry_after_s);
        while let Some(&ore) = trip.plan.get(trip.next) {
            trip.next += 1;
            let count = world.ores.get(&ore).copied().unwrap_or(0);
            let rested = due(self.sold_at.get(&ore).copied(), retry, now);
            if ore == PALLADIUM && count >= PALLADIUM_LOT && rested {
                // The 5-2 exchange, in whole lots.
                let lots = count / PALLADIUM_LOT * PALLADIUM_LOT;
                tracing::info!("ore seller: exchanging {lots} palladium");
                orders.legacy.push(format!("XCP|{lots}"));
            } else if ore != PALLADIUM && count > 0 && rested {
                tracing::info!("ore seller: selling {count} of ore {ore}");
                orders.sell_ore = Some((ore, count));
            } else {
                continue;
            }
            self.sold_at.insert(ore, now);
            trip.last_sale = now;
            return false;
        }
        // All gone through: the wait after the last sale, then back.
        trip.done = true;
        false
    }

    /// The auto trigger: the cargo at the level set, and selling would take it under.
    /// The Palladium module's instead: at its level, to 5-2, palladium
    /// counted in lots.
    fn trigger(&mut self, world: &World, profile: &Profile, now: Ms) {
        let settings = &profile.ore_seller;
        let Some(hero) = &world.hero else { return };
        let palladium = profile.module == crate::api::ModuleKind::Palladium;
        // Hangar mode: the collect ship switches instead, the sell ship sells whatever palladium
        // it has; on neither hangar, nothing.
        let role = palladium.then(|| crate::game::modules::palladium::role(world, profile, now));
        let aboard = crate::game::modules::palladium::lots(world);
        let lots_aboard = aboard > 0;
        use crate::game::modules::palladium::Role;
        match role {
            Some(Role::Unknown) => return,
            Some(Role::Collect) if lots_aboard => return,
            _ => {}
        }
        let sell_ship = role == Some(Role::Sell) && lots_aboard;
        if palladium && !settings.enabled && hero.cargo_max > 0 && hero.cargo >= hero.cargo_max {
            // The module sells through the Ore Seller only (off: one ship just fills).
            if !self.said_off {
                self.said_off = true;
                tracing::info!("ore seller: off, the palladium cargo is not sold");
            }
            return;
        }
        self.said_off = false;
        if !settings.enabled || now < self.grace_until || hero.cargo_max <= 0 || !world.ores_known {
            return;
        }
        // Auto Lab first takes the lab ore aboard, which may free the room.
        if world.lab_busy {
            return;
        }
        let level = if palladium {
            profile.palladium.sell_at_cargo_percent
        } else {
            settings.sell_at_cargo_percent
        };
        let (max, used, at) = (
            f64::from(hero.cargo_max),
            f64::from(hero.cargo),
            threshold(level),
        );
        if used / max < at && !sell_ship {
            self.said_short = false;
            return;
        }
        let amount = |o: &SellOre| world.ores.get(&o.id()).copied().unwrap_or(0);
        // The cargo, with palladium and the module, as found not worth the trip.
        let cargo = signature(world);
        let held = cargo + 7 * i64::from(palladium);
        if self.held == Some(held) && !sell_ship {
            return;
        }
        let lots = if palladium { aboard } else { 0 };
        let kept = crate::game::tasks::skylab::transported(profile);
        let sellable: i64 = (settings.ores.iter())
            .filter(|o| !kept.contains(&o.id()))
            .map(amount)
            .sum::<i64>()
            + lots;
        if used - sellable as f64 >= at * max && !sell_ship {
            if !self.said_short {
                self.said_short = true;
                tracing::info!(
                    "ore seller: cargo {:.0}% full, only {sellable} of it set to sell: not going",
                    used / max * 100.0
                );
            }
            self.held = Some(held);
            return;
        }
        let map = if palladium {
            PIRATE_BASE
        } else {
            sell_map(settings.sell_map, hero.faction)
        };
        tracing::info!(
            "ore seller: cargo {:.0}% full, off to sell on map {map}",
            used / max * 100.0
        );
        self.trip = Some(Trip {
            sell_ship,
            ..Trip::new(map, palladium, cargo, now)
        });
    }

    /// On a trip now.
    pub fn selling(&self) -> bool {
        self.trip.is_some()
    }

    /// A trip to sell one ore for a quest: palladium on 5-2, the rest
    /// at the home base. `false` if one's under way. Asked for, it goes whether the Ore Seller
    /// is on or not (the Urgent quest asks only with it on; the Train Builder's starter quests
    /// on a fresh profile).
    pub fn sell_for_quest(&mut self, world: &World, ore: i32, now: Ms) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        if self.trip.is_some() {
            return false;
        }
        let map = if ore == PALLADIUM {
            PIRATE_BASE
        } else {
            sell_map(SellMap::HomeBase, hero.faction)
        };
        tracing::info!("ore seller: selling ore {ore} for a quest, on map {map}");
        self.trip = Some(Trip {
            only: Some(ore),
            ..Trip::new(map, ore == PALLADIUM, signature(world), now)
        });
        true
    }
}

/// The cargo and every ore in it, palladium too: what a trip should change.
fn signature(world: &World) -> i64 {
    let cargo = world.hero.as_ref().map_or(0, |h| i64::from(h.cargo));
    cargo
        + (world.ores.iter())
            .map(|(&id, &n)| 31 * n * i64::from(id + 1))
            .sum::<i64>()
}

/// The cargo share selling starts at: the Palladium module's (the collect ship's switch, else
/// its trip with the Ore Seller on), else the Ore Seller's when on; none on the sell ship, while
/// the hangar isn't known, or with nothing set to sell.
pub fn sell_level(world: &World, profile: &Profile, now: Ms) -> Option<f64> {
    use crate::game::modules::palladium::{Role, role};
    let on = profile.ore_seller.enabled;
    if profile.module != crate::api::ModuleKind::Palladium {
        return on.then(|| threshold(profile.ore_seller.sell_at_cargo_percent));
    }
    let level = threshold(profile.palladium.sell_at_cargo_percent);
    match role(world, profile, now) {
        Role::Collect => Some(level),
        Role::Single | Role::Other => on.then_some(level),
        Role::Sell | Role::Unknown => None,
    }
}

/// A sell level in percent as a share of the cargo (out of 1 to 100: full).
pub fn threshold(level: u32) -> f64 {
    match fraction(level) {
        t if t > 0.0 && t <= 1.0 => t,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{
        AssetCreateCommand, AssetType, AssetTypeModule, AttributeOreCountUpdateCommand, Message,
        OreCountModule, OreType, OreTypeModule, ShipInitializationCommand,
    };

    fn ores(world: &mut World, list: &[(OreType, i64)]) {
        world.apply(
            &Message::AttributeOreCountUpdateCommand(AttributeOreCountUpdateCommand {
                oreCountList: (list.iter())
                    .map(|&(ore, count)| {
                        Some(Box::new(OreCountModule {
                            oreType: Some(Box::new(OreTypeModule { typeValue: ore })),
                            count,
                        }))
                    })
                    .collect(),
            }),
            0,
        );
    }

    #[test]
    fn a_full_cargo_of_ore_goes_to_the_refinery_and_sells() {
        let mut world = World::default();
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                mapId: 92,
                factionId: 1,
                x: 5000,
                y: 3000,
                // No room left: what's free.
                cargoSpace: 0,
                cargoSpaceMax: 100,
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 4,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::ORE_TRADE_HOME,
                })),
                posX: 5100,
                posY: 3000,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.ore_seller.enabled = true;
        let mut seller = OreSeller::default();
        let mut travel = Travel::new(1);
        let atlas = Atlas::known();
        let mut tick = |world: &World, now: Ms| {
            let mut orders = Orders::default();
            let free = seller.tick(&mut travel, world, &profile, &atlas, now, &mut orders);
            (free, orders)
        };

        // Full, but of other things: no trip, and not again for the same cargo.
        ores(&mut world, &[(OreType::XENOMIT, 100)]);
        assert!(tick(&world, 0).0);

        // Full of ore to sell instead (the other things gone): at the refinery, the trade
        // opens, then a sale per interval.
        world.hero.as_mut().unwrap().cargo = 0;
        ores(
            &mut world,
            &[(OreType::PROMETIUM, 60), (OreType::TERBIUM, 40)],
        );
        let (free, orders) = tick(&world, 100);
        assert!(!free);
        assert_eq!(orders.trade, Some(4));
        let (_, orders) = tick(&world, 900);
        assert_eq!(orders.sell_ore, Some((0, 60)));
        let (_, orders) = tick(&world, 1000);
        assert_eq!(orders.sell_ore, None);
        let (_, orders) = tick(&world, 1700);
        assert_eq!(orders.sell_ore, Some((2, 40)));
        // Sold: a wait, then the ship goes back.
        ores(&mut world, &[]);
        // The cargo empties with the ores, though the server sends no space update.
        assert_eq!(world.hero.as_ref().unwrap().cargo, 0);
        assert!(!tick(&world, 2000).0);
        // The plan gone through an interval after the last sale, then the
        // wait after it.
        assert!(!tick(&world, 2500).0);
        assert!(tick(&world, 2600).0);
    }

    #[test]
    fn waits_for_auto_lab_and_never_sells_what_the_skylab_sends_up() {
        let mut world = on_5_2(&[(OreType::PROMETIUM, 60), (OreType::PROMERIUM, 40)]);
        at(&mut world, 5000);
        let mut profile = Profile::default();
        profile.ore_seller.enabled = true;
        let s = &mut profile.tasks.skylab;
        (s.enabled, s.transport_promerium) = (true, true);
        let (mut seller, mut travel, atlas) =
            (OreSeller::default(), Travel::new(1), Atlas::known());
        let mut tick = |world: &World, now: Ms| {
            let mut orders = Orders::default();
            let free = seller.tick(&mut travel, world, &profile, &atlas, now, &mut orders);
            (free, orders)
        };
        // Auto Lab busy with the cargo: no trip yet.
        world.lab_busy = true;
        assert!(tick(&world, 0).0);
        // Done: off to sell, the Prometium only.
        world.lab_busy = false;
        let (free, orders) = tick(&world, 100);
        assert!(!free);
        assert_eq!(orders.trade, Some(4));
        assert_eq!(tick(&world, 900).1.sell_ore, Some((0, 60)));
        assert_eq!(tick(&world, 1700).1.sell_ore, None);
    }

    /// A hero on 5-2 at 1000/3000, a refinery at 5100/3000, the cargo full of `list`.
    fn on_5_2(list: &[(OreType, i64)]) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 92,
            factionId: 1,
            x: 1000,
            y: 3000,
            speed: 300,
            cargoSpace: 0,
            cargoSpaceMax: 100,
            ..Default::default()
        });
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 4,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::ORE_TRADE_HOME,
                })),
                posX: 5100,
                posY: 3000,
                ..Default::default()
            }),
            0,
        );
        ores(&mut world, list);
        world
    }

    fn at(world: &mut World, x: i32) {
        let hero = world.hero.as_mut().unwrap();
        hero.motion = crate::game::world::Motion::still(x, 3000);
    }

    #[test]
    fn the_dock_timeout_runs_from_the_trade_opened_not_from_the_arrival() {
        let mut world = on_5_2(&[(OreType::PROMETIUM, 60), (OreType::TERBIUM, 40)]);
        let mut profile = Profile::default();
        profile.ore_seller.enabled = true;
        profile.ore_seller.ores = vec![SellOre::Prometium];
        let (mut seller, mut travel, atlas) =
            (OreSeller::default(), Travel::new(1), Atlas::known());
        let mut tick = |world: &World, now: Ms| {
            let mut orders = Orders::default();
            seller.tick(&mut travel, world, &profile, &atlas, now, &mut orders);
            orders
        };
        // Far off on 5-2 for longer than the timeout (a flee, a repair): still on its way.
        assert!(tick(&world, 0).move_to.is_some());
        assert!(tick(&world, 120_000).move_to.is_some());
        // There: the trade, and the timeout from then.
        at(&mut world, 5000);
        assert_eq!(tick(&world, 121_000).trade, Some(4));
        assert_eq!(tick(&world, 122_000).sell_ore, Some((0, 60)));
    }

    #[test]
    fn an_ore_that_does_not_sell_is_passed_over_in_the_same_tick() {
        // Prometium set to sell but none aboard; terbium the next.
        let mut world = on_5_2(&[(OreType::TERBIUM, 100)]);
        at(&mut world, 5000);
        let mut profile = Profile::default();
        profile.ore_seller.enabled = true;
        profile.ore_seller.ores = vec![SellOre::Prometium, SellOre::Terbium];
        let (mut seller, mut travel, atlas) =
            (OreSeller::default(), Travel::new(1), Atlas::known());
        let mut orders = Orders::default();
        seller.tick(&mut travel, &world, &profile, &atlas, 0, &mut orders);
        assert_eq!(orders.trade, Some(4));
        // The plan holds terbium only (none of the rest aboard), sold at the first interval.
        let mut orders = Orders::default();
        seller.tick(&mut travel, &world, &profile, &atlas, 800, &mut orders);
        assert_eq!(orders.sell_ore, Some((2, 100)));
        // Moving at the refinery: stopped before the trade.
        let mut seller = OreSeller::default();
        let hero = world.hero.as_mut().unwrap();
        hero.motion = crate::game::world::Motion {
            from: (5000, 3000),
            to: (5050, 3000),
            start: 0,
            duration: 300,
        };
        let mut orders = Orders::default();
        seller.tick(&mut travel, &world, &profile, &atlas, 0, &mut orders);
        assert_eq!((orders.stop, orders.trade), (true, None));
    }

    #[test]
    fn the_sell_ship_back_with_palladium_aboard_tries_again_in_a_minute() {
        let mut world = on_5_2(&[(OreType::PALLADIUM, 30)]);
        at(&mut world, 5000);
        world.hangar = Some(2);
        world.hangars = vec![(1, String::new()), (2, String::new())];
        let mut profile = Profile {
            module: crate::api::ModuleKind::Palladium,
            ..Profile::default()
        };
        profile.ore_seller.enabled = true;
        profile.palladium.sell_hangars = vec![2];
        profile.palladium.collect_hangars = vec![1];
        let (mut seller, mut travel, atlas) =
            (OreSeller::default(), Travel::new(1), Atlas::known());
        let mut tick = |world: &World, now: Ms| {
            let mut orders = Orders::default();
            let free = seller.tick(&mut travel, world, &profile, &atlas, now, &mut orders);
            (free, orders)
        };
        let mut start = 0;
        for round in 0..3 {
            // Docked, the exchange refused: the palladium stays.
            assert_eq!(tick(&world, start).1.trade, Some(4), "round {round}");
            assert_eq!(tick(&world, start + 1000).1.legacy, ["XCP|30"]);
            assert!(!tick(&world, start + 2000).0);
            assert!(tick(&world, start + 3000).0);
            // Not again before the minute is up; after the third, ten minutes.
            let wait = if round == 2 { 600_000 } else { 60_000 };
            assert!(tick(&world, start + 3000 + wait - 1000).1.trade.is_none());
            start += 3000 + wait;
        }
        assert_eq!(tick(&world, start).1.trade, Some(4));
    }

    #[test]
    fn the_palladium_module_exchanges_palladium_in_lots_on_5_2() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 92,
            factionId: 1,
            x: 5000,
            y: 3000,
            cargoSpace: 0,
            cargoSpaceMax: 100,
            ..Default::default()
        });
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 4,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::ORE_TRADE_HOME,
                })),
                posX: 5100,
                posY: 3000,
                ..Default::default()
            }),
            0,
        );
        // The Ore Seller off: one ship that just fills up.
        let mut profile = Profile {
            module: crate::api::ModuleKind::Palladium,
            ..Profile::default()
        };
        let mut seller = OreSeller::default();
        let mut travel = Travel::new(1);
        let atlas = Atlas::known();
        let mut tick = |world: &World, profile: &Profile, now: Ms| {
            let mut orders = Orders::default();
            seller.tick(&mut travel, world, profile, &atlas, now, &mut orders);
            orders
        };
        ores(&mut world, &[(OreType::PALLADIUM, 100)]);
        assert_eq!(tick(&world, &profile, 100).trade, None);
        // On: the module's level and 5-2, whatever the Ore Seller's own.
        profile.ore_seller.enabled = true;
        assert_eq!(tick(&world, &profile, 200).trade, Some(4));
        assert_eq!(tick(&world, &profile, 1000).legacy, ["XCP|90"]);
    }

    #[test]
    fn sell_maps() {
        assert_eq!(sell_map(SellMap::HomeBase, 2), 5);
        assert_eq!(sell_map(SellMap::OutpostBase, 3), 28);
        assert_eq!(sell_map(SellMap::PirateBase, 1), 92);
    }
}
