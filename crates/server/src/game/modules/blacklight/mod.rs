//! The Black Light modules (Behemoth, Invoke and Strokelight, one config between them): on a BL map
//! it waits at the boss's spot for its respawn, kills the boss, then its boxes and the adds left in
//! its area, and moves on to the next BL map of the rotation; Behemoth and Invoke clear a flooded
//! field first, and Invoke plans its maps by the respawns it queued, from a home map. The names,
//! the spots and the boxes are guesses: the spot is the map's centre until the boss is seen, then
//! where it was. The field gates, the lap, Behemoth's drag, Invoke's planner, Strokelight's rules,
//! the PvP helper and the learnt times each have a file here. Pure, like every module.

mod behemoth;
mod enemy;
mod field;
mod invoke;
mod lap;
mod strokelight;
mod times;

pub use times::{BlTimes, BossTimes};

use std::collections::BTreeMap;

use super::KillCollect;
use super::collect::with_boxes;
use super::ebg::Cloak;
use super::npc_killer::npc_key;
use super::pvp::Engagement;
use super::quest::bare;
use crate::api::{BlSettings, NpcFlag, NpcRow, Profile};
use crate::game::atlas::Atlas;
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::company::{BL_MAPS, bl_map, is_bl_map};
use crate::game::geometry::{Nearest, along, distance};
use crate::game::pathfinder::{Area, obstacles};
use crate::game::rng::Rng;
use crate::game::world::{Ms, Ship, World, due, map_name, secs};
use behemoth::Drag;
use field::{Clearing, Field};
use lap::Gather;
use strokelight::Strokelight;
use times::Learnt;

/// A kite or lap ring's next place this far round.
const RING_STEP: f64 = std::f64::consts::PI / 6.0;
/// The bosses and their adds, by bare name.
const BEHEMOTH: &str = "mindfire behemoth";
const INVOKE: &str = "invoke xvi";
const STROKELIGHT: &str = "strokelight barrage";
const ATTEND: &str = "attend ix";
const IMPULSE: &str = "impulse ii";
const ABIDE: &str = "abide i";
const STEADFAST: &str = "steadfast iii";
const ROCKET: &str = "barrage seeker rocket";
/// The NPCs the table is seeded with: bosses first.
const SEEDED: [(&str, i32); 8] = [
    (BEHEMOTH, 0),
    (INVOKE, 0),
    (STROKELIGHT, 0),
    (ATTEND, 10),
    (IMPULSE, 10),
    (ABIDE, 10),
    (STEADFAST, 10),
    (ROCKET, 10),
];
const SEED_RADIUS: u32 = 600;
/// The boss boxes.
const BOSS_BOXES: [&str; 3] = ["SOLAR_CLASH", "MINDFIRE_BEHEMOTH_BOX_2", INVOKE_BOX];
/// Invoke's own box, collected anywhere on the map (Invoke roams).
const INVOKE_BOX: &str = "INVOKE_XVI_BOX_2";
/// Behemoth's and Strokelight's respawn.
const RESPAWN: Ms = 900_000;
/// The spot before the boss is seen: the map's centre.
const CENTRE: (i32, i32) = (10_400, 6_400);
/// No new add is taken on until this long after the boss is due.
const AFTER_SPAWN: Ms = 25_000;
/// Invoke waits this near its waiting point.
const INVOKE_WAIT: f64 = 150.0;
/// A new place on the spot every 1 to 2 s.
const ROAM_EVERY: Ms = 1000;
/// At a portal within this.
const AT_PORTAL: f64 = 200.0;
/// A boss gone this soon after the hero died isn't a kill, unless it was destroyed.
const DEATH_GRACE: Ms = 30_000;
/// The P.E.T.'s combat beacon gear, wanted at most this long.
const BEACON_HOLD: Ms = 30_000;
/// A-BL, shot first at a boss for this long.
const ABL: &str = "ammunition_laser_a-bl";
const ABL_FIRST: Ms = 2000;
const LASERS: &str = "ammunition_laser_";
/// A cloak only this long out of a fight; the trip's cloak waited for at most this long before the
/// map change goes on without it.
const CLOAK_CALM: Ms = 5000;
const CLOAK_TRIP_WAIT: Ms = 15_000;
/// Kept this far in from the map's edges.
const EDGE: i32 = 300;
/// The repair hold keeps this far off the boss, moving again once it's nearer than the lesser
///.
const REPAIR_OFF_BOSS: f64 = 1500.0;
const REPAIR_BOSS_NEAR: f64 = 1000.0;
const REPAIR_AT: f64 = 20.0;
/// The locator's ping counts this long; within this of it, it's been reached.
const LOCATOR_FRESH: Ms = 10_000;
const LOCATOR_REACHED: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Boss {
    Behemoth,
    Invoke,
    Strokelight,
}

impl Boss {
    fn name(self) -> &'static str {
        match self {
            Self::Behemoth => BEHEMOTH,
            Self::Invoke => INVOKE,
            Self::Strokelight => STROKELIGHT,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Behemoth => "Behemoth",
            Self::Invoke => "Invoke",
            Self::Strokelight => "Strokelight",
        }
    }

    fn respawn(self, s: &BlSettings) -> Ms {
        match self {
            Self::Invoke => secs(s.invoke.respawn_s),
            _ => RESPAWN,
        }
    }

    /// Waits in the roam config, else the attack one.
    fn waits_in_roam(self, s: &BlSettings) -> bool {
        match self {
            Self::Behemoth => s.behemoth.wait_in_roam_config,
            Self::Invoke => s.invoke.wait_in_roam_config,
            Self::Strokelight => false,
        }
    }

    /// The adds cleared before moving on, with "Maps to clear on" and "Clean Impulse".
    fn leftovers(self, clear_here: bool, impulse: bool) -> Vec<&'static str> {
        let mut names = Vec::new();
        if clear_here {
            match self {
                Self::Behemoth => names.push(ATTEND),
                Self::Strokelight => names.extend([ABIDE, STEADFAST]),
                Self::Invoke => {}
            }
        }
        if impulse {
            names.push(IMPULSE);
        }
        names
    }
}

/// The map after `map`: 3-2-1 with "Rotate maps" on, else 1-2-3; the ones not to visit skipped.
fn next_map(s: &BlSettings, map: u32) -> Option<u32> {
    let visit = &s.map.maps_to_visit;
    let order: Vec<u32> = if s.map.rotation {
        BL_MAPS.iter().rev().copied().collect()
    } else {
        BL_MAPS.to_vec()
    };
    let at = order.iter().position(|&m| m == map);
    let start = at.map_or(0, |i| i + 1);
    (0..order.len())
        .map(|k| order[(start + k) % order.len()])
        .find(|m| visit.contains(m))
}

/// The rows it works with: the BL NPCs seeded into the table (a row the user changed is kept), the
/// bosses fought whoever else does. With Use SAB-50 off, no NPC here gets SAB.
fn bl_row(profile: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    let mut row = table.cloned().unwrap_or_default();
    if !ship.npc {
        return row;
    }
    let name = bare(&ship.name);
    if let Some(&(_, priority)) = SEEDED.iter().find(|(n, _)| *n == name) {
        let untouched = NpcRow {
            maps: row.maps.clone(),
            ..NpcRow::default()
        };
        if row == untouched {
            row.kill = true;
            row.radius = SEED_RADIUS;
            row.priority = priority;
        }
        if priority == 0 {
            for flag in [NpcFlag::IgnoreOwnership, NpcFlag::IgnoreAttacked] {
                if !row.flags.contains(&flag) {
                    row.flags.push(flag);
                }
            }
        }
    }
    if !profile.blacklight.ammo.sab && !row.flags.contains(&NpcFlag::NoSab) {
        row.flags.push(NpcFlag::NoSab);
    }
    row
}

