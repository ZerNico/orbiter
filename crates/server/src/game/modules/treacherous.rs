//! The Treacherous Domain module on the gate engine (see [`super::gate`]): the world boss's map.
//! While the world boss's event runs, the ship goes to its company's X-1 (X-8 with "Prefer the
//! outpost entry"; on any X-1 or X-8 it stays and looks there) and jumps the Treacherous Domain's
//! portal, asking for the world boss's info while it isn't there. Inside, the Harbingers are fought
//! (about 5 minutes) until the Dreadfyre Fortress comes, then its Guardians (the beacons,
//! deactivated ones left alone) before the Fortress itself; boxes are collected with the map clear;
//! with nothing to do it waits by the heal zone, and with the hull low it flies there and heals
//! until it's back (instead of the engine's repair), while the Fortress is up. Once the Fortress
//! and its Guardians are gone, the battle's over: the boxes collected and out by the portal that
//! comes. Destroyed inside, it goes back in ("Re-enter after dying"), or sits out the rest of the
//! event's window. It has no day, no "no attempts" action and no Auto Rotation rule.
//!
//! The maps are 471 Easy and 472 Normal by 238 on X-1 and X-8, 482 by 239 on either; the names the
//! client's (`DREADFYRE_FORTRESS`, `DREADFYRE_GUARDIAN`); guesses: the Guardians are the beacons;
//! the heal zone is the nearest healing pod on the map, else its middle ("Healing at center"), the
//! ship within 500 of it; the retreat starts below the account's "Repair below" and ends at its
//! "Repair until"; the way out is any portal on the map not known to lead in; the boss's status
//! reads "Dreadfyre Fortress (45% - Tier 3)". The way out is taken only once the battle's over: the
//! return portal can't be told from another.

use super::gate::{
    Entry, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn, exit_portal, on_or_out,
};
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::company::{company_map, is_base};
use crate::game::geometry::{Nearest, distance};
use crate::game::requests;
use crate::game::said::Shown;
use crate::game::world::{Ms, Portal, World, due, map_name};
use std::collections::BTreeMap;

/// The Treacherous Domain module.
pub type TreacherousDomain = GateRun<Td>;

impl TreacherousDomain {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Td::default(), seed)
    }
}

/// The Treacherous Domain's maps (Easy, Normal and the one portal 239 leads to); one map each, no
/// waves.
static TD: Gate = Gate {
    key: "treacherous_domain",
    maps: &[471, 472, 482],
    entry: Entry::Picked,
};
/// The designs of the portals into it.
const ENTRY_DESIGNS: [i32; 2] = [238, 239];

/// The boss and its Guardians (the beacons), by the client's names.
const BOSS: &str = "Dreadfyre Fortress";
const GUARDIAN: &str = "Dreadfyre Guardian";
/// The Harbingers' phase before the boss comes.
const HARBINGER: Ms = 300_000;
/// The heal zone (guesses): a healing pod; in it within this of its middle.
const HEAL_POD: &str = "healing_pod";
const HEAL_RADIUS: f64 = 500.0;
/// The world boss's info asked for again after this long without it.
const INFO_GAP: Ms = 10_000;
/// The world boss's window, opened to ask for its info.
const BOSS_WINDOW: &str = "publicWorldBoss";

/// The Treacherous Domain kind: the event's state and what it reads of the battle.
#[derive(Default)]
pub struct Td {
    /// The world boss's event runs.
    open: bool,
    /// Inside since, and the hero's deaths then.
    entered: Option<(Ms, u32)>,
    /// The boss seen, and gone with its Guardians.
    boss_seen: bool,
    boss_dead: bool,
    /// Flying to the heal zone and healing there.
    healing: bool,
    /// Destroyed inside without re-entering: out until the event's window is over.
    sitting_out: bool,
    /// The heal zone's middle.
    heal: (i32, i32),
    /// The world boss's info last asked for, and whether its window was opened.
    info_at: Option<Ms>,
    window: bool,
    status: Shown,
}

