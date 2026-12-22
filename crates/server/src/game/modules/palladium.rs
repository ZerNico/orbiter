//! The Palladium module. One ship: Kill & Collect, and the Ore Seller takes the palladium to 5-2.
//! With a sell and a collect hangar set (hangar mode), each ship does its own job:
//! - the collect ship farms on 5-3 and, full of palladium, switches to the sell ship;
//! - the sell ship has the Ore Seller sell on 5-2, then switches back to the collect ship from
//!   the 5-2 base or where it is.
//!
//! A switch is the fleet's (log out, switch over the web, log back in). Until the active hangar
//! is known, the module holds; on a third ship it's one ship's way, with no switch.

use super::KillCollect;
use crate::api::Profile;
use crate::game::behaviours::ore_seller::threshold;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{Nearest, distance};
use crate::game::pathfinder::obstacles;
use crate::game::world::{Ms, World, due};

/// 5-2, where palladium is sold, and 5-3, where it's collected.
pub const SELL_MAP: u32 = 92;
pub const COLLECT_MAP: u32 = 93;
/// Palladium's `OreType`, and the lot it's sold in.
const PALLADIUM: i32 = 8;
const LOT: i64 = 15;
/// A switch asked for again at most this often.
const ASK_GAP: Ms = 30_000;
/// Near a portal this much counts as at it.
const AT_PORTAL: f64 = 150.0;

/// The cargo known this long before the sell ship judges it.
const SETTLE: Ms = 5000;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Role {
    /// No hangar mode: one ship does it all.
    Single,
    Collect,
    Sell,
    /// Hangar mode, on a third ship: one ship's way, no switch.
    Other,
    /// Hangar mode, the active hangar not known yet.
    Unknown,
}

/// This account's sell and collect hangars: of those set, the ones it has.
pub fn hangars(world: &World, profile: &Profile) -> Option<(i64, i64)> {
    let p = &profile.palladium;
    let mine = |list: &[i32]| {
        (list.iter().map(|&h| i64::from(h)))
            .find(|h| *h > 0 && world.hangars.iter().any(|(id, _)| id == h))
    };
    let (sell, collect) = (mine(&p.sell_hangars)?, mine(&p.collect_hangars)?);
    (sell != collect).then_some((sell, collect))
}

/// The ship's job: by the active hangar, in hangar mode (both set, and not the same); one ship
/// the way of it after a failed switch, until it may be asked again.
pub fn role(world: &World, profile: &Profile, now: Ms) -> Role {
    let Some((sell, collect)) = hangars(world, profile) else {
        return Role::Single;
    };
    if world.hangar_blocked_until.is_some_and(|until| now < until) {
        return Role::Single;
    }
    match world.hangar {
        Some(h) if h == collect => Role::Collect,
        Some(h) if h == sell => Role::Sell,
        Some(h) if h > 0 => Role::Other,
        _ => Role::Unknown,
    }
}

/// Whole lots of palladium in the cargo.
pub fn lots(world: &World) -> i64 {
    world.ores.get(&PALLADIUM).copied().unwrap_or(0) / LOT * LOT
}

/// Whether [`lots`] can be judged: the ores are known, or the cargo holds less than a lot of
/// anything (the server needn't send the ores on a connection where none changes).
fn lots_known(world: &World) -> bool {
    world.ores_known
        || (world.hero.as_ref()).is_some_and(|h| h.cargo_max > 0 && i64::from(h.cargo) < LOT)
}

/// The sell ship docked with nothing to sell (revived at a base after a death): it switches back
/// from there, not flown to 5-2 first.
fn docked_empty(world: &World) -> bool {
    world.equip_ready && lots_known(world) && lots(world) == 0
}

/// Where travel takes the ship: the collect ship to 5-3, the sell ship to 5-2 (to log out in its
/// base, if so set, unless [`docked_empty`]), else the working map.
pub fn travel_target(world: &World, profile: &Profile, now: Ms) -> Option<u32> {
    match role(world, profile, now) {
        Role::Collect => Some(COLLECT_MAP),
        Role::Sell
            if lots(world) > 0
                || (profile.palladium.sell_ship_logout_in_base && !docked_empty(world)) =>
        {
            Some(SELL_MAP)
        }
        Role::Sell | Role::Unknown => None,
        Role::Single | Role::Other => profile.working_map,
    }
}

