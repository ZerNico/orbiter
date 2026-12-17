//! Killing NPCs and collecting boxes together: with a target it keeps firing and goes for a box in
//! the Collect page's search radius on the way, unless the NPC is nearly dead, the box's priority
//! comes after the NPC's or (Ignore boxes) the box is far from it; with none it collects anywhere
//! on the map (with Prioritize boxes the boxes in the radius first), and with Prioritize boxes
//! picks no new NPC while a box is near and no NPC fires at it. Pure, like every module.

use std::cell::OnceCell;

use super::collect::BoxFn;
use super::npc_killer::{Fight, Host, RowFn};
use super::{Collect, NpcKiller};
use crate::api::{BoxSettings, NpcFlag, NpcRow, Profile};
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{Nearest, distance};
use crate::game::pathfinder::{self, Area};
use crate::game::world::{Entity, Ms, Ship, World};

/// A box it went for may be this much farther still (at most half the radius)…
const COMMITMENT_SLACK: f64 = 400.0;
/// …but not for an NPC below this share of its hull…
const ALMOST_DEAD: f64 = 0.25;
/// …and with Ignore boxes only boxes this near the NPC (at most twice its radius).
const IGNORE_BOXES_RANGE: f64 = 800.0;

pub struct KillCollect {
    killer: NpcKiller,
    collect: Collect,
    /// The box it went for while fighting.
    committed: Option<String>,
    /// The attacker fought off before a switch (Palladium's).
    attacker: Option<i32>,
}

impl KillCollect {
    pub fn new(seed: u64) -> Self {
        Self {
            killer: NpcKiller::new(seed),
            collect: Collect::new(seed.rotate_left(7)),
            committed: None,
            attacker: None,
        }
    }

    /// Palladium's fight before a switch: the attacker already fought while it's there, else the
    /// nearest NPC firing at the hero that's in the NPC table to kill and not left alone, fought
    /// where it is, no roaming, no boxes. `false`: none, the switch goes on.
    pub fn fight_attacker(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        if let Some(id) = self.attacker
            && !world.ships.contains_key(&id)
        {
            tracing::info!("palladium: attacker {id} gone");
            self.attacker = None;
        }
        if self.attacker.is_none() {
            let here = hero.motion.at(now);
            let Some(npc) = (world.ships.values())
                .filter(|s| {
                    s.npc
                        && s.fires_at(hero.user_id)
                        && !self.killer.blacklisted(s.user_id, now)
                        && self.killer.row(profile, s).kill
                })
                .nearest(here, |s| s.motion.at(now))
            else {
                return false;
            };
            tracing::info!(
                "palladium: fighting off {} ({}) before the switch",
                npc.name,
                npc.user_id
            );
            self.attacker = Some(npc.user_id);
        }
        self.killer.aim(self.attacker);
        self.killer
            .fight(world, profile, areas, now, Fight::Orbit, orders);
        true
    }

    /// No attacker to fight off.
    pub fn release_attacker(&mut self) {
        if self.attacker.take().is_some() {
            self.killer.aim(None);
        }
    }

    /// The owner's NPC and box rows in place of the table's (`None`: the table's), both at once
    /// so nothing an earlier plan said stays.
    pub fn host(&mut self, rows: Option<RowFn>, boxes: Option<BoxFn>) {
        self.killer.host = Host {
            row: rows,
            ..Host::default()
        };
        self.collect.boxes = boxes;
    }

    /// Spots to search when nothing's in sight (see [`super::Patrol`]); none: the usual roaming.
    pub fn search(&mut self, spots: Vec<[i32; 4]>) {
        self.collect.search(spots);
    }

    /// The row the NPC killer fights `ship` by.
    pub fn row(&self, profile: &Profile, ship: &Ship) -> NpcRow {
        self.killer.row(profile, ship)
    }

    /// The row the collector collects a box of `kind` by.
    pub fn box_row(&self, profile: &Profile, kind: &str) -> Option<BoxSettings> {
        self.collect.box_row(profile, kind)
    }

    /// NPCs not to fight now (another module's veto).
    pub fn skip(&mut self, ids: Vec<i32>) {
        self.killer.skip = ids;
    }

    /// Boxes not to collect now (another module's veto), by hash.
    pub fn skip_boxes(&mut self, hashes: Vec<String>) {
        self.collect.skip = hashes;
    }

    /// The NPC it fights, if any.
    pub fn target(&self) -> Option<i32> {
        self.killer.current()
    }