pub struct Blacklight {
    boss: Boss,
    kill: KillCollect,
    /// The BL map to be on (the working map it sets), and the map it was on last tick, since.
    work: Option<u32>,
    map: Option<u32>,
    arrived: Ms,
    /// Where the boss was last seen, per map.
    spots: BTreeMap<u32, (i32, i32)>,
    /// What it learns, kept across restarts.
    learnt: Learnt,
    /// The boss in sight, and the ships destroyed as last seen: gone with one more, it's
    /// killed.
    boss_id: Option<i32>,
    destroyed: u32,
    /// The boss killed here, when.
    killed_at: Option<Ms>,
    /// The hero's deaths as last seen, the ones on this map, the last one's time.
    deaths: Option<u32>,
    death_count: u32,
    died_at: Option<Ms>,
    field: Field,
    /// The place on the spot flown to, until when.
    roam: Option<((i32, i32), Ms)>,
    /// Cloak settings: the CL04K kept; a map change waiting for the trip's cloak, since; the
    /// last fight.
    cloak: Cloak,
    trip: Option<(u32, Ms)>,
    fought_at: Ms,
    /// The damage beacon placed for this spawn, wanted until.
    beacon_used: bool,
    beacon_until: Option<Ms>,
    /// A-BL due at the next boss, shot since.
    abl_due: bool,
    abl_since: Option<Ms>,
    /// The PvP helper's fights.
    pvp: Engagement,
    /// Waiting for the group given up on this arrival.
    group_given_up: bool,
    strokelight: Strokelight,
    dragging: Drag,
    /// The Impulse held while clearing, since.
    held_impulse: Option<(i32, Ms)>,
    gather: Gather,
    /// Map settings › Safety, as last read; the repair hold and where it waits.
    safety: bool,
    repair_hold: Option<Option<(i32, i32)>>,
    /// Flying to the locator's ping; the map held for it, said.
    locator_hunt: bool,
    locator_said: bool,
    status: String,
    rng: Rng,
}

impl Blacklight {
    pub fn new(boss: Boss, seed: u64) -> Self {
        Self {
            boss,
            kill: {
                let mut kill = KillCollect::new(seed);
                kill.host(Some(Box::new(bl_row)), Some(with_boxes(&BOSS_BOXES)));
                kill
            },
            work: None,
            map: None,
            arrived: 0,
            spots: BTreeMap::new(),
            learnt: Learnt::default(),
            boss_id: None,
            destroyed: 0,
            killed_at: None,
            deaths: None,
            death_count: 0,
            died_at: None,
            field: Field::default(),
            roam: None,
            cloak: Cloak::default(),
            trip: None,
            fought_at: 0,
            beacon_used: false,
            beacon_until: None,
            abl_due: true,
            abl_since: None,
            pvp: Engagement::new(seed.rotate_left(17)),
            group_given_up: false,
            strokelight: Strokelight::default(),
            dragging: Drag::default(),
            held_impulse: None,
            gather: Gather::default(),
            safety: false,
            repair_hold: None,
            locator_hunt: false,
            locator_said: false,
            status: "Starting".into(),
            rng: Rng::new(seed),
        }
    }

    fn spot(&self, map: u32) -> (i32, i32) {
        self.spots.get(&map).copied().unwrap_or(CENTRE)
    }

    /// Within the spot's radius.
    fn in_area(&self, s: &BlSettings, map: u32, at: (i32, i32)) -> bool {
        distance(self.spot(map), at) <= f64::from(s.map.npc_radius)
    }

    /// When the boss is next due on `map`, 0 unknown: Invoke's soonest queued respawn.
    fn due(&self, map: u32) -> Ms {
        match self.boss {
            Boss::Invoke => (self.learnt.respawns.get(&map))
                .and_then(|r| r.iter().min().copied())
                .unwrap_or(0),
            _ => self.learnt.next_spawn.get(&map).copied().unwrap_or(0),
        }
    }

