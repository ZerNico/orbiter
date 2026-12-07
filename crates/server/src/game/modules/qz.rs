//! The Quarantine module on the gate engine (see [`super::gate`]): the Quarantine Zone (map 229),
//! entered from X-7. Outside, the ship goes to its company's X-7 (on any X-7 it stays there) and
//! waits there for its group ("Minimum group members"); then it flies to the Quarantine Zone's
//! portal, uses a Quarantine Zone CPU near it, and jumps. Inside, every wave is fought by the
//! engine; with the Gygerim Overlord the only NPC left it holds a point in its range ("Boss range
//! safety margin" inside it), re-picked every 5–15 s; Plague Rockets are fought only with "Attack
//! Plague Rockets" on and alone or leading the group; the P.E.T.'s combat beacon is fired near the
//! Overlord; an oil box is picked up mid-fight; before the first wave and between waves (the map
//! clear, a portal up: no portal taken) it waits at the "Start position". After a run: "Pause after
//! a run". Out of CPUs (at most "Minimum CPUs to enter" for "Confirm out-of-CPUs after"), "When
//! CPUs run low" decides: stop, pause (for the pause after a run), another profile or module, or
//! the working map farmed until there are CPUs. It has no day and no Auto Rotation rule.
//!
//! The map is 229 ("Quarantine Zone"); the names the client's (the Overlord "Gygerim Overlord", the
//! Plague Rocket "Seeker Rocket"); guesses: the staging maps are the X-7s; the portal in is one the
//! atlas knows leads to 229, else one it knows nothing of that isn't a regular gate's; the CPU's
//! used within 500 of it; the oil box is a box whose type has "oil"; the spots are the fractions of
//! the map in [`SPOTS`], as their labels put them; the Overlord's zone is where the Overlord is;
//! the way out any portal not known to lead in. "Play safe" on, the safety runs all the way; off,
//! not on the way to the portal and at it, only while waiting for the group. With "Buy PRC booster"
//! on, inside it buys the PRC booster from the shop once it has "Buy PRC booster below (min)" or
//! less left. The server's "wrong gate stage" (`msg_quarantine_zone_wrong_gate_stage`: a run's
//! going on) heard on an X-7: "gate in progress, waiting 30s" (the engine's [`GateKind::REFUSAL`]).

use super::Collect;
use super::gate::{
    FightSetup, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn, account_repair,
    exit_portal, group_slot,
};
use super::low_cpu::LowCpuFallback;
use super::npc_killer::{GATE_RADIUS, table_radius};
use crate::api::{BoardGate, Profile, QuarantineStartPosition};
use crate::game::behaviours::group::BoardHold;
use crate::game::behaviours::pet::gear;
use crate::game::bot::Orders;
use crate::game::company::company_map;
use crate::game::geometry::{bearing, distance, point};
use crate::game::pathfinder::obstacles;
use crate::game::rng::Rng;
use crate::game::said::Said;
use crate::game::said::Shown;
use crate::game::world::{Ms, Portal, World, due, map_name, secs, secs_left};
use std::collections::BTreeMap;

/// The Quarantine module.
pub type Quarantine = GateRun<Qz>;

impl Quarantine {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Qz::new(seed), seed)
    }
}

/// Its key: the "Switch module" fallback runs while it's marked out.
const KEY: &str = "quarantine";

/// The Quarantine Zone, one map of waves; its portal's design isn't known.
static QZ: Gate = Gate {
    key: KEY,
    maps: &[229],
    entry: super::gate::Entry::Picked,
};

/// The CPU that opens it, used within this of the portal (a guess), at most this often.
const CPU: &str = "ammunition_ggportal_quarantine-zone-cpu";
const CPU_REACH: f64 = 500.0;
const CPU_GAP: Ms = 5000;
/// The client's names: the boss, and the Plague Rocket (its comment's; named "Seeker Rocket").
const OVERLORD: &str = "Gygerim Overlord";
const PLAGUE_ROCKET: &str = "Seeker Rocket";
/// The P.E.T.'s combat beacon (its cooldown id 11), fired with the Overlord and the P.E.T. this
/// near, the P.E.T. this near the hero, not again for 6 s, nor while its effect (335: the ship's
/// red or green glow modifier) is on the hero.
const BEACON_REACH: f64 = 700.0;
const BEACON_PET_REACH: f64 = 300.0;
const BEACON_RETRY: Ms = 6000;
const BEACON_ON: [i16; 2] = [97, 98];
/// The PRC booster, looked at this often inside, and after a buy not bought again for this long,
/// nor until a listing newer than the buy.
const PRC: &str = "booster_prc-b00";
const PRC_CHECK: Ms = 15_000;
const PRC_SETTLE: Ms = 300_000;

/// The start spots (ONE–EIGHT) as shares of the map's width and height, as their labels put them
/// (guesses).
pub const SPOTS: [(f64, f64); 8] = [
    (0.15, 0.15), // 1 - top left
    (0.15, 0.50), // 2 - middle left
    (0.15, 0.85), // 3 - bottom left
    (0.30, 0.35), // 4 - upper left-centre
    (0.30, 0.65), // 5 - lower left-centre
    (0.50, 0.15), // 6 - top centre
    (0.50, 0.85), // 7 - bottom centre
    (0.50, 0.50), // 8 - middle centre
];

/// Any company's X-7.
fn staging_map(map: u32) -> bool {
    [19, 23, 27].contains(&map)
}

/// A share of a side, kept 600 off its edges.
fn resolve(share: f64, side: i32) -> i32 {
    let side = f64::from(side);
    if side <= 1200.0 {
        return (side / 2.0) as i32;
    }
    (share * side).clamp(600.0, side - 600.0) as i32
}

/// The phase of a run, inside.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Starting,
    Fighting,
    Boss,
    Collecting,
    Waiting,
    Ending,
}