/// The cargo at the module's sell level.
fn full(world: &World, profile: &Profile) -> bool {
    let at = threshold(profile.palladium.sell_at_cargo_percent);
    world.ores_known
        && (world.hero.as_ref())
            .is_some_and(|h| h.cargo_max > 0 && f64::from(h.cargo) >= at * f64::from(h.cargo_max))
}

/// Where the full collect ship logs out on 5-3.
struct Spot {
    at: (i32, i32),
    /// It's there.
    reached: bool,
    /// In the preferred zone, not at a portal.
    zone: bool,
}

/// The logout spot: in the preferred zone (the nearest cell), else at the nearest portal; none
/// known, none.
fn logout_spot(world: &World, profile: &Profile, now: Ms) -> Option<Spot> {
    let here = world.hero_at(now)?;
    let size = world.size();
    let near = |a: (i32, i32)| distance(here, a);
    if let Some(zone) = profile
        .preferred
        .get(&COLLECT_MAP)
        .filter(|z| !z.is_empty())
    {
        let reached = zone.contains(here, size);
        let at = if reached {
            here
        } else {
            (zone.cells())
                .map(|cell| zone.inner_point(cell, (0.5, 0.5), size))
                .nearest(here, |&p| p)?
        };
        return Some(Spot {
            at,
            reached,
            zone: true,
        });
    }
    let at = world.nearest_portal(here)?;
    Some(Spot {
        at,
        reached: near(at) <= AT_PORTAL,
        zone: false,
    })
}

pub struct Palladium {
    farm: KillCollect,
    asked_at: Option<Ms>,
    said: Option<Role>,
    /// Since when the palladium aboard is known on this connection ([`lots_known`]).
    cargo_since: Option<Ms>,
    /// The way to the logout spot said.
    said_spot: bool,
    /// Why the sell ship isn't switching back yet, said once each.
    waiting: Option<&'static str>,
}

impl Palladium {
    pub fn new(seed: u64) -> Self {
        Self {
            farm: KillCollect::new(seed),
            asked_at: None,
            said: None,
            cargo_since: None,
            said_spot: false,
            waiting: None,
        }
    }

    /// The sell ship holds for `why` (none: it doesn't); each new reason said once.
    fn wait(&mut self, why: Option<&'static str>) {
        if why.is_some() && why != self.waiting {
            tracing::info!("palladium: sell ship waiting: {}", why.unwrap_or_default());
        }
        self.waiting = why;
    }

    /// To the ship in hangar `to`; `safety`: flown to safety before logging out, else logged out
    /// where it stands.
    fn switch(&mut self, to: i64, safety: bool, why: &str, now: Ms, orders: &mut Orders) {
        if !due(self.asked_at, ASK_GAP, now) {
            return;
        }
        self.asked_at = Some(now);
        tracing::info!("palladium: {why}: switching to hangar {to}");
        orders.hangar = Some((to, safety));
    }

    /// An NPC firing at the hero fought off first, with `hold`; `true` while one is.
    fn hold_for_attacker(
        &mut self,
        hold: bool,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if hold
            && (self.farm).fight_attacker(world, profile, &obstacles(world, profile), now, orders)
        {
            return true;
        }
        self.farm.release_attacker();
        false
    }
}

