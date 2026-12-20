//! The P.E.T., run every tick while the bot runs: launched, put away, repaired when destroyed,
//! fuel bought, and the chosen gear selected. Pure, like the module: the world and the time in,
//! orders out.

use crate::api::{HpLinkMode, HpLinkSkip, Profile, ShipKind};
use crate::game::bot::Orders;
use crate::game::geometry::distance;
use crate::game::world::effect;
use crate::game::world::{Ms, World, due};
use gear::{
    COMBO_GUARD, COMBO_REPAIR, COMBO_REPAIR_COOLDOWN, ENEMY_LOCATOR, GUARD, HP_LINK,
    HP_LINK_COOLDOWN, PASSIVE, REPAIR,
};

/// The P.E.T.'s gears by id.
pub mod gear {
    pub const PASSIVE: i16 = 1;
    pub const GUARD: i16 = 2;
    pub const LOOTER: i16 = 4;
    pub const ENEMY_LOCATOR: i16 = 6;
    /// The Pet Gear Manager's: REPAIR, COMBO_SHIP_REPAIR, HP_LINK.
    pub const REPAIR: i16 = 9;
    pub const COMBO_REPAIR: i16 = 11;
    pub const COMBO_GUARD: i16 = 12;
    pub const HP_LINK: i16 = 16;
    pub const BEACON_COMBAT: i16 = 18;
    /// The cooldown ids of COMBO_SHIP_REPAIR, HP_LINK and BEACON_COMBAT.
    pub const COMBO_REPAIR_COOLDOWN: i16 = 6;
    pub const HP_LINK_COOLDOWN: i16 = 9;
    pub const BEACON_COMBAT_COOLDOWN: i16 = 11;

    /// Each gear as an action names it, ids from 1.
    const NAMES: [&str; 20] = [
        "passive",
        "guard",
        "destroyer",
        "looter",
        "resource",
        "enemy_locator",
        "resource_locator",
        "trader",
        "repair",
        "kamikaze",
        "combo_repair",
        "combo_guard",
        "destroyer_2",
        "sacrificial",
        "pet_target",
        "hp_link",
        "mega_mine",
        "beacon_combat",
        "beacon_hp",
        "heat_release",
    ];

    /// A gear by its name in an action, like `combo_repair`.
    pub fn named(name: &str) -> Option<i16> {
        let index = NAMES.iter().position(|&g| g == name)?;
        i16::try_from(index + 1).ok()
    }
}

/// Launching and putting away at most this often, launching this many
/// times at most until it's out…
const TOGGLE_GAP: Ms = 3000;
const MAX_LAUNCHES: u32 = 10;
/// …repairing, buying fuel, a gear.
const REPAIR_GAP: Ms = 5000;
const FUEL_GAP: Ms = 10_000;
const GEAR_GAP: Ms = 1500;
/// The Enemy Locator's list of what it finds awaited this long once the gears are known.
const TARGETS_WAIT: Ms = 20_000;
/// An NPC the locator couldn't find (no gear, not on its list): tried again after this long.
const UNLOCATABLE_FOR: Ms = 600_000;
/// No gears known this long, it's put away and launched again for the server to send them, this
/// many times at most.
const GEARS_MISSING: Ms = 5000;
const MAX_GEAR_CYCLES: u32 = 3;
/// How long a choice of the Pet Gear Manager holds.
const OVERRIDE_HOLDS: Ms = 6000;
/// HP-Link fired at most this often (the server's cooldown arrives late), and no other gear
/// for this long once it's on.
const HP_LINK_GAP: Ms = 10_000;
const HP_LINK_LOCK: Ms = 20_000;
/// Combo Repair waits this long after the ship was last fired at.
const COMBO_AFTER_FIRE: Ms = 5000;

/// What to ask of the P.E.T.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetOrder {
    Launch,
    PutAway,
    Repair,
    BuyFuel,
    Gear(i16),
    /// The Enemy Locator on, finding this NPC (its id).
    Locate(i16),
}