/// The Quarantine kind: its run's phase and what it does outside.
pub struct Qz {
    rng: Rng,
    phase: Phase,
    /// In the zone last tick.
    was_inside: bool,
    /// Paused until then, and why.
    paused_until: Option<Ms>,
    /// Out of CPUs: what's done about it.
    low: LowCpuFallback,
    collect: Collect,
    cpu_at: Option<Ms>,
    /// The start spot chosen for this run.
    spot: Option<usize>,
    /// The point held round the Overlord, its distance from it, and till when.
    orbit: Option<((i32, i32), f64)>,
    orbit_until: Ms,
    /// The combat beacon asked for this tick (one tick, then the page's gear again), and not again
    /// before then.
    beacon: bool,
    beacon_retry: Ms,
    /// The map clear with a portal up (`WAITING`, or collecting then): the kind's alone, no
    /// portal taken, no repair.
    parked: bool,
    /// Waited on staging for the group: going in is logged.
    waited: bool,
    /// On the way to the portal or at it last tick, with "Play safe" off: no safety then.
    unsafe_travel: bool,
    status: Shown,
    /// The PRC booster last looked at, and what was said of it.
    prc_at: Option<Ms>,
    prc_said: Said,
    /// The group's size last tick, and when it last grew.
    seen_size: usize,
    grew_at: Ms,
    /// Held on staging for the group board's members.
    board_hold: BoardHold,
}

/// How long to wait yet for more members, the minimum in: none with "Wait for more members" 0 or
/// the group full, else that long since it last grew.
fn wait_left(size: usize, max: usize, since_grew: Ms, wait_sec: u32) -> Ms {
    if wait_sec == 0 || (max > 0 && size >= max) {
        return 0;
    }
    (secs(wait_sec)).saturating_sub(since_grew)
}

