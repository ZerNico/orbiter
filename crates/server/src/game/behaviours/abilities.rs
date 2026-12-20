//! The Ability Controller: ship abilities and a few items, beside any module, grouped by ship.
//! Each tick the first of these that should go goes, then nothing for 500 ms:
//! Solace (the hero's HP low, or a group member's on the map), ISH (under fire and fighting at
//! most 700 away, HP low), Orcus (the same, HP low and not rising in the last 5 s), Energy Leech
//! (fighting, HP low), the Citadel's (Prismatic Endurance under fire with the HP or shield low;
//! in a group Draw Fire on enemies near, Protection with the P.E.T. near), EMP (fighting a target
//! with its shield up, the hero's HP at most the EMP's), PLD-8 (fighting a target whose HP is
//! still high), the Berserker's (Revenge with enough players shooting the hero, Berserk while
//! fighting with enough enemies on the map), the Spearhead's (JAM-X and its kin, Target Marker,
//! with an enemy Citadel Plus near under Prismatic Endurance).
//!
//! An item goes from the item bar as any other (`orders.use_items`): there, not blocked, not on
//! already, ready. One a module already uses this tick isn't pressed again, as the gate
//! modules' own ISH, EMP, Energy Leech and Orcus go their way.

use crate::api::ShipKind;
use crate::api::{AbilitySettings, CitadelAbility};
use crate::game::bot::{Orders, Select};
use crate::game::geometry::distance;
use crate::game::items::{EMP, ISH, LEECH, ORCUS, PLD8};
use crate::game::world::{Ms, World, due, effect};

/// Between two uses.
const GAP: Ms = 500;
/// ISH and Orcus only for a target this near.
const NEAR: f64 = 700.0;
/// Orcus not while the hull rose this recently.
const RISING: Ms = 5000;
/// The Citadel's and the Spearhead's reach: enemies this near, the P.E.T. this near.
const REACH: f64 = 500.0;
/// Protection also for a crowd: more than this many enemies this near.
const CROWD: (usize, f64) = (5, 600.0);

pub const SOLACE_PLUS: &str = "ability_solace-plus_nano-cluster-repairer-plus";
pub const SOLACE: &str = "ability_solace";
const PRISMATIC: &str = "ability_citadel-plus_prismatic-endurance";
const DRAW_FIRE: &str = "ability_citadel_draw-fire";
const PROTECTION: &str = "ability_citadel_protection";
/// JAM-X and the Spearhead Plus' answers to it, in the order tried.
const JAMX: [&str; 3] = [
    "ability_spearhead_jam-x",
    "ability_spearhead-plus_jamx-creed",
    "ability_spearhead-plus_neutralizing-marker",
];
const TARGET_MARKER: &str = "ability_spearhead_target-marker";
const BERSERK: &str = "ability_berserker_bsk";
const AEGIS_REPAIR: &str = "ability_aegis_hp-repair";
/// The Aegis' hull repair: for a group member this near, the lock awaited this long.
const AEGIS_REACH: f64 = 700.0;
const AEGIS_LOCK_WAIT: Ms = 2000;
const REVENGE: &str = "ability_berserker_rvg";

#[derive(Default)]
pub struct AbilityController {
    used_at: Option<Ms>,
    /// The hull a tick ago, and when it last rose.
    hp: Option<i64>,
    rose_at: Option<Ms>,
    /// The group member locked for the Aegis' hull repair, and since when.
    healing: Option<(i32, Ms)>,
}

/// A share of a whole, in percent.
fn percent(now: i64, max: i64) -> f64 {
    if max > 0 {
        now as f64 * 100.0 / max as f64
    } else {
        0.0
    }
}

/// Ready to press: on the bar, usable now, not on already, some left of one that's spent, not
/// pressed by the module this tick.
fn ready(world: &World, orders: &Orders, id: &str) -> bool {
    let spent = id.starts_with("tech_") || id.starts_with("ammunition_") || id == ISH;
    let pressed = (orders.use_items.iter().chain(&orders.activate_items)).any(|o| o == id);
    !pressed
        && (world.menu.get(id))
            .is_some_and(|i| i.usable() && !i.selected && !(spent && i.count <= 0))
}

