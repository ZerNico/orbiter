//! The Mimesis Mutiny module on the gate engine (see [`super::gate`]): the EM Freighter escorted
//! through an Escort map. The server says the escort's state (`PayloadEscortInfoCommand`): the keys
//! held, the seconds to the next freighter and to the entry window's close. With a key, once the
//! window's open or the freighter's due within "Go to the entrance this early", the ship goes to
//! its company's X-1 (or stays on its X-8) and jumps the escort portal while the window's open,
//! waiting by it meanwhile. Otherwise the gate's out: with keys until it's time to go (the server's
//! cooldown), with none for the recheck; then its "no attempts" action ("Between escorts", farming
//! the working map by default, boxes collected as "Collect boxes while farming keys" says), the
//! farm ending as soon as it's time to go.
//!
//! Inside, the freighter is never fought, nor any NPC before it's under way, nor one outside its
//! protection zone, nor a clone; an elite fought "Rotate elites every" is left for another not
//! hit yet. With nothing to fight, and while repairing, the ship waits by the freighter ("Wait
//! distance"); boxes are swept within its zone, any box (the box table's or not), and one near
//! the hero picked up mid-fight ("Collect while fighting") unless the target's below a quarter of
//! its hull. Energy Leech once the run's that many minutes old and the hull below the share set.
//! A portal up, or the session over after it was on, the run's over: the config "After the run"
//! on, no repairing, the leftover boxes swept down to "Leave below HP", then out by the exit
//! portal. The P.E.T.'s out as the page says only on the escort, put away outside.
//!
//! The maps are 430–438 ("Escort VRU/MMO/EIC 1–3") with the portal of design 54 at (10500, 6500) on
//! X-1 and X-8; the freighter and the only ally are the NPC named like the client's "EM Freighter";
//! a clone is a "Cloned Mimesis"; the zone's radius is half its `PAYLOAD_PROTECTION_ZONE`
//! modifier's attribute. 438 is the Eternal Gate too: it's an Escort map only jumped into through
//! the escort portal, or with the escort's session on.

use super::Collect;
use super::gate::{
    Day, Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, STALL_REFRESH, Tuning,
    account_repair, base_map,
};
use super::npc_key;
use super::npc_killer::{GATE_RADIUS, table_radius};
use super::unknown_map::{JUMP_LOCK, jump_cpu, jumps_from};
use crate::api::{NoAttempts, Profile};
use crate::game::bot::Orders;
use crate::game::geometry::{along, distance};
use crate::game::items::LEECH;
use crate::game::pathfinder::obstacles;
use crate::game::world::effect::ENERGY_LEECH;
use crate::game::world::{Ms, Portal, Ship, World, due, mins};
use std::collections::BTreeSet;

/// The Mimesis Mutiny module.
pub type MimesisMutiny = GateRun<Mimesis>;

impl MimesisMutiny {
    pub fn new(seed: u64) -> Self {
        let kind = Mimesis {
            seed,
            ..Mimesis::default()
        };
        GateRun::with(kind, seed)
    }
}

const KEY: &str = "mimesis_mutiny";

/// The Escort maps (a guess), entered by the portal of design 54.
static ESCORT: Gate = Gate {
    key: KEY,
    maps: &[430, 431, 432, 433, 434, 435, 436, 437, 438],
    entry: Entry::Portal(54),
};
/// "Escort EIC 3", and the Eternal Gate as well.
const ETERNAL_GATE: u32 = 438;
/// Where the escort portal is on X-1 and X-8, and how far from there one of its design counts.
const ENTRY_AT: (i32, i32) = (10_500, 6500);
const ENTRY_REACH: f64 = 1000.0;
/// Waiting for the window, this near the portal.
const PORTAL_NEAR: f64 = 200.0;

/// The freighter (and the ally) and the clones, by a part of their names (guesses: the client's).
const FREIGHTER: &str = "Freighter";
const CLONE: &str = "Cloned Mimesis";
/// The freighter's zone with the server saying none, and what's kept inside the one it says.
const SAFE_RADIUS: f64 = 1900.0;
const SAFE_MARGIN: f64 = 100.0;
/// The freighter's under way once this far from where it was first seen.
const UNDER_WAY: f64 = 100.0;
/// An elite: its row's priority this or lower.
const ELITE: i32 = -1000;
/// Elites rotated only every second or longer.
const MIN_ROTATE: u32 = 1000;
/// Energy Leech: its item, at most this often.
const LEECH_GAP: Ms = 5000;
/// The Jump CPU used at most this often.
const CPU_GAP: Ms = 2000;
/// A box mid-fight only while the target has this share of its hull or more.
const MID_FIGHT_HULL: f64 = 0.25;

/// Head out now: a key, and the window open or the freighter due soon.
pub fn should_head_out(keys: i32, gate_close: i64, next_spawn: i64, start_travel: u32) -> bool {
    keys > 0 && (gate_close > 0 || (next_spawn > 0 && next_spawn <= i64::from(start_travel)))
}

/// The run's over: on an Escort map with a portal up, or the session over after it was on.
pub fn run_over(escort_map: bool, portals: bool, session_seen: bool, in_session: bool) -> bool {
    escort_map && (portals || (session_seen && !in_session))
}