impl Qz {
    /// On a staging map, the group waited for (its minimum, more for a while, the board's
    /// hold); whether it's waiting.
    fn group_wait(&mut self, world: &World, profile: &Profile, now: Ms) -> bool {
        let size = self.seen_size;
        if !world.map_id.is_some_and(staging_map) {
            return false;
        }
        let q = &profile.quarantine;
        let min = q.min_group_members;
        if size < min as usize {
            self.waited = true;
            self.show(format!("group {size}/{min}, waiting on staging"));
            return true;
        }
        // The minimum in: more waited for, unless one of them is in the zone already.
        let group = world.group.as_ref();
        let max = group.map_or(0, |g| usize::try_from(g.max_size).unwrap_or(0));
        let in_zone = group.is_some_and(|g| (g.members.values()).any(|m| QZ.maps.contains(&m.map)));
        let left = if in_zone {
            0
        } else {
            wait_left(
                size,
                max,
                now.saturating_sub(self.grew_at),
                q.wait_for_more_s,
            )
        };
        if left > 0 {
            self.waited = true;
            let secs = left.div_ceil(1000);
            self.show(format!("group {size}/{max}, waiting {secs} s for more"));
            return true;
        }
        if std::mem::take(&mut self.waited) {
            // Why it's going in now.
            let why = match () {
                () if group.is_none() => "no group to wait for".to_owned(),
                () if in_zone => "a group member is already inside".to_owned(),
                () if size >= max => "the group is full".to_owned(),
                () if q.wait_for_more_s == 0 => "the minimum is reached".to_owned(),
                () => format!("nobody joined for {} s", q.wait_for_more_s),
            };
            let max = if group.is_some() { max } else { 1 };
            tracing::info!("{}: Group {size}/{max}, going in: {why}", Self::NAME);
        }
        if let Some(wait) = self.board_hold.wait(world, now) {
            self.show(wait);
            return true;
        }
        false
    }

    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            phase: Phase::Starting,
            was_inside: false,
            paused_until: None,
            low: LowCpuFallback::new(seed),
            collect: Collect::new(seed.rotate_left(13)),
            cpu_at: None,
            seen_size: 0,
            grew_at: 0,
            spot: None,
            orbit: None,
            orbit_until: 0,
            beacon: false,
            beacon_retry: 0,
            parked: false,
            waited: false,
            unsafe_travel: false,
            status: Shown::default(),
            prc_at: None,
            prc_said: Said::default(),
            board_hold: BoardHold::default(),
        }
    }

    /// The PRC booster, bought inside once it runs low.
    fn prc(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let q = &profile.quarantine;
        if !q.buy_prc_booster || !due(self.prc_at, PRC_CHECK, now) {
            return;
        }
        self.prc_at = Some(now);
        let shop = &world.shop;
        // The booster tab listed fresh; a list from before the last buy doesn't show it, and isn't
        // trusted.
        let bought = shop.bought_at(PRC);
        orders.shop_fresh.push(("booster".into(), bought));
        let listed = (shop.listed_at(PRC)).filter(|&(_, at)| bought.is_none_or(|b| at > b));
        let listed_left = listed.map(|(item, at)| secs_left(item.seconds_left, at, now));
        let left = listed_left
            .unwrap_or(0)
            .max(world.booster_left(PRC, now).unwrap_or(0));
        let why = if listed.is_some_and(|(item, _)| item.subscribed) {
            "subscription running".to_owned()
        } else if left > i64::from(q.prc_booster_buy_below_min) * 60 {
            format!("{}m left > {}m", left / 60, q.prc_booster_buy_below_min)
        } else if let Some(at) = bought.filter(|&at| now < at + PRC_SETTLE || listed.is_none()) {
            let ago = (now - at) / 1000;
            format!("bought {ago}s ago, awaiting a fresh listing")
        } else {
            orders.buy = Some(PRC.into());
            format!("Buying {PRC} ({}m left)", left / 60)
        };
        if self.prc_said.changed(&why) {
            tracing::info!("{}: PRC booster: {why}", Self::NAME);
        }
    }

    /// The status, logged when it changes.
    fn show(&mut self, what: String) {
        self.status.show(Self::NAME, what);
    }

    /// The CPUs there are.
    fn cpus(world: &World) -> i64 {
        world.menu.get(CPU).map_or(0, |i| i.count)
    }

    /// Paused this long, saying why.
    fn pause(&mut self, for_ms: Ms, why: &str, now: Ms) {
        self.paused_until = Some(now + for_ms);
        self.show(why.to_owned());
    }

    /// Out of CPUs: "When CPUs run low".
    fn out_of_cpus(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) {
        let q = &profile.quarantine;
        let config = (&q.low_cpu, q.post_run_pause_s, KEY);
        if let Some(step) = (self.low).act(world, profile, config, now, floor, orders) {
            match step.pause {
                Some(pause) => self.pause(pause, &step.status, now),
                None => self.show(step.status),
            }
        }
    }

    /// Plague Rockets are fought: with the setting on, alone or leading.
    fn fights_rockets(world: &World, profile: &Profile) -> bool {
        let me = world.hero_id().unwrap_or(0);
        profile.quarantine.attack_plague_rocket
            && world.group.as_ref().is_none_or(|g| g.leader == me)
    }

    /// Where it waits for a wave: the "Start position" spot, kept for the run.
    fn start(&mut self, world: &World, profile: &Profile) -> (i32, i32) {
        let spot = match profile.quarantine.start_position {
            QuarantineStartPosition::Random => match self.spot {
                Some(spot) => spot,
                None => (self.rng.share(1_000_000) * SPOTS.len() as f64) as usize % SPOTS.len(),
            },
            QuarantineStartPosition::Group => group_slot(world, SPOTS.len()),
            fixed => fixed as usize - QuarantineStartPosition::One as usize,
        };
        self.spot = Some(spot);
        let (w, h) = world.size();
        let (x, y) = SPOTS[spot];
        (resolve(x, w), resolve(y, h))
    }

    /// The Overlord, if it's on the map.
    fn overlord(world: &World) -> Option<&crate::game::world::Ship> {
        (world.ships.values()).find(|n| n.npc && n.name.contains(OVERLORD))
    }

    /// With the Overlord alone, the point held in its range: its radius less the safety margin, at
    /// an angle near the hero's, re-picked every 5–15 s or when out of range.
    fn hold_point(&mut self, world: &World, profile: &Profile, now: Ms) {
        let Some(boss) = Self::overlord(world).filter(|_| self.phase == Phase::Boss) else {
            self.orbit = None;
            return;
        };
        let radius = (profile.npc_killer.npcs.get(&super::npc_key(&boss.name)))
            .map_or(GATE_RADIUS, table_radius);
        let margin = profile.quarantine.boss_safety_diff.clamp(0.0, 0.9);
        let (low, high) = (radius * (1.0 - margin), radius);
        let center = boss.motion.at(now);
        let held = self.orbit.is_some_and(|(_, r)| r >= low && r <= high);
        if held && now < self.orbit_until {
            return;
        }
        let here = world.hero.as_ref().map_or(center, |h| h.motion.at(now));
        let angle = bearing(center, here) + self.rng.share(1_000_000) * 0.1 - 0.05;
        let r = low + (high - low) * self.rng.share(1_000_000);
        let at = point(center, angle, r);
        self.orbit = Some((at, r));
        self.orbit_until = now + 5000 + (self.rng.share(1_000_000) * 10_000.0) as Ms;
    }

    /// The combat beacon: asked for one tick, then the page's gear again. Asked with the setting
    /// on, the P.E.T. out, attacking the Overlord, it and the P.E.T. within 700 of it and the
    /// P.E.T. within 300 of the hero, the gear owned and not cooling down, 6 s after the last ask,
    /// its effect not on the hero.
    fn fire_beacon(&mut self, world: &World, profile: &Profile, now: Ms) {
        if self.beacon {
            self.beacon = false;
            return;
        }
        let pet = &world.pet;
        let (Some(hero), Some(boss)) = (&world.hero, Self::overlord(world)) else {
            return;
        };
        let out = pet.has_pet && pet.active && profile.pet.enabled;
        if !profile.quarantine.use_combat_beacon || !out || world.attacking != Some(boss.user_id) {
            return;
        }
        let Some(at) = world.ships.get(&pet.id).map(|p| p.motion.at(now)) else {
            return;
        };
        let (me, it) = (hero.motion.at(now), boss.motion.at(now));
        if distance(me, it) > BEACON_REACH
            || distance(at, it) > BEACON_REACH
            || distance(me, at) > BEACON_PET_REACH
        {
            return;
        }
        let cooling =
            (pet.cooldowns.get(&gear::BEACON_COMBAT_COOLDOWN)).is_some_and(|&until| now < until);
        let on = (world.effects.get(&hero.user_id))
            .is_some_and(|e| BEACON_ON.iter().any(|m| e.contains(m)));
        if pet.gears.contains_key(&gear::BEACON_COMBAT)
            && !cooling
            && now >= self.beacon_retry
            && !on
        {
            self.beacon = true;
            self.beacon_retry = now + BEACON_RETRY;
        }
    }

    /// The oil box on the map, if any (a guess: its type has "oil").
    fn oil_box(world: &World) -> Option<&crate::game::world::Entity> {
        (world.entities.values())
            .find(|e| e.kind == "box" && e.detail.to_ascii_lowercase().contains("oil"))
    }
}