    /// The map to start on: the working map if it's a BL map to visit, else Invoke's home, else the
    /// company's, else the first to visit.
    fn first_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        let s = &profile.blacklight;
        let visit = &s.map.maps_to_visit;
        if let Some(map) = profile.working_map.filter(|m| visit.contains(m)) {
            return Some(map);
        }
        // The company not known yet: waited for.
        let faction = world.hero.as_ref()?.faction;
        let company = bl_map(faction)?;
        let home = (self.boss == Boss::Invoke && s.invoke.use_home_map)
            .then(|| self.home(s, faction))
            .flatten();
        home.or(Some(company).filter(|m| visit.contains(m)))
            .or_else(|| BL_MAPS.into_iter().find(|m| visit.contains(m)))
    }

    /// Moving on, after the trip's cloak with Buy cloak on main NPC death and the boss killed.
    fn change_map_cloaked(&mut self, s: &BlSettings, to: u32, why: &str, now: Ms) {
        if s.cloak.buy_on_main_npc_death && self.killed_at.is_some() && self.work != Some(to) {
            if self.trip.is_none() {
                tracing::info!(
                    "{}: Cloak: up for the trip to the next map",
                    self.boss.label()
                );
                self.trip = Some((to, now));
            }
            return;
        }
        self.change_map(to, why, now);
    }

    fn change_map(&mut self, to: u32, why: &str, now: Ms) {
        self.trip = None;
        self.beacon_used = false;
        self.beacon_until = None;
        self.abl_due = true;
        self.abl_since = None;
        self.learnt.travel_from = self.map.map(|m| (m, now));
        tracing::info!(
            "{}: changing map to {} ({why})",
            self.boss.label(),
            map_name(to)
        );
        self.work = Some(to);
        self.killed_at = None;
        self.death_count = 0;
        self.field = Field::default();
        self.roam = None;
    }

    /// A new map: the boss and its kill are this map's.
    fn arrive(&mut self, map: u32, now: Ms) {
        if self.map != Some(map) {
            self.learnt.trip_over(map, now);
            self.map = Some(map);
            self.arrived = now;
            self.boss_id = None;
            self.killed_at = None;
            self.field = Field::default();
            self.roam = None;
            self.group_given_up = false;
        }
    }

    /// The boss seen, gone, killed; the hero's deaths.
    fn watch(&mut self, world: &World, s: &BlSettings, map: u32, now: Ms) {
        let deaths = world.hero_deaths;
        if self.deaths.is_some_and(|d| deaths > d) {
            self.death_count += deaths - self.deaths.unwrap_or(deaths);
            self.died_at = Some(now);
        }
        self.deaths = Some(deaths);
        let boss = self.boss_ship(world, now);
        match (boss, self.boss_id) {
            (Some(b), _) => {
                if self.boss_id != Some(b.user_id) {
                    tracing::info!("{}: spawned on {}", self.boss.label(), map_name(map));
                    self.learnt.spawn_seen = Some(now);
                    self.beacon_until = None;
                    if self.boss == Boss::Strokelight && s.ammo.double_lock_on_spawn {
                        tracing::info!("strokelight: spawned - lock + attack sent twice");
                        self.strokelight.lock = Some((b.user_id, 2));
                    }
                }
                self.boss_id = Some(b.user_id);
                self.killed_at = None;
                self.spots.insert(map, b.motion.at(now));
            }
            (None, Some(_)) => {
                let hero_died = world.death.is_some()
                    || self
                        .died_at
                        .is_some_and(|d| now.saturating_sub(d) < DEATH_GRACE);
                // Gone from sight counts too.
                if world.destroyed > self.destroyed || !hero_died {
                    let respawn = now + self.boss.respawn(s);
                    tracing::info!(
                        "{}: killed on {}, next in {} s",
                        self.boss.label(),
                        map_name(map),
                        self.boss.respawn(s) / 1000
                    );
                    self.killed_at = Some(now);
                    self.learnt.killed(map, respawn, now);
                    (self.abl_due, self.abl_since) = (true, None);
                }
                (self.boss_id, self.learnt.spawn_seen) = (None, None);
            }
            (None, None) => {}
        }
        self.destroyed = world.destroyed;
        // Respawns past are the boss up (or missed).
        for queue in self.learnt.respawns.values_mut() {
            queue.retain(|&t| t > now);
        }
    }

    /// The boss in sight, the nearest.
    fn boss_ship<'w>(&self, world: &'w World, now: Ms) -> Option<&'w Ship> {
        let here = world.hero_at(now)?;
        (world.ships.values())
            .filter(|s| s.npc && bare(&s.name) == self.boss.name())
            .filter(|s| !self.strokelight.skipped.contains_key(&s.user_id))
            .nearest(here, |s| s.motion.at(now))
    }

    /// The NPCs named so in the spot's area.
    fn in_field<'w>(
        &self,
        world: &'w World,
        s: &BlSettings,
        map: u32,
        names: &[&str],
        now: Ms,
    ) -> Vec<&'w Ship> {
        (world.ships.values())
            .filter(|n| n.npc && names.contains(&bare(&n.name).as_str()))
            .filter(|n| self.in_area(s, map, n.motion.at(now)))
            .collect()
    }

    /// Other players within the NPC clear radius of the spot.
    fn players(&self, world: &World, s: &BlSettings, map: u32, now: Ms) -> u32 {
        let hero = world.hero_id();
        let n = (world.ships.values())
            .filter(|p| !p.npc && Some(p.user_id) != hero)
            .filter(|p| self.in_area(s, map, p.motion.at(now)))
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// The boxes to collect now: Collect boxes on, the boss down (or the ship on the spot) and no
    /// BL boss in sight; every box the profile collects within twice the NPC clear radius of the
    /// spot (Invoke's own box anywhere on the map), a boss box only with the EXP boost at the
    /// minimum.
    fn boss_boxes(&self, world: &World, profile: &Profile, map: u32, now: Ms) -> Vec<String> {
        let s = &profile.blacklight;
        let Some(hero) = &world.hero else {
            return Vec::new();
        };
        let here = hero.motion.at(now);
        let exp = (world.boosted.iter())
            .filter(|(kind, _)| is_experience(kind))
            .map(|(_, &v)| config_percent(v))
            .max()
            .unwrap_or(0);
        let boss_up = (world.ships.values()).any(|n| {
            n.npc
                && [BEHEMOTH, INVOKE, STROKELIGHT].contains(&bare(&n.name).as_str())
                && !self.strokelight.skipped.contains_key(&n.user_id)
        });
        let ok = s.collect.collect
            && (self.killed_at.is_some() || self.in_area(s, map, here))
            && !boss_up;
        if !ok {
            return Vec::new();
        }
        let exp_ok = s.collect.min_exp_boost == 0 || exp >= s.collect.min_exp_boost;
        let reach = 2.0 * f64::from(s.map.npc_radius);
        (world.entities.values())
            .filter(|e| e.kind == "box")
            .filter(|e| {
                self.kill
                    .box_row(profile, &e.detail)
                    .is_some_and(|b| b.collect)
            })
            .filter(|e| exp_ok || !BOSS_BOXES.contains(&e.detail.as_str()))
            .filter(|e| {
                distance(self.spot(map), (e.x, e.y)) <= reach
                    || (self.boss == Boss::Invoke && e.detail == INVOKE_BOX)
            })
            .map(|e| e.hash.clone())
            .collect()
    }

    /// Not a new add from the damage beacon's lead before the boss is due until 25 s after overdue
    /// longer, the boss is taken to be up elsewhere or missed.
    fn add_window_open(&self, s: &BlSettings, map: u32, now: Ms) -> bool {
        let due = self.due(map);
        let lead = secs(s.pet.spawn_beacon_s);
        due == 0 || now + lead <= due || now >= due + AFTER_SPAWN
    }

    /// The NPC to fight, first that applies: Strokelight's rocket anywhere on the map; the field
    /// gate's (an Impulse the one held, else none while a gate is on); the boss; none while the
    /// boxes are collected; an add on the spot; one attacking the ship while Invoke hunts; an
    /// Impulse (Clean Impulse); any NPC on the spot. The one fought already is kept within its
    /// tier. Adds only outside the spawn's window.
    fn pick(
        &self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        map: u32,
        collecting: bool,
        now: Ms,
    ) -> Option<i32> {
        let s = &profile.blacklight;
        let (gate, impulse) = (self.field.clearing, self.held_impulse.map(|(id, _)| id));
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let current = self.kill.target();
        let ok = |n: &&Ship| {
            n.npc
                && !self.strokelight.skipped.contains_key(&n.user_id)
                && self.kill.eligible(world, profile, n, areas, now)
        };
        if let Some((id, _)) = self
            .strokelight
            .lock
            .filter(|(id, _)| world.ships.contains_key(id))
        {
            return Some(id);
        }
        let nearest = |list: Vec<&Ship>| -> Option<i32> {
            (list.into_iter())
                .nearest(here, |s| s.motion.at(now))
                .map(|n| n.user_id)
        };
        // The Barrage Seeker Rocket over any target.
        let rockets = (world.ships.values())
            .filter(|n| bare(&n.name) == ROCKET)
            .filter(ok)
            .collect();
        if let Some(id) = nearest(rockets) {
            return Some(id);
        }
        let window = self.add_window_open(s, map, now);
        let best = |list: Vec<&Ship>| -> Option<i32> {
            if !window {
                return None;
            }
            if let Some(c) = current.filter(|c| list.iter().any(|n| n.user_id == *c)) {
                return Some(c);
            }
            nearest(list)
        };
        let named = |names: &[&str]| -> Vec<&Ship> {
            (self.in_field(world, s, map, names, now).into_iter())
                .filter(|n| ok(n))
                .collect()
        };
        if let Some(what) = gate {
            if what == Clearing::Impulse && impulse.is_some() {
                return impulse.filter(|_| window);
            }
            let names: &[&str] = match what {
                Clearing::Impulse => &[IMPULSE],
                Clearing::Attend => &[ATTEND],
            };
            // Nothing else while the field is cleared.
            return best(named(names));
        }
        if let Some(b) = self.boss_ship(world, now).filter(|b| ok(b)) {
            return Some(b.user_id);
        }
        if collecting {
            return None;
        }
        if let Some(id) = best(named(&[ATTEND, ABIDE, STEADFAST])) {
            return Some(id);
        }
        if self.hunting(s)
            && let Some(id) = self.attacker(world, profile, areas, now)
        {
            return Some(id);
        }
        if s.clear.clean_impulse
            && let Some(id) = best(named(&[IMPULSE]))
        {
            return Some(id);
        }
        let any: Vec<&Ship> = (world.ships.values())
            .filter(ok)
            .filter(|n| self.in_area(s, map, n.motion.at(now)))
            .collect();
        best(any)
    }

    /// The nearest NPC the table kills that is attacking the ship.
    fn attacker(&self, world: &World, profile: &Profile, areas: &[Area], now: Ms) -> Option<i32> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|n| n.npc && n.fires_at(hero.user_id))
            .filter(|n| !self.strokelight.skipped.contains_key(&n.user_id))
            .filter(|n| self.kill.eligible(world, profile, n, areas, now))
            .nearest(here, |s| s.motion.at(now))
            .map(|n| n.user_id)
    }

    /// Moving on: after the death counter's deaths; after a kill and the delay, once no add is left
    /// in the area. Invoke plans its own.
    fn map_change(&mut self, world: &World, s: &BlSettings, map: u32, now: Ms) {
        // Not while the locator reports the boss here.
        if self.locator_fix(world, s, now).is_some() {
            if !self.locator_said {
                tracing::info!(
                    "{}: Not changing map: the locator reports the boss on this map",
                    self.boss.label()
                );
                self.locator_said = true;
            }
            return;
        }
        self.locator_said = false;
        if s.map.enable_death_count && self.death_count >= s.map.death_count {
            self.learnt
                .next_spawn
                .entry(map)
                .or_insert(now + self.boss.respawn(s));
            if let Some(to) = next_map(s, map) {
                self.change_map(to, &format!("{} deaths", self.death_count), now);
            }
            return;
        }
        // After a kill, the base rotation; Invoke plans its own only otherwise.
        let delay = (s.collect.delay_before_map_change_s * 1000.0) as Ms;
        let clear_here = s.clear.maps_to_clean.contains(&map);
        let names = self.boss.leftovers(clear_here, s.clear.clean_impulse);
        let done = self
            .killed_at
            .is_some_and(|k| now.saturating_sub(k) >= delay)
            && self.in_field(world, s, map, &names, now).is_empty();
        if done && let Some(to) = next_map(s, map) {
            self.change_map_cloaked(s, to, "boss killed", now);
            return;
        }
        if self.boss == Boss::Invoke {
            self.plan_invoke(world, s, map, now);
        }
    }

    /// Group members not on this map yet: one in sight is here, else where the group panel says;
    /// ones in a gate, logged out or on a map not known aren't waited for.
    fn group_missing(world: &World, map: u32) -> Vec<String> {
        let (Some(group), Some(hero)) = (&world.group, &world.hero) else {
            return Vec::new();
        };
        (group.members.iter())
            .filter(|(id, m)| **id != hero.user_id && !m.in_gate && !m.logged_out && m.map > 0)
            .filter(|(id, m)| !world.ships.contains_key(id) && m.map != map)
            .map(|(_, m)| m.name.clone())
            .collect()
    }

    /// Waiting at the portal for the group after a jump, at most Longest wait for group (0: no
    /// limit).
    fn wait_for_group(&mut self, world: &World, s: &BlSettings, map: u32, now: Ms) -> bool {
        if !s.wait.wait_for_group || self.group_given_up {
            return false;
        }
        let missing = Self::group_missing(world, map);
        if missing.is_empty() {
            return false;
        }
        let max = secs(s.wait.wait_for_group_max_s);
        if max > 0 && now.saturating_sub(self.arrived) >= max {
            tracing::info!(
                "{}: going on without the group, missing: {}",
                self.boss.label(),
                missing.join(", ")
            );
            self.group_given_up = true;
            return false;
        }
        self.status = format!("Waiting for the group ({})", missing.join(", "));
        true
    }

    /// The damage beacon: on a map to use it on, Place damage beacon before main NPC seconds before
    /// the boss is due, once a spawn.
    fn beacon(&mut self, s: &BlSettings, map: u32, now: Ms) {
        let due = self.due(map);
        let lead = secs(s.pet.spawn_beacon_s);
        if due > 0
            && due.saturating_sub(now) <= lead
            && !self.beacon_used
            && s.pet.maps_to_use_dmg_beacon.contains(&map)
        {
            tracing::info!("{}: damage beacon before the spawn", self.boss.label());
            self.beacon_used = true;
            self.beacon_until = Some(now + BEACON_HOLD);
        }
        if self.beacon_until.is_some_and(|until| now >= until) {
            self.beacon_until = None;
        }
    }

    /// A-BL first and Direct attack over the NPC killer's lasers and lock: A-BL for the first
    /// moments on a boss; with Direct attack off the lasers wait for the lock.
    fn ammo(
        &mut self,
        world: &World,
        s: &BlSettings,
        target: Option<i32>,
        now: Ms,
        o: &mut Orders,
    ) {
        let on_boss = target.is_some() && target == self.boss_id;
        let abl = world.menu.get(ABL).filter(|i| i.available && i.count > 0);
        if s.ammo.abl_first && on_boss && self.abl_due && abl.is_some() {
            (self.abl_due, self.abl_since) = (false, Some(now));
        }
        if on_boss && !due(self.abl_since, ABL_FIRST, now) {
            o.use_items.retain(|i| !i.starts_with(LASERS));
            if abl.is_some_and(|i| !i.selected) {
                o.use_items.push(ABL.into());
            }
        }
        let locking = self
            .strokelight
            .lock
            .is_some_and(|(id, _)| target == Some(id));
        if !s.ammo.direct_attack
            && !locking
            && let Some(fire) = o.fire
            && world.selected != Some(fire.target)
            && world.attacking != Some(fire.target)
        {
            o.fire = None;
        }
    }

    /// The repair hold: the hull under the repair minimum with no fight under way at the boss,
    /// firing stops and the ship waits, out of the boss's reach, in the repair config until the
    /// hull is back at the minimum.
    fn repair_hold(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        let min = f64::from(profile.safety.repair_hp_below_percent);
        let hp = hero.hull_share() * 100.0;
        let label = self.boss.label();
        match self.repair_hold {
            None => {
                let fighting_boss = self.boss_id.is_some() && self.kill.target() == self.boss_id;
                if hp >= min || fighting_boss || world.death.is_some() {
                    return false;
                }
                tracing::info!(
                    "{label}: HP {}% is under the {min}% repair minimum, holding off the fight to repair",
                    hp.round()
                );
                self.repair_hold = Some(None);
            }
            Some(_) if hp >= min => {
                tracing::info!(
                    "{label}: Repair hold over: HP {}% is back at the {min}% repair minimum; back to the fight",
                    hp.round()
                );
                self.repair_hold = None;
                return false;
            }
            Some(_) => {}
        }
        orders.stop_firing = world.attacking.is_some();
        orders.mode = Some(profile.safety.repair_config);
        let here = hero.motion.at(now);
        if let Some(boss) = self.boss_ship(world, now).map(|b| b.motion.at(now)) {
            let point = self.repair_hold.flatten();
            let stale = point.is_none_or(|p| distance(p, boss) < REPAIR_BOSS_NEAR);
            if distance(here, boss) < REPAIR_OFF_BOSS && stale {
                let at = along(boss, here, REPAIR_OFF_BOSS);
                tracing::info!(
                    "{label}: Repairing out of the boss's reach at ({}, {})",
                    at.0,
                    at.1
                );
                self.repair_hold = Some(Some(at));
            }
        }
        if let Some(at) = self
            .repair_hold
            .flatten()
            .filter(|&at| distance(here, at) > REPAIR_AT)
        {
            orders.move_to = Some(at);
        }
        self.roam = None;
        self.status = format!("Repairing (HP {}%)", hp.round());
        true
    }

    /// Where the P.E.T. locator puts the boss on this map: with Find the boss with the P.E.T.
    /// locator, a ping not yet stale.
    fn locator_fix(&self, world: &World, s: &BlSettings, now: Ms) -> Option<(i32, i32)> {
        let (x, y, at) = world.locator?;
        (s.map.hunt_with_locator && x >= 0 && y >= 0 && now.saturating_sub(at) < LOCATOR_FRESH)
            .then_some((x, y))
    }

    /// The locator hunt: the boss not killed and out of sight where the locator pings it, flown to
    /// in the roam config, nothing fought on the way.
    fn hunt_with_locator(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.blacklight;
        let label = self.boss.label();
        let fix = self
            .locator_fix(world, s, now)
            .filter(|_| self.killed_at.is_none());
        let in_sight = self.boss_ship(world, now).is_some();
        let here = world.hero_at(now);
        let (Some(fix), Some(here), false) = (fix, here, in_sight) else {
            if self.locator_hunt {
                let why = if in_sight {
                    ": the boss is in sight"
                } else {
                    ""
                };
                tracing::info!("{label}: Locator hunt over{why}");
                self.locator_hunt = false;
            }
            return false;
        };
        let away = distance(here, fix);
        if away < LOCATOR_REACHED {
            return false;
        }
        if !self.locator_hunt {
            tracing::info!(
                "{label}: The locator puts the boss at ({}, {}), {}u away and out of sight: flying there in the roam config",
                fix.0,
                fix.1,
                away.round()
            );
            self.locator_hunt = true;
        }
        orders.stop_firing = world.attacking.is_some();
        orders.mode = Some(profile.configs.roam);
        orders.move_to = Some(fix);
        self.roam = None;
        self.status = format!("Hunting {label} by the locator, {}u away", away.round());
        true
    }

    /// Nothing to fight or collect: after a jump, wait; the boss dead, hold for the map change;
    /// else to the spot: at the nearest portal with "Wait on portal" while the spawn is further off
    /// than "Start waiting before spawn", else a place within the radius of the spot, a new one
    /// every 1 to 2 s with "Roam on spot"; Invoke still in the middle of its zone.
    fn idle(&mut self, world: &World, profile: &Profile, map: u32, now: Ms, orders: &mut Orders) {
        let s = &profile.blacklight;
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        orders.mode = Some(if self.boss.waits_in_roam(s) {
            profile.configs.roam
        } else {
            profile.configs.offensive
        });
        let boss = self.boss.label();
        if now.saturating_sub(self.arrived) < secs(s.wait.wait_after_jump_s) {
            self.status = "Waiting after the jump".into();
            return;
        }
        if self.killed_at.is_some() {
            self.status = format!("{boss} dead, waiting for the map change");
            return;
        }
        let due = self.due(map);
        let left = (due > now).then(|| (due - now) / 1000);
        let spawn = left.map_or(String::new(), |l| format!(", spawn in {l} s"));
        let early =
            s.wait.time_to_spawn_s > 0 && left.is_some_and(|l| l >= s.wait.time_to_spawn_s.into());
        let calm = now.saturating_sub(self.fought_at) >= CLOAK_CALM;
        if early && s.wait.wait_on_portal {
            let portal = world.nearest_portal(here);
            if let Some(at) = portal {
                if distance(here, at) > AT_PORTAL {
                    orders.move_to = Some(at);
                }
                // Buy cloak after being uncloaked.
                if s.cloak.rebuy && calm {
                    self.cloak.tick(world, true, boss, now, orders);
                }
                self.status = format!("Waiting for {boss} at the portal{spawn}");
                return;
            }
        }
        // Buy cloak on NPCs cleared: nothing left on the spot.
        let spot = self.spot(map);
        if s.cloak.buy_on_npcs_cleared && calm {
            let left =
                (world.ships.values()).any(|n| n.npc && self.in_area(s, map, n.motion.at(now)));
            if !left {
                self.cloak.tick(world, true, boss, now, orders);
            }
        }
        // Wait on preferred zone: early, a place in the zone painted on this map.
        let zone = (profile.preferred.get(&map)).filter(|z| !z.is_empty());
        if early
            && s.wait.wait_on_preferred_zone
            && let Some(zone) = zone
        {
            let size = world.size();
            if !zone.contains(here, size)
                && self.roam.is_none_or(|(at, _)| !zone.contains(at, size))
            {
                let cells: Vec<_> = zone.cells().collect();
                let cell = cells[(self.rng.unit() * cells.len() as f64) as usize % cells.len()];
                let at = zone.inner_point(cell, (self.rng.unit(), self.rng.unit()), size);
                self.roam = Some((at, now + ROAM_EVERY));
            }
            if let Some((at, _)) = self.roam.filter(|_| !zone.contains(here, size)) {
                orders.move_to = Some(at);
            }
            self.status = format!("Waiting for {boss} in the preferred zone{spawn}");
            return;
        }
        // Invoke roams the map: it waits in the middle of its zone, the preferred zone painted
        // on this map or else the spot, still.
        if self.boss == Boss::Invoke {
            self.roam = None;
            let at = zone.and_then(|z| z.middle(world.size())).unwrap_or(spot);
            if distance(here, at) > INVOKE_WAIT {
                orders.move_to = Some(at);
            }
            self.status = format!("Waiting for {boss} on {}{spawn}", map_name(map));
            return;
        }
        let radius = f64::from(s.map.npc_radius);
        let roam_on_spot = s.wait.roam_on_spot;
        let inside = distance(here, spot) <= radius;
        let stale = self.roam.is_none_or(|(_, until)| now >= until);
        if (!inside && self.roam.is_none()) || (roam_on_spot && stale) {
            let angle = self.rng.unit() * std::f64::consts::TAU;
            let r = self.rng.unit() * radius * 0.8;
            let at = (
                spot.0 + (r * angle.cos()) as i32,
                spot.1 + (r * angle.sin()) as i32,
            );
            let every = ROAM_EVERY + (self.rng.unit() * ROAM_EVERY as f64) as Ms;
            self.roam = Some((at, now + every));
        }
        if let Some((at, _)) = self.roam {
            if inside && !roam_on_spot {
                self.roam = None;
            } else {
                orders.move_to = Some(at);
            }
        }
        self.status = format!("Waiting for {boss} on {}{spawn}", map_name(map));
    }

    /// The tick on the BL map it works on, or on the way there.
    fn tick_on(
        &mut self,
        world: &World,
        profile: &Profile,
        map: u32,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.blacklight;
        if !is_bl_map(map) || self.work != Some(map) {
            // On the way: nothing fought or collected.
            let npcs = (world.ships.values()).filter(|s| s.npc).map(|s| s.user_id);
            self.kill.skip(npcs.collect());
            self.kill
                .skip_boxes(world.entities.keys().cloned().collect());
            self.kill.tick(world, profile, now, orders);
            self.status = match self.work {
                Some(w) => format!("Travelling to {}", map_name(w)),
                None => "No BL map to visit".into(),
            };
            return;
        }
        self.arrive(map, now);
        self.watch(world, s, map, now);
        self.ownership(world, s, now);
        self.beacon(s, map, now);
        if world.death.is_some() {
            self.trip = None;
        }
        // The trip's cloak, then on: firing stopped meanwhile.
        if let Some((to, since)) = self.trip {
            let cloaked = world.hero.as_ref().is_some_and(|h| h.cloaked);
            if cloaked || now.saturating_sub(since) >= CLOAK_TRIP_WAIT {
                if !cloaked {
                    tracing::info!(
                        "{}: Cloak: could not get one for the trip",
                        self.boss.label()
                    );
                }
                self.change_map(to, "boss killed, cloaked", now);
                return;
            }
            orders.stop_firing = world.attacking.is_some();
            self.cloak.tick(world, true, self.boss.label(), now, orders);
            self.status = "Cloaking for the trip".into();
            return;
        }
        if self.repair_hold(world, profile, now, orders) {
            (self.gather, self.held_impulse) = (Gather::default(), None);
            return;
        }
        let h = &s.pvp_helper;
        let pvp_on = h.focus_enemy_first || h.focus_enemy_after_big_npcs || h.focus_enemy_last;
        let mut enemy = if pvp_on {
            self.enemy(world, profile, now)
        } else {
            None
        };
        // Focus enemy before killing big BL map NPCs.
        if h.focus_enemy_first
            && let Some(enemy) = enemy.take()
        {
            self.fight_enemy(world, enemy, now, orders);
            return;
        }
        let gate = self.field_gate(world, s, map, now);
        let areas = obstacles(world, profile);
        if gate == Some(Clearing::Impulse) {
            self.clearing_impulse(world, profile, &areas, map, now);
        } else {
            self.held_impulse = None;
        }
        let boxes = self.boss_boxes(world, profile, map, now);
        let collecting = !boxes.is_empty();
        if gate.is_none() && !collecting && self.hunt_with_locator(world, profile, now, orders) {
            if self.pvp.target().is_some() {
                self.pvp
                    .drop_target("hunting the boss by the locator", world);
            }
            return;
        }
        let wanted = self.pick(world, profile, &areas, map, collecting, now);
        let big = gate.is_some() || (wanted.is_some() && wanted == self.boss_id);
        // Focus enemy after killing big BL map NPCs, or after all of them.
        if !big
            && !collecting
            && ((h.focus_enemy_after_big_npcs) || (h.focus_enemy_last && wanted.is_none()))
            && let Some(enemy) = enemy
        {
            self.fight_enemy(world, enemy, now, orders);
            return;
        }
        if self.pvp.target().is_some() {
            self.pvp.drop_target("no longer the focus", world);
        }
        // Nothing else to do: waiting for the group at the nearest portal, answering what shoots
        // the ship.
        let group_wait = wanted.is_none() && !collecting && self.wait_for_group(world, s, map, now);
        let wanted = if group_wait {
            self.attacker(world, profile, &areas, now)
        } else {
            wanted
        };
        let npcs = (world.ships.values())
            .filter(|s| s.npc && Some(s.user_id) != wanted)
            .map(|s| s.user_id);
        self.kill.skip(npcs.collect());
        // Collect while fighting within: a box this near, not a boss box, picked up mid-fight
        // (not while clearing the field).
        let detour = s.collect.collect_detour_radius;
        let detouring = wanted.is_some() && !collecting && gate.is_none() && s.collect.collect;
        let detouring = detouring && detour > 0;
        let here = world.hero_at(now);
        let on_the_way = |hash: &String| {
            (world.entities.get(hash)).is_some_and(|e| {
                e.kind == "box"
                    && !BOSS_BOXES.contains(&e.detail.as_str())
                    && here.is_some_and(|h| distance(h, (e.x, e.y)) <= f64::from(detour))
            })
        };
        let other_boxes = (world.entities.keys())
            .filter(|h| !((collecting && boxes.contains(h)) || (detouring && on_the_way(h))));
        self.kill.skip_boxes(other_boxes.cloned().collect());
        if wanted.is_some() || collecting {
            self.roam = None;
            let radius = detouring.then_some(detour);
            (self.kill).step_within(world, profile, &areas, radius, now, orders);
            self.ammo(world, s, wanted, now, orders);
            self.strokelight.lock = self
                .strokelight
                .lock
                .and_then(|(id, left)| (left > 1).then_some((id, left - 1)));
            if wanted.is_some() {
                self.fought_at = now;
            }
            let target = wanted.and_then(|id| world.ships.get(&id));
            self.status = match target {
                Some(n) => {
                    let hp = n.hp_note();
                    let why = if gate.is_some() {
                        " - clearing the field"
                    } else {
                        ""
                    };
                    format!("Killing {}{hp}{why}", n.name)
                }
                None => format!("Collecting {} box(es)", boxes.len()),
            };
            self.drag(world, s, wanted, now, orders);
            self.lap_step(world, profile, &areas, wanted, now, orders);
            self.collect_hold(world, s, wanted, now);
        } else {
            self.dragging = Drag::default();
            self.gather = Gather::default();
            if group_wait {
                self.roam = None;
                let here = world.hero_at(now).unwrap_or((0, 0));
                let portal = world.nearest_portal(here);
                if let Some(at) = portal.filter(|&at| distance(here, at) > AT_PORTAL) {
                    orders.move_to = Some(at);
                }
            } else {
                self.idle(world, profile, map, now, orders);
            }
        }
        if now < self.strokelight.collect_until {
            orders.mode = Some(profile.configs.collect);
        }
        if !collecting {
            self.map_change(world, s, map, now);
        }
    }
}