/// Boxes still swept before leaving: the run's not over, or the hull's at `leave_below` % or more.
pub fn keep_sweeping(over: bool, hp: i64, max: i64, leave_below: u32) -> bool {
    !over || max <= 0 || hp as f64 * 100.0 / max as f64 >= f64::from(leave_below)
}

/// The Mimesis Mutiny kind: what it reads of the escort.
#[derive(Default)]
pub struct Mimesis {
    /// The run's seed, for the mid-fight collector.
    seed: u64,
    /// The freighter: its id, where it is, its zone's radius (less the margin).
    freighter: Option<(i32, (i32, i32))>,
    safe: f64,
    /// The freighter as first seen (id, where), and whether it's under way.
    first_seen: Option<(i32, (i32, i32))>,
    under_way: bool,
    /// The session's been on during this run; since when it's in.
    session_seen: bool,
    entered_at: Option<Ms>,
    /// The elite fought and since when; those fought long enough; on which map.
    elite: Option<(i32, Ms)>,
    tagged: BTreeSet<i32>,
    elite_map: Option<u32>,
    leech_at: Option<Ms>,
    /// The run's over; the NPCs left alone now; where to wait.
    over: bool,
    skip: Vec<i32>,
    fightable: usize,
    hold: Option<(i32, (i32, i32))>,
    /// Picking up a box mid-fight, with its own collector.
    collect: Option<Collect>,
    /// Jumping the escort portal (438's an Escort map then).
    jumped: bool,
    /// Home by the Jump CPU, on the way to the entrance, and when last used.
    cpu_home: bool,
    cpu_at: Option<Ms>,
    status: Option<String>,
}

/// Its row's radius, else 600.
fn radius(profile: &Profile, ship: &Ship) -> f64 {
    (profile.npc_killer.npcs.get(&npc_key(&ship.name))).map_or(GATE_RADIUS, table_radius)
}

/// An elite in the NPC table.
fn elite(profile: &Profile, ship: &Ship) -> bool {
    (profile.npc_killer.npcs.get(&npc_key(&ship.name))).is_some_and(|r| r.priority <= ELITE)
}

impl Mimesis {
    /// On an Escort map; 438 only jumped into through the escort portal, or with the session on
    /// (else it's the Eternal Gate).
    fn on_escort(&self, world: &World) -> bool {
        world.map_id.is_some_and(|m| {
            ESCORT.maps.contains(&m)
                && (m != ETERNAL_GATE || self.jumped || world.escort.in_session)
        })
    }

    /// `npc` fought within the freighter's zone, its radius too.
    fn in_zone(&self, profile: &Profile, npc: &Ship, now: Ms) -> bool {
        let Some((_, at)) = self.freighter else {
            return true;
        };
        distance(npc.motion.at(now), at) + radius(profile, npc) <= self.safe
    }

    /// Left alone now, given the elites fought long enough and whether another elite not fought yet
    /// is in reach.
    fn skipped(&self, profile: &Profile, npc: &Ship, fresh_elite: bool, now: Ms) -> bool {
        npc.name.contains(FREIGHTER)
            || (self.freighter.is_some() && !self.under_way)
            || !self.in_zone(profile, npc, now)
            || npc.name.contains(CLONE)
            || (self.tagged.contains(&npc.user_id) && fresh_elite)
    }

    /// The elite it's on: another after `rotate` ms on one.
    fn rotate_elites(&mut self, world: &World, profile: &Profile, now: Ms) {
        if world.map_id != self.elite_map {
            (self.elite_map, self.elite) = (world.map_id, None);
            self.tagged.clear();
        }
        let rotate = profile.mimesis_mutiny.rotate_elites_ms;
        let target = (world.selected)
            .and_then(|id| world.ships.get(&id))
            .filter(|n| n.npc && elite(profile, n));
        let Some(target) = target.filter(|_| rotate >= MIN_ROTATE) else {
            self.elite = None;
            return;
        };
        match self.elite {
            Some((id, since)) if id == target.user_id => {
                if now >= since + Ms::from(rotate) {
                    self.tagged.insert(id);
                }
            }
            _ => self.elite = Some((target.user_id, now)),
        }
    }

    /// Where to wait: `follow` from the freighter, on the hero's side.
    fn hold_point(world: &World, at: (i32, i32), follow: u32, now: Ms) -> Option<(i32, i32)> {
        Some(along(at, world.hero_at(now)?, f64::from(follow)))
    }

    /// Off to the entrance, and what it says there: with "Jump home with the Jump CPU", home by it
    /// from a map it jumps from.
    fn head_out(&mut self, world: &World, profile: &Profile, close: i64, next: i64) {
        let (map, base) = (world.map_id, base_map(world));
        self.cpu_home = profile.mimesis_mutiny.use_jump_cpu
            && map != base
            && jump_cpu(world).is_some_and(|(id, item)| {
                item.count > 0 && map.is_some_and(|m| jumps_from(m, id.ends_with("jp-02")))
            });
        self.status = Some(if self.cpu_home {
            "Jumping home to the entrance".into()
        } else if map != base {
            "Traveling to the entrance".into()
        } else if close > 0 {
            format!("Jumping into the Escort map ({close}s of the window left)")
        } else if entry_portal(world).is_some() {
            format!("At the entrance, the freighter spawns in {next}s")
        } else {
            "At the entrance, waiting for the escort portal".into()
        });
    }