impl GateKind for Qz {
    const NAME: &'static str = "quarantine";
    const REFUSAL: Option<&'static str> = Some("msg_quarantine_zone_wrong_gate_stage");

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world.map_id.filter(|m| QZ.maps.contains(m)).map(|_| &QZ)
    }

    /// On the group board as the Quarantine Zone: stage 1 inside, 0 outside.
    fn board(&self, world: &World) -> Option<(BoardGate, i32)> {
        Some((
            BoardGate::Quarantine,
            i32::from(self.inside(world).is_some()),
        ))
    }

    /// Every tick, inside or out, paused or not: the group's size seen, and when it grew.
    fn pre_tick(&mut self, world: &World, _profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        (self.status.now, self.unsafe_travel) = (None, false);
        let size = world.group_size();
        if size > self.seen_size {
            self.grew_at = now;
        }
        self.seen_size = size;
        if self.inside(world).is_some() {
            self.was_inside = true;
        } else {
            self.beacon = false;
        }
        false
    }

    /// Paused, just out of a run, out of CPUs, or waiting for the group; then to the portal.
    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        if let Some(until) = self.paused_until {
            if now < until {
                self.status.now = Some(format!("paused {}s", (until - now) / 1000));
                return Outside::Took;
            }
            self.paused_until = None;
        }
        if self.was_inside {
            // Out of a run: the next starts afresh.
            (self.was_inside, self.phase, self.spot, self.orbit) =
                (false, Phase::Starting, None, None);
            let pause = profile.quarantine.post_run_pause_s;
            if pause > 0 {
                self.pause(secs(pause), "post-run cooldown", now);
                return Outside::Took;
            }
        }
        let low = &profile.quarantine.low_cpu;
        if self.low.low(world, Self::cpus(world), low, now) {
            self.out_of_cpus(world, profile, now, floor, orders);
            return Outside::Took;
        }
        if self.group_wait(world, profile, now) {
            return Outside::Took;
        }
        let Some(hero) = &world.hero else {
            return Outside::Took;
        };
        self.unsafe_travel = !profile.quarantine.play_safe;
        if world.map_id.is_some_and(staging_map) {
            // The portal's looked for by the engine (`entry_portal`); said here.
            let what = if portal(world, &floor.leads).is_some() {
                "flying and jumping to QZ portal"
            } else {
                "waiting for QZ portal"
            };
            self.show(what.into());
        } else {
            let to = company_map(7, hero.faction);
            self.show(format!("traveling to {}", to.map_or("?".into(), map_name)));
        }
        Outside::Go(&QZ)
    }

    /// "Play safe" off: none on the way to the portal and at it.
    fn safety(&self, _world: &World) -> bool {
        !self.unsafe_travel
    }

    /// Where it is on any X-7, else the company's; the working map while farming; nowhere
    /// paused.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        if self.paused_until.is_some() {
            return None;
        }
        if self.low.farming {
            return profile.working_map;
        }
        match world.map_id {
            Some(map) if staging_map(map) => Some(map),
            _ => world.hero.as_ref().and_then(|h| company_map(7, h.faction)),
        }
    }

    /// Near the portal, the CPU used (once it's not selected, at most every 5 s), then the
    /// engine jumps.
    fn enter(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &'static Gate,
        floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let (Some(hero), Some(portal)) = (&world.hero, portal(world, &floor.leads)) else {
            return false;
        };
        let near = distance(hero.motion.at(now), (portal.x, portal.y)) < CPU_REACH;
        // Usable, off cooldown (`READY`), not selected.
        let ready = (world.menu.get(CPU)).is_some_and(|i| {
            i.available && !i.selected && i.timer.is_none_or(|(_, until, _)| now >= until)
        });
        if near && ready && due(self.cpu_at, CPU_GAP, now) {
            self.cpu_at = Some(now);
            orders.use_items.push(CPU.to_owned());
        }
        false
    }

    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        portal(world, &floor.leads)
    }

    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: true,
            collect_before_jump: true,
            ..Tuning::default()
        }
    }

    /// One map, no wave after it, never out by itself: with the map clear and a portal up it waits
    /// for the next wave roaming; out only when asked.
    fn way_on<'w>(
        &self,
        _world: &'w World,
        _gate: &Gate,
        _leads: &BTreeMap<i32, u32>,
        _npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        WayOn::Roam
    }

    /// Out only with the map clear.
    fn jump_with_npcs(&self) -> bool {
        false
    }

    /// Not with the map clear and a portal up (no "repairing before jump": it isn't jumping).
    fn repair_range(&self, _world: &World, profile: &Profile) -> Option<(u32, u32)> {
        (!self.parked).then(|| account_repair(profile))
    }

    /// The engine's way out, else any portal not known to lead in (a guess).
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

    /// Plague Rockets, unless fought.
    fn skip_npcs(&self, world: &World, profile: &Profile, _now: Ms) -> Vec<i32> {
        if Self::fights_rockets(world, profile) {
            return Vec::new();
        }
        (world.ships.values())
            .filter(|n| n.npc && n.name.contains(PLAGUE_ROCKET))
            .map(|n| n.user_id)
            .collect()
    }

    /// The phase (every NPC counted, Plague Rockets too), the Overlord's point, the combat beacon,
    /// and an oil box picked up (the engine left out then). The map clear with a portal up, it
    /// never leaves by itself: it collects, else roams about the start zone, no portal taken.
    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        self.prc(world, profile, now, orders);
        let npcs: Vec<_> = world.ships.values().filter(|n| n.npc).collect();
        let boxes = world.entities.values().any(|e| e.kind == "box");
        self.phase = if !npcs.is_empty() {
            if npcs.len() == 1 && npcs[0].name.contains(OVERLORD) {
                Phase::Boss
            } else {
                Phase::Fighting
            }
        } else if boxes {
            Phase::Collecting
        } else if !world.portals.is_empty() {
            Phase::Waiting
        } else if self.phase == Phase::Starting || self.phase == Phase::Waiting {
            Phase::Starting
        } else {
            Phase::Ending
        };
        self.parked = npcs.is_empty() && !world.portals.is_empty();
        self.hold_point(world, profile, now);
        // Waiting for a wave, or roaming the start zone: about the start spot.
        if matches!(self.phase, Phase::Starting | Phase::Waiting) {
            self.start(world, profile);
        }
        self.fire_beacon(world, profile, now);
        if !self.parked
            && let Some(oil) = Self::oil_box(world)
        {
            let areas = obstacles(world, profile);
            self.collect
                .collect(world, profile, &areas, oil, now, orders);
            self.show("fighting, collecting oil box".into());
            return true;
        }
        false
    }

    /// What it's at.
    fn after_inside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        _now: Ms,
        _orders: &mut Orders,
    ) {
        let what = match self.phase {
            Phase::Boss => match self.orbit {
                Some((_, r)) => format!("boss - orbit r={}", r as i32),
                None => "fighting - 1 npcs".into(),
            },
            Phase::Fighting => {
                let npcs = world.ships.values().filter(|n| n.npc).count();
                format!("fighting - {npcs} npcs")
            }
            _ if repairing => "repairing before jump".into(),
            Phase::Collecting => "collecting".into(),
            Phase::Waiting => "waiting".into(),
            Phase::Starting => "waiting for wave".into(),
            Phase::Ending => "ending".into(),
        };
        self.show(what);
    }

    /// The point held round the Overlord, alone on the map.
    fn hold(&self, _world: &World, _target: Option<i32>, _now: Ms) -> Option<(i32, i32)> {
        self.orbit.map(|(at, _)| at)
    }

    /// The combat beacon, for the tick it's fired.
    fn pet_gear(&self) -> Option<i16> {
        self.beacon.then_some(gear::BEACON_COMBAT)
    }

    /// The start spot waiting for the first wave, and the start zone between waves (a guess:
    /// the start spot); otherwise, ending say, the Overlord's zone (a guess: the map's middle).
    fn idle_point(&self, world: &World) -> (i32, i32) {
        let (w, h) = world.size();
        match self.spot {
            Some(spot) if matches!(self.phase, Phase::Starting | Phase::Waiting) => {
                let (x, y) = SPOTS[spot];
                (resolve(x, w), resolve(y, h))
            }
            _ => world.middle(),
        }
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.quarantine.corner_rule)
    }

    fn status(&self) -> Option<String> {
        self.status.now.clone()
    }
}