impl Module for Palladium {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let p = &profile.palladium;
        let role = role(world, profile, now);
        if role != Role::Sell {
            self.waiting = None;
        }
        if lots_known(world) {
            self.cargo_since.get_or_insert(now);
        }
        let Some((sell, collect)) = hangars(world, profile) else {
            self.farm.tick(world, profile, now, orders);
            return;
        };
        if self.said != Some(role) {
            self.said = Some(role);
            match role {
                Role::Unknown => tracing::info!("palladium: waiting for the hangar list"),
                Role::Other => tracing::info!(
                    "palladium: on neither configured hangar: selling by flying, no switch"
                ),
                _ => {}
            }
        }
        match role {
            Role::Single | Role::Other => self.farm.tick(world, profile, now, orders),
            Role::Unknown => {}
            Role::Collect => {
                // Full of palladium: the sell ship's turn; full of other things: one ship's
                // way (the Ore Seller), until there's palladium to switch for. Auto Lab first
                // takes the lab ore aboard (a while at most): collecting goes on meanwhile.
                if full(world, profile) && lots(world) > 0 && !world.lab_busy {
                    // Not in the open: first rid of an attacker, then to the logout spot (the
                    // preferred zone on 5-3, else its nearest portal).
                    if world.map_id != Some(COLLECT_MAP) {
                        return;
                    }
                    let spot = logout_spot(world, profile, now);
                    // Fought off only alive, out of a peace area, bound for the zone: at a portal
                    // the ship gets away through it.
                    let in_peace = world.hero.as_ref().is_some_and(|h| h.in_peace_area);
                    let hold =
                        world.death.is_none() && !in_peace && spot.as_ref().is_some_and(|s| s.zone);
                    if self.hold_for_attacker(hold, world, profile, now, orders) {
                        return;
                    }
                    match spot {
                        // Logged out at the spot reached, no flight to safety.
                        Some(Spot { reached: true, .. }) => {
                            self.switch(sell, false, "collect ship full", now, orders);
                        }
                        Some(Spot { at: spot, .. }) => {
                            if !self.said_spot {
                                self.said_spot = true;
                                tracing::info!(
                                    "palladium: collect ship full: to its logout spot ({}, {})",
                                    spot.0,
                                    spot.1
                                );
                            }
                            orders.move_to = Some(spot);
                        }
                        None => {
                            if !self.said_spot {
                                self.said_spot = true;
                                tracing::info!(
                                    "palladium: collect ship full, but 5-3 shows no preferred zone and no portal yet: holding rather than logging out in the open"
                                );
                            }
                        }
                    }
                } else if world.map_id == Some(COLLECT_MAP) || !full(world, profile) {
                    self.farm.tick(world, profile, now, orders);
                }
            }
            Role::Sell => {
                // The Ore Seller sells what there is; nothing left, back to the collect ship
                // (from the 5-2 base, if so set: the logout flies there; docked at another base
                // with nothing aboard, from there).
                let there = !p.sell_ship_logout_in_base
                    || world.map_id == Some(SELL_MAP)
                    || docked_empty(world);
                let settled = self.cargo_since.is_some_and(|at| now >= at + SETTLE);
                // Docked counts as a peace area: the 5-2 pirate base isn't one, and fighting a
                // pirate there undocked the sell ship and kept it from ever switching back.
                let in_peace =
                    world.equip_ready || world.hero.as_ref().is_some_and(|h| h.in_peace_area);
                // The cargo settling is a moment's wait, not said.
                let why = if !there {
                    Some("not on 5-2 yet")
                } else if lots(world) > 0 {
                    Some("palladium aboard, for the Ore Seller")
                } else if !lots_known(world) {
                    Some("no ore count from the server yet")
                } else if !settled {
                    None
                } else if self.hold_for_attacker(!in_peace, world, profile, now, orders) {
                    // An attacker fought off before logging out, out of a peace area.
                    Some("fighting off an attacker")
                } else {
                    // Into the 5-2 base first if so set, else where it stands.
                    let safety = p.sell_ship_logout_in_base;
                    self.switch(collect, safety, "sell ship done", now, orders);
                    None
                };
                self.wait(why);
            }
        }
    }

    /// No other hour or rotation target while on the sell ship, or once the full collect ship is to
    /// switch to it: the ship would be left on the sell hangar.
    fn holds_switch(&self, world: &World, profile: &Profile, now: Ms) -> Option<String> {
        match role(world, profile, now) {
            Role::Sell => {
                Some("Palladium is on the sell ship - waiting for the switch back".into())
            }
            Role::Collect if full(world, profile) && lots(world) > 0 => {
                Some("Palladium is switching to the sell ship".into())
            }
            _ => None,
        }
    }

    /// What the sell ship waits for, if anything.
    fn status(&self, _: &Profile) -> Option<String> {
        self.waiting.map(|why| format!("Sell ship waiting: {why}"))
    }

    fn joined(&mut self) {
        self.asked_at = None;
        self.cargo_since = None;
        self.said_spot = false;
        self.waiting = None;
        self.farm.release_attacker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::bot::LabOrder;
    use crate::game::testing::{orders_of, spawn, with_hero};
    use orbiter_protocol::{
        AttackLaserRunCommand, AttributeOreCountUpdateCommand, Message, OreCountModule, OreType,
        OreTypeModule, ShipCreateCommand, ShipInitializationCommand,
    };

    fn world(map: i32, palladium: i64, hangar: i64) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            mapId: map,
            factionId: 1,
            cargoSpace: 0,
            cargoSpaceMax: 100,
            ..Default::default()
        });
        world.apply(
            &Message::AttributeOreCountUpdateCommand(AttributeOreCountUpdateCommand {
                oreCountList: vec![Some(Box::new(OreCountModule {
                    oreType: Some(Box::new(OreTypeModule {
                        typeValue: OreType::PALLADIUM,
                    })),
                    count: palladium,
                }))],
            }),
            0,
        );
        world.hangar = Some(hangar);
        world.hangars = [1, 2, 3].map(|h| (h, String::new())).into();
        world
    }

    fn profile() -> Profile {
        let mut profile = Profile {
            module: crate::api::ModuleKind::Palladium,
            ..Profile::default()
        };
        profile.palladium.sell_hangars = vec![2, 77];
        profile.palladium.collect_hangars = vec![1];
        profile
    }

    #[test]
    fn the_collect_ship_full_switches_to_the_sell_ship_and_back() {
        let profile = profile();
        let mut module = Palladium::new(1);
        let tick = |module: &mut Palladium, world: &World, now| {
            let mut orders = Orders::default();
            module.tick(world, &profile, now, &mut orders);
            orders.hangar.map(|(h, _)| h)
        };
        // Collecting on 5-3: not full, farming.
        let w = world(93, 30, 1);
        assert_eq!(role(&w, &profile, 0), Role::Collect);
        assert_eq!(travel_target(&w, &profile, 0), Some(COLLECT_MAP));
        // Full of palladium, but no safe spot known on 5-3: holding, not logging out in the open.
        let mut w = world(93, 100, 1);
        assert_eq!(tick(&mut module, &w, 500), None);
        // A portal far off: flying there first.
        let portal = |x| crate::game::world::Portal { x, y: 0, design: 1 };
        w.portals.insert(1, portal(5000));
        let mut orders = Orders::default();
        module.tick(&w, &profile, 600, &mut orders);
        assert_eq!((orders.hangar, orders.move_to), (None, Some((5000, 0))));
        // At it: to the sell ship (this account's: 2, not 77).
        w.portals.insert(1, portal(100));
        assert_eq!(tick(&mut module, &w, 1000), Some(2));
        assert_eq!(tick(&mut module, &w, 2000), None);
        // The sell ship with palladium: the Ore Seller's; sold, back, once the cargo settled.
        module.joined();
        let w = world(92, 90, 2);
        assert_eq!(travel_target(&w, &profile, 0), Some(SELL_MAP));
        assert_eq!(tick(&mut module, &w, 40_000), None);
        let w = world(92, 5, 2);
        assert_eq!(tick(&mut module, &w, 42_000), None);
        assert_eq!(tick(&mut module, &w, 46_000), Some(1));
        // A third ship: one ship's way, farming on the working map, no switch.
        let w = world(92, 5, 3);
        assert_eq!(role(&w, &profile, 0), Role::Other);
        assert_eq!(travel_target(&w, &profile, 0), profile.working_map);
        assert_eq!(tick(&mut module, &w, 200_000), None);
        // The active hangar not known yet: holding.
        let mut w = world(92, 5, 3);
        w.hangar = None;
        assert_eq!(role(&w, &profile, 0), Role::Unknown);
        let mut orders = Orders::default();
        module.tick(&w, &profile, 210_000, &mut orders);
        assert_eq!((orders.hangar, orders.move_to), (None, None));
        // A switch failed lately: one ship.
        let mut w = world(93, 100, 1);
        w.hangar_blocked_until = Some(300_000);
        assert_eq!(role(&w, &profile, 250_000), Role::Single);
        assert_eq!(role(&w, &profile, 300_000), Role::Collect);
    }

    /// Live: docked at the 5-2 pirate base (no peace area), a pirate firing at the sell ship
    /// made it undock to fight, and it never switched back.
    #[test]
    fn the_docked_sell_ship_switches_back_though_fired_at() {
        let mut profile = profile();
        profile.npc_killer.npcs.insert(
            "Streuner".into(),
            crate::api::NpcRow {
                kill: true,
                ..Default::default()
            },
        );
        let mut w = world(92, 0, 2);
        w.equip_ready = true;
        fired_at(&mut w, "Streuner");
        let mut module = Palladium::new(1);
        orders_of(&mut module, &w, &profile, 1000);
        let o = orders_of(&mut module, &w, &profile, 7000);
        assert_eq!((o.hangar, module.farm.target()), (Some((1, true)), None));
    }

    /// Live: the sell ship destroyed, revived at the 3-8 base with no repair, flew off to log out
    /// on 5-2 and was destroyed again on the way, over and over.
    #[test]
    fn the_sell_ship_revived_elsewhere_with_nothing_aboard_switches_back_from_its_base() {
        let profile = profile();
        let mut w = world(28, 0, 2);
        let mut module = Palladium::new(1);
        // In space on 3-8: off to 5-2 to log out there.
        assert_eq!(travel_target(&w, &profile, 0), Some(SELL_MAP));
        assert_eq!(orders_of(&mut module, &w, &profile, 1000).hangar, None);
        // Docked: no trip, back to the collect ship from here.
        w.equip_ready = true;
        assert_eq!(travel_target(&w, &profile, 0), None);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 7000).hangar,
            Some((1, true))
        );
        // Palladium aboard: still off to 5-2 to sell it.
        let mut w = world(28, 90, 2);
        w.equip_ready = true;
        assert_eq!(travel_target(&w, &profile, 0), Some(SELL_MAP));
    }

    #[test]
    fn the_sell_ship_without_an_ore_count_switches_back_on_a_cargo_under_a_lot() {
        let profile = profile();
        // Docked on 5-2 after a map change or a login: 12 in the cargo, and the server sent no
        // ore count on this connection.
        let mut w = with_hero(ShipInitializationCommand {
            userId: 7,
            mapId: 92,
            factionId: 1,
            cargoSpace: 4988,
            cargoSpaceMax: 5000,
            ..Default::default()
        });
        w.hangar = Some(2);
        w.hangars = [1, 2].map(|h| (h, String::new())).into();
        w.hero.as_mut().unwrap().in_peace_area = true;
        assert!(!w.ores_known);
        let mut module = Palladium::new(1);
        assert_eq!(orders_of(&mut module, &w, &profile, 1000).hangar, None);
        assert_eq!(module.status(&profile), None);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 6000).hangar,
            Some((1, true))
        );
        // A lot's worth or more of something unknown: held, and the reason shown.
        w.hero.as_mut().unwrap().cargo = 300;
        let mut module = Palladium::new(1);
        assert_eq!(orders_of(&mut module, &w, &profile, 60_000).hangar, None);
        assert_eq!(
            module.status(&profile).as_deref(),
            Some("Sell ship waiting: no ore count from the server yet")
        );
    }

    #[test]
    fn the_sell_trip_holds_the_schedule_and_the_rotation() {
        let profile = profile();
        let module = Palladium::new(1);
        let holds = |w: &World| module.holds_switch(w, &profile, 0);
        // Less than a lot of palladium: collecting on.
        assert_eq!(holds(&world(93, 10, 1)), None);
        assert_eq!(
            holds(&world(93, 100, 1)).as_deref(),
            Some("Palladium is switching to the sell ship")
        );
        assert_eq!(
            holds(&world(92, 0, 2)).as_deref(),
            Some("Palladium is on the sell ship - waiting for the switch back")
        );
        // One ship (no hangar mode): nothing to hold.
        let mut single = world(93, 100, 1);
        single.hangars = vec![(1, String::new())];
        assert_eq!(holds(&single), None);
    }

    /// NPC 9, `name`, at 300/0 firing at the hero.
    fn fired_at(world: &mut World, name: &str) {
        spawn(
            world,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                userName: name.into(),
                x: 300,
                y: 0,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 9,
                targetId: 7,
                ..Default::default()
            }),
            0,
        );
    }

    #[test]
    fn the_full_collect_ship_fights_off_an_attacker_only_bound_for_the_zone_then_logs_out_there() {
        let mut profile = profile();
        let mut zone = crate::api::ZoneGrid::new(10);
        zone.paint((5, 5), (5, 5), true);
        profile.preferred.insert(COLLECT_MAP, zone);
        let mut w = world(93, 100, 1);
        // An NPC not in the table to kill: no fight, on to the zone.
        fired_at(&mut w, "Streuner");
        let mut module = Palladium::new(1);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert!(o.move_to.is_some());
        assert_eq!(module.farm.target(), None);
        // One to kill: fought off first, no switch.
        profile.npc_killer.npcs.insert(
            "Streuner".into(),
            crate::api::NpcRow {
                kill: true,
                ..Default::default()
            },
        );
        let o = orders_of(&mut module, &w, &profile, 2000);
        assert_eq!((o.hangar, module.farm.target()), (None, Some(9)));
        // In a peace area: none fought.
        w.hero.as_mut().unwrap().in_peace_area = true;
        let mut module = Palladium::new(1);
        orders_of(&mut module, &w, &profile, 3000);
        assert_eq!(module.farm.target(), None);
        // In the zone: logged out there, no flight to safety.
        w.hero.as_mut().unwrap().in_peace_area = false;
        w.ships.clear();
        let size = w.size();
        w.hero.as_mut().unwrap().motion =
            crate::game::world::Motion::still(size.0 * 11 / 20, size.1 * 11 / 20);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 4000).hangar,
            Some((2, false))
        );
    }

    #[test]
    fn bound_for_a_portal_the_collect_ship_fights_nothing_and_the_sell_ship_logs_out_as_set() {
        let mut profile = profile();
        profile.npc_killer.npcs.insert(
            "Streuner".into(),
            crate::api::NpcRow {
                kill: true,
                ..Default::default()
            },
        );
        // Full, a portal at hand, fired at: switched all the same, where it stands.
        let mut w = world(93, 100, 1);
        w.portals.insert(
            1,
            crate::game::world::Portal {
                x: 100,
                y: 0,
                design: 1,
            },
        );
        fired_at(&mut w, "Streuner");
        let mut module = Palladium::new(1);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 1000).hangar,
            Some((2, false))
        );
        // The sell ship done on 5-2: fired at, fought off first; then into the base to log out.
        let mut w = world(92, 5, 2);
        fired_at(&mut w, "Streuner");
        let mut module = Palladium::new(1);
        orders_of(&mut module, &w, &profile, 0);
        let o = orders_of(&mut module, &w, &profile, 6000);
        assert_eq!((o.hangar, module.farm.target()), (None, Some(9)));
        w.ships.clear();
        assert_eq!(
            orders_of(&mut module, &w, &profile, 7000).hangar,
            Some((1, true))
        );
        // Logout in base off: where it stands.
        profile.palladium.sell_ship_logout_in_base = false;
        let mut module = Palladium::new(1);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 6000).hangar,
            Some((1, false))
        );
    }

    #[test]
    fn the_full_collect_ship_lets_auto_lab_take_its_lab_ore_before_switching() {
        use crate::game::behaviours::auto_lab::AutoLab;
        let mut profile = profile();
        let lab = &mut profile.behaviours.auto_lab;
        (lab.enabled, lab.speed) = (true, crate::api::LabOre::Promerium);
        // Full: 60 palladium and 40 Promerium, at a portal.
        let mut w = world(93, 60, 1);
        w.ores.insert(6, 40);
        w.lab = [None, None, Some((6, 0)), None];
        w.lab_reports = 1;
        w.portals.insert(
            1,
            crate::game::world::Portal {
                x: 100,
                y: 0,
                design: 1,
            },
        );
        let mut lab = AutoLab::default();
        let mut module = Palladium::new(1);
        let mut tick = |w: &mut World, profile: &Profile, now| {
            let mut orders = Orders::default();
            lab.tick(w, profile, now, &mut orders);
            w.lab_busy = lab.busy(profile, now);
            module.tick(w, profile, now, &mut orders);
            (orders.lab, orders.hangar.map(|(h, _)| h))
        };
        // The Promerium goes into the speed slot; no switch, collecting goes on.
        let applied = Some(LabOrder::TopUp {
            slot: 2,
            ore: 6,
            units: 40,
        });
        assert_eq!(tick(&mut w, &profile, 1000), (applied, None));
        assert_eq!(tick(&mut w, &profile, 2000), (None, None));
        // Taken: room again, still collecting.
        w.ores.insert(6, 0);
        w.hero.as_mut().unwrap().cargo = 60;
        assert_eq!(tick(&mut w, &profile, 3000), (None, None));
        // Full of palladium: nothing for the lab, the switch.
        w.ores.insert(8, 100);
        w.hero.as_mut().unwrap().cargo = 100;
        assert_eq!(tick(&mut w, &profile, 4000).1, Some(2));
        // Auto Lab off: the Promerium aboard changes nothing, the switch.
        profile.behaviours.auto_lab.enabled = false;
        let mut w = world(93, 60, 1);
        w.ores.insert(6, 40);
        w.portals.insert(
            1,
            crate::game::world::Portal {
                x: 100,
                y: 0,
                design: 1,
            },
        );
        let mut module = Palladium::new(1);
        let mut lab = AutoLab::default();
        let mut orders = Orders::default();
        lab.tick(&w, &profile, 1000, &mut orders);
        w.lab_busy = lab.busy(&profile, 1000);
        module.tick(&w, &profile, 1000, &mut orders);
        assert_eq!((orders.lab, orders.hangar.map(|(h, _)| h)), (None, Some(2)));
    }
}