    /// Whether the NPC killer would pick `ship` now, whatever the veto says.
    pub fn eligible(
        &self,
        world: &World,
        profile: &Profile,
        ship: &Ship,
        areas: &[Area],
        now: Ms,
    ) -> bool {
        self.killer.eligible(world, profile, ship, areas, now)
    }

    /// An NPC to fight or a box to collect: not idle.
    pub fn busy(&mut self, world: &World, profile: &Profile, areas: &[Area], now: Ms) -> bool {
        let radius = f64::from(profile.collect.search_radius);
        let near = || self.collect.best(world, profile, areas, now, radius);
        let hold = Self::hold(world, profile, radius, now, near);
        self.killer
            .acquire(world, profile, areas, now, hold)
            .is_some()
            || self.collect.waiting(world, now)
            || self.collect.find(world, profile, areas, now).is_some()
    }

    /// Prioritize boxes: a box to collect within the search radius (`near`, the collector's box by
    /// it), and no NPC firing at us.
    fn hold<'w>(
        world: &World,
        profile: &Profile,
        radius: f64,
        now: Ms,
        near: impl FnOnce() -> Option<&'w Entity>,
    ) -> bool {
        let Some(here) = world.hero_at(now) else {
            return false;
        };
        let hero = world.hero_id();
        let fired_at = (world.ships.values())
            .any(|s| s.npc && hero.is_some_and(|h| s.laser_target == Some(h)));
        profile.collect.prioritize_boxes
            && !fired_at
            && near().is_some_and(|b| distance(here, (b.x, b.y)) <= radius)
    }
}

impl Module for KillCollect {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let areas = pathfinder::obstacles(world, profile);
        self.step(world, profile, &areas, now, orders);
    }
}

impl KillCollect {
    /// A tick with the obstacles now.
    pub fn step(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        orders: &mut Orders,
    ) {
        self.step_within(world, profile, areas, None, now, orders);
    }

    /// [`Self::step`] with the owner's search radius over the Collect page's.
    pub fn step_within(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        search_radius: Option<u32>,
        now: Ms,
        orders: &mut Orders,
    ) {
        let radius = f64::from(search_radius.unwrap_or(profile.collect.search_radius));
        // The collector's box, looked for once for both its asks.
        let found = OnceCell::new();
        let near = || *found.get_or_init(|| self.collect.best(world, profile, areas, now, radius));
        let hold = Self::hold(world, profile, radius, now, near);
        if self
            .killer
            .acquire(world, profile, areas, now, hold)
            .is_none()
        {
            self.committed = None;
            // Any box on the map; with "Prioritize boxes" those in the radius first, and no route.
            let prioritize = profile.collect.prioritize_boxes;
            let radius = if prioritize { radius } else { f64::INFINITY };
            self.collect
                .step_within(world, profile, areas, !prioritize, radius, now, orders);
            return;
        }
        // At a box: still, firing on.
        if self.collect.waiting(world, now) {
            self.killer
                .fight(world, profile, areas, now, Fight::Still, orders);
            return;
        }
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        // The collector's box: the one it went for while still worth it and no other much
        // nearer, or the best one now.
        let candidate = near();
        let go = candidate.filter(|b| {
            let is_committed = Some(&b.hash) == self.committed.as_ref();
            let slack = if is_committed {
                (radius * 0.5).min(COMMITMENT_SLACK)
            } else {
                0.0
            };
            if distance(here, (b.x, b.y)) > radius + slack {
                return false;
            }
            if is_committed {
                return true;
            }
            let Some((npc, row, npc_radius)) = self.killer.target(world, profile) else {
                return false;
            };
            let low = npc.hull_share() < ALMOST_DEAD;
            let far_from_npc =
                distance(npc.motion.at(now), (b.x, b.y)) > IGNORE_BOXES_RANGE.min(2.0 * npc_radius);
            let ignored = row.flags.contains(&NpcFlag::IgnoreBoxes) && far_from_npc;
            // A box of a lower priority (a higher number) waits for the kill.
            let box_priority = self
                .collect
                .box_row(profile, &b.detail)
                .map_or(0, |s| s.priority);
            !(low || box_priority > row.priority || ignored)
        });
        match go {
            Some(target) => {
                self.committed = Some(target.hash.clone());
                self.collect
                    .collect(world, profile, areas, target, now, orders);
                self.killer
                    .fight(world, profile, areas, now, Fight::StillAttackMode, orders);
            }
            None => {
                self.committed = None;
                self.killer
                    .fight(world, profile, areas, now, Fight::Orbit, orders);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{BoxSettings, NpcRow};
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{AddBoxCommand, Message, ShipCreateCommand, ShipInitializationCommand};

    /// A hero at 5000/5000 fighting a Streuner of priority 5 at 5600/5000, a box at 5200/5000 of
    /// priority `box_priority`: whether it goes for the box.
    fn diverts(box_priority: i32) -> bool {
        let (world, profile) = scene(box_priority, 5600, 5200);
        let mut module = KillCollect::new(1);
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert_eq!(module.target(), Some(1));
        module.committed.is_some()
    }

    #[test]
    fn a_box_of_a_lower_priority_waits_for_the_kill() {
        assert!(diverts(5));
        assert!(diverts(1));
        assert!(!diverts(6));
    }

    /// Seen against OpenOrbit: a box the server never gave kept the hero on it, firing at a
    /// Streuner out of range, as long as the box stayed.
    #[test]
    fn a_box_it_went_for_is_left_once_its_retries_are_spent() {
        let (mut world, profile) = scene(0, 5775, 5000);
        let mut module = KillCollect::new(1);
        module.committed = Some("b".into());
        world.entities.get_mut("b").unwrap().retries = profile.collect.max_retries;
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert_eq!(orders.collect.as_deref(), Some("b"), "still asked");

        // Its wait over, the last retry spent.
        world.entities.get_mut("b").unwrap().retries = profile.collect.max_retries + 1;
        let mut orders = Orders::default();
        module.tick(&world, &profile, 2000, &mut orders);
        assert_eq!((module.committed.as_deref(), orders.collect), (None, None));
        assert!(orders.move_to.is_some(), "goes for the Streuner");
    }

    /// Mid-fight a box much nearer than the one it went for takes its place.
    #[test]
    fn a_much_nearer_box_replaces_the_one_it_went_for() {
        let (mut world, profile) = scene(0, 5600, 5400);
        let mut module = KillCollect::new(1);
        module.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(module.committed.as_deref(), Some("b"));
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "n".into(),
                boxType: "BONUS_BOX".into(),
                x: 5050,
                y: 5000,
            }),
            0,
        );
        let mut orders = Orders::default();
        module.tick(&world, &profile, 100, &mut orders);
        assert_eq!(module.committed.as_deref(), Some("n"));
        assert_eq!(orders.move_to, Some((5050, 5000)));
    }