    /// Boxes near the hero to pick up mid-fight, the target having a quarter of its hull or more;
    /// whether it does.
    fn mid_fight(
        &mut self,
        world: &World,
        profile: &Profile,
        repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let reach = f64::from(profile.mimesis_mutiny.collect_while_fighting);
        let target = (world.selected)
            .and_then(|id| world.ships.get(&id))
            .filter(|n| n.npc && !self.skip.contains(&n.user_id));
        let (Some(target), Some(hero)) = (target, &world.hero) else {
            return false;
        };
        let healthy = target
            .hull
            .is_none_or(|(hp, max)| max <= 0 || hp as f64 >= MID_FIGHT_HULL * max as f64);
        // Not off the repair spot.
        if self.over || repairing || reach <= 0.0 || !healthy {
            return false;
        }
        let here = hero.motion.at(now);
        let far = (world.entities.values())
            .filter(|e| e.kind == "box")
            .filter(|e| distance(here, (e.x, e.y)) > reach || self.vetoed((e.x, e.y)))
            .map(|e| e.hash.clone())
            .collect();
        let collect = self
            .collect
            .get_or_insert_with(|| Collect::new(self.seed.rotate_left(7)));
        collect.skip = far;
        collect.any_box = true;
        let areas = obstacles(world, profile);
        if collect.find(world, profile, &areas, now).is_none() {
            return false;
        }
        collect.step(world, profile, &areas, false, now, orders);
        true
    }

    /// A box outside the freighter's zone (the collector's veto).
    fn vetoed(&self, at: (i32, i32)) -> bool {
        self.freighter
            .is_some_and(|(_, f)| distance(at, f) > self.safe)
    }
}

/// The escort portal on X-1 or X-8: of its design, by where it stands.
fn entry_portal(world: &World) -> Option<&Portal> {
    let Entry::Portal(design) = ESCORT.entry else {
        return None;
    };
    (world.portals.values())
        .find(|p| p.design == design && distance((p.x, p.y), ENTRY_AT) <= ENTRY_REACH)
}