/// An NPC whose name has `part`, alive; the nearest.
fn npc(world: &World, part: &str, now: Ms) -> Option<i32> {
    let here = world.hero_at(now).unwrap_or((0, 0));
    (world.ships.values())
        .filter(|n| n.npc && n.name.contains(part) && n.hull.is_none_or(|(hp, _)| hp > 0))
        .nearest(here, |s| s.motion.at(now))
        .map(|n| n.user_id)
}

impl Td {
    /// The status, logged when it changes.
    fn show(&mut self, what: String) {
        self.status.show(Self::NAME, what);
    }

    /// Before the boss: how long it's still to come.
    fn harbinger(&self, now: Ms) -> String {
        let since = self.entered.map_or(now, |(at, _)| at);
        let left = (since + HARBINGER).saturating_sub(now);
        if left > 0 {
            format!("Waiting for boss spawn ({}s)", left / 1000)
        } else {
            "Boss should spawn soon...".into()
        }
    }

    /// What the fight's at.
    fn fighting(&self, world: &World) -> String {
        if self.boss_dead {
            return "Cleaning up remaining NPCs".into();
        }
        let target = (world.attacking.or(world.selected)).and_then(|id| world.ships.get(&id));
        match target {
            Some(n) if n.name.contains(GUARDIAN) => {
                format!("Deactivating beacon ({})", n.name)
            }
            Some(n) if n.name.contains(BOSS) => {
                let (hp, max, tier) = world.boss.health.unwrap_or_default();
                if max > 0 {
                    format!("{BOSS} ({}% - Tier {tier})", hp * 100 / max)
                } else {
                    format!("{BOSS} (Tier {tier})")
                }
            }
            _ => {
                let npcs = world.ships.values().filter(|n| n.npc).count();
                format!("Killing NPCs ({npcs}) + collecting boxes")
            }
        }
    }

    /// The entry: the company's X-8 with "Prefer the outpost entry", else its X-1.
    fn entry(world: &World, profile: &Profile) -> Option<u32> {
        let slot = if profile.treacherous_domain.prefer_outpost_entry {
            8
        } else {
            1
        };
        company_map(slot, world.hero.as_ref()?.faction)
    }
}