impl AbilityController {
    /// A new connection: the gap starts over.
    pub fn joined(&mut self) {
        *self = Self::default();
    }

    /// `orcus_held`: the module has Orcus' assimilate to itself now (Deep Space Echoes inside
    /// its gate).
    pub fn tick(
        &mut self,
        world: &World,
        s: &AbilitySettings,
        orcus_held: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        if self.hp.is_some_and(|hp| hero.hitpoints > hp) {
            self.rose_at = Some(now);
        }
        self.hp = Some(hero.hitpoints);
        if !s.enabled || hero.hitpoints <= 0 || world.death.is_some() {
            return;
        }
        if !due(self.used_at, GAP, now) {
            return;
        }
        // The max not known yet: not low (`hp / max` past 1).
        let hp = hero.hull_share() * 100.0;
        let below = |threshold: u32| hp <= f64::from(threshold);
        let at = hero.motion.at(now);
        let target = (world.attacking).and_then(|id| world.ships.get(&id));
        let near = target.is_some_and(|t| distance(at, t.motion.at(now)) <= NEAR);
        let attacked = world.under_fire();
        let fighting = target.is_some();
        let aegis = self.aegis(world, s, orders, now);
        let ready = |id: &str| ready(world, orders, id);
        let (g, solace) = (&s.general, &s.solace);
        let pick = aegis;
        let pick = pick
            .or_else(|| {
                if (solace.heal_self && below(solace.hp_percent))
                    || (solace.heal_group && group_low(world, solace.group_hp_percent))
                {
                    // The first variant there and usable; on already, none.
                    [SOLACE_PLUS, SOLACE]
                        .into_iter()
                        .find(|id| world.usable(id))
                        .filter(|id| ready(id))
                } else {
                    None
                }
            })
            .or_else(|| {
                (g.ish && attacked && fighting && near && below(g.ish_hp_percent) && ready(ISH))
                    .then_some(ISH)
            })
            .or_else(|| {
                let rising = !due(self.rose_at, RISING, now);
                (s.orcus.enabled
                    && !orcus_held
                    && fighting
                    && near
                    && !rising
                    && below(s.orcus.hp_percent)
                    && ready(ORCUS))
                .then_some(ORCUS)
            })
            .or_else(|| {
                (g.energy_leech && fighting && below(g.energy_leech_hp_percent) && ready(LEECH))
                    .then_some(LEECH)
            })
            .or_else(|| citadel(world, &s.citadel, orders, now))
            .or_else(|| {
                let shield = target.and_then(|t| t.shield).filter(|&(_, max)| max > 0)?;
                let up =
                    percent(shield.0.into(), shield.1.into()) >= f64::from(g.emp_threshold_percent);
                (g.emp && up && below(g.emp_hero_hp_below_percent) && ready(EMP)).then_some(EMP)
            })
            .or_else(|| {
                let (hull, max) = target.and_then(|t| t.hull)?;
                let high = percent(hull, max) >= f64::from(g.pld8_min_hp_percent);
                (g.pld8 && high && ready(PLD8)).then_some(PLD8)
            })
            .or_else(|| berserker(world, s, fighting, orders))
            .or_else(|| spearhead(world, s, orders, now));
        if let Some(id) = pick {
            tracing::info!("ability controller: activated {id}");
            orders.use_items.push(id.to_owned());
            self.used_at = Some(now);
        }
    }
}

