//! The Ability Controller: abilities used by HP thresholds, beside
//! any module. Each tick the first of these that should go goes, then nothing for 500 ms:
//! Solace (the hero's HP low, or a group member's on the map with Group Heal), ISH (under fire
//! and fighting at most 700 away, HP low), Orcus (the same, HP low and not rising in the last
//! 5 s), Energy Leech (fighting, HP low), EMP (fighting a target with its shield up, the hero's
//! HP at most the EMP's), PLD-8 (fighting a target whose HP is still high).
//!
//! An item goes from the item bar as any other (`orders.use_items`): there, not blocked, not on
//! already, ready. One a module already uses this tick isn't pressed again, as the gate
//! modules' own ISH, EMP, Energy Leech and Orcus go their way.

use crate::api::AbilitySettings;
use crate::game::bot::Orders;
use crate::game::geometry::distance;
use crate::game::items::{EMP, ISH, LEECH, ORCUS, PLD8};
use crate::game::world::{Ms, World, due};

/// Between two uses.
const GAP: Ms = 500;
/// ISH and Orcus only for a target this near.
const NEAR: f64 = 700.0;
/// Orcus not while the hull rose this recently.
const RISING: Ms = 5000;

pub const SOLACE_PLUS: &str = "ability_solace-plus_nano-cluster-repairer-plus";
pub const SOLACE: &str = "ability_solace";

#[derive(Default)]
pub struct AbilityController {
    used_at: Option<Ms>,
    /// The hull a tick ago, and when it last rose.
    hp: Option<i64>,
    rose_at: Option<Ms>,
}

/// A share of a whole, in percent.
fn percent(now: i64, max: i64) -> f64 {
    if max > 0 {
        now as f64 * 100.0 / max as f64
    } else {
        0.0
    }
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
        // Ready to press: on the bar, usable now, not on already, some left of one that's spent,
        // not pressed by the module this tick.
        let ready = |id: &str| {
            let spent = id.starts_with("tech_") || id.starts_with("ammunition_") || id == ISH;
            let pressed = (orders.use_items.iter().chain(&orders.activate_items)).any(|o| o == id);
            !pressed
                && (world.menu.get(id))
                    .is_some_and(|i| i.usable() && !i.selected && !(spent && i.count <= 0))
        };
        let pick = if (s.solace && below(s.solace_hp_percent))
            || (s.solace_group && group_low(world, s))
        {
            // The first variant there and usable; on already, none.
            [SOLACE_PLUS, SOLACE]
                .into_iter()
                .find(|id| world.usable(id))
                .filter(|id| ready(id))
        } else {
            None
        }
        .or_else(|| {
            (s.ish && attacked && fighting && near && below(s.ish_hp_percent) && ready(ISH))
                .then_some(ISH)
        })
        .or_else(|| {
            let rising = !due(self.rose_at, RISING, now);
            (s.orcus
                && !orcus_held
                && fighting
                && near
                && !rising
                && below(s.orcus_hp_percent)
                && ready(ORCUS))
            .then_some(ORCUS)
        })
        .or_else(|| {
            (s.energy_leech && fighting && below(s.energy_leech_hp_percent) && ready(LEECH))
                .then_some(LEECH)
        })
        .or_else(|| {
            let shield = target.and_then(|t| t.shield).filter(|&(_, max)| max > 0)?;
            let up =
                percent(shield.0.into(), shield.1.into()) >= f64::from(s.emp_threshold_percent);
            (s.emp && up && below(s.emp_hero_hp_below_percent) && ready(EMP)).then_some(EMP)
        })
        .or_else(|| {
            let (hull, max) = target.and_then(|t| t.hull)?;
            let high = percent(hull, max) >= f64::from(s.pld8_min_hp_percent);
            (s.pld8 && high && ready(PLD8)).then_some(PLD8)
        });
        if let Some(id) = pick {
            tracing::info!("ability controller: activated {id}");
            orders.use_items.push(id.to_owned());
            self.used_at = Some(now);
        }
    }
}

/// A group member on the hero's map, alive, its hull known and at most Solace's group share.
fn group_low(world: &World, s: &AbilitySettings) -> bool {
    let (Some(group), Some(map), Some(hero)) = (&world.group, world.map_id, &world.hero) else {
        return false;
    };
    (group.members.iter()).any(|(&id, m)| {
        id != hero.user_id
            && m.active
            && m.hp.1 > 0
            && m.map == map
            && percent(m.hp.0, m.hp.1) <= f64::from(s.solace_group_hp_percent)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::{Group, Member, MenuItem};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    const HERO: i32 = 1;
    const NPC: i32 = 20;

    /// The hero at (1000, 1000) with 100 000 hull, fighting an NPC `away` from it with the
    /// item bar's abilities ready.
    fn world(hp: i64, away: i32) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: HERO,
            x: 1000,
            y: 1000,
            mapId: 1,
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
        let ready = MenuItem {
            available: true,
            activatable: true,
            count: 10,
            ..MenuItem::default()
        };
        for id in [SOLACE, ISH, ORCUS, LEECH, EMP, PLD8] {
            world.menu.insert(id.into(), ready.clone());
        }
        world
    }

    fn all_on() -> AbilitySettings {
        AbilitySettings {
            emp: true,
            pld8: true,
            orcus: true,
            ish: true,
            energy_leech: true,
            solace: true,
            ..AbilitySettings::default()
        }
    }

    fn tick(c: &mut AbilityController, world: &World, s: &AbilitySettings, now: Ms) -> Vec<String> {
        let mut orders = Orders::default();
        c.tick(world, s, false, now, &mut orders);
        orders.use_items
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
            orcus: true,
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
        let s = AbilitySettings {
            emp: true,
            pld8: true,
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
            emp_hero_hp_below_percent: 90,
            pld8: false,
            ..s
        };
        assert!(tick(&mut c, &w, &s, 1000).is_empty());
    }

    #[test]
    fn solace_for_a_group_member_low_on_the_same_map() {
        let s = AbilitySettings {
            solace_group: true,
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
}