#[derive(Default)]
pub struct PetKeeper {
    toggled_at: Option<Ms>,
    launches: u32,
    repaired_at: Option<Ms>,
    fuel_at: Option<Ms>,
    gear_at: Option<Ms>,
    /// The gear asked for last (taken as on until the server says otherwise).
    gear: Option<i16>,
    missing_since: Option<Ms>,
    cycles: u32,
    was_active: bool,
    /// The Pet Gear Manager's choice, until when; HP-Link fired, and on since.
    chosen: Option<(i16, Ms)>,
    linked_at: Option<Ms>,
    link_since: Option<Ms>,
    /// When an NPC or a player was last seen firing at the ship.
    shot_at: Option<Ms>,
    /// The gear the module wants on now, over the page's and the manager's (VoT's looter).
    pub held: Option<i16>,
    /// The module wants it put away now (a gate module outside its gate).
    pub away: bool,
    /// Kept out whatever the page says (the PvP Helper).
    pub out: bool,
    /// An NPC (its id) to find with the Enemy Locator, the module's; read ahead of each tick.
    pub locate: Option<i32>,
    /// The NPC the locator was set to; those it can't find (no gear, not on its list), and
    /// since when its list is awaited.
    locating: Option<i32>,
    /// By map (the locator lists only that map's NPCs), until when: tried again after that, the
    /// gear fitted meanwhile or the list changed.
    unlocatable: std::collections::BTreeMap<(u32, i32), Ms>,
    targets_since: Option<Ms>,
    /// The module has it out (true) or in (false), whatever the page says (Fiesta in its gate,
    /// Plutus outside the open gauntlet).
    pub enabled: Option<bool>,
}