impl GateKind for Td {
    const NAME: &'static str = "treacherous domain";

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world.map_id.filter(|m| TD.maps.contains(m)).map(|_| &TD)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.status.now = None;
        self.open = world.boss_event_on(now);
        if self.inside(world).is_none() {
            // Just out: destroyed in there?
            if let Some((_, deaths)) = self.entered.take() {
                let died = world.hero_deaths > deaths || world.death.is_some();
                if died && !profile.treacherous_domain.reenter_on_death {
                    self.sitting_out = true;
                    tracing::info!(
                        "{}: Destroyed inside - REENTER_ON_DEATH is off, sitting out this window",
                        Self::NAME
                    );
                } else if died {
                    self.show("Re-entering after death".into());
                }
            }
            self.healing = false;
            // Waiting on an X-1 or X-8 for the portal: the world boss's info asked for.
            let waiting = world.map_id.is_some_and(is_base)
                && !world
                    .portals
                    .values()
                    .any(|p| ENTRY_DESIGNS.contains(&p.design));
            if self.open
                && !self.sitting_out
                && waiting
                && !world.boss.raid_info
                && due(self.info_at, INFO_GAP, now)
            {
                self.info_at = Some(now);
                if !self.window {
                    self.window = true;
                    orders.windows.push(BOSS_WINDOW);
                }
                orders.request(requests::boss_info());
            }
            return false;
        }
        // Just in.
        if self.entered.is_none() {
            self.entered = Some((now, world.hero_deaths));
            (self.boss_seen, self.boss_dead, self.healing) = (false, false, false);
        }
        let here = world.hero_at(now).unwrap_or((0, 0));
        self.heal = (world.stations.values())
            .filter(|s| s.kind == HEAL_POD)
            .map(|s| (s.x, s.y))
            .nearest(here, |&p| p)
            .unwrap_or(world.middle());
        let boss = npc(world, BOSS, now).is_some();
        self.boss_seen |= boss;
        // Down: gone with its Guardians, and its health not said above 0.
        let health = world.boss.health.is_some_and(|(hp, _, _)| hp > 0);
        if self.boss_seen
            && !self.boss_dead
            && !boss
            && !health
            && npc(world, GUARDIAN, now).is_none()
        {
            tracing::info!("{}: {BOSS} down", Self::NAME);
            self.boss_dead = true;
        }
        // Below the retreat: to the heal zone, while the boss isn't down.
        let hp = world.hero_hull();
        let below = f64::from(profile.safety.repair_hp_below_percent) / 100.0;
        if !self.healing && !self.boss_dead && hp > 0.0 && hp < below {
            self.healing = true;
        }
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        _now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        if !self.open {
            self.sitting_out = false;
            return Outside::Wait("Gate not open, waiting for next window".into());
        }
        if self.sitting_out {
            return Outside::Wait(
                "Destroyed this window - not re-entering (re-enter on death is off)".into(),
            );
        }
        let Some(map) = world.map_id else {
            return Outside::Took;
        };
        if is_base(map) {
            if world
                .portals
                .values()
                .any(|p| ENTRY_DESIGNS.contains(&p.design))
            {
                self.show("Jumping into Treacherous Domain".into());
            } else {
                self.show(format!("On {}, waiting for TD portal", map_name(map)));
            }
        } else if let Some(to) = Self::entry(world, profile) {
            self.show(format!("Traveling to {}", map_name(to)));
        }
        Outside::Go(&TD)
    }

    /// Where it is on any X-1 or X-8, else the company's entry; while the event runs.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        if !self.open || self.sitting_out {
            return None;
        }
        match world.map_id {
            Some(map) if is_base(map) => Some(map),
            _ => Self::entry(world, profile),
        }
    }

    /// A portal of the Treacherous Domain's designs, unless the atlas knows it leads elsewhere
    ///.
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        let leads = &floor.leads;
        (world.portals.iter())
            .find(|(id, p)| {
                ENTRY_DESIGNS.contains(&p.design)
                    && leads.get(id).is_none_or(|to| gate.maps.contains(to))
            })
            .map(|(_, p)| p)
    }

    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: true,
            collect_before_jump: true,
            ..Tuning::default()
        }
    }

    /// One map, no wave after it: out only once the battle's over.
    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        on_or_out(None, npcs || !self.boss_dead, || {
            self.exit_portal(world, gate, leads)
        })
    }

    /// The engine's way out, else any portal not known to lead in (its return portal, a guess).
    fn exit_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        exit_portal(world, gate, leads).or_else(|| {
            (world.portals.iter())
                .find(|(id, _)| leads.get(id).is_none_or(|to| !gate.maps.contains(to)))
                .map(|(_, p)| p)
        })
    }

    /// With the boss up: a Guardian first, then the boss.
    fn target(&mut self, world: &World, _profile: &Profile, _gate: &Gate, now: Ms) -> Option<i32> {
        if !self.boss_seen || self.boss_dead {
            return None;
        }
        npc(world, GUARDIAN, now).or_else(|| npc(world, BOSS, now))
    }

    /// Deactivated beacons.
    fn skip_npcs(&self, world: &World, _profile: &Profile, _now: Ms) -> Vec<i32> {
        (world.ships.values())
            .filter(|n| n.npc && n.name.contains(GUARDIAN))
            .filter(|n| n.hull.is_some_and(|(hp, _)| hp <= 0))
            .map(|n| n.user_id)
            .collect()
    }

    /// Healing: to the heal zone and there until back at "Repair until"; the engine's left out
    /// meanwhile.
    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if !self.healing {
            return false;
        }
        let Some(hero) = &world.hero else {
            return false;
        };
        let hp = world.hero_hull();
        if self.boss_dead || hp >= f64::from(profile.safety.repair_hp_until_percent) / 100.0 {
            self.healing = false;
            self.show("Healed, resuming combat".into());
            return true;
        }
        let pct = (hp * 100.0) as i32;
        if distance(hero.motion.at(now), self.heal) > HEAL_RADIUS {
            self.show(format!("Flying to healing zone ({pct}% HP)"));
            if distance(hero.motion.to, self.heal) > HEAL_RADIUS / 2.0 {
                orders.move_to = Some(self.heal);
            }
        } else {
            self.show(format!("Healing at center ({pct}% HP)"));
        }
        true
    }

    /// What it's at.
    fn after_inside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        now: Ms,
        _orders: &mut Orders,
    ) {
        let npcs = world.ships.values().any(|n| n.npc);
        let portal = !world.portals.is_empty();
        let boxes = world.entities.values().any(|e| e.kind == "box");
        let what = if npcs {
            self.fighting(world)
        } else if !self.boss_dead && !boxes {
            self.harbinger(now)
        } else if !portal && boxes && self.boss_dead {
            "Boss dead - collecting remaining boxes".into()
        } else if !portal && boxes {
            "Collecting between phases".into()
        } else if !portal {
            "Battle complete - staying for rewards".into()
        } else if boxes {
            "Collecting BIRTHDAY boxes".into()
        } else if repairing {
            "Repairing before portal".into()
        } else {
            "Waiting on permanent return portal".into()
        };
        self.show(what);
    }

    /// By the heal zone.
    fn idle_point(&self, _world: &World) -> (i32, i32) {
        self.heal
    }

    fn status(&self) -> Option<String> {
        self.status.now.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{gate_tick, hero, spawn, with_hero};
    use orbiter_protocol::{
        Message, ShipCreateCommand, ShipDestroyedCommand, WorldBossInfoCommand,
        WorldBossInfoUpdateCommand,
    };

    /// The hero on `map` at (1000, 1000), the world boss's event on or not.
    fn world(map: i32, open: bool) -> World {
        let mut world = with_hero(hero(map));
        world.features.insert(BOSS_WINDOW.into(), true);
        if open {
            world.apply(
                &Message::WorldBossInfoCommand(WorldBossInfoCommand {
                    timeToEventEnd: 86_400,
                    currHealth: 800,
                    maxHealth: 1000,
                    currTier: 2,
                    ..Default::default()
                }),
                0,
            );
        }
        world
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: format!("-=[ {name} ]=-"),
                npc: true,
                x,
                y: 1000,
                ..Default::default()
            },
        );
    }

    fn portal(world: &mut World, id: i32, x: i32, design: i32) {
        world.portals.insert(id, Portal { x, y: 1000, design });
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::TreacherousDomain,
            ..Profile::default()
        }
    }

    fn tick(td: &mut TreacherousDomain, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(td, world, profile, &Setup::default(), now)
    }

    fn status(td: &TreacherousDomain) -> String {
        td.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn the_world_boss_info_keeps_its_health_and_tier_and_the_event_runs_by_it() {
        let mut w = world(1, true);
        assert!(w.boss_event_on(0));
        assert_eq!(w.boss.health, Some((800, 1000, 2)));
        w.apply(
            &Message::WorldBossInfoUpdateCommand(WorldBossInfoUpdateCommand {
                currHealth: 400,
                maxHealth: 1000,
                currTier: 3,
            }),
            0,
        );
        assert_eq!(w.boss.health, Some((400, 1000, 3)));
        // Its time over, or its feature gone: not on.
        assert!(!w.boss_event_on(86_400_000));
        w.features.insert(BOSS_WINDOW.into(), false);
        assert!(!w.boss_event_on(0));
        // The hero's deaths are counted once each.
        let destroyed = Message::ShipDestroyedCommand(ShipDestroyedCommand {
            destroyedUserId: 1,
            ..Default::default()
        });
        w.apply(&destroyed, 0);
        w.apply(&destroyed, 0);
        assert_eq!(w.hero_deaths, 1);
    }

    #[test]
    fn outside_it_waits_for_the_event_then_goes_to_the_x1_and_jumps_the_portal() {
        let profile = profile();
        let atlas = Default::default();
        let mut td = TreacherousDomain::new(1);
        // Not on: nowhere.
        let closed = world(2, false);
        tick(&mut td, &closed, &profile, 0);
        assert_eq!(status(&td), "Gate not open, waiting for next window");
        assert_eq!(td.travel(&closed, &profile, &atlas, 0), None);
        // On: to the X-1, or the X-8 preferred.
        let away = world(2, true);
        tick(&mut td, &away, &profile, 0);
        assert_eq!(td.travel(&away, &profile, &atlas, 0), Some(1));
        assert_eq!(status(&td), "Traveling to 1-1");
        let mut outpost = profile.clone();
        outpost.treacherous_domain.prefer_outpost_entry = true;
        assert_eq!(td.travel(&away, &outpost, &atlas, 0), Some(20));
        // On an X-8 already: it looks there; no portal: the world boss's info asked for.
        let mut x8 = world(20, true);
        assert_eq!(td.travel(&x8, &profile, &atlas, 0), Some(20));
        let orders = tick(&mut td, &x8, &profile, 0);
        assert_eq!(status(&td), "On 1-8, waiting for TD portal");
        assert!(orders.requests.contains(&requests::boss_info()));
        assert_eq!(orders.windows, [BOSS_WINDOW]);
        assert!(
            !tick(&mut td, &x8, &profile, 5000)
                .requests
                .contains(&requests::boss_info())
        );
        assert!(
            tick(&mut td, &x8, &profile, 10_000)
                .requests
                .contains(&requests::boss_info())
        );
        // Its portal (not another): jumped.
        portal(&mut x8, 1, 5000, 1);
        portal(&mut x8, 2, 1100, 239);
        let orders = tick(&mut td, &x8, &profile, 20_000);
        assert!(orders.jump);
        assert_eq!(status(&td), "Jumping into Treacherous Domain");
    }

    #[test]
    fn inside_the_harbingers_then_the_guardians_before_the_fortress() {
        let profile = profile();
        let mut td = TreacherousDomain::new(1);
        let mut w = world(482, true);
        assert!(td.in_gate(&w));
        assert!(!td.revive_in_gate(&w));
        tick(&mut td, &w, &profile, 0);
        assert_eq!(status(&td), "Waiting for boss spawn (300s)");
        tick(&mut td, &w, &profile, 301_000);
        assert_eq!(status(&td), "Boss should spawn soon...");
        // Harbingers: the engine's pick.
        npc(&mut w, 10, "Dreadfyre Harbinger", 1500);
        tick(&mut td, &w, &profile, 302_000);
        assert_eq!(status(&td), "Killing NPCs (1) + collecting boxes");
        let mut kind = Td::default();
        kind.pre_tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(kind.target(&w, &profile, &TD, 0), None);
        // The Fortress and its Guardians: the nearest live Guardian, then the Fortress.
        npc(&mut w, 11, "Dreadfyre Fortress", 3000);
        npc(&mut w, 12, "Dreadfyre Guardian", 2500);
        npc(&mut w, 13, "Dreadfyre Guardian", 1200);
        w.ships.get_mut(&13).unwrap().hull = Some((0, 100));
        kind.pre_tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(kind.target(&w, &profile, &TD, 0), Some(12));
        assert_eq!(kind.skip_npcs(&w, &Profile::default(), 0), [13]);
        w.ships.remove(&12);
        assert_eq!(kind.target(&w, &profile, &TD, 0), Some(11));
        w.attacking = Some(11);
        assert_eq!(kind.fighting(&w), "Dreadfyre Fortress (80% - Tier 2)");
        w.attacking = Some(12);
        // Gone with its Guardians, but its health still said above 0: not down yet.
        w.ships.remove(&11);
        w.ships.remove(&13);
        kind.pre_tick(&w, &profile, 0, &mut Orders::default());
        assert!(!kind.boss_dead);
        // Down: the battle's over, the rest cleaned up.
        w.boss.health = Some((0, 1000, 2));
        kind.pre_tick(&w, &profile, 0, &mut Orders::default());
        assert!(kind.boss_dead);
        assert_eq!(kind.target(&w, &profile, &TD, 0), None);
        assert_eq!(kind.fighting(&w), "Cleaning up remaining NPCs");
    }

    #[test]
    fn the_way_out_is_taken_only_once_the_battle_is_over() {
        let profile = profile();
        let mut td = TreacherousDomain::new(1);
        let mut w = world(471, true);
        portal(&mut w, 1, 1050, 8);
        // The map clear before the boss: it stays by the heal zone.
        let orders = tick(&mut td, &w, &profile, 0);
        assert!(!orders.jump);
        assert!(status(&td).starts_with("Waiting for boss spawn"));
        // The boss seen and gone: out by the portal there.
        npc(&mut w, 11, "Dreadfyre Fortress", 3000);
        tick(&mut td, &w, &profile, 1000);
        w.ships.remove(&11);
        w.boss.health = Some((0, 1000, 2));
        let orders = tick(&mut td, &w, &profile, 2000);
        assert!(orders.jump);
        assert_eq!(status(&td), "Waiting on permanent return portal");
        // No portal: staying for the rewards.
        w.portals.clear();
        tick(&mut td, &w, &profile, 3000);
        assert_eq!(status(&td), "Battle complete - staying for rewards");
    }

    #[test]
    fn with_the_hull_low_it_heals_at_the_heal_zone_instead_of_fighting() {
        let mut profile = profile();
        (
            profile.safety.repair_hp_below_percent,
            profile.safety.repair_hp_until_percent,
        ) = (40, 80);
        let mut td = TreacherousDomain::new(1);
        let mut w = world(472, true);
        npc(&mut w, 11, "Dreadfyre Fortress", 3000);
        w.hero.as_mut().unwrap().hitpoints = 30_000;
        let orders = tick(&mut td, &w, &profile, 0);
        let (width, height) = w.size();
        assert_eq!(orders.move_to, Some((width / 2, height / 2)));
        assert!(orders.fire.is_none() && orders.select.is_none());
        assert_eq!(status(&td), "Flying to healing zone (30% HP)");
        // There: healing, until back at "Repair until".
        let hero = w.hero.as_mut().unwrap();
        hero.motion = crate::game::world::Motion::still(width / 2 + 100, height / 2);
        let orders = tick(&mut td, &w, &profile, 1000);
        assert_eq!(orders.move_to, None);
        assert_eq!(status(&td), "Healing at center (30% HP)");
        w.hero.as_mut().unwrap().hitpoints = 85_000;
        tick(&mut td, &w, &profile, 2000);
        assert_eq!(status(&td), "Healed, resuming combat");
        tick(&mut td, &w, &profile, 3000);
        assert!(status(&td).starts_with("Killing NPCs") || status(&td).contains("Fortress"));
    }

    #[test]
    fn destroyed_inside_it_sits_out_the_window_unless_it_re_enters() {
        let atlas = Default::default();
        for reenter in [true, false] {
            let mut profile = profile();
            profile.treacherous_domain.reenter_on_death = reenter;
            let mut td = TreacherousDomain::new(1);
            let inside = world(482, true);
            tick(&mut td, &inside, &profile, 0);
            // Revived on the X-1, one death on.
            let mut home = world(1, true);
            home.hero_deaths = 1;
            tick(&mut td, &home, &profile, 1000);
            if reenter {
                assert_eq!(td.travel(&home, &profile, &atlas, 1000), Some(1));
                assert_eq!(status(&td), "On 1-1, waiting for TD portal");
            } else {
                assert_eq!(td.travel(&home, &profile, &atlas, 1000), None);
                assert_eq!(
                    status(&td),
                    "Destroyed this window - not re-entering (re-enter on death is off)"
                );
                // The window over: in again next time.
                tick(&mut td, &world(1, false), &profile, 2000);
                tick(&mut td, &home, &profile, 3000);
                assert_eq!(td.travel(&home, &profile, &atlas, 3000), Some(1));
            }
        }
        // Out through the portal (no death): in again.
        let profile = profile();
        let mut td = TreacherousDomain::new(1);
        tick(&mut td, &world(482, true), &profile, 0);
        let home = world(1, true);
        tick(&mut td, &home, &profile, 1000);
        assert_eq!(td.travel(&home, &profile, &atlas, 1000), Some(1));
    }
}