/// The portal into the Quarantine Zone on an X-7: one the atlas knows leads there (by portal id),
/// else one it knows nothing of that isn't a regular gate's (a guess).
fn portal<'w>(world: &'w World, leads: &BTreeMap<i32, u32>) -> Option<&'w Portal> {
    if !world.map_id.is_some_and(staging_map) {
        return None;
    }
    let known = (world.portals.iter()).find(|(id, _)| leads.get(id) == Some(&QZ.maps[0]));
    let unknown = || {
        (world.portals.iter()).find(|(id, p)| {
            !leads.contains_key(id) && !super::gate::EXIT_DESIGNS.contains(&p.design)
        })
    };
    known.or_else(unknown).map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ModuleKind, NoAttemptsAction};
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::{FleetAsk, Module};
    use crate::game::testing::{gate_tick, hero, spawn, with_hero};
    use crate::game::world::{Entity, Group, Member, MenuItem, Motion};
    use orbiter_protocol::{Message, ShipCreateCommand};

    /// The hero (id 1, company 1) on `map` at (1000, 1000).
    fn world(map: i32) -> World {
        with_hero(hero(map))
    }

    fn cpus(world: &mut World, count: i64) {
        let item = MenuItem {
            available: true,
            count,
            ..Default::default()
        };
        world.menu.insert(CPU.into(), item);
    }

    /// A group of the hero and `others`, led by `leader`.
    fn group(world: &mut World, leader: i32, others: &[i32]) {
        let members = (others.iter().chain([&1]))
            .map(|&id| (id, Member::default()))
            .collect();
        world.group = Some(Group {
            leader,
            members,
            ..Default::default()
        });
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

    /// Quarantine, going in at the minimum.
    fn profile() -> Profile {
        let mut profile = Profile {
            module: ModuleKind::Quarantine,
            ..Profile::default()
        };
        profile.quarantine.wait_for_more_s = 0;
        profile
    }

    fn tick(qz: &mut Quarantine, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(qz, world, profile, &Setup::default(), now)
    }

    fn status(qz: &Quarantine) -> String {
        qz.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn the_minimum_in_it_waits_for_more_till_nobody_joined_a_while_or_the_group_is_full() {
        let mut profile = profile();
        profile.quarantine.wait_for_more_s = 20;
        let mut qz = Quarantine::new(1);
        let mut x7 = world(23);
        cpus(&mut x7, 5);
        group(&mut x7, 1, &[7, 8]);
        x7.group.as_mut().unwrap().max_size = 5;
        tick(&mut qz, &x7, &profile, 0);
        assert_eq!(status(&qz), "group 3/5, waiting 20 s for more");
        // One more at 15 s: 20 s more from then.
        group(&mut x7, 1, &[7, 8, 9]);
        x7.group.as_mut().unwrap().max_size = 5;
        tick(&mut qz, &x7, &profile, 15_000);
        assert_eq!(status(&qz), "group 4/5, waiting 20 s for more");
        tick(&mut qz, &x7, &profile, 34_500);
        assert_eq!(status(&qz), "group 4/5, waiting 1 s for more");
        tick(&mut qz, &x7, &profile, 35_000);
        assert_eq!(status(&qz), "waiting for QZ portal");
        // Full: in at once.
        assert_eq!(wait_left(5, 5, 0, 20), 0);
        assert_eq!(wait_left(4, 0, 5_000, 20), 15_000);
        assert_eq!(wait_left(4, 5, 0, 0), 0);
        // A member in the zone already: no waiting.
        let mut qz = Quarantine::new(1);
        x7.group.as_mut().unwrap().members.get_mut(&7).unwrap().map = 229;
        tick(&mut qz, &x7, &profile, 40_000);
        assert_eq!(status(&qz), "waiting for QZ portal");
    }

    #[test]
    fn it_waits_on_x7_for_its_group_then_uses_a_cpu_at_the_portal_and_jumps() {
        let profile = profile();
        let atlas = Default::default();
        let mut qz = Quarantine::new(1);
        // Elsewhere: to the company's X-7.
        let mut away = world(2);
        cpus(&mut away, 5);
        tick(&mut qz, &away, &profile, 0);
        assert_eq!(qz.travel(&away, &profile, &atlas, 0), Some(19));
        assert_eq!(status(&qz), "traveling to 1-7");
        // On another X-7: it stays there, and waits for the group.
        let mut x7 = world(23);
        cpus(&mut x7, 5);
        assert_eq!(qz.travel(&x7, &profile, &atlas, 0), Some(23));
        tick(&mut qz, &x7, &profile, 0);
        assert_eq!(status(&qz), "group 1/3, waiting on staging");
        group(&mut x7, 1, &[7, 8]);
        tick(&mut qz, &x7, &profile, 1000);
        assert_eq!(status(&qz), "waiting for QZ portal");
        // A regular portal isn't it; another one is: to it, the CPU near it, then the jump.
        x7.portals.insert(
            1,
            Portal {
                x: 9000,
                y: 1000,
                design: 1,
            },
        );
        x7.portals.insert(
            2,
            Portal {
                x: 1300,
                y: 1000,
                design: 99,
            },
        );
        let orders = tick(&mut qz, &x7, &profile, 2000);
        assert_eq!(status(&qz), "flying and jumping to QZ portal");
        assert_eq!(orders.use_items, [CPU]);
        assert_eq!(orders.move_to, Some((1300, 1000)));
        // Not again within 5 s, nor once selected.
        assert!(tick(&mut qz, &x7, &profile, 3000).use_items.is_empty());
        x7.menu.get_mut(CPU).unwrap().selected = true;
        assert!(tick(&mut qz, &x7, &profile, 9000).use_items.is_empty());
        x7.hero.as_mut().unwrap().motion = Motion::still(1300, 1000);
        assert!(tick(&mut qz, &x7, &profile, 10_000).jump);
    }

    #[test]
    fn play_safe_off_the_safety_runs_only_while_waiting_for_the_group() {
        let mut profile = profile();
        let mut qz = Quarantine::new(1);
        let mut x7 = world(19);
        cpus(&mut x7, 5);
        // On: always.
        tick(&mut qz, &world(2), &profile, 0);
        assert!(qz.safety(&world(2)));
        // Off: not on the way, nor at the portal; waiting for the group, yes.
        profile.quarantine.play_safe = false;
        tick(&mut qz, &world(2), &profile, 1000);
        assert!(!qz.safety(&world(2)));
        tick(&mut qz, &x7, &profile, 2000);
        assert_eq!(status(&qz), "group 1/3, waiting on staging");
        assert!(qz.safety(&x7));
        group(&mut x7, 1, &[7, 8]);
        tick(&mut qz, &x7, &profile, 3000);
        assert!(!qz.safety(&x7));
    }

    #[test]
    fn the_entry_refused_on_an_x7_it_waits_30_s() {
        let profile = profile();
        let mut qz = Quarantine::new(1);
        let mut x7 = world(23);
        cpus(&mut x7, 5);
        group(&mut x7, 1, &[7, 8]);
        let refusal = orbiter_protocol::LegacyModule {
            message: "0|A|STM|msg_quarantine_zone_wrong_gate_stage".into(),
        };
        x7.apply(&Message::LegacyModule(refusal), 1000);
        tick(&mut qz, &x7, &profile, 1000);
        assert_eq!(status(&qz), "paused 30s");
        tick(&mut qz, &x7, &profile, 31_000);
        assert_eq!(status(&qz), "waiting for QZ portal");
    }

    #[test]
    fn out_of_cpus_a_while_its_action_is_taken() {
        let mut profile = profile();
        let mut qz = Quarantine::new(1);
        let mut x7 = world(19);
        group(&mut x7, 1, &[7, 8]);
        cpus(&mut x7, 0);
        // Not before the confirm time.
        tick(&mut qz, &x7, &profile, 0);
        tick(&mut qz, &x7, &profile, 29_000);
        assert_eq!(status(&qz), "waiting for QZ portal");
        // Then paused for the pause after a run.
        tick(&mut qz, &x7, &profile, 30_000);
        assert_eq!(status(&qz), "out of CPUs, paused");
        tick(&mut qz, &x7, &profile, 40_000);
        assert_eq!(status(&qz), "paused 5s");
        // An empty item bar isn't out of CPUs.
        let mut unloaded = x7.clone();
        unloaded.menu.clear();
        let mut fresh = Quarantine::new(1);
        tick(&mut fresh, &unloaded, &profile, 0);
        tick(&mut fresh, &unloaded, &profile, 60_000);
        assert_eq!(status(&fresh), "waiting for QZ portal");
        // Stop: asked once.
        profile.quarantine.low_cpu.fallback.action = NoAttemptsAction::StopBot;
        let mut qz = Quarantine::new(1);
        tick(&mut qz, &x7, &profile, 0);
        let orders = tick(&mut qz, &x7, &profile, 30_000);
        assert!(matches!(&orders.ask[..], [FleetAsk::Pause(s)] if s == "out of CPUs, stopped"));
        assert!(tick(&mut qz, &x7, &profile, 31_000).ask.is_empty());
        // No fallback module: stopped, saying so.
        profile.quarantine.low_cpu.fallback.action = NoAttemptsAction::SwitchModule;
        let mut qz = Quarantine::new(1);
        tick(&mut qz, &x7, &profile, 0);
        tick(&mut qz, &x7, &profile, 30_000);
        assert_eq!(status(&qz), "out of CPUs, no fallback module, stopped");
        // Farming: on the working map until there are CPUs again.
        profile.quarantine.low_cpu.fallback.action = NoAttemptsAction::FarmWorkingMap;
        profile.working_map = Some(2);
        let mut qz = Quarantine::new(1);
        tick(&mut qz, &x7, &profile, 0);
        tick(&mut qz, &x7, &profile, 30_000);
        assert_eq!(status(&qz), "out of CPUs, farming the working map");
        assert_eq!(
            qz.travel(&x7, &profile, &Default::default(), 30_000),
            Some(2)
        );
        cpus(&mut x7, 3);
        tick(&mut qz, &x7, &profile, 31_000);
        assert_eq!(
            qz.travel(&x7, &profile, &Default::default(), 31_000),
            Some(19)
        );
    }

    #[test]
    fn plague_rockets_are_fought_alone_or_leading_with_the_setting_on() {
        let mut profile = profile();
        let mut w = world(229);
        npc(&mut w, 10, "Seeker Rocket", 2000);
        npc(&mut w, 11, "Plagued Gygerthrall", 3000);
        let kind = Qz::new(1);
        assert!(kind.skip_npcs(&w, &profile, 0).is_empty());
        group(&mut w, 1, &[7]);
        assert!(kind.skip_npcs(&w, &profile, 0).is_empty());
        group(&mut w, 7, &[7]);
        assert_eq!(kind.skip_npcs(&w, &profile, 0), [10]);
        w.group = None;
        profile.quarantine.attack_plague_rocket = false;
        assert_eq!(kind.skip_npcs(&w, &profile, 0), [10]);
    }

    #[test]
    fn with_the_overlord_alone_it_holds_inside_its_range_with_the_combat_beacon() {
        let profile = profile();
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 10, "Gygerim Overlord", 5000);
        npc(&mut w, 11, "Plagued Gygerthrall", 3000);
        tick(&mut qz, &w, &profile, 0);
        assert!(status(&qz).starts_with("fighting - 2 npcs"));
        assert_eq!(qz.kind().hold(&w, None, 0), None);
        w.ships.remove(&11);
        tick(&mut qz, &w, &profile, 1000);
        let at = qz
            .kind()
            .hold(&w, None, 1000)
            .expect("a point by the Overlord");
        let r = distance(at, (5000, 1000));
        assert!((570.0..=601.0).contains(&r), "{r}");
        // On the hero's side of it.
        assert!(at.0 < 5000);
        assert!(status(&qz).starts_with("boss - orbit r="));
        // Kept a while, then picked again.
        tick(&mut qz, &w, &profile, 2000);
        assert_eq!(qz.kind().hold(&w, None, 2000), Some(at));
    }

    #[test]
    fn plague_rockets_left_beside_the_overlord_keep_it_fighting() {
        let mut profile = profile();
        profile.quarantine.attack_plague_rocket = false;
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 10, "Gygerim Overlord", 5000);
        npc(&mut w, 12, "Seeker Rocket", 3000);
        tick(&mut qz, &w, &profile, 0);
        assert_eq!(status(&qz), "fighting - 2 npcs");
        assert_eq!(qz.kind().hold(&w, None, 0), None);
    }

    #[test]
    fn the_combat_beacon_is_fired_once_with_the_pet_near_then_not_for_6_s() {
        let mut profile = profile();
        profile.pet.enabled = true;
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 10, "Gygerim Overlord", 1500);
        w.attacking = Some(10);
        w.pet.has_pet = true;
        w.pet.active = true;
        w.pet.id = 50;
        w.pet.gears.insert(gear::BEACON_COMBAT, true);
        // No P.E.T. in sight: none.
        tick(&mut qz, &w, &profile, 0);
        assert_eq!(qz.pet_gear(), None);
        // Too far from the hero: none.
        npc(&mut w, 50, "P.E.T.", 1400);
        w.ships.get_mut(&50).unwrap().npc = false;
        tick(&mut qz, &w, &profile, 1000);
        assert_eq!(qz.pet_gear(), None);
        // Near: fired for one tick, then the page's gear.
        w.ships.get_mut(&50).unwrap().motion = Motion::still(1100, 1000);
        tick(&mut qz, &w, &profile, 2000);
        assert_eq!(qz.pet_gear(), Some(gear::BEACON_COMBAT));
        tick(&mut qz, &w, &profile, 2100);
        assert_eq!(qz.pet_gear(), None);
        tick(&mut qz, &w, &profile, 7900);
        assert_eq!(qz.pet_gear(), None);
        tick(&mut qz, &w, &profile, 8000);
        assert_eq!(qz.pet_gear(), Some(gear::BEACON_COMBAT));
        tick(&mut qz, &w, &profile, 8100);
        // Cooling down, or its glow on the hero: none.
        w.pet.cooldowns.insert(gear::BEACON_COMBAT_COOLDOWN, 30_000);
        tick(&mut qz, &w, &profile, 20_000);
        assert_eq!(qz.pet_gear(), None);
        w.pet.cooldowns.clear();
        w.effects.entry(1).or_default().insert(97);
        tick(&mut qz, &w, &profile, 21_000);
        assert_eq!(qz.pet_gear(), None);
        w.effects.clear();
        // Not owned, or not attacking the Overlord: none.
        w.pet.gears.clear();
        tick(&mut qz, &w, &profile, 22_000);
        assert_eq!(qz.pet_gear(), None);
        w.pet.gears.insert(gear::BEACON_COMBAT, true);
        w.attacking = None;
        tick(&mut qz, &w, &profile, 23_000);
        assert_eq!(qz.pet_gear(), None);
        w.attacking = Some(10);
        tick(&mut qz, &w, &profile, 24_000);
        assert_eq!(qz.pet_gear(), Some(gear::BEACON_COMBAT));
    }

    #[test]
    fn the_map_clear_with_a_portal_up_it_waits_for_the_next_wave_and_never_leaves() {
        let mut profile = profile();
        profile.quarantine.start_position = QuarantineStartPosition::Eight;
        profile.quarantine.attack_plague_rocket = false;
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 11, "Plagued Gygerthrall", 3000);
        tick(&mut qz, &w, &profile, 0);
        w.ships.clear();
        w.portals.insert(
            1,
            Portal {
                x: 1100,
                y: 1000,
                design: 1,
            },
        );
        // Low on hull too: no repair before a jump, none taken; about the start spot.
        w.hero.as_mut().unwrap().hitpoints = 10_000;
        let orders = tick(&mut qz, &w, &profile, 60_000);
        assert!(!orders.jump);
        assert_eq!(status(&qz), "waiting");
        let to = orders.move_to.expect("roaming the start zone");
        assert!(distance(to, (10_500, 6550)) <= 500.0, "{to:?}");
        // Only a Plague Rocket left, not fought: still no way out.
        npc(&mut w, 12, "Seeker Rocket", 3000);
        assert!(!tick(&mut qz, &w, &profile, 70_000).jump);
    }

    #[test]
    fn a_cpu_cooling_down_isnt_used() {
        let profile = profile();
        let mut qz = Quarantine::new(1);
        let mut x7 = world(19);
        cpus(&mut x7, 5);
        group(&mut x7, 1, &[7, 8]);
        x7.portals.insert(
            2,
            Portal {
                x: 1300,
                y: 1000,
                design: 99,
            },
        );
        x7.menu.get_mut(CPU).unwrap().timer = Some((false, 5000, 10_000));
        assert!(tick(&mut qz, &x7, &profile, 1000).use_items.is_empty());
        assert_eq!(tick(&mut qz, &x7, &profile, 5000).use_items, [CPU]);
    }

    #[test]
    fn a_member_joining_during_the_pause_after_a_run_counts_from_then() {
        let mut profile = profile();
        profile.quarantine.wait_for_more_s = 20;
        let mut qz = Quarantine::new(1);
        let mut inside = world(229);
        cpus(&mut inside, 5);
        tick(&mut qz, &inside, &profile, 0);
        let mut x7 = world(19);
        cpus(&mut x7, 5);
        group(&mut x7, 1, &[7, 8]);
        x7.group.as_mut().unwrap().max_size = 5;
        tick(&mut qz, &x7, &profile, 1000);
        assert_eq!(status(&qz), "post-run cooldown");
        // Paused till 16 s; the group grew at 1 s: 5 s left of the wait for more.
        tick(&mut qz, &x7, &profile, 16_000);
        assert_eq!(status(&qz), "group 3/5, waiting 5 s for more");
    }

    #[test]
    fn inside_the_prc_booster_is_bought_once_it_runs_low() {
        use orbiter_protocol::{ShopItemBuyCommand, ShopItemCommand, ShopItemListCommand};
        let mut profile = profile();
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 11, "Plagued Gygerthrall", 3000);
        w.boosters.insert(PRC.into(), (20 * 60, 0));
        // Off: nothing.
        assert_eq!(tick(&mut qz, &w, &profile, 0).buy, None);
        profile.quarantine.buy_prc_booster = true;
        profile.quarantine.prc_booster_buy_below_min = 10;
        // 20 minutes left of it, more than 10.
        assert_eq!(tick(&mut qz, &w, &profile, 1000).buy, None);
        profile.quarantine.prc_booster_buy_below_min = 30;
        // Looked at again only 15 s on; then below 30 minutes: bought.
        assert_eq!(tick(&mut qz, &w, &profile, 2000).buy, None);
        assert_eq!(tick(&mut qz, &w, &profile, 16_000).buy, Some(PRC.into()));
        let bought = ShopItemBuyCommand {
            lootId: PRC.into(),
            resultId: 1,
            ..Default::default()
        };
        w.apply(&Message::ShopItemBuyCommand(bought), 17_000);
        // Bought: not again while its listing catches up, the booster tab asked fresh.
        let orders = tick(&mut qz, &w, &profile, 31_000);
        assert_eq!(orders.buy, None);
        assert_eq!(orders.shop_fresh, vec![("booster".into(), Some(17_000))]);
        // Past the settling, still no listing since the buy: not yet.
        assert_eq!(tick(&mut qz, &w, &profile, 320_000).buy, None);
        // A list from before the buy, its booster out: not trusted.
        let list = |seconds_left, subscribed| ShopItemListCommand {
            category: "booster".into(),
            itemList: vec![Some(Box::new(ShopItemCommand {
                lootId: PRC.into(),
                secondsLeft: seconds_left,
                isSubscriptionRunning: subscribed,
                ..Default::default()
            }))],
            ..Default::default()
        };
        w.apply(&Message::ShopItemListCommand(list(0, false)), 10_000);
        assert_eq!(tick(&mut qz, &w, &profile, 340_000).buy, None);
        // A fresh one, 2 hours left: none bought.
        w.apply(&Message::ShopItemListCommand(list(7200, false)), 341_000);
        assert_eq!(tick(&mut qz, &w, &profile, 360_000).buy, None);
        assert_eq!(qz.kind().prc_said.get(), Some("119m left > 30m"));
        // A fresh one, run out: bought again.
        w.apply(&Message::ShopItemListCommand(list(60, false)), 361_000);
        assert_eq!(tick(&mut qz, &w, &profile, 380_000).buy, Some(PRC.into()));
    }

    #[test]
    fn an_oil_box_is_picked_up_mid_fight_and_between_waves_it_waits_at_its_spot() {
        let mut profile = profile();
        profile.quarantine.start_position = QuarantineStartPosition::Eight;
        let mut qz = Quarantine::new(1);
        let mut w = world(229);
        npc(&mut w, 11, "Plagued Gygerthrall", 3000);
        let oil = Entity {
            kind: "box",
            detail: "QZ_OIL_BOX".into(),
            hash: "oil".into(),
            x: 1010,
            y: 1000,
            in_sight: true,
            unseen_since: None,
            near_since: None,
            retries: 0,
            collected_until: 0,
            refused_at_cargo: 0,
        };
        w.entities.insert("oil".into(), oil);
        let orders = tick(&mut qz, &w, &profile, 0);
        assert_eq!(orders.collect.as_deref(), Some("oil"));
        assert_eq!(status(&qz), "fighting, collecting oil box");
        // The map empty after a fight: "ending", at spot 8, the middle.
        w.entities.clear();
        w.ships.clear();
        tick(&mut qz, &w, &profile, 1000);
        assert_eq!(status(&qz), "ending");
        assert_eq!(qz.kind().idle_point(&w), (10_500, 6550));
        // Just in, nothing yet: waiting for the first wave.
        let mut fresh = Quarantine::new(1);
        tick(&mut fresh, &w, &profile, 0);
        assert_eq!(status(&fresh), "waiting for wave");
    }

    #[test]
    fn after_a_run_it_pauses_before_the_next() {
        let profile = profile();
        let mut qz = Quarantine::new(1);
        let mut inside = world(229);
        cpus(&mut inside, 5);
        tick(&mut qz, &inside, &profile, 0);
        let mut out = world(19);
        cpus(&mut out, 5);
        tick(&mut qz, &out, &profile, 1000);
        assert_eq!(status(&qz), "post-run cooldown");
        assert_eq!(qz.travel(&out, &profile, &Default::default(), 1000), None);
        tick(&mut qz, &out, &profile, 6000);
        assert_eq!(status(&qz), "paused 10s");
        tick(&mut qz, &out, &profile, 16_000);
        assert_eq!(status(&qz), "group 1/3, waiting on staging");
    }

    #[test]
    fn start_spots_are_kept_off_the_edges() {
        assert_eq!(resolve(0.0, 21000), 600);
        assert_eq!(resolve(1.0, 21000), 20_400);
        assert_eq!(resolve(0.3, 1000), 500);
    }
}