impl PetKeeper {
    /// One tick.
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let pet = &world.pet;
        // The Palladium module has the P.E.T. out or not, on its gear.
        let palladium = profile.module == crate::api::ModuleKind::Palladium;
        let settings = &profile.pet;
        let map = world.map_id.unwrap_or(0);
        let locate = (self.locate).filter(|&t| {
            self.unlocatable
                .get(&(map, t))
                .is_none_or(|&until| now >= until)
        });
        let (enabled, gear) = if locate.is_some() && !self.away {
            (true, ENEMY_LOCATOR)
        } else if self.away || self.enabled.is_some() {
            (self.enabled == Some(true) && !self.away, settings.gear)
        } else if palladium {
            (profile.palladium.use_pet, profile.palladium.pet_gear)
        } else {
            (settings.enabled || self.out, settings.gear)
        };
        if !pet.has_pet {
            return;
        }
        if pet.active && !self.was_active {
            self.launches = 0;
        }
        if !pet.active {
            self.gear = None;
            self.locating = None;
        }
        self.was_active = pet.active;
        let since = |at: Option<Ms>| at.map_or(Ms::MAX, |at| now.saturating_sub(at));
        // Launch.
        if enabled && !pet.active && pet.repaired && pet.has_fuel {
            if self.launches < MAX_LAUNCHES && since(self.toggled_at) > TOGGLE_GAP {
                self.toggled_at = Some(now);
                self.launches += 1;
                orders.pet.push(PetOrder::Launch);
            }
            return;
        }
        // Put away, passive first.
        if !enabled && pet.active {
            if since(self.toggled_at) > TOGGLE_GAP {
                self.toggled_at = Some(now);
                if self.current(world) != Some(PASSIVE) {
                    orders.pet.push(PetOrder::Gear(PASSIVE));
                }
                orders.pet.push(PetOrder::PutAway);
            }
            return;
        }
        if enabled && settings.repair && !pet.repaired && !pet.active {
            if since(self.repaired_at) > REPAIR_GAP {
                self.repaired_at = Some(now);
                orders.pet.push(PetOrder::Repair);
            }
            return;
        }
        if enabled && settings.buy_fuel && !pet.has_fuel {
            if since(self.fuel_at) > FUEL_GAP {
                self.fuel_at = Some(now);
                orders.pet.push(PetOrder::BuyFuel);
            }
            return;
        }
        if !pet.active {
            return;
        }
        // No gears known yet: in and out again, so the server sends them.
        if pet.gears.is_empty() {
            if self.cycles >= MAX_GEAR_CYCLES {
                return;
            }
            let missing = *self.missing_since.get_or_insert(now);
            if now >= missing + GEARS_MISSING && since(self.toggled_at) > TOGGLE_GAP {
                self.toggled_at = Some(now);
                if self.current(world) != Some(PASSIVE) {
                    self.gear = Some(PASSIVE);
                    orders.pet.push(PetOrder::Gear(PASSIVE));
                } else {
                    self.missing_since = None;
                    self.cycles += 1;
                    orders.pet.push(PetOrder::PutAway);
                }
            }
            return;
        }
        self.missing_since = None;
        if let Some(target) = locate {
            self.locate_tick(world, target, now, orders);
            return;
        }
        self.targets_since = None;
        // HP-Link on: nothing replaces it for a while.
        let me = world.hero_id().unwrap_or(0);
        let linked = [me, pet.id].iter().any(|id| {
            world
                .effects
                .get(id)
                .is_some_and(|on| on.contains(&effect::HP_LINK))
        });
        if !linked {
            self.link_since = None;
        } else if now < *self.link_since.get_or_insert(now) + HP_LINK_LOCK {
            return;
        }
        if let Some(gear) = self.manage(world, profile, linked, now) {
            self.chosen = Some((gear, now + OVERRIDE_HOLDS));
        }
        // The gear: the manager's for a while, else the page's; owned (Passive and Guard
        // always), usable, not too soon.
        let want = self.held.unwrap_or_else(|| {
            (self.chosen)
                .filter(|&(_, until)| now < until)
                .map_or(gear, |(gear, _)| gear)
        });
        let on = self.current(world);
        let satisfied = on == Some(want)
            || (want == GUARD && on == Some(COMBO_GUARD))
            || (want == REPAIR && on == Some(COMBO_REPAIR));
        if satisfied {
            return;
        }
        let owned = want == PASSIVE || want == GUARD || pet.gears.contains_key(&want);
        let usable = pet.gears.get(&want).is_none_or(|&on| on);
        if owned && usable && since(self.gear_at) >= GEAR_GAP {
            self.gear_at = Some(now);
            self.gear = Some(want);
            orders.pet.push(PetOrder::Gear(want));
        }
    }

    /// The Enemy Locator set to `target`: once its list says it can find it (a while for the list,
    /// else given up, as without the gear).
    fn locate_tick(&mut self, world: &World, target: i32, now: Ms, orders: &mut Orders) {
        let pet = &world.pet;
        let give_up = |me: &mut Self, why: String| {
            tracing::info!("pet: can't locate NPC {target}: {why}");
            me.unlocatable
                .insert((world.map_id.unwrap_or(0), target), now + UNLOCATABLE_FOR);
            me.targets_since = None;
        };
        if !pet.gears.contains_key(&ENEMY_LOCATOR) {
            return give_up(self, "no Enemy Locator gear".into());
        }
        let Some(targets) = pet.locator_targets.get(&ENEMY_LOCATOR) else {
            let since = *self.targets_since.get_or_insert(now);
            if now >= since + TARGETS_WAIT {
                give_up(self, "the locator's list didn't come".into());
            }
            return;
        };
        if !targets.contains(&target) {
            return give_up(self, format!("not on the locator's list {targets:?}"));
        }
        let on = self.current(world) == Some(ENEMY_LOCATOR) && self.locating == Some(target);
        let gap = self
            .gear_at
            .is_none_or(|at| now.saturating_sub(at) >= GEAR_GAP);
        if !on
            && gap
            && let Ok(param) = i16::try_from(target)
        {
            self.gear_at = Some(now);
            (self.gear, self.locating) = (Some(ENEMY_LOCATOR), Some(target));
            orders.pet.push(PetOrder::Locate(param));
        }
    }

    /// The Pet Gear Manager: a gear to hold over the page's, if any.
    /// Holding a running HP-Link, firing it, nothing while the P.E.T. fights, Combo Repair
    /// between fights (5 s after the ship was last fired at), then P.E.T. repair until it's full.
    fn manage(&mut self, world: &World, profile: &Profile, linked: bool, now: Ms) -> Option<i16> {
        let settings = &profile.behaviours.pet_gears;
        let (pet, hero) = (&world.pet, world.hero.as_ref()?);
        if !settings.enabled {
            return None;
        }
        if linked {
            return Some(HP_LINK);
        }
        let percent = |(now, max): (i64, i64)| if max > 0 { now * 100 / max } else { 100 };
        let hero_hp = percent((hero.hitpoints, hero.hitpoints_max));
        let pet_hp = pet
            .hp
            .map_or(100, |(now, max)| percent((i64::from(now), i64::from(max))));
        let owned = |gear: i16| pet.gears.get(&gear).is_some_and(|&usable| usable);
        let cooling = |id: i16| pet.cooldowns.get(&id).is_some_and(|&until| now < until);
        // HP-Link: the hero low, the P.E.T. well, firing at a target near enough.
        let on = |effect: i16| world.has_modifier(hero.user_id, effect);
        let held_back = settings.skip_while.iter().any(|skip| match skip {
            HpLinkSkip::Orcus => on(effect::ASSIMILATE),
            HpLinkSkip::PrismaticEndurance => on(effect::PRISMATIC_ENDURANCE),
            HpLinkSkip::EnergyLeech => on(effect::ENERGY_LEECH),
            HpLinkSkip::Radiation => hero.in_radiation,
        });
        let here = hero.motion.at(now);
        let target = (world.attacking).and_then(|id| world.ships.get(&id));
        let near = target
            .is_some_and(|t| distance(here, t.motion.at(now)) <= f64::from(settings.hp_link_range));
        let fired_at_by_enemy = (world.ships.values())
            .any(|s| !s.npc && s.kind(hero.faction) == ShipKind::Enemy && s.fires_at(hero.user_id));
        let mode_lets = match settings.hp_link {
            HpLinkMode::Off => false,
            HpLinkMode::AnyTarget => target.is_some_and(|t| t.npc),
            HpLinkMode::AnyTargetPvp => target.is_some_and(|t| t.npc) || fired_at_by_enemy,
        };
        if mode_lets
            && owned(HP_LINK)
            && !cooling(HP_LINK_COOLDOWN)
            && due(self.linked_at, HP_LINK_GAP, now)
            && hero_hp <= i64::from(settings.hp_link_below_percent)
            && pet_hp >= i64::from(settings.hp_link_min_pet_hp_percent)
            && near
            && !held_back
        {
            self.linked_at = Some(now);
            return Some(HP_LINK);
        }
        // The P.E.T. fights: no repair gear.
        let pet_fights = world
            .ships
            .get(&pet.id)
            .is_some_and(|p| p.laser_target.is_some());
        if pet_fights {
            return None;
        }
        if world.under_fire() {
            self.shot_at = Some(now);
        }
        if world.attacking.is_none()
            && due(self.shot_at, COMBO_AFTER_FIRE, now)
            && settings.combo_repair
            && owned(COMBO_REPAIR)
            && !cooling(COMBO_REPAIR_COOLDOWN)
            && hero_hp <= i64::from(settings.combo_repair_below_percent)
        {
            return Some(COMBO_REPAIR);
        }
        // Repairing goes on until full.
        let repairing = self.current(world) == Some(REPAIR);
        let wants_repair = if repairing {
            pet_hp < 100
        } else {
            pet_hp < i64::from(settings.pet_repair_below_percent)
        };
        (settings.pet_repair && owned(REPAIR) && wants_repair).then_some(REPAIR)
    }

    /// The gear on: the server's word, else the one asked for.
    fn current(&self, world: &World) -> Option<i16> {
        world.pet.gear.or(self.gear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::*;

    #[test]
    fn a_module_wanting_it_away_puts_it_away() {
        let mut profile = Profile::default();
        profile.pet.enabled = true;
        let mut world = World::default();
        world.pet.has_pet = true;
        world.pet.active = true;
        let mut keeper = PetKeeper {
            away: true,
            ..PetKeeper::default()
        };
        let mut orders = Orders::default();
        keeper.tick(&world, &profile, 0, &mut orders);
        assert_eq!(orders.pet.last(), Some(&PetOrder::PutAway));
    }

    #[test]
    fn launches_then_selects_the_gear_and_repairs_when_destroyed() {
        let mut profile = Profile::default();
        profile.pet.enabled = true;
        profile.pet.gear = 4;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        world.apply(
            &Message::PetInitializationCommand(PetInitializationCommand {
                hasPet: true,
                hasFuel: true,
                petIsAlive: true,
            }),
            0,
        );
        let mut keeper = PetKeeper::default();
        let tick = |keeper: &mut PetKeeper, world: &World, now| {
            let mut orders = Orders::default();
            keeper.tick(world, &profile, now, &mut orders);
            orders.pet
        };
        assert_eq!(tick(&mut keeper, &world, 0), [PetOrder::Launch]);
        assert!(tick(&mut keeper, &world, 1000).is_empty());
        world.apply(
            &Message::PetHeroActivationCommand(PetHeroActivationCommand {
                ownerId: 7,
                petId: 70,
                ..Default::default()
            }),
            2000,
        );
        world.apply(
            &Message::PetGearAddCommand(PetGearAddCommand {
                gearType: Some(Box::new(PetGearTypeModule {
                    typeValue: PetGearType::AUTO_LOOT,
                })),
                ..Default::default()
            }),
            2000,
        );
        assert_eq!(tick(&mut keeper, &world, 2000), [PetOrder::Gear(4)]);
        assert!(tick(&mut keeper, &world, 2500).is_empty());
        // Destroyed: repaired every 5 s.
        world.apply(
            &Message::PetIsDestroyedCommand(PetIsDestroyedCommand::default()),
            3000,
        );
        assert_eq!(tick(&mut keeper, &world, 3000), [PetOrder::Repair]);
        assert!(tick(&mut keeper, &world, 7000).is_empty());
        assert_eq!(tick(&mut keeper, &world, 8001), [PetOrder::Repair]);
    }

    /// As in a gate: out on Passive, owning Passive and Guard. Guard asked for once: the
    /// server switches without a word.
    #[test]
    fn a_gear_asked_for_is_on_until_the_server_says_otherwise() {
        let mut profile = Profile::default();
        profile.pet.enabled = true;
        profile.pet.gear = GUARD;
        profile.behaviours.pet_gears.enabled = true;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        let select = |gear| {
            Message::PetGearSelectCommand(PetGearSelectCommand {
                gearType: Some(Box::new(PetGearTypeModule { typeValue: gear })),
                optionalParams: vec![0],
            })
        };
        let mut messages = vec![
            Message::PetInitializationCommand(PetInitializationCommand {
                hasPet: true,
                hasFuel: true,
                petIsAlive: true,
            }),
            Message::PetHeroActivationCommand(PetHeroActivationCommand {
                ownerId: 7,
                petId: 70,
                ..Default::default()
            }),
            Message::PetGearResetCommand(PetGearResetCommand::default()),
        ];
        for gear in [PetGearType::PASSIVE, PetGearType::GUARD] {
            messages.push(Message::PetGearAddCommand(PetGearAddCommand {
                gearType: Some(Box::new(PetGearTypeModule { typeValue: gear })),
                ..Default::default()
            }));
        }
        messages.push(select(PetGearType::PASSIVE));
        for message in &messages {
            world.apply(message, 0);
        }
        let mut keeper = PetKeeper::default();
        let mut tick = |world: &mut World, now| {
            let mut orders = Orders::default();
            keeper.tick(world, &profile, now, &mut orders);
            let asked = orders.pet.clone();
            crate::game::bot::send(orders, world, &profile, now);
            asked
        };
        assert_eq!(tick(&mut world, 0), [PetOrder::Gear(GUARD)]);
        assert_eq!(world.pet.gear, Some(GUARD));
        assert!(tick(&mut world, 5000).is_empty());
        assert!(tick(&mut world, 60_000).is_empty());
        // Refused (the server's word, Passive): asked again.
        world.apply(&select(PetGearType::PASSIVE), 61_000);
        assert_eq!(tick(&mut world, 62_000), [PetOrder::Gear(GUARD)]);
    }

    #[test]
    fn a_located_npc_takes_it_out_with_the_enemy_locator_if_on_its_list() {
        // The P.E.T. off on the page: out for locating all the same.
        let profile = Profile::default();
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        world.apply(
            &Message::PetInitializationCommand(PetInitializationCommand {
                hasPet: true,
                hasFuel: true,
                petIsAlive: true,
            }),
            0,
        );
        let mut keeper = PetKeeper {
            locate: Some(54),
            ..PetKeeper::default()
        };
        let tick = |keeper: &mut PetKeeper, world: &World, now| {
            let mut orders = Orders::default();
            keeper.tick(world, &profile, now, &mut orders);
            orders.pet
        };
        assert_eq!(tick(&mut keeper, &world, 0), [PetOrder::Launch]);
        world.apply(
            &Message::PetHeroActivationCommand(PetHeroActivationCommand {
                ownerId: 7,
                petId: 70,
                ..Default::default()
            }),
            1000,
        );
        let locator = || {
            Some(Box::new(PetGearTypeModule {
                typeValue: PetGearType::ENEMY_LOCATOR,
            }))
        };
        world.apply(
            &Message::PetGearAddCommand(PetGearAddCommand {
                gearType: locator(),
                ..Default::default()
            }),
            1000,
        );
        // Its list awaited; then set to the Ice Meteoroid (54), once.
        assert!(tick(&mut keeper, &world, 1000).is_empty());
        world.apply(
            &Message::PetLocatorGearInitializationCommand(PetLocatorGearInitializationCommand {
                locatorType: locator(),
                possibleTargetValues: vec![1, 54],
            }),
            1500,
        );
        assert_eq!(tick(&mut keeper, &world, 2000), [PetOrder::Locate(54)]);
        world.pet.gear = Some(ENEMY_LOCATOR);
        assert!(tick(&mut keeper, &world, 5000).is_empty());
        // One not on its list: given up, the P.E.T. put away (off on the page).
        keeper.locate = Some(56);
        assert!(tick(&mut keeper, &world, 10_000).is_empty());
        assert!(keeper.unlocatable.contains_key(&(0, 56)));
        assert_eq!(
            tick(&mut keeper, &world, 20_000),
            [PetOrder::Gear(PASSIVE), PetOrder::PutAway]
        );
        // Ten minutes on, tried again: on its list now, located.
        world
            .pet
            .locator_targets
            .insert(ENEMY_LOCATOR, vec![1, 54, 56]);
        world.pet.gear = Some(PASSIVE);
        let later = 10_000 + UNLOCATABLE_FOR;
        assert!(tick(&mut keeper, &world, later).contains(&PetOrder::Locate(56)));
    }

    #[test]
    fn the_gear_manager_links_hp_in_a_fight_and_repairs_between() {
        let mut profile = Profile::default();
        profile.pet.enabled = true;
        profile.pet.gear = PASSIVE;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: 1000,
            y: 1000,
            hitPoints: 500,
            hitMax: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::PetInitializationCommand(PetInitializationCommand {
                hasPet: true,
                hasFuel: true,
                petIsAlive: true,
            }),
            0,
        );
        world.apply(
            &Message::PetHeroActivationCommand(PetHeroActivationCommand {
                ownerId: 7,
                petId: 70,
                ..Default::default()
            }),
            0,
        );
        for gear in [
            PetGearType::HP_LINK,
            PetGearType::COMBO_SHIP_REPAIR,
            PetGearType::REPAIR_PET,
        ] {
            world.apply(
                &Message::PetGearAddCommand(PetGearAddCommand {
                    gearType: Some(Box::new(PetGearTypeModule { typeValue: gear })),
                    ..Default::default()
                }),
                0,
            );
        }
        // Firing at an NPC near, the hero at half its hull: HP-Link.
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        world.attacking = Some(9);
        let mut keeper = PetKeeper::default();
        let tick = |keeper: &mut PetKeeper, world: &World, now| {
            let mut orders = Orders::default();
            keeper.tick(world, &profile, now, &mut orders);
            orders.pet
        };
        assert_eq!(tick(&mut keeper, &world, 0), [PetOrder::Gear(HP_LINK)]);
        // Between fights, the hero below 95 %: Combo Repair, once nothing has fired at the
        // ship for 5 s.
        world.attacking = None;
        world.pet.gear = Some(HP_LINK);
        world.ships.get_mut(&9).unwrap().laser_target = Some(7);
        let combo = [PetOrder::Gear(COMBO_REPAIR)];
        assert_ne!(tick(&mut keeper, &world, 7000), combo);
        world.ships.get_mut(&9).unwrap().laser_target = None;
        assert_ne!(tick(&mut keeper, &world, 11_000), combo);
        assert_eq!(tick(&mut keeper, &world, 13_000), combo);
        // Combo cooling down and the P.E.T. hurt: its repair, on until it's full.
        world.pet.cooldowns.insert(COMBO_REPAIR_COOLDOWN, 60_000);
        world.pet.hp = Some((500, 1000));
        world.pet.gear = Some(PASSIVE);
        assert_eq!(tick(&mut keeper, &world, 19_000), [PetOrder::Gear(REPAIR)]);
        world.pet.gear = Some(REPAIR);
        world.pet.hp = Some((900, 1000));
        assert!(tick(&mut keeper, &world, 21_000).is_empty());
    }
}