/// How far an NPC is kept fighting: its row's radius and the Impulse drop buffer.
fn drop_range(profile: &Profile, npc: &Ship) -> f64 {
    let buffer = profile.blacklight.invoke.impulse_drop_buffer;
    let table = profile.npc_killer.npcs.get(&npc_key(&npc.name));
    f64::from(bl_row(profile, npc, table).radius + buffer)
}

/// On the map, away from its edges.
fn on_map(world: &World, (x, y): (i32, i32)) -> bool {
    let (w, h) = world.size();
    x >= EDGE && y >= EDGE && x <= w - EDGE && y <= h - EDGE
}

/// An EXP booster's attribute: "experience", "xp", "_xp", "xp_".
fn is_experience(kind: &str) -> bool {
    let k = kind.to_lowercase();
    k.contains("experience") || k == "xp" || k.contains("_xp") || k.contains("xp_")
}

/// A boost as the settings count it: a fraction up to 3 is times 100, more is a percentage already.
fn config_percent(v: f32) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    let v = f64::from(v);
    let pct = if v <= 3.0 { v * 100.0 } else { v };
    pct.round() as u32
}

impl Module for Blacklight {
    /// The BL map it works on.
    fn travel(&mut self, world: &World, profile: &Profile, _: &Atlas, _: Ms) -> Option<u32> {
        self.safety = profile.blacklight.map.safety;
        let visit = &profile.blacklight.map.maps_to_visit;
        if self.work.is_none_or(|w| !visit.contains(&w)) {
            self.work = self.first_map(world, profile);
        }
        self.work.or(profile.working_map)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.blacklight;
        self.safety = s.map.safety;
        let (Some(map), Some(_)) = (world.map_id, &world.hero) else {
            self.status = "Waiting for the map".into();
            return;
        };
        if self.work.is_none() {
            self.work = self.first_map(world, profile);
        }
        self.learnt.load(world, self.boss);
        self.tick_on(world, profile, map, now, orders);
        self.learnt.persist(self.boss);
    }