    /// No NPC: any box on the map, with "Prioritize boxes" those in the radius first.
    #[test]
    fn with_no_npc_it_collects_beyond_the_radius_with_prioritize_boxes_the_radius_first() {
        let (mut world, mut profile) = scene(5, 5600, 9000);
        profile.npc_killer.npcs.clear();
        profile.collect.boxes.insert(
            "PIRATE_BOOTY".into(),
            BoxSettings {
                collect: true,
                priority: 9,
                ..BoxSettings::default()
            },
        );
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "near".into(),
                boxType: "PIRATE_BOOTY".into(),
                x: 5500,
                y: 5000,
            }),
            0,
        );
        let target = |world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            KillCollect::new(1).tick(world, profile, 0, &mut orders);
            orders.move_to
        };
        assert_eq!(
            target(&world, &profile),
            Some((9000, 5000)),
            "priority first"
        );
        profile.collect.prioritize_boxes = true;
        assert_eq!(
            target(&world, &profile),
            Some((5500, 5000)),
            "the radius first"
        );
        world.entities.remove("near");
        assert_eq!(
            target(&world, &profile),
            Some((9000, 5000)),
            "then beyond it"
        );
    }

    /// The hero at 5000/5000, a Streuner of priority 5 at `npc_x`/5000, a BONUS_BOX of
    /// `box_priority` at `box_x`/5000.
    fn scene(box_priority: i32, npc_x: i32, box_x: i32) -> (World, Profile) {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: 5000,
            y: 5000,
            speed: 400,
            ..Default::default()
        });
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 1,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                x: npc_x,
                y: 5000,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "b".into(),
                boxType: "BONUS_BOX".into(),
                x: box_x,
                y: 5000,
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.npc_killer.npcs.insert(
            "-=[ Streuner ]=-".into(),
            NpcRow {
                kill: true,
                priority: 5,
                ..NpcRow::default()
            },
        );
        profile.collect.boxes.insert(
            "BONUS_BOX".into(),
            BoxSettings {
                collect: true,
                priority: box_priority,
                ..BoxSettings::default()
            },
        );
        (world, profile)
    }
}