impl GateKind for Mimesis {
    const NAME: &'static str = "mimesis mutiny";
    const KEY: Option<&'static str> = Some(KEY);
    const REVIVE_IN_GATE: bool = true;

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        self.on_escort(world).then_some(&ESCORT)
    }

    /// No stall reconnect while a freighter is escorted, else the engine's.
    fn stall_refresh(&self) -> Option<Ms> {
        match self.freighter {
            Some(_) => None,
            None => Some(STALL_REFRESH),
        }
    }

    /// Put away outside, out as the page says on the escort.
    fn pet_away(&self, world: &World) -> bool {
        !self.on_escort(world)
    }

    /// The freighter, the session, the elites, what's left alone and where to wait; outside, all
    /// forgotten.
    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        self.status = None;
        if !self.on_escort(world) {
            let (collect, cpu_home, cpu_at) = (self.collect.take(), self.cpu_home, self.cpu_at);
            *self = Self {
                collect,
                cpu_home,
                cpu_at,
                ..Self::default()
            };
            return false;
        }
        let hero_at = world.hero_at(now);
        let freighter = (world.ships.values())
            .filter(|n| n.npc && n.name.contains(FREIGHTER))
            .min_by(|a, b| {
                let d = |n: &Ship| hero_at.map_or(0.0, |h| distance(h, n.motion.at(now)));
                d(a).total_cmp(&d(b))
            });
        self.freighter = freighter.map(|f| (f.user_id, f.motion.at(now)));
        self.safe = (freighter.and_then(|f| world.protection.get(&f.user_id)))
            .filter(|&&r| r > 0)
            .map_or(SAFE_RADIUS, |&r| f64::from(r) - SAFE_MARGIN);
        if let Some(f) = freighter {
            let at = f.motion.at(now);
            match self.first_seen {
                Some((id, _)) if id == f.user_id => {}
                _ => self.first_seen = Some((f.user_id, at)),
            }
            let moved = (self.first_seen).is_some_and(|(_, was)| distance(at, was) > UNDER_WAY);
            if !self.under_way && (f.motion.moving(now) || moved) {
                self.under_way = true;
                tracing::info!("{}: The freighter is under way", Self::NAME);
            }
        }
        self.session_seen |= world.escort.in_session;
        self.entered_at.get_or_insert(now);
        self.over = run_over(
            true,
            !world.portals.is_empty(),
            self.session_seen,
            world.escort.in_session,
        );
        self.rotate_elites(world, profile, now);
        let npcs: Vec<&Ship> = world.ships.values().filter(|n| n.npc).collect();
        let fresh_elite = npcs.iter().any(|n| {
            !self.tagged.contains(&n.user_id) && elite(profile, n) && self.in_zone(profile, n, now)
        });
        self.skip = (npcs.iter())
            .filter(|n| self.skipped(profile, n, fresh_elite, now))
            .map(|n| n.user_id)
            .collect();
        self.fightable = npcs.len() - self.skip.len();
        let s = &profile.mimesis_mutiny;
        let low = (world.hero.as_ref()).is_some_and(|h| {
            h.hull_share() * 100.0 < f64::from(profile.safety.repair_hp_below_percent)
        });
        self.hold = self
            .freighter
            .filter(|_| self.fightable == 0 || (low && !self.over))
            .and_then(|(id, at)| Some((id, Self::hold_point(world, at, s.follow_radius, now)?)));
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        let e = &world.escort;
        let (close, next) = (e.left(e.gate_close, now), e.left(e.next_spawn, now));
        if should_head_out(e.keys, close, next, profile.mimesis_mutiny.start_travel_s) {
            self.head_out(world, profile, close, next);
            return Outside::Go(&ESCORT);
        }
        self.cpu_home = false;
        let why = if e.keys <= 0 {
            "No Escort Keys".to_owned()
        } else {
            format!("Next freighter in {next}s")
        };
        Outside::Out { why, today: false }
    }

    /// With keys, out until it's time to go (the server's cooldown): now if the freighter's due and
    /// the window not said open yet; with none, for the recheck.
    fn out_until(&self, world: &World, profile: &Profile, floor: &Floor, now: Ms) -> Option<i64> {
        let e = &world.escort;
        let next = e.left(e.next_spawn, now);
        let start = i64::from(profile.mimesis_mutiny.start_travel_s);
        (e.keys > 0).then(|| floor.wall + (next - start).max(0) * 1000)
    }

    /// Off the entrance: travel takes it there, or the Jump CPU home (once its cooldown's over,
    /// 10.5 s after arriving on the map as the ???-Traveller, at most every 2 s). At it with the window shut: by the portal.
    fn enter(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &'static Gate,
        _floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if world.map_id != base_map(world) {
            if let Some((id, item)) = jump_cpu(world).filter(|_| self.cpu_home)
                && !item.blocked
                && now >= world.map_since + JUMP_LOCK
                && due(self.cpu_at, CPU_GAP, now)
            {
                self.cpu_at = Some(now);
                orders.use_items.push(id.to_owned());
            }
            return true;
        }
        let e = &world.escort;
        if e.left(e.gate_close, now) > 0 {
            return false;
        }
        if let (Some(p), Some(hero)) = (entry_portal(world), &world.hero)
            && distance(hero.motion.at(now), (p.x, p.y)) > PORTAL_NEAR
            && distance(hero.motion.to, (p.x, p.y)) > PORTAL_NEAR
        {
            orders.move_to = Some((p.x, p.y));
        }
        true
    }

    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        _floor: &Floor,
    ) -> Option<&'w Portal> {
        let portal = (world.map_id == base_map(world))
            .then(|| entry_portal(world))
            .flatten();
        self.jumped = portal.is_some();
        portal
    }

    /// The company's X-1, or its X-8 where it is; none on an Escort map, nor jumping home by the
    /// Jump CPU.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        if self.cpu_home {
            return None;
        }
        base_map(world)
    }

    /// Boxes swept in the freighter's zone; before leaving, down to "Leave below HP".
    fn tuning(&self, world: &World, profile: &Profile, _gate: &Gate) -> Tuning {
        let (hp, max) = world
            .hero
            .as_ref()
            .map_or((0, 0), |h| (h.hitpoints, h.hitpoints_max));
        let leave = profile.mimesis_mutiny.leave_below_hp_percent;
        Tuning {
            collect_boxes: true,
            collect_before_jump: keep_sweeping(self.over, hp, max, leave),
            ..Tuning::default()
        }
    }

    fn exit(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> bool {
        self.over
    }

    fn skip_npcs(&self, _world: &World, _profile: &Profile, _now: Ms) -> Vec<i32> {
        self.skip.clone()
    }

    /// Any box in the freighter's zone (`ANY_BOX` included, the rest vetoed).
    const ANY_BOX: bool = true;

    fn skip_boxes(&self, world: &World, _profile: &Profile, _now: Ms) -> Vec<String> {
        (world.entities.values())
            .filter(|e| e.kind == "box" && self.vetoed((e.x, e.y)))
            .map(|e| e.hash.clone())
            .collect()
    }

    /// No repairing once the run's over.
    fn repair_range(&self, _world: &World, profile: &Profile) -> Option<(u32, u32)> {
        (!self.over).then(|| account_repair(profile))
    }

    /// By the freighter with nothing to fight, and while repairing.
    fn hold(&self, _world: &World, _target: Option<i32>, _now: Ms) -> Option<(i32, i32)> {
        self.hold.map(|(_, at)| at)
    }

    /// By the freighter, else the middle of the map.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        if let Some((_, at)) = self.hold {
            return at;
        }
        world.middle()
    }

    /// The config after the run, Energy Leech, a box mid-fight; what it's at.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.mimesis_mutiny;
        if self.over {
            orders.mode = Some(s.end_mode);
        }
        if let Some(hero) = &world.hero {
            let leeching = world.has_modifier(hero.user_id, ENERGY_LEECH);
            let ready = world.usable(LEECH);
            let leech = s.leech_after_min >= 0
                && self
                    .entered_at
                    .is_some_and(|at| now >= at + mins(s.leech_after_min.unsigned_abs()));
            if leech
                && ready
                && !leeching
                && hero.hull_share() * 100.0 <= f64::from(s.leech_below_hp_percent)
                && due(self.leech_at, LEECH_GAP, now)
            {
                self.leech_at = Some(now);
                orders.use_items.push(LEECH.to_owned());
            }
        }
        let boxes = (world.entities.values()).any(|e| e.kind == "box" && !self.vetoed((e.x, e.y)));
        let target = (world.selected)
            .and_then(|id| world.ships.get(&id))
            .filter(|n| n.npc && !self.skip.contains(&n.user_id));
        self.status = Some(if self.over {
            let (hp, max) = world
                .hero
                .as_ref()
                .map_or((0, 0), |h| (h.hitpoints, h.hitpoints_max));
            if boxes && keep_sweeping(true, hp, max, s.leave_below_hp_percent) {
                "Run over, sweeping the leftover boxes before leaving".into()
            } else {
                "Run over, leaving via the exit gate".into()
            }
        } else if self.mid_fight(world, profile, repairing, now, orders) {
            "Picking up a box mid-fight".into()
        } else if let Some(t) = target {
            format!("Escorting {} | {} NPCs", t.name.trim(), self.fightable)
        } else if self.fightable == 0 && boxes {
            "Sweeping boxes near the freighter".into()
        } else if self.freighter.is_some() {
            "Following the freighter".into()
        } else {
            "Waiting".into()
        });
    }

    /// Farming keys between escorts.
    fn farm_tick(&mut self, world: &World, _profile: &Profile, now: Ms) -> Option<String> {
        let e = &world.escort;
        let next = e.left(e.next_spawn, now);
        let when = if next > 0 {
            format!(", next freighter in {next}s")
        } else {
            String::new()
        };
        Some(format!("Farming keys ({} held){when}", e.keys))
    }

    fn farm_collects(&self, profile: &Profile) -> bool {
        profile.mimesis_mutiny.collect_boxes
    }

    /// Time to go.
    fn farm_done(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        let e = &world.escort;
        should_head_out(
            e.keys,
            e.left(e.gate_close, now),
            e.left(e.next_spawn, now),
            profile.mimesis_mutiny.start_travel_s,
        )
    }

    fn no_attempts(&self, profile: &Profile) -> NoAttempts {
        profile.mimesis_mutiny.no_attempts.clone()
    }

    fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Mimesis Mutiny",
            complete: floor.known_out(),
            resets_daily: false,
            ..Day::default()
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.mimesis_mutiny.log_status
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.mimesis_mutiny.corner_rule)
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GateSource;
    use crate::api::{ModuleKind, NoAttemptsAction, NpcRow};
    use crate::game::atlas::Atlas;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{self, gate_tick, hero, marks, with_hero};
    use crate::game::world::Motion;
    use orbiter_protocol::{
        LegacyModule, Message, PayloadEscortInfoCommand, PayloadEscortKeyInfoCommand,
        PayloadEscortTimeInfoCommand, VisualModifier, VisualModifierCommand,
    };

    const H: i64 = 3600 * 1000;

    #[test]
    fn the_mid_fight_collector_is_seeded_by_the_run() {
        assert_eq!(MimesisMutiny::new(5).kind().seed, 5);
    }

    fn world(map: i32) -> World {
        with_hero(hero(map))
    }

    /// The escort as the server says it: keys, seconds to the next freighter and the window's
    /// close, in a session.
    fn escort(world: &mut World, keys: i32, next: i64, close: i64, session: bool, now: Ms) {
        world.apply(
            &Message::PayloadEscortInfoCommand(PayloadEscortInfoCommand {
                isInSession: session,
                keyInfoCommand: Some(Box::new(PayloadEscortKeyInfoCommand { keyCount: keys })),
                timeInfoCommand: Some(Box::new(PayloadEscortTimeInfoCommand {
                    timeToNextSpawn: next,
                    timeToGateClose: close,
                    timeToSessionEnd: 3600,
                })),
                ..Default::default()
            }),
            now,
        );
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32, y: i32) {
        testing::npc(world, id, name, (x, y));
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::MimesisMutiny,
            working_map: Some(6),
            ..Profile::default()
        }
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            next_reset: 24 * H,
            ..Setup::default()
        }
    }

    fn tick(
        gate: &mut MimesisMutiny,
        world: &World,
        profile: &Profile,
        setup: &Setup,
        now: Ms,
    ) -> Orders {
        gate_tick(gate, world, profile, setup, now)
    }

    #[test]
    fn heads_out_with_a_key_and_the_window_open_or_the_freighter_due() {
        assert!(should_head_out(1, 30, 0, 120));
        assert!(should_head_out(1, 0, 120, 120));
        assert!(!should_head_out(1, 0, 121, 120));
        assert!(!should_head_out(0, 30, 10, 120));
        assert!(!should_head_out(2, 0, 0, 120));
        // Over: a portal on an Escort map, or the session gone after it was on.
        assert!(run_over(true, true, false, false));
        assert!(run_over(true, false, true, false));
        assert!(!run_over(true, false, true, true));
        assert!(!run_over(true, false, false, false));
        assert!(!run_over(false, true, true, false));
        // Boxes swept after the run down to the hull set.
        assert!(keep_sweeping(false, 1, 100, 10));
        assert!(keep_sweeping(true, 10, 100, 10));
        assert!(!keep_sweeping(true, 9, 100, 10));
    }

    #[test]
    fn the_world_keeps_the_escort_counting_down_and_the_window_shut_when_too_late() {
        let mut world = world(1);
        escort(&mut world, 2, 300, 60, true, 1000);
        let e = &world.escort;
        assert_eq!((e.keys, e.in_session), (2, true));
        assert_eq!(e.left(e.next_spawn, 11_000), 290);
        assert_eq!(e.left(e.gate_close, 100_000), 0);
        world.apply(
            &Message::PayloadEscortKeyInfoCommand(PayloadEscortKeyInfoCommand { keyCount: 1 }),
            2000,
        );
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|STM|msg_mutiny_escort_too_late".into(),
            }),
            2000,
        );
        assert_eq!((world.escort.keys, world.escort.gate_close), (1, 0));
    }

    #[test]
    fn with_no_keys_it_farms_the_working_map_till_a_key_and_the_freighter_are_due() {
        let profile = profile();
        let mut setup = setup();
        let mut home = world(1);
        escort(&mut home, 0, 600, 0, false, 0);
        let mut gate = MimesisMutiny::new(1);
        let orders = tick(&mut gate, &home, &profile, &setup, 0);
        let mark = marks(&orders)[0].clone();
        assert_eq!(
            mark.out.map(|o| (o.until, o.source)),
            Some((11 * H, GateSource::NoAttempts))
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("No Escort Keys; farming the working map until it opens")
        );
        setup.gates.apply(&mark, setup.wall);
        // Farming on the working map, saying so.
        tick(&mut gate, &home, &profile, &setup, 1000);
        assert_eq!(
            gate.travel(&home, &profile, &Atlas::default(), 1000),
            Some(6)
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Farming keys (0 held), next freighter in 599s")
        );
        // A key, the freighter due in 100 s: the farm's over, the gate open, to the entrance.
        escort(&mut home, 1, 100, 0, false, 2000);
        let orders = tick(&mut gate, &home, &profile, &setup, 2000);
        let clear = marks(&orders)[0].clone();
        assert_eq!(clear.out, None);
        setup.gates.apply(&clear, setup.wall);
        let mut working = world(6);
        escort(&mut working, 1, 99, 0, false, 3000);
        tick(&mut gate, &working, &profile, &setup, 3000);
        assert_eq!(
            gate.travel(&working, &profile, &Atlas::default(), 3000),
            Some(1)
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Traveling to the entrance")
        );
    }

    #[test]
    fn with_the_jump_cpu_it_jumps_home_to_the_entrance() {
        let mut profile = profile();
        profile.mimesis_mutiny.use_jump_cpu = true;
        let setup = setup();
        let mut working = world(6);
        escort(&mut working, 1, 60, 0, false, 0);
        let cpu = crate::game::world::MenuItem {
            available: true,
            count: 3,
            ..Default::default()
        };
        working.menu.insert("equipment_extra_cpu_jp-01".into(), cpu);
        let mut gate = MimesisMutiny::new(1);
        let atlas = Atlas::default();
        // Not travelling: the CPU, once the map's 10.5 s old, at most every 2 s.
        let used = |o: Orders| o.use_items;
        let t = working.map_since + JUMP_LOCK;
        assert!(used(tick(&mut gate, &working, &profile, &setup, t - 1)).is_empty());
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Jumping home to the entrance")
        );
        assert_eq!(
            used(tick(&mut gate, &working, &profile, &setup, t)),
            ["equipment_extra_cpu_jp-01"]
        );
        assert_eq!(gate.travel(&working, &profile, &atlas, t + 1000), None);
        assert!(used(tick(&mut gate, &working, &profile, &setup, t + 1000)).is_empty());
        let orders = tick(&mut gate, &working, &profile, &setup, t + 2000);
        assert_eq!(used(orders).len(), 1);
        // Off: by travel.
        profile.mimesis_mutiny.use_jump_cpu = false;
        tick(&mut gate, &working, &profile, &setup, t + 4000);
        assert_eq!(gate.travel(&working, &profile, &atlas, t + 4000), Some(1));
    }

    #[test]
    fn with_keys_and_the_freighter_far_off_its_out_until_time_to_go() {
        let profile = profile();
        let mut home = world(1);
        escort(&mut home, 3, 600, 0, false, 0);
        let mut gate = MimesisMutiny::new(1);
        let orders = tick(&mut gate, &home, &profile, &setup(), 0);
        assert_eq!(
            marks(&orders)[0].out.map(|o| (o.until, o.source)),
            Some((10 * H + 480_000, GateSource::ServerCooldown))
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Next freighter in 600s; farming the working map until it opens")
        );
        // Its day: done while out, though it doesn't reset daily.
        let daily = gate.daily(&home).unwrap();
        assert!(daily.complete && !daily.resets_daily);
        // Paused instead, as set.
        let mut profile = profile.clone();
        profile.mimesis_mutiny.no_attempts.fallback.action = NoAttemptsAction::Pause;
        let mut gate = MimesisMutiny::new(1);
        tick(&mut gate, &home, &profile, &setup(), 0);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Next freighter in 600s; paused")
        );
    }

    #[test]
    fn at_the_entrance_it_waits_by_the_portal_and_jumps_while_the_window_is_open() {
        let profile = profile();
        let setup = setup();
        let mut home = world(1);
        escort(&mut home, 1, 60, 0, false, 0);
        // A gate portal of the same design elsewhere, and the escort's.
        home.portals.insert(
            1,
            Portal {
                x: 2000,
                y: 2000,
                design: 54,
            },
        );
        home.portals.insert(
            2,
            Portal {
                x: 10_500,
                y: 6500,
                design: 54,
            },
        );
        let mut gate = MimesisMutiny::new(1);
        let orders = tick(&mut gate, &home, &profile, &setup, 0);
        assert_eq!(orders.move_to, Some((10_500, 6500)));
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("At the entrance, the freighter spawns in 60s")
        );
        // At it, the window open: through it.
        let hero = home.hero.as_mut().unwrap();
        hero.motion = Motion {
            from: (10_450, 6500),
            to: (10_450, 6500),
            start: 0,
            duration: 0,
        };
        escort(&mut home, 1, 0, 200, true, 1000);
        let orders = tick(&mut gate, &home, &profile, &setup, 1000);
        assert!(orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Jumping into the Escort map (200s of the window left)")
        );
    }

    #[test]
    fn inside_only_npcs_in_the_freighters_zone_once_its_under_way() {
        let profile = profile();
        let setup = setup();
        let mut map = world(433);
        assert!(Mimesis::default().inside(&map).is_some());
        escort(&mut map, 0, 0, 0, true, 0);
        npc(&mut map, 10, "-=[ EM Freighter ]=-", 5000, 5000);
        npc(&mut map, 11, "-=[ Raider Mimesis ]=-", 5600, 5000);
        npc(&mut map, 12, "-=[ Hexor Mimesis ]=-", 9000, 5000);
        npc(&mut map, 13, "-=[ Cloned Mimesis ]=-", 5200, 5000);
        let mut gate = MimesisMutiny::new(1);
        let orders = tick(&mut gate, &map, &profile, &setup, 0);
        // Not under way: nothing fought, waiting 500 from it on the hero's side.
        assert_eq!(gate.kind().skip_npcs(&map, &profile, 0), [10, 11, 12, 13]);
        assert_eq!(gate.kind().idle_point(&map), (4647, 4647));
        assert_eq!(orders.fire, None);
        // Under way: the Raider in its zone (1900), not the Hexor beyond it, nor the clone.
        map.ships.get_mut(&10).unwrap().motion = Motion {
            from: (5000, 5000),
            to: (5300, 5000),
            start: 0,
            duration: 10_000,
        };
        tick(&mut gate, &map, &profile, &setup, 1000);
        assert_eq!(gate.kind().skip_npcs(&map, &profile, 0), [10, 12, 13]);
        // A zone of 4000 across said by the server: 1900 less the margin.
        map.apply(
            &Message::VisualModifierCommand(VisualModifierCommand {
                userId: 10,
                modifier: VisualModifier::PAYLOAD_PROTECTION_ZONE,
                attribute: 4000,
                activated: true,
                ..Default::default()
            }),
            2000,
        );
        assert_eq!(map.protection.get(&10), Some(&2000));
        tick(&mut gate, &map, &profile, &setup, 2000);
        assert!(gate.kind().skip_npcs(&map, &profile, 0).contains(&12));
        // Boxes outside its zone are left.
        for (hash, x) in [("near", 6000), ("far", 9000)] {
            let e = crate::game::world::Entity {
                kind: "box",
                detail: "BONUS_BOX".into(),
                hash: hash.into(),
                x,
                y: 5000,
                in_sight: true,
                unseen_since: None,
                near_since: None,
                retries: 0,
                collected_until: 0,
                refused_at_cargo: 0,
            };
            map.entities.insert(hash.into(), e);
        }
        assert_eq!(gate.kind().skip_boxes(&map, &profile, 2000), ["far"]);
    }

    #[test]
    fn an_elite_fought_long_enough_is_left_for_another() {
        let mut profile = profile();
        for name in ["-=[ Hexor Mimesis ]=-", "-=[ Raging Mimesis ]=-"] {
            let row = NpcRow {
                priority: -1000,
                ..NpcRow::default()
            };
            profile.npc_killer.npcs.insert(npc_key(name), row);
        }
        let setup = setup();
        let mut map = world(430);
        npc(&mut map, 11, "-=[ Hexor Mimesis ]=-", 1500, 1000);
        npc(&mut map, 12, "-=[ Raging Mimesis ]=-", 1800, 1000);
        map.selected = Some(11);
        let mut gate = MimesisMutiny::new(1);
        tick(&mut gate, &map, &profile, &setup, 0);
        assert!(gate.kind().skip_npcs(&map, &profile, 0).is_empty());
        tick(&mut gate, &map, &profile, &setup, 2500);
        assert_eq!(gate.kind().skip_npcs(&map, &profile, 0), [11]);
        // Both fought long enough: neither left.
        map.selected = Some(12);
        tick(&mut gate, &map, &profile, &setup, 3000);
        tick(&mut gate, &map, &profile, &setup, 5500);
        assert!(gate.kind().skip_npcs(&map, &profile, 0).is_empty());
    }

    #[test]
    fn the_run_over_it_sweeps_then_leaves_by_the_exit_in_the_config_after_the_run() {
        let mut profile = profile();
        profile.mimesis_mutiny.end_mode.config = 2;
        let setup = setup();
        let mut map = world(436);
        escort(&mut map, 0, 0, 0, false, 0);
        map.portals.insert(
            1,
            Portal {
                x: 1050,
                y: 1000,
                design: 1,
            },
        );
        // Low on hull: no repairing now, out at once.
        map.hero.as_mut().unwrap().hitpoints = 5000;
        let mut gate = MimesisMutiny::new(1);
        let orders = tick(&mut gate, &map, &profile, &setup, 0);
        assert!(gate.kind().exit(&map, &profile, &ESCORT));
        assert!(orders.jump);
        assert_eq!(orders.mode.map(|m| m.config), Some(2));
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Run over, leaving via the exit gate")
        );
    }

    #[test]
    fn farming_stops_once_its_time_to_go_and_a_due_freighter_is_no_long_outage() {
        let profile = profile();
        let mut setup = setup();
        let mut home = world(1);
        escort(&mut home, 3, 600, 0, false, 0);
        let mut gate = MimesisMutiny::new(1);
        let mark = marks(&tick(&mut gate, &home, &profile, &setup, 0))[0].clone();
        setup.gates.apply(&mark, setup.wall);
        let atlas = Atlas::default();
        let mut working = world(6);
        escort(&mut working, 3, 590, 0, false, 10_000);
        tick(&mut gate, &working, &profile, &setup, 10_000);
        assert_eq!(gate.travel(&working, &profile, &atlas, 10_000), Some(6));
        // Time to go by the freighter: back to the entrance, though the farm hasn't ticked.
        escort(&mut working, 3, 100, 0, false, 20_000);
        assert_eq!(gate.travel(&working, &profile, &atlas, 20_000), Some(1));
        // Or the gate's cooldown over.
        escort(&mut working, 3, 590, 0, false, 30_000);
        assert_eq!(gate.travel(&working, &profile, &atlas, 30_000), Some(6));
        setup.wall += 480_000;
        gate.gate_floor(&setup);
        assert_eq!(gate.travel(&working, &profile, &atlas, 30_000), Some(1));
        // The keys' freighter due, the window not said open yet: out until now, not marked
        // out for the recheck, and to the entrance.
        let mut gate = MimesisMutiny::new(1);
        escort(&mut home, 3, 0, 0, false, 40_000);
        let orders = tick(&mut gate, &home, &profile, &super::tests::setup(), 40_000);
        assert!(marks(&orders).is_empty());
        assert!(!gate.daily(&home).unwrap().complete);
        assert_eq!(gate.travel(&home, &profile, &atlas, 40_000), Some(1));
    }

    #[test]
    fn map_438_is_an_escort_map_only_jumped_into_or_in_the_session() {
        let kind = Mimesis::default();
        assert!(kind.inside(&world(437)).is_some());
        // The Eternal Gate shares its id.
        let mut eternal = world(438);
        assert!(kind.inside(&eternal).is_none());
        escort(&mut eternal, 1, 0, 0, true, 0);
        assert!(kind.inside(&eternal).is_some());
        // Jumped into from the entrance.
        let mut home = world(1);
        home.portals.insert(
            2,
            Portal {
                x: 10_500,
                y: 6500,
                design: 54,
            },
        );
        let mut kind = Mimesis::default();
        assert!(
            kind.entry_portal(&home, &ESCORT, &Floor::default())
                .is_some()
        );
        assert!(kind.inside(&world(438)).is_some());
    }

    #[test]
    fn no_box_mid_fight_while_repairing() {
        let mut profile = profile();
        profile.mimesis_mutiny.collect_while_fighting = 1000;
        let mut map = world(430);
        npc(&mut map, 11, "-=[ Raider Mimesis ]=-", 1500, 1000);
        map.selected = Some(11);
        let e = crate::game::world::Entity {
            kind: "box",
            detail: "BONUS_BOX".into(),
            hash: "b".into(),
            x: 1200,
            y: 1000,
            in_sight: true,
            unseen_since: None,
            near_since: None,
            retries: 0,
            collected_until: 0,
            refused_at_cargo: 0,
        };
        map.entities.insert("b".into(), e);
        let mut kind = Mimesis::default();
        let mut orders = Orders::default();
        kind.after_inside(&map, &profile, &ESCORT, true, 0, &mut orders);
        assert_ne!(kind.status.as_deref(), Some("Picking up a box mid-fight"));
        kind.after_inside(&map, &profile, &ESCORT, false, 0, &mut orders);
        assert_eq!(kind.status.as_deref(), Some("Picking up a box mid-fight"));
    }

    #[test]
    fn destroyed_inside_it_revives_in_the_gate() {
        let gate = MimesisMutiny::new(1);
        assert!(gate.revive_in_gate(&world(430)));
        assert!(!gate.revive_in_gate(&world(1)));
    }

    #[test]
    fn the_pet_is_out_on_the_escort_only() {
        let gate = MimesisMutiny::new(1);
        assert!(!gate.pet_away(&world(430)));
        assert!(gate.pet_away(&world(1)));
    }
}