    fn status(&self, _: &Profile) -> Option<String> {
        Some(self.status.clone())
    }

    fn pet_gear(&self) -> Option<i16> {
        self.beacon_until.map(|_| gear::BEACON_COMBAT)
    }

    fn bl_times(&mut self) -> Option<BlTimes> {
        self.learnt.to_save.take()
    }

    /// Map settings › Safety: off, the safety leaves the ship to the module (its repair hold).
    fn safety(&self, _world: &World) -> bool {
        self.safety
    }

    fn joined(&mut self) {
        self.map = None;
        self.boss_id = None;
        self.destroyed = 0;
        self.deaths = None;
        self.field = Field::default();
        self.roam = None;
        self.trip = None;
        self.repair_hold = None;
        (self.gather, self.held_impulse) = (Gather::default(), None);
        self.locator_hunt = false;
        self.pvp.joined();
    }
}

/// Worlds for the BL tests.
#[cfg(test)]
mod testing {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    pub(super) fn world(map: i32, faction: i32, x: i32, y: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: faction,
            x,
            y,
            speed: 500,
            ..Default::default()
        })
    }

    pub(super) fn ship(world: &mut World, id: i32, name: &str, npc: bool, x: i32, y: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                npc,
                userName: name.into(),
                x,
                y,
                ..Default::default()
            },
        );
    }

    /// The ship destroyed: gone, one more counted.
    pub(super) fn destroy(world: &mut World, id: i32) {
        world.ships.remove(&id);
        world.destroyed += 1;
    }

    /// The NPC it locks onto or fires at.
    pub(super) fn aimed(o: &Orders) -> Option<i32> {
        o.fire.map(|f| f.target).or(o.select.map(|s| s.target))
    }

    /// Invoke's field flooded with Impulse (more than one): clearing.
    pub(super) fn flooded(profile: &mut Profile) {
        let i = &mut profile.blacklight.invoke;
        (i.max_impulse_in_field, i.impulse_clear_target) = (1, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::game::testing::orders_of;
    use orbiter_protocol::{AddBoxCommand, Message};

    #[test]
    fn rotates_3_2_1_or_1_2_3_over_the_maps_to_visit() {
        let mut s = BlSettings::default();
        assert_eq!(next_map(&s, 308), Some(307));
        assert_eq!(next_map(&s, 306), Some(308));
        s.map.rotation = false;
        assert_eq!(next_map(&s, 306), Some(307));
        assert_eq!(next_map(&s, 308), Some(306));
        s.map.maps_to_visit = vec![306, 308];
        assert_eq!(next_map(&s, 306), Some(308));
        // Off the cluster: the first to visit.
        assert_eq!(next_map(&s, 1), Some(306));
        // Only one: that one.
        s.map.maps_to_visit = vec![307];
        assert_eq!(next_map(&s, 307), Some(307));
        s.map.maps_to_visit.clear();
        assert_eq!(next_map(&s, 307), None);
    }

    #[test]
    fn starts_on_the_working_map_or_the_companys() {
        let mut profile = Profile::default();
        let w = world(5, 2, 1000, 1000);
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(307));
        let o = orders_of(&mut module, &w, &profile, 0);
        assert!(o.select.is_none() && o.collect.is_none());
        assert_eq!(module.status, "Travelling to 2-BL");
        profile.working_map = Some(308);
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(308));
        // A map not visited is left for one that is.
        profile.blacklight.map.maps_to_visit = vec![306];
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(306));
    }

    #[test]
    fn waits_on_the_spot_kills_the_boss_and_moves_on() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let w = world(306, 1, 2000, 2000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        // Off the spot: to a place within its radius.
        let at = orders_of(&mut module, &w, &profile, 0)
            .move_to
            .expect("to the spot");
        assert!(distance(at, CENTRE) <= 700.0);
        assert_eq!(module.status, "Waiting for Behemoth on 1-BL");
        // The boss, fought; its place is the spot now.
        let mut w = world(306, 1, 9000, 6000);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9500, 6200);
        ship(&mut w, 51, "-=[ Attend IX ]=-", true, 9400, 6100);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(50));
        assert!(
            module
                .status
                .starts_with("Killing -=[ Mindfire Behemoth ]=-")
        );
        assert_eq!(module.spot(306), (9500, 6200));
        // Killed: the Attend left on the spot next (the killer picks again after a second),
        // then on to 3-BL after the delay.
        destroy(&mut w, 50);
        orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(module.due(306), 2000 + RESPAWN);
        let o = orders_of(&mut module, &w, &profile, 3000);
        assert_eq!(aimed(&o), Some(51));
        destroy(&mut w, 51);
        orders_of(&mut module, &w, &profile, 4000);
        assert_eq!(module.status, "Behemoth dead, waiting for the map change");
        assert_eq!(module.work, Some(306));
        orders_of(&mut module, &w, &profile, 4600);
        assert_eq!(module.work, Some(308));
        assert_eq!(
            module.travel(&w, &profile, &Atlas::known(), 4600),
            Some(308)
        );
    }

    #[test]
    fn collects_the_boss_boxes_before_moving_on() {
        let mut profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 0);
        destroy(&mut w, 50);
        w.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "b1".into(),
                boxType: "MINDFIRE_BEHEMOTH_BOX_2".into(),
                x: 9400,
                y: 6100,
            }),
            1000,
        );
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.status, "Collecting 1 box(es)");
        assert!(o.move_to.is_some() || o.collect.is_some());
        orders_of(&mut module, &w, &profile, 9000);
        assert_eq!(module.work, Some(306));
        // Collect boxes off: on after the delay.
        profile.blacklight.collect.collect = false;
        orders_of(&mut module, &w, &profile, 9000);
        assert_eq!(module.work, Some(308));
    }

    #[test]
    fn a_boss_out_of_sight_is_a_kill_unless_the_hero_just_died() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 60, "-=[ Strokelight Barrage ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 0);
        w.ships.remove(&60);
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.killed_at, Some(1000));
        assert_eq!(module.due(306), 1000 + RESPAWN);
        // The hero died 29 s ago: not a kill.
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 60, "-=[ Strokelight Barrage ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 0);
        w.hero_deaths = 1;
        orders_of(&mut module, &w, &profile, 1000);
        w.ships.remove(&60);
        orders_of(&mut module, &w, &profile, 30_000);
        assert_eq!(module.killed_at, None);
        // Destroyed, though: a kill.
        ship(&mut w, 61, "-=[ Strokelight Barrage ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 30_500);
        destroy(&mut w, 61);
        orders_of(&mut module, &w, &profile, 31_000);
        assert_eq!(module.killed_at, Some(31_000));
    }

    #[test]
    fn the_seeker_rocket_goes_before_everything() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            50,
            "-=[ Strokelight Barrage ]=-",
            true,
            CENTRE.0 + 100,
            CENTRE.1,
        );
        ship(
            &mut w,
            51,
            "-=[ Barrage Seeker Rocket ]=-",
            true,
            CENTRE.0 - 500,
            CENTRE.1,
        );
        let o = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(aimed(&o), Some(51));
    }

    #[test]
    fn no_new_add_from_the_beacon_lead_until_25_s_after_the_spawn() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            51,
            "-=[ Attend IX ]=-",
            true,
            CENTRE.0 + 100,
            CENTRE.1,
        );
        module.learnt.next_spawn.insert(306, 100_000);
        assert_eq!(
            aimed(&orders_of(&mut module, &w, &profile, 85_000)),
            Some(51)
        );
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.learnt.next_spawn.insert(306, 100_000);
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 91_000)), None);
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 124_000)), None);
        assert_eq!(
            aimed(&orders_of(&mut module, &w, &profile, 125_000)),
            Some(51)
        );
    }

    #[test]
    fn every_box_collected_near_the_spot_with_no_boss_up() {
        let mut profile = Profile::default();
        profile
            .collect
            .boxes
            .entry("BONUS_BOX".into())
            .or_default()
            .collect = true;
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        for (hash, kind, x) in [
            ("bonus", "BONUS_BOX", CENTRE.0 + 1200),
            ("far", "BONUS_BOX", CENTRE.0 + 1500),
            ("other", "CARGO_BOX", CENTRE.0 + 100),
        ] {
            w.apply(
                &Message::AddBoxCommand(AddBoxCommand {
                    hash: hash.into(),
                    boxType: kind.into(),
                    x,
                    y: CENTRE.1,
                }),
                0,
            );
        }
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.killed_at = Some(0);
        assert_eq!(module.boss_boxes(&w, &profile, 306, 0), ["bonus"]);
        // Any BL boss in sight: none.
        ship(&mut w, 50, "-=[ Invoke XVI ]=-", true, 1000, 1000);
        assert!(module.boss_boxes(&w, &profile, 306, 0).is_empty());
    }

    #[test]
    fn the_group_is_waited_for_only_with_nothing_to_fight() {
        use crate::game::world::{Group, Member};
        let mut profile = Profile::default();
        profile.blacklight.wait.wait_for_group = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        w.group = Some(Group {
            members: [(
                9,
                Member {
                    name: "mate".into(),
                    map: 307,
                    ..Member::default()
                },
            )]
            .into(),
            ..Group::default()
        });
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            CENTRE.0 + 100,
            CENTRE.1,
        );
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 0)), Some(50));
        destroy(&mut w, 50);
        orders_of(&mut module, &w, &profile, 1000);
        orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(module.status, "Waiting for the group (mate)");
    }

    #[test]
    fn the_death_counter_moves_on() {
        let mut profile = Profile::default();
        profile.blacklight.map.enable_death_count = true;
        profile.blacklight.map.death_count = 2;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(307, 2, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        orders_of(&mut module, &w, &profile, 0);
        w.hero_deaths = 1;
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.work, Some(307));
        w.hero_deaths = 2;
        orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(module.work, Some(306));
    }

    #[test]
    fn invoke_collects_its_own_box_anywhere_on_the_map() {
        let profile = Profile::default();
        let mut w = world(306, 1, 10_400, 6_400);
        for (hash, kind) in [("own", INVOKE_BOX), ("other", "MINDFIRE_BEHEMOTH_BOX_2")] {
            w.apply(
                &Message::AddBoxCommand(AddBoxCommand {
                    hash: hash.into(),
                    boxType: kind.into(),
                    x: 1000,
                    y: 1000,
                }),
                0,
            );
        }
        let mut invoke = Blacklight::new(Boss::Invoke, 1);
        invoke.killed_at = Some(0);
        assert_eq!(invoke.boss_boxes(&w, &profile, 306, 0), ["own"]);
        let mut behemoth = Blacklight::new(Boss::Behemoth, 1);
        behemoth.killed_at = Some(0);
        assert!(behemoth.boss_boxes(&w, &profile, 306, 0).is_empty());
    }

    #[test]
    fn a_cloak_for_the_trip_after_the_kill_then_on() {
        let mut profile = Profile::default();
        profile.blacklight.cloak.buy_on_main_npc_death = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 1000);
        destroy(&mut w, 50);
        orders_of(&mut module, &w, &profile, 2000);
        orders_of(&mut module, &w, &profile, 5000);
        // No cloak held: one bought, the map kept until it's on.
        let o = orders_of(&mut module, &w, &profile, 5100);
        assert_eq!(o.buy.as_deref(), Some("equipment_extra_cpu_cl04k-xs"));
        assert_eq!(module.work, Some(306));
        assert_eq!(module.status, "Cloaking for the trip");
        w.hero.as_mut().unwrap().cloaked = true;
        orders_of(&mut module, &w, &profile, 6000);
        assert_eq!(module.work, Some(308));
    }

    #[test]
    fn the_damage_beacon_before_the_spawn_on_its_maps() {
        let mut profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.learnt.next_spawn.insert(306, 60_000);
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.pet_gear(), None);
        orders_of(&mut module, &w, &profile, 50_000);
        assert_eq!(module.pet_gear(), Some(gear::BEACON_COMBAT));
        // Once a spawn; not on a map left out.
        orders_of(&mut module, &w, &profile, 50_000 + BEACON_HOLD);
        assert_eq!(module.pet_gear(), None);
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        profile.blacklight.pet.maps_to_use_dmg_beacon = vec![307];
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.learnt.next_spawn.insert(306, 60_000);
        orders_of(&mut module, &w, &profile, 55_000);
        assert_eq!(module.pet_gear(), None);
    }

    #[test]
    fn waits_for_the_group_at_the_portal_at_most_so_long() {
        use crate::game::world::{Group, Member};
        let mut profile = Profile::default();
        profile.blacklight.wait.wait_for_group = true;
        profile.blacklight.wait.wait_for_group_max_s = 30;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 2000, 2000);
        let member = |map| Member {
            name: "mate".into(),
            map,
            ..Member::default()
        };
        w.group = Some(Group {
            members: [(1, member(306)), (9, member(307))].into(),
            ..Group::default()
        });
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(o.move_to, None);
        assert_eq!(module.status, "Waiting for the group (mate)");
        // Too long: on without it.
        let o = orders_of(&mut module, &w, &profile, 30_000);
        assert!(o.move_to.is_some());
    }

    #[test]
    fn a_bl_first_and_lasers_after_the_lock_without_direct_attack() {
        let mut profile = Profile::default();
        profile.blacklight.ammo.abl_first = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 9000, 6000);
        w.menu.insert(
            ABL.into(),
            crate::game::world::MenuItem {
                available: true,
                count: 5000,
                ..Default::default()
            },
        );
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9300, 6000);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert!(o.select.is_some() && o.fire.is_none());
        assert!(o.use_items.contains(&ABL.to_owned()));
        // Locked: the lasers; A-BL over after its moments.
        w.selected = Some(50);
        let o = orders_of(&mut module, &w, &profile, 1600);
        assert_eq!(o.fire.map(|f| f.target), Some(50));
        let o = orders_of(&mut module, &w, &profile, 1000 + ABL_FIRST + 600);
        assert!(!o.use_items.contains(&ABL.to_owned()));
        profile.blacklight.ammo.direct_attack = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        w.selected = None;
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(o.fire.map(|f| f.target), Some(50));
    }

    #[test]
    fn a_box_near_is_picked_up_mid_fight() {
        let mut profile = Profile::default();
        profile
            .collect
            .boxes
            .entry("BONUS_BOX".into())
            .or_default()
            .collect = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            CENTRE.0 + 500,
            CENTRE.1,
        );
        let bonus = |w: &mut World| {
            w.apply(
                &Message::AddBoxCommand(AddBoxCommand {
                    hash: "b".into(),
                    boxType: "BONUS_BOX".into(),
                    x: CENTRE.0 - 200,
                    y: CENTRE.1,
                }),
                0,
            )
        };
        bonus(&mut w);
        let goes = |o: &Orders| {
            o.collect.as_deref() == Some("b") || o.move_to == Some((CENTRE.0 - 200, CENTRE.1))
        };
        let o = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(aimed(&o), Some(50));
        assert!(goes(&o), "{o:?}");
        // 0: only between fights.
        profile.blacklight.collect.collect_detour_radius = 0;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 0);
        assert!(!goes(&o));
    }

    #[test]
    fn low_hp_holds_off_the_fight_out_of_the_bosss_reach() {
        let mut profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        assert!(!module.safety(&w));
        profile.blacklight.map.safety = true;
        module.travel(&w, &profile, &Atlas::known(), 0);
        assert!(module.safety(&w));
        let boss = (CENTRE.0 + 500, CENTRE.1);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            boss.0,
            boss.1,
        );
        let hero = w.hero.as_mut().unwrap();
        (hero.hitpoints, hero.hitpoints_max) = (30, 100);
        let o = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(aimed(&o), None);
        assert_eq!(o.mode, Some(profile.safety.repair_config));
        assert!(module.status.starts_with("Repairing"));
        assert!((distance(o.move_to.expect("off the boss"), boss) - 1500.0).abs() < 2.0);
        // Back at the minimum: the fight.
        w.hero.as_mut().unwrap().hitpoints = 40;
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(50));
        // Under it while fighting the boss: on.
        w.hero.as_mut().unwrap().hitpoints = 30;
        let o = orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(aimed(&o), Some(50));
    }

    #[test]
    fn the_locator_finds_the_boss_out_of_sight_and_holds_the_map() {
        let mut profile = Profile::default();
        profile.blacklight.map.hunt_with_locator = true;
        profile.blacklight.map.enable_death_count = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        w.locator = Some((3000, 3000, 0));
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(o.move_to, Some((3000, 3000)));
        assert_eq!(o.mode, Some(profile.configs.roam));
        // A death would move on; not while the locator has it here.
        module.death_count = 1;
        orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(module.work, Some(306));
        // Stale: on.
        orders_of(&mut module, &w, &profile, 20_000);
        assert_ne!(module.work, Some(306));
        // Off: never.
        profile.blacklight.map.hunt_with_locator = false;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_ne!(o.move_to, Some((3000, 3000)));
    }

    #[test]
    fn use_sab_off_keeps_sab_off_every_npc() {
        let mut profile = Profile::default();
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            CENTRE.0,
            CENTRE.1,
        );
        ship(&mut w, 51, "-=[ Streuner ]=-", true, CENTRE.0, CENTRE.1);
        let no_sab = |p: &Profile| {
            (w.ships.values())
                .filter(|s| (bl_row(p, s, None).flags).contains(&NpcFlag::NoSab))
                .count()
        };
        assert_eq!(no_sab(&profile), 0);
        profile.blacklight.ammo.sab = false;
        assert_eq!(no_sab(&profile), 2);
    }

    #[test]
    fn boss_boxes_wait_for_the_exp_boost() {
        assert!(is_experience("EXPERIENCE_POINTS") && is_experience("xp"));
        assert!(!is_experience("DAMAGE"));
        assert_eq!(config_percent(0.5), 50);
        assert_eq!(config_percent(50.0), 50);
        assert_eq!(config_percent(f32::NAN), 0);
    }
}