impl AbilityController {
    /// The Aegis' hull repair on a group member: the one lowest on its hull within reach, at most
    /// the threshold, locked first (the repair goes to the ship locked); once the server has the
    /// lock, the repair (sent before the module's lock back on its target); given up after 2 s.
    fn aegis(
        &mut self,
        world: &World,
        s: &AbilitySettings,
        orders: &mut Orders,
        now: Ms,
    ) -> Option<&'static str> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let lock = |id: i32| -> Option<Select> {
            let ship = world.ships.get(&id)?;
            Some(Select::click(here, id, ship.motion.at(now), (0, 0)))
        };
        if let Some((id, since)) = self.healing {
            if now > since + AEGIS_LOCK_WAIT || !ready(world, orders, AEGIS_REPAIR) {
                self.healing = None;
                return None;
            }
            if world.selected == Some(id) {
                self.healing = None;
                return Some(AEGIS_REPAIR);
            }
            orders.select = lock(id);
            return None;
        }
        if !s.aegis.heal_group || !ready(world, orders, AEGIS_REPAIR) {
            return None;
        }
        let (group, map) = (world.group.as_ref()?, world.map_id?);
        let (id, _) = (group.members.iter())
            .filter(|(id, m)| {
                **id != hero.user_id
                    && m.active
                    && m.hp.1 > 0
                    && m.map == map
                    && percent(m.hp.0, m.hp.1) <= f64::from(s.aegis.group_hp_percent)
            })
            .filter(|(id, _)| {
                (world.ships.get(id))
                    .is_some_and(|sh| distance(here, sh.motion.at(now)) <= AEGIS_REACH)
            })
            .map(|(&id, m)| (id, percent(m.hp.0, m.hp.1)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        tracing::info!("ability controller: locking group member {id} for the Aegis hull repair");
        orders.select = lock(id);
        self.healing = Some((id, now));
        None
    }
}

/// A group member on the hero's map, alive, its hull known and at most `threshold` percent.
fn group_low(world: &World, threshold: u32) -> bool {
    let (Some(group), Some(map), Some(hero)) = (&world.group, world.map_id, &world.hero) else {
        return false;
    };
    (group.members.iter()).any(|(&id, m)| {
        id != hero.user_id
            && m.active
            && m.hp.1 > 0
            && m.map == map
            && percent(m.hp.0, m.hp.1) <= f64::from(threshold)
    })
}

/// The enemy players on the map with how far each is from the hero.
fn enemies(world: &World, now: Ms) -> impl Iterator<Item = (&crate::game::world::Ship, f64)> {
    let faction = world.faction();
    let at = world.hero.as_ref().map(|h| h.motion.at(now));
    (world.ships.values())
        .filter(move |s| s.kind(faction) == ShipKind::Enemy)
        .filter_map(move |s| Some((s, distance(at?, s.motion.at(now)))))
}

/// Citadel and Citadel Plus: Prismatic Endurance while under fire with the HP or shield at most
/// its share (not while it's on); in a group, Draw Fire on an enemy player within 500 not lured
/// already (only one firing at the leader, never when the hero leads, with "only when the
/// leader is attacked") while Prismatic is ready or on, or an ISH is ready with more than one
/// left; Protection with the P.E.T. within 500 and an enemy player within 500, or more than 5
/// within 600.
fn citadel(world: &World, c: &CitadelAbility, orders: &Orders, now: Ms) -> Option<&'static str> {
    let hero = world.hero.as_ref()?;
    let ready = |id: &str| ready(world, orders, id);
    let prismatic_on = world.hero_has(effect::PRISMATIC_ENDURANCE);
    if c.prismatic && ready(PRISMATIC) && world.under_fire() && !prismatic_on {
        let low = hero.hull_share() * 100.0 <= f64::from(c.prismatic_hp_percent)
            || hero.shield_share() * 100.0 <= f64::from(c.prismatic_shield_percent);
        if low {
            return Some(PRISMATIC);
        }
    }
    let mut draw = c.draw_fire && ready(DRAW_FIRE) && !hero.cloaked;
    let pet_near = world.pet.active
        && (world.pet.motion.as_ref())
            .is_some_and(|m| distance(hero.motion.at(now), m.at(now)) <= REACH);
    let protect = c.protection && ready(PROTECTION) && pet_near;
    let group = world.group.as_ref()?;
    if !(draw || protect) {
        return None;
    }
    // Only for an enemy on the leader, and never while the hero leads.
    let leader = c.draw_fire_only_on_leader_attack.then_some(group.leader);
    if leader.is_some_and(|l| l == 0 || l == hero.user_id) {
        draw = false;
    }
    if !(draw || protect) {
        return None;
    }
    let (mut lure, mut close, mut crowd) = (0, 0, 0);
    for (ship, away) in enemies(world, now) {
        if away > CROWD.1 {
            continue;
        }
        crowd += 1;
        if away >= REACH {
            continue;
        }
        close += 1;
        let on_leader = leader.is_none_or(|l| ship.laser_target == Some(l));
        if on_leader && !world.has_modifier(ship.user_id, effect::DRAW_FIRE_TARGET) {
            lure += 1;
        }
    }
    let shielded = prismatic_on
        || ready(PRISMATIC)
        || (ready(ISH) && world.menu.get(ISH).is_some_and(|i| i.count > 1));
    if draw && lure >= 1 && shielded {
        return Some(DRAW_FIRE);
    }
    (protect && (close >= 1 || crowd > CROWD.0)).then_some(PROTECTION)
}

/// Berserker: Revenge with at least so many players shooting the hero, else Berserk while
/// fighting with at least so many enemy players on the map.
fn berserker(
    world: &World,
    s: &AbilitySettings,
    fighting: bool,
    orders: &Orders,
) -> Option<&'static str> {
    let b = &s.berserker;
    let berserk = b.berserk && fighting && ready(world, orders, BERSERK);
    let revenge = b.revenge && ready(world, orders, REVENGE);
    if !(berserk || revenge) {
        return None;
    }
    let me = world.hero_id()?;
    let faction = world.faction();
    let ships = || world.ships.values().filter(|s| !s.npc);
    let shooters = ships().filter(|s| s.fires_at(me)).count();
    if revenge && shooters >= b.revenge_min_shooters.max(1) as usize {
        return Some(REVENGE);
    }
    let enemies = ships()
        .filter(|s| s.kind(faction) == ShipKind::Enemy)
        .count();
    (berserk && enemies >= b.berserk_min_enemies.max(1) as usize).then_some(BERSERK)
}

/// Spearhead and Spearhead Plus, with an enemy Citadel Plus within 500 under Prismatic Endurance:
/// the first of JAM-X, JamX Creed and Neutralizing Marker ready, else Target Marker.
fn spearhead(world: &World, s: &AbilitySettings, orders: &Orders, now: Ms) -> Option<&'static str> {
    let sp = &s.spearhead;
    let ready = |id: &str| ready(world, orders, id);
    let jam = sp.jamx && JAMX.iter().any(|id| ready(id));
    let marker = sp.target_marker && ready(TARGET_MARKER);
    if !(jam || marker) {
        return None;
    }
    let prismatic = enemies(world, now).any(|(ship, away)| {
        away < REACH && world.has_modifier(ship.user_id, effect::PRISMATIC_ENDURANCE)
    });
    if !prismatic {
        return None;
    }
    if jam && let Some(id) = JAMX.into_iter().find(|id| ready(id)) {
        return Some(id);
    }
    marker.then_some(TARGET_MARKER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SpearheadAbility;
    use crate::api::{BerserkerAbility, GeneralAbilities, OrcusAbility, SolaceAbility};
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::{Group, Member, MenuItem, Motion};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    const HERO: i32 = 1;
    const NPC: i32 = 20;

    fn ready_item() -> MenuItem {
        MenuItem {
            available: true,
            activatable: true,
            count: 10,
            ..MenuItem::default()
        }
    }

    /// The hero at (1000, 1000) with 100 000 hull, fighting an NPC `away` from it with the
    /// item bar's abilities ready.
    fn world(hp: i64, away: i32) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: HERO,
            x: 1000,
            y: 1000,
            mapId: 1,
            factionId: 1,
            ..Default::default()
        });
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: NPC,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                x: 1000 + away,
                y: 1000,
                ..Default::default()
            },
        );
        let hero = world.hero.as_mut().unwrap();
        (hero.hitpoints, hero.hitpoints_max) = (hp, 100_000);
        world.attacking = Some(NPC);
        for id in [SOLACE, ISH, ORCUS, LEECH, EMP, PLD8] {
            world.menu.insert(id.into(), ready_item());
        }
        world
    }

    /// An enemy player (company 2) `away` to the hero's right.
    fn enemy(world: &mut World, id: i32, away: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: format!("enemy{id}"),
                factionId: 2,
                x: 1000 + away,
                y: 1000,
                ..Default::default()
            },
        );
    }

    fn all_on() -> AbilitySettings {
        AbilitySettings {
            general: GeneralAbilities {
                emp: true,
                pld8: true,
                ish: true,
                energy_leech: true,
                ..GeneralAbilities::default()
            },
            solace: SolaceAbility {
                heal_self: true,
                ..SolaceAbility::default()
            },
            orcus: OrcusAbility {
                enabled: true,
                ..OrcusAbility::default()
            },
            ..AbilitySettings::default()
        }
    }

    fn tick(c: &mut AbilityController, world: &World, s: &AbilitySettings, now: Ms) -> Vec<String> {
        let mut orders = Orders::default();
        c.tick(world, s, false, now, &mut orders);
        orders.use_items
    }

    fn once(world: &World, s: &AbilitySettings) -> Vec<String> {
        tick(&mut AbilityController::default(), world, s, 0)
    }

    #[test]
    fn the_first_due_goes_then_nothing_for_half_a_second() {
        let s = all_on();
        let mut c = AbilityController::default();
        let mut w = world(20_000, 500);
        w.ships.get_mut(&NPC).unwrap().laser_target = Some(HERO);
        assert_eq!(tick(&mut c, &w, &s, 0), [SOLACE]);
        assert!(tick(&mut c, &w, &s, 499).is_empty());
        // Solace on now: ISH next (under fire, fighting, near, HP at 20 %).
        w.menu.get_mut(SOLACE).unwrap().selected = true;
        assert_eq!(tick(&mut c, &w, &s, 500), [ISH]);
        w.menu.get_mut(ISH).unwrap().activatable = false;
        assert_eq!(tick(&mut c, &w, &s, 1000), [ORCUS]);
        w.menu.remove(ORCUS);
        assert_eq!(tick(&mut c, &w, &s, 1500), [LEECH]);
    }

    #[test]
    fn nothing_while_off_or_above_the_thresholds() {
        let mut c = AbilityController::default();
        let w = world(90_000, 500);
        assert!(tick(&mut c, &w, &AbilitySettings::default(), 0).is_empty());
        let off = AbilitySettings {
            enabled: false,
            ..all_on()
        };
        assert!(tick(&mut c, &world(10_000, 500), &off, 0).is_empty());
        // 90 %: only PLD-8 (the target's HP unknown: no) and EMP (no shield known: no).
        assert!(tick(&mut c, &w, &all_on(), 0).is_empty());
    }

    #[test]
    fn ish_and_orcus_only_near_and_orcus_not_while_the_hull_rises() {
        let s = AbilitySettings {
            orcus: OrcusAbility {
                enabled: true,
                ..OrcusAbility::default()
            },
            ..AbilitySettings::default()
        };
        let mut c = AbilityController::default();
        assert!(
            tick(&mut c, &world(40_000, 800), &s, 0).is_empty(),
            "800 away"
        );
        let mut c = AbilityController::default();
        tick(&mut c, &world(30_000, 500), &s, 0);
        let mut w = world(40_000, 500);
        // From 30 000 to 40 000: rising, no Orcus for 5 s.
        assert!(tick(&mut c, &w, &s, 1000).is_empty());
        assert!(tick(&mut c, &w, &s, 5999).is_empty());
        assert_eq!(tick(&mut c, &w, &s, 6000), [ORCUS]);
        // Not pressed again while the module presses it this tick.
        w.hero.as_mut().unwrap().hitpoints = 40_000;
        let mut c = AbilityController::default();
        let mut orders = Orders::default();
        orders.use_items.push(ORCUS.into());
        c.tick(&w, &s, false, 0, &mut orders);
        assert_eq!(orders.use_items, [ORCUS]);
        // Deep Space Echoes inside its gate has it to itself.
        let mut c = AbilityController::default();
        let mut orders = Orders::default();
        c.tick(&w, &s, true, 0, &mut orders);
        assert!(orders.use_items.is_empty());
    }

    #[test]
    fn an_unknown_max_hp_isnt_low_and_an_ish_needs_some_left() {
        let s = all_on();
        let mut c = AbilityController::default();
        let mut w = world(20_000, 500);
        w.hero.as_mut().unwrap().hitpoints_max = 0;
        assert!(tick(&mut c, &w, &s, 0).is_empty());
        let mut w = world(20_000, 500);
        w.ships.get_mut(&NPC).unwrap().laser_target = Some(HERO);
        w.menu.remove(SOLACE);
        w.menu.get_mut(ISH).unwrap().count = 0;
        assert_eq!(tick(&mut c, &w, &s, 0), [ORCUS]);
    }

    #[test]
    fn solace_plus_on_keeps_plain_solace_off() {
        let s = all_on();
        let mut w = world(20_000, 2000);
        let mut plus = w.menu[SOLACE].clone();
        plus.selected = true;
        w.menu.insert(SOLACE_PLUS.into(), plus);
        // Nothing else due 2000 away but the Energy Leech.
        let mut c = AbilityController::default();
        assert_eq!(tick(&mut c, &w, &s, 0), [LEECH]);
    }

    #[test]
    fn emp_against_a_shielded_target_and_pld8_against_a_healthy_one() {
        let general = GeneralAbilities {
            emp: true,
            pld8: true,
            ..GeneralAbilities::default()
        };
        let s = AbilitySettings {
            general: general.clone(),
            ..AbilitySettings::default()
        };
        let mut c = AbilityController::default();
        let mut w = world(100_000, 500);
        let npc = w.ships.get_mut(&NPC).unwrap();
        (npc.shield, npc.hull) = (Some((5000, 10_000)), Some((3000, 10_000)));
        assert!(tick(&mut c, &w, &s, 0).is_empty(), "shield 50 %, HP 30 %");
        let npc = w.ships.get_mut(&NPC).unwrap();
        npc.hull = Some((4000, 10_000));
        assert_eq!(tick(&mut c, &w, &s, 0), [PLD8]);
        let npc = w.ships.get_mut(&NPC).unwrap();
        npc.shield = Some((6000, 10_000));
        assert_eq!(tick(&mut c, &w, &s, 500), [EMP]);
        // EMP's own HP limit.
        let s = AbilitySettings {
            general: GeneralAbilities {
                emp_hero_hp_below_percent: 90,
                pld8: false,
                ..general
            },
            ..AbilitySettings::default()
        };
        assert!(tick(&mut c, &w, &s, 1000).is_empty());
    }

    #[test]
    fn solace_for_a_group_member_low_on_the_same_map() {
        let s = AbilitySettings {
            solace: SolaceAbility {
                heal_group: true,
                ..SolaceAbility::default()
            },
            ..AbilitySettings::default()
        };
        let mut w = world(100_000, 500);
        w.menu.insert(SOLACE_PLUS.into(), w.menu[SOLACE].clone());
        let member = |map, hp| Member {
            map,
            active: true,
            hp: (hp, 100_000),
            ..Member::default()
        };
        w.group = Some(Group {
            members: [
                (HERO, member(1, 10_000)),
                (2, member(2, 10_000)),
                (3, member(1, 60_000)),
            ]
            .into(),
            ..Group::default()
        });
        let mut c = AbilityController::default();
        assert!(tick(&mut c, &w, &s, 0).is_empty());
        w.group.as_mut().unwrap().members.get_mut(&3).unwrap().hp.0 = 50_000;
        assert_eq!(tick(&mut c, &w, &s, 0), [SOLACE_PLUS]);
    }

    #[test]
    fn the_aegis_locks_the_lowest_group_member_near_then_repairs_its_hull() {
        let s = AbilitySettings {
            aegis: crate::api::AegisAbility {
                heal_group: true,
                ..crate::api::AegisAbility::default()
            },
            ..AbilitySettings::default()
        };
        let mut w = world(100_000, 500);
        w.menu.insert(AEGIS_REPAIR.into(), ready_item());
        let member = |hp| Member {
            map: 1,
            active: true,
            hp: (hp, 100_000),
            ..Member::default()
        };
        // 3 near at 40 %, 4 at 30 % but 2000 off, 5 near at 80 %.
        for (id, x) in [(3, 1300), (4, 3000), (5, 1200)] {
            spawn(
                &mut w,
                ShipCreateCommand {
                    userId: id,
                    userName: format!("ally{id}"),
                    factionId: 1,
                    x,
                    y: 1000,
                    ..Default::default()
                },
            );
        }
        w.group = Some(Group {
            members: [
                (HERO, member(100_000)),
                (3, member(40_000)),
                (4, member(30_000)),
                (5, member(80_000)),
            ]
            .into(),
            ..Group::default()
        });
        let mut c = AbilityController::default();
        // First the lock on 3, nothing pressed.
        let mut orders = Orders::default();
        c.tick(&w, &s, false, 0, &mut orders);
        assert_eq!(orders.select.map(|l| l.target), Some(3));
        assert!(orders.use_items.is_empty());
        // Locked: the repair.
        w.selected = Some(3);
        let mut orders = Orders::default();
        c.tick(&w, &s, false, 600, &mut orders);
        assert_eq!(orders.use_items, [AEGIS_REPAIR]);
        // No lock within 2 s: given up, nothing pressed.
        w.selected = Some(NPC);
        let mut c = AbilityController::default();
        let mut orders = Orders::default();
        c.tick(&w, &s, false, 0, &mut orders);
        let mut orders = Orders::default();
        c.tick(&w, &s, false, 2600, &mut orders);
        assert!(orders.use_items.is_empty());
    }

    fn citadel_on(c: CitadelAbility) -> AbilitySettings {
        AbilitySettings {
            citadel: c,
            ..AbilitySettings::default()
        }
    }

    #[test]
    fn prismatic_under_fire_with_the_hp_or_the_shield_low_and_not_while_on() {
        let s = citadel_on(CitadelAbility {
            prismatic: true,
            ..CitadelAbility::default()
        });
        let mut w = world(60_000, 500);
        w.menu.insert(PRISMATIC.into(), ready_item());
        let hero = w.hero.as_mut().unwrap();
        (hero.shield, hero.shield_max) = (8000, 10_000);
        assert!(once(&w, &s).is_empty(), "not under fire");
        w.ships.get_mut(&NPC).unwrap().laser_target = Some(HERO);
        assert!(once(&w, &s).is_empty(), "HP 60 %, shield 80 %");
        w.hero.as_mut().unwrap().shield = 7000;
        assert_eq!(once(&w, &s), [PRISMATIC]);
        w.effects
            .entry(HERO)
            .or_default()
            .insert(effect::PRISMATIC_ENDURANCE);
        assert!(once(&w, &s).is_empty(), "on already");
    }

    /// The hero in a group led by `leader`, Draw Fire and Protection ready, the P.E.T. by the
    /// hero, Prismatic ready.
    fn citadel_world(leader: i32) -> World {
        let mut w = world(100_000, 3000);
        for id in [DRAW_FIRE, PROTECTION, PRISMATIC] {
            w.menu.insert(id.into(), ready_item());
        }
        w.group = Some(Group {
            leader,
            members: [(HERO, Member::default()), (7, Member::default())].into(),
            ..Group::default()
        });
        w.pet.active = true;
        w.pet.motion = Some(Motion::still(1100, 1000));
        w
    }

    #[test]
    fn draw_fire_on_an_enemy_near_not_lured_with_prismatic_ready() {
        let s = citadel_on(CitadelAbility {
            draw_fire: true,
            ..CitadelAbility::default()
        });
        let mut w = citadel_world(7);
        enemy(&mut w, 40, 550);
        assert!(once(&w, &s).is_empty(), "550 away");
        enemy(&mut w, 41, 400);
        assert_eq!(once(&w, &s), [DRAW_FIRE]);
        // Lured already.
        w.effects
            .entry(41)
            .or_default()
            .insert(effect::DRAW_FIRE_TARGET);
        assert!(once(&w, &s).is_empty());
        w.effects.clear();
        // No Prismatic and one ISH: not; two ISH: yes.
        w.menu.remove(PRISMATIC);
        w.menu.get_mut(ISH).unwrap().count = 1;
        assert!(once(&w, &s).is_empty());
        w.menu.get_mut(ISH).unwrap().count = 2;
        assert_eq!(once(&w, &s), [DRAW_FIRE]);
        // Out of a group: not.
        w.group = None;
        assert!(once(&w, &s).is_empty());
    }

    #[test]
    fn draw_fire_only_on_the_leaders_attacker_and_never_as_leader() {
        let s = citadel_on(CitadelAbility {
            draw_fire: true,
            draw_fire_only_on_leader_attack: true,
            ..CitadelAbility::default()
        });
        let mut w = citadel_world(7);
        enemy(&mut w, 41, 400);
        assert!(once(&w, &s).is_empty(), "not on the leader");
        w.ships.get_mut(&41).unwrap().laser_target = Some(7);
        assert_eq!(once(&w, &s), [DRAW_FIRE]);
        let mut w = citadel_world(HERO);
        enemy(&mut w, 41, 400);
        w.ships.get_mut(&41).unwrap().laser_target = Some(HERO);
        assert!(once(&w, &s).is_empty(), "the hero leads");
    }

    #[test]
    fn protection_with_the_pet_near_and_an_enemy_near_or_a_crowd() {
        let s = citadel_on(CitadelAbility {
            protection: true,
            ..CitadelAbility::default()
        });
        let mut w = citadel_world(7);
        for id in 40..45 {
            enemy(&mut w, id, 550);
        }
        assert!(once(&w, &s).is_empty(), "five within 600");
        enemy(&mut w, 45, 580);
        assert_eq!(once(&w, &s), [PROTECTION]);
        w.pet.motion = Some(Motion::still(1600, 1000));
        assert!(once(&w, &s).is_empty(), "the P.E.T. 600 away");
        let mut w = citadel_world(7);
        enemy(&mut w, 40, 450);
        assert_eq!(once(&w, &s), [PROTECTION]);
    }

    #[test]
    fn revenge_by_shooters_then_berserk_by_enemies_on_the_map() {
        let s = AbilitySettings {
            berserker: BerserkerAbility {
                berserk: true,
                berserk_min_enemies: 3,
                revenge: true,
                revenge_min_shooters: 2,
            },
            ..AbilitySettings::default()
        };
        let mut w = world(100_000, 3000);
        for id in [BERSERK, REVENGE] {
            w.menu.insert(id.into(), ready_item());
        }
        enemy(&mut w, 40, 5000);
        enemy(&mut w, 41, 6000);
        assert!(once(&w, &s).is_empty(), "two enemies");
        w.ships.get_mut(&40).unwrap().laser_target = Some(HERO);
        enemy(&mut w, 42, 7000);
        assert_eq!(once(&w, &s), [BERSERK]);
        w.ships.get_mut(&41).unwrap().laser_target = Some(HERO);
        assert_eq!(once(&w, &s), [REVENGE]);
        // Berserk only while fighting.
        w.menu.remove(REVENGE);
        w.attacking = None;
        assert!(once(&w, &s).is_empty());
    }

    #[test]
    fn spearhead_against_a_prismatic_citadel_near() {
        let s = AbilitySettings {
            spearhead: SpearheadAbility {
                jamx: true,
                target_marker: true,
            },
            ..AbilitySettings::default()
        };
        let mut w = world(100_000, 3000);
        for id in [JAMX[1], JAMX[2], TARGET_MARKER] {
            w.menu.insert(id.into(), ready_item());
        }
        enemy(&mut w, 40, 450);
        assert!(once(&w, &s).is_empty(), "no Prismatic up");
        w.effects
            .entry(40)
            .or_default()
            .insert(effect::PRISMATIC_ENDURANCE);
        assert_eq!(once(&w, &s), [JAMX[1]]);
        w.menu.remove(JAMX[1]);
        w.menu.remove(JAMX[2]);
        assert_eq!(once(&w, &s), [TARGET_MARKER]);
        w.ships.get_mut(&40).unwrap().motion = Motion::still(1600, 1000);
        assert!(once(&w, &s).is_empty(), "600 away");
    }
}
