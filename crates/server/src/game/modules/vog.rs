//! The Vortex of Greed module on the gate engine (see [`super::gate`]): the Vortex of Greed, a PvP
//! gate whose Stellar Coins are kept only by evacuating with them.
//!
//! Outside, it asks the server about the vortex (`StrikeAndExitInfoRequest`: every 10 s until
//! it first answers, then every 60 s while it needs to know: the session's info 2 min old, or its
//! opening due; the entry goes on meanwhile; what it said before the end of a session done with
//! counts as no answer). Each out is only marked, never followed by the
//! "no attempts" action: it says why and looks again once the mark lapses. No first
//! answer in 30 s: out for the recheck. The weekly coin cap reached: out until the next Monday's
//! daily reset. Closed: out until 2 min before it opens, waiting on the company's X-1 meanwhile
//! (owned by Auto Rotation: left to it). In session: to X-1 and through the vortex's portal; no
//! entry in 90 s on X-1, out 20 min.
//!
//! Inside: due to evacuate as the Bounty Target (the spotlight on the hero), with "Evacuate at
//! coins" carried (0: any), or with "Evacuate with seconds left" left (more if the nearest zone's
//! farther than that at the hero's speed, plus 40 s); then to the nearest Evacuation Zone (an
//! anchor with the exit-area effect), held there; held 30 s without leaving, that zone's left alone
//! for 2 min. Due with no zone known and zones out (the last 420 s): searching the map for one.
//! Otherwise, by General › Running: away from players who attacked the hero (2500, for the visit)
//! and, with "Run by line of sight", from any within the sight distance (1000 more while keeping
//! away), 2000 from the nearest; else the engine fights the NPCs ("Fight the Deadly Battleray" off:
//! the boss left alone) and collects the coin boxes, those within 600 first unless its target's
//! below a quarter of its hull. Destroyed with more than 45 s left, it's back by the vortex's own
//! revive (Strike and exit). Out again with not enough of the session left to be worth it, done
//! until the session's end and 15 s more, then the server's asked when the next one opens (20 min,
//! the session's end not known).
//!
//! The Evacuation Zones: on the vortex, ships of type `RABBIT_TYPE` (anchors, never fought) with
//! the `EXIT_AREA` effect on. The portal: the one the atlas knows leads to the vortex, else one of
//! design 55 it doesn't know (as Galaxy Trek's).

use super::gate::{Day, Entry, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn};
use crate::api::GateSource;
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::company::home_map;
use crate::game::geometry::{Nearest, distance};
use crate::game::requests;
use crate::game::rng::Rng;
use crate::game::world::{DAY, Ms, Portal, VogInfo, World, due, secs, secs_left};
use std::collections::{BTreeMap, BTreeSet};

/// The Vortex of Greed module.
pub type VortexOfGreed = GateRun<Vog>;

impl VortexOfGreed {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Vog::new(seed), seed)
    }
}

const KEY: &str = "vortex_of_greed";
/// Its maps (483–493), entered on 483.
const FIRST: u32 = 483;
const LAST: u32 = 493;
static VOG: Gate = Gate {
    key: KEY,
    maps: &[483, 484, 485, 486, 487, 488, 489, 490, 491, 492, 493],
    entry: Entry::Picked,
};
/// Its portal's design on X-1, as Galaxy Trek has it.
const PORTAL: i32 = 55;
/// Its button on the feature bar, pressed before asking.
const FEATURE: &str = "strikeAndExit";

/// The `VisualModifier`s: an Evacuation Zone's anchor, and the Bounty Target's spotlight.
const EXIT_AREA: i16 = 142;
const SPOT_LIGHT: i16 = 143;
/// The anchors' ship type (`RABBIT_TYPE`).
const ANCHOR: &str = "RABBIT_TYPE";

/// Not known (`UNKNOWN`).
const UNKNOWN: i32 = i32::MAX;
/// Zones show up with this much of the session left.
const ZONES_FROM: i32 = 420;
/// Time to fly to a zone and hold there, on top of the trip.
const HOLD_AND_MARGIN: i32 = 40;
/// Worth going back in with this much more than "Evacuate with seconds left".
const REENTER_MARGIN: i32 = 60;
/// Revived in the vortex with more than this left.
const REVIVE_MIN: i32 = 45;

/// Asking: at most this often, given up after this; the session's info asked again this old.
const ASK_GAP: Ms = 10_000;
/// Answered before: asked again at most this often.
const ASK_GAP_ANSWERED: Ms = 60_000;
const NO_ANSWER: Ms = 30_000;
const RECHECK: Ms = 120_000;
/// Closed: out until this long before it opens.
const OPEN_LEAD: i64 = 120_000;
/// Done with a session whose end isn't known, or no entry in time: out this long.
const SESSION_DONE: i64 = 1_200_000;
/// Done with a session: back this long after its end.
const AFTER_SESSION: Ms = 15_000;
const ENTRY_LIMIT: Ms = 90_000;
/// In a zone: held this long to leave, given up on after this, left alone this long.
const HOLD_NEEDED: Ms = 10_000;
const HOLD_GIVE_UP: Ms = 30_000;
const ZONE_RETRY: Ms = 120_000;
/// No progress this long inside: a reconnect.
const STALL: Ms = 960_000;
/// A zone's this near (at it), held within this.
const AT_ZONE: f64 = 100.0;
const HOLD_REACH: f64 = 50.0;
/// Searching: the next point once this near.
const SEARCH_REACH: f64 = 500.0;
/// Away from a player: this far, kept this far off the map's edge.
const AWAY: f64 = 2000.0;
const EDGE: f64 = 500.0;
/// Roaming: a new spot this often, or this near it.
const ROAM_GAP: Ms = 30_000;
const ROAM_REACH: f64 = 400.0;
/// Inside, farming: the coin boxes within this first.
const COLLECT_FIRST: f64 = 600.0;

/// What's done inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inside {
    Farm,
    Evacuate,
    FindZone,
}

/// Inside: what to do, by the seconds left, the coins carried (−1: not known), "Evacuate at
/// coins", the seconds-left threshold, whether the hero's the Bounty Target and whether a zone's
/// known (`inside`).
pub fn plan(left: i32, coins: i32, at_coins: i32, below: i32, bounty: bool, zone: bool) -> Inside {
    let late = left != UNKNOWN && left <= below;
    let due = bounty
        || if coins < 0 {
            late
        } else {
            coins > 0 && (coins >= at_coins || late)
        };
    if !due {
        Inside::Farm
    } else if zone {
        Inside::Evacuate
    } else if left != UNKNOWN && left <= ZONES_FROM {
        Inside::FindZone
    } else {
        Inside::Farm
    }
}

/// "Evacuate with seconds left", at least the trip to the zone (`dist` away, −1: none) at `speed`
/// and 40 s more.
pub fn below_sec(setting: i32, dist: f64, speed: f64) -> i32 {
    if dist < 0.0 || speed <= 0.0 {
        return setting;
    }
    setting.max((dist / speed).ceil() as i32 + HOLD_AND_MARGIN)
}

/// A player `d` away is kept away from: one that attacked within 2500, any within the sight
/// distance (0: not), 1000 more while keeping away already.
pub fn keep_away(d: f64, attacker: bool, sight: i32, keeping: bool) -> bool {
    let more = if keeping { 1000.0 } else { 0.0 };
    (attacker && d < 2500.0 + more) || (sight > 0 && d < f64::from(sight) + more)
}

/// 2000 away from the player at `from`, from the middle when on top of it; kept 500 off the edges.
pub fn away_from(here: (i32, i32), from: (i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    let (hx, hy) = (f64::from(here.0), f64::from(here.1));
    let (mut dx, mut dy) = (hx - f64::from(from.0), hy - f64::from(from.1));
    let mut len = dx.hypot(dy);
    if len < 1.0 {
        dx = f64::from(w) / 2.0 - hx;
        dy = f64::from(h) / 2.0 - hy;
        len = dx.hypot(dy).max(1.0);
    }
    let x = (hx + dx / len * AWAY).clamp(EDGE, f64::from(w) - EDGE);
    let y = (hy + dy / len * AWAY).clamp(EDGE, f64::from(h) - EDGE);
    (x as i32, y as i32)
}

/// Back in after leaving with this much left.
pub fn worth_reentering(left: i32, below: i32) -> bool {
    left != UNKNOWN && left > below + REENTER_MARGIN
}

/// The first daily reset from `next_reset` on a Monday (Unix ms; the week's coins start again
/// then); none known, a day from `wall`.
pub fn weekly_reset(next_reset: i64, wall: i64) -> i64 {
    if next_reset <= 0 {
        return wall + DAY;
    }
    let mut at = next_reset;
    // 1970-01-01 was a Thursday: Monday is 0 here.
    while (at.div_euclid(DAY) + 3).rem_euclid(7) != 0 {
        at += DAY;
    }
    at
}

/// When a time `ms` ahead is: "in 4m30s".
fn until_text(ms: i64) -> String {
    if ms <= 0 {
        return "elapsed".into();
    }
    let d = if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m{}s", ms / 60_000, ms / 1000 % 60)
    };
    format!("in {d}")
}

/// "N coins", or "coins unknown".
fn coins_text(coins: i32) -> String {
    if coins < 0 {
        "coins unknown".into()
    } else {
        format!("{coins} coins")
    }
}

/// The Vortex of Greed kind: what it asked, what it saw inside, where it's going.
#[derive(Default)]
pub struct Vog {
    rng: Rng,
    status: Option<String>,
    /// Asked the server last, and first since the last answer.
    asked: Option<Ms>,
    first_ask: Option<Ms>,
    /// No answer: out, once.
    no_answer: bool,
    /// Done with the session, the seconds it had left (`UNKNOWN`: not known): out until its end,
    /// once; and not before then anyway.
    session_done: Option<i32>,
    done_until: Option<Ms>,
    /// On X-1 for the session since then.
    on_entry: Option<Ms>,
    /// Outside: to X-1 now.
    to_x1: bool,
    /// Inside: since the last tick; when the session ends; the coins carried.
    was_inside: bool,
    ends_at: Option<Ms>,
    coins: i32,
    /// The zones seen (anchor id → where), those left alone until then.
    zones: BTreeMap<i32, (i32, i32)>,
    failed: BTreeMap<i32, Ms>,
    /// The zone gone for, held since then (not yet: 0 s), and whether it held there.
    hold_zone: Option<i32>,
    hold_since: Option<Ms>,
    holding: bool,
    /// Searching: the step on the lattice.
    search: usize,
    /// The players that attacked the hero (for the visit), and keeping away now.
    attackers: BTreeSet<i32>,
    keeping: bool,
    /// Roaming about this spot, picked then.
    roam: Option<((i32, i32), Ms)>,
    /// Revived by the vortex's own way now.
    strike: bool,
    /// The coin boxes' type (the map info's).
    box_type: String,
    /// What it's doing inside, for its status.
    state: Option<Inside>,
    left: i32,
}

impl Vog {
    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            coins: -1,
            left: UNKNOWN,
            ..Self::default()
        }
    }

    /// What the server last said, unless it's from before the end of a session done with.
    fn known(&self, world: &World) -> Option<VogInfo> {
        (world.vog).filter(|v| self.done_until.is_none_or(|done| v.at >= done))
    }

    /// The server's word wanted now: none yet, the session's 2 min old, or its opening due.
    fn wants_info(known: Option<VogInfo>, now: Ms) -> bool {
        match known {
            None => true,
            Some(v) if v.in_session => now > v.at + RECHECK,
            Some(v) => opens_in(v, now) <= 0,
        }
    }

    /// Asks the server: every 10 s until it first answers, then every 60 s while its word is
    /// wanted; no answer 30 s after the first ask, the gate's out. Whether to go on: answered, and
    /// fresh or in session (the entry goes on while the session's info is refreshed).
    fn ask(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        let known = self.known(world);
        let wants = Self::wants_info(known, now);
        if wants {
            let gap = if known.is_none() {
                ASK_GAP
            } else {
                ASK_GAP_ANSWERED
            };
            if due(self.asked, gap, now) {
                self.first_ask.get_or_insert(now);
                self.asked = Some(now);
                if world.features.get(FEATURE) == Some(&true) {
                    orders.use_buttons.push(FEATURE.into());
                }
                orders.request(requests::vog_info());
            }
        }
        if let Some(v) = known {
            self.first_ask = None;
            if !wants || v.in_session {
                return true;
            }
        } else if self.first_ask.is_some_and(|first| now > first + NO_ANSWER) {
            tracing::info!(
                "{}: No answer about Vortex of Greed (event not running?)",
                Self::NAME
            );
            self.first_ask = None;
            self.no_answer = true;
            return false;
        }
        self.status = Some("Asking the server about Vortex of Greed".into());
        false
    }

    /// Outside: what's shown, or the step the engine takes.
    fn outside_step(&mut self, world: &World, now: Ms, floor: &Floor, o: &mut Orders) -> Outside {
        let out = |why: String| Outside::Out { why, today: false };
        if floor.known_out() && floor.source == Some(GateSource::NoAttempts) {
            let until = until_text(floor.available_at - floor.wall);
            return Outside::Wait(format!(
                "Vortex of Greed not available on this account or not running; checking again {until}"
            ));
        }
        if self.done_until.is_some_and(|at| now < at) {
            return Outside::Wait("Done with this session".into());
        }
        if !self.ask(world, now, o) {
            if self.no_answer {
                self.no_answer = false;
                return out("No answer about Vortex of Greed (event not running?)".into());
            }
            return Outside::Took;
        }
        let (Some(v), Some(hero)) = (world.vog, &world.hero) else {
            return Outside::Took;
        };
        if v.coin_limit > 0 && v.coins >= v.coin_limit {
            let why = format!(
                "Weekly Stellar Coin cap reached ({}/{})",
                v.coins, v.coin_limit
            );
            if floor.known_out() {
                return Outside::Wait(why);
            }
            return out(why);
        }
        let Some(entry) = home_map(hero.faction) else {
            return Outside::Wait("waiting for the hero's faction".into());
        };
        if !v.in_session {
            self.on_entry = None;
            let opens = opens_in(v, now);
            let text = format!("opens in {} min", (opens / 60_000).max(0));
            let why = if floor.owned {
                format!("Closed, {text}; Auto Rotation picks what is next")
            } else {
                self.to_x1 = true;
                format!("Waiting on X-1 for the session ({text})")
            };
            if opens > OPEN_LEAD && !floor.known_out() {
                return out(why);
            }
            if !floor.owned && world.map_id != Some(entry) {
                return Outside::Wait("Travelling to X-1 to wait".into());
            }
            return Outside::Wait(why);
        }
        self.to_x1 = true;
        if world.map_id != Some(entry) {
            self.on_entry = None;
            self.status = Some("Travelling to X-1 to enter".into());
            return Outside::Go(&VOG);
        }
        let since = *self.on_entry.get_or_insert(now);
        if now > since + ENTRY_LIMIT {
            self.on_entry = None;
            self.done_until = Some(now + SESSION_DONE as Ms);
            return out(
                "Vortex of Greed entry did not happen in 90 s; looking again in 20 min".into(),
            );
        }
        Outside::Go(&VOG)
    }

    /// Just out of the vortex: evacuated or not, and done with the session unless enough's left
    ///.
    fn left_gate(&mut self, profile: &Profile, now: Ms) {
        self.was_inside = false;
        self.zones.clear();
        let left = self.ends_at.map_or(UNKNOWN, |at| {
            i32::try_from(at.saturating_sub(now) / 1000).unwrap_or(UNKNOWN)
        });
        let coins = coins_text(self.coins);
        if self.holding {
            tracing::info!("{}: Evacuated with {coins}", Self::NAME);
        } else {
            tracing::info!("{}: Left the gate without evacuating ({coins})", Self::NAME);
        }
        (self.holding, self.hold_since, self.ends_at) = (false, None, None);
        let below = profile.vortex_of_greed.evacuate_below_s as i32;
        if !worth_reentering(left, below) {
            self.session_done = Some(left);
        }
    }

    /// The zones the map shows now (anchors with the exit area on), new ones logged; those left
    /// alone come back in time.
    fn zones(&mut self, world: &World, now: Ms) {
        let shown: BTreeMap<i32, (i32, i32)> = (world.ships.values())
            .filter(|s| s.ship_type == ANCHOR)
            .filter(|s| {
                world
                    .effects
                    .get(&s.user_id)
                    .is_some_and(|e| e.contains(&EXIT_AREA))
            })
            .map(|s| (s.user_id, s.motion.at(now)))
            .collect();
        for (id, at) in &shown {
            if !self.zones.contains_key(id) {
                tracing::info!("{}: Evacuation Zone at ({}, {})", Self::NAME, at.0, at.1);
            }
        }
        self.zones = shown;
        self.failed.retain(|_, until| now < *until);
    }

    /// The nearest zone not left alone.
    fn nearest_zone(&self, here: (i32, i32)) -> Option<(i32, (i32, i32))> {
        (self.zones.iter())
            .filter(|(id, _)| !self.failed.contains_key(id))
            .map(|(&id, &at)| (id, at))
            .nearest(here, |a| a.1)
    }

    /// To the zone and held there; given up after 30 s held there with no way out. The first tick
    /// at a zone other than the one gone for is still heading there.
    fn evacuate(
        &mut self,
        world: &World,
        zone: (i32, (i32, i32)),
        why: &str,
        now: Ms,
        o: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let (id, at) = zone;
        let away = distance(here, at);
        if away > HOLD_REACH {
            o.move_to = Some(at);
        }
        if away > AT_ZONE || self.hold_zone != Some(id) {
            (self.hold_zone, self.hold_since, self.holding) = (Some(id), None, false);
            self.status = Some(format!(
                "Heading to an Evacuation Zone, {}u away ({why})",
                away as i32
            ));
            return;
        }
        let since = *self.hold_since.get_or_insert(now);
        self.holding = true;
        let held = now.saturating_sub(since);
        if held >= HOLD_GIVE_UP {
            self.failed.insert(id, now + ZONE_RETRY);
            tracing::info!(
                "{}: Held {} s in Evacuation Zone {id} without evacuating - trying another",
                Self::NAME,
                held / 1000
            );
            // Still holding (left now: evacuated), only the time starts again.
            self.hold_since = None;
            return;
        }
        self.status = Some(format!(
            "Holding in an Evacuation Zone {}/10 s ({}, {why})",
            held.min(HOLD_NEEDED) / 1000,
            coins_text(self.coins)
        ));
    }

    /// Searching the map for a zone, a lattice's points in turn.
    fn find_zone(&mut self, world: &World, why: &str, now: Ms, o: &mut Orders) {
        const LATTICE: [(f64, f64); 5] = [
            (0.25, 0.25),
            (0.75, 0.25),
            (0.75, 0.75),
            (0.25, 0.75),
            (0.5, 0.5),
        ];
        (self.holding, self.hold_since) = (false, None);
        let Some(hero) = &world.hero else { return };
        let (w, h) = world.size();
        let point = |i: usize| {
            let (fx, fy) = LATTICE[i % LATTICE.len()];
            ((f64::from(w) * fx) as i32, (f64::from(h) * fy) as i32)
        };
        if distance(hero.motion.at(now), point(self.search)) < SEARCH_REACH {
            self.search += 1;
        }
        o.move_to = Some(point(self.search));
        self.status = Some(format!(
            "Evacuation due ({why}), looking for an Evacuation Zone"
        ));
    }

    /// Away from players that attacked the hero, or any in sight, by General › Running; whether
    /// it's keeping away.
    fn keep_off(&mut self, world: &World, profile: &Profile, now: Ms, o: &mut Orders) -> bool {
        let running = &profile.running;
        let Some(hero) = &world.hero else {
            return false;
        };
        if !running.run_from_enemies && !running.run_by_line_of_sight {
            self.keeping = false;
            return false;
        }
        let here = hero.motion.at(now);
        let sight = if running.run_by_line_of_sight {
            running.max_sight_distance as i32
        } else {
            0
        };
        let mut nearest: Option<(f64, &crate::game::world::Ship)> = None;
        for p in world
            .ships
            .values()
            .filter(|s| !s.npc && s.user_id != hero.user_id)
        {
            if running.run_from_enemies
                && p.fires_at(hero.user_id)
                && self.attackers.insert(p.user_id)
            {
                tracing::info!(
                    "{}: Attacked by {} - keeping away from them for the rest of this visit",
                    Self::NAME,
                    p.name
                );
            }
            let d = distance(here, p.motion.at(now));
            let attacker = self.attackers.contains(&p.user_id);
            if keep_away(d, attacker, sight, self.keeping) && nearest.is_none_or(|(n, _)| d < n) {
                nearest = Some((d, p));
            }
        }
        let Some((d, p)) = nearest else {
            self.keeping = false;
            return false;
        };
        self.keeping = true;
        o.move_to = Some(away_from(here, p.motion.at(now), world.size()));
        self.status = Some(format!(
            "Keeping away from {}, {}u ({})",
            p.name,
            d as i32,
            coins_text(self.coins)
        ));
        true
    }

    /// Roaming: a spot in the middle 70 % of the map, a new one each 30 s or once near it.
    fn roam(&mut self, world: &World, now: Ms) {
        let here = world.hero_at(now);
        let fresh = self.roam.is_some_and(|(at, since)| {
            now < since + ROAM_GAP && here.is_none_or(|h| distance(h, at) >= ROAM_REACH)
        });
        if !fresh {
            let (w, h) = world.size();
            let x = f64::from(w) * (0.15 + self.rng.share(10_000) * 0.7);
            let y = f64::from(h) * (0.15 + self.rng.share(10_000) * 0.7);
            self.roam = Some(((x as i32, y as i32), now));
        }
    }
}

/// The seconds left in the session by the map's info, not known once that's past (stale, from an
/// earlier visit).
fn remaining(m: &crate::game::world::VogMap, now: Ms) -> i32 {
    let left = secs_left(m.remaining_s.into(), m.at, now);
    if left < 0 {
        UNKNOWN
    } else {
        i32::try_from(left).unwrap_or(UNKNOWN)
    }
}

/// The seconds until it opens, counted down since the server said.
fn opens_in(v: VogInfo, now: Ms) -> i64 {
    i64::from(v.next_open_s) * 1000 - now.saturating_sub(v.at) as i64
}

impl GateKind for Vog {
    const NAME: &'static str = "vortex of greed";
    const KEY: Option<&'static str> = Some(KEY);
    const MARK_ONLY: bool = true;

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world
            .map_id
            .filter(|m| (FIRST..=LAST).contains(m))
            .map(|_| &VOG)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        let inside = self.inside(world).is_some();
        if self.was_inside && !inside {
            self.left_gate(profile, now);
        }
        if !inside {
            self.state = None;
        }
        // On X-1 for the session since then.
        let entry = world.hero.as_ref().and_then(|h| home_map(h.faction));
        if inside || world.map_id.is_none() || world.map_id != entry {
            self.on_entry = None;
        }
        false
    }

    fn outside(
        &mut self,
        world: &World,
        _profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        (self.status, self.to_x1) = (None, false);
        match self.session_done.take() {
            Some(UNKNOWN) => {
                self.done_until = Some(now + SESSION_DONE as Ms);
                return Outside::Out {
                    why: "Vortex of Greed session done; looking again in 20 min".into(),
                    today: false,
                };
            }
            // Back once it's over, for when the next one opens.
            Some(left) => {
                let at = now + secs(left.max(0).unsigned_abs()) + AFTER_SESSION;
                self.done_until = Some(at);
                return Outside::Wait(format!(
                    "Session done; asking when the next one opens in {} s",
                    (at - now) / 1000
                ));
            }
            None => {}
        }
        self.outside_step(world, now, floor, orders)
    }

    /// Timed outs: the week's cap to the Monday reset, closed to 2 min before it opens, the
    /// session done or no entry 20 min; the rest (no answer, no portal) for the recheck.
    fn out_until(&self, world: &World, _profile: &Profile, f: &Floor, now: Ms) -> Option<i64> {
        let v = world.vog?;
        if v.coin_limit > 0 && v.coins >= v.coin_limit {
            return Some(weekly_reset(f.next_reset, f.wall));
        }
        if let Some(at) = self.done_until.filter(|&at| at > now) {
            return Some(f.wall + (at - now) as i64);
        }
        if !v.in_session {
            let opens = opens_in(v, now);
            return (opens > OPEN_LEAD).then(|| f.wall + opens - OPEN_LEAD);
        }
        None
    }

    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        if !self.to_x1 {
            return None;
        }
        world.hero.as_ref().and_then(|h| home_map(h.faction))
    }

    /// On X-1: the portal the atlas knows leads in, else one of its design it doesn't know.
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        let leads = &floor.leads;
        let portal = (world.portals.iter())
            .find(|(id, _)| leads.get(id) == Some(&FIRST))
            .or_else(|| {
                (world.portals.iter()).find(|(id, p)| p.design == PORTAL && !leads.contains_key(id))
            })
            .map(|(_, p)| p)?;
        self.status = Some("Entering Vortex of Greed".into());
        Some(portal)
    }

    fn waiting_portal(&self, _world: &World) -> String {
        "Waiting for the Vortex of Greed portal".into()
    }

    const COLLECT_FIRST: Option<f64> = Some(COLLECT_FIRST);

    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: true,
            ..Tuning::default()
        }
    }

    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        o: &mut Orders,
    ) -> bool {
        self.status = None;
        if !self.was_inside {
            self.was_inside = true;
            (self.zones, self.failed, self.attackers) = Default::default();
            (self.keeping, self.on_entry, self.search) = (false, None, 0);
            (self.hold_zone, self.hold_since, self.holding) = (None, None, false);
            tracing::info!("{}: Entered Vortex of Greed", Self::NAME);
        }
        let Some(hero) = &world.hero else {
            return false;
        };
        let left = world
            .vog_map
            .as_ref()
            .map_or(UNKNOWN, |m| remaining(m, now));
        if left != UNKNOWN {
            self.ends_at = Some(now + secs(left.unsigned_abs()));
        }
        self.left = left;
        self.coins = world.vog_coins.unwrap_or(-1);
        self.strike = left != UNKNOWN && left > REVIVE_MIN;
        self.box_type = world
            .vog_map
            .as_ref()
            .map(|m| m.box_type.clone())
            .unwrap_or_default();
        self.zones(world, now);
        self.roam(world, now);
        let bounty = world
            .effects
            .get(&hero.user_id)
            .is_some_and(|e| e.contains(&SPOT_LIGHT))
            || world
                .vog_map
                .as_ref()
                .is_some_and(|m| !m.spotlight.is_empty() && m.spotlight == hero.name);
        let here = hero.motion.at(now);
        let zone = self.nearest_zone(here);
        let s = &profile.vortex_of_greed;
        let below = below_sec(
            s.evacuate_below_s as i32,
            zone.map_or(-1.0, |(_, at)| distance(here, at)),
            f64::from(hero.speed),
        );
        let at_coins = s.evacuate_at_coins as i32;
        let state = plan(left, self.coins, at_coins, below, bounty, zone.is_some());
        self.state = Some(state);
        let why = if bounty {
            "Bounty Target".to_owned()
        } else if self.coins >= at_coins {
            coins_text(self.coins)
        } else {
            format!("{left} s left")
        };
        match (state, zone) {
            (Inside::Evacuate, Some(zone)) => {
                self.evacuate(world, zone, &why, now, o);
                true
            }
            (Inside::FindZone, _) => {
                self.find_zone(world, &why, now, o);
                true
            }
            _ => {
                (self.holding, self.hold_since) = (false, None);
                self.keep_off(world, profile, now, o)
            }
        }
    }

    fn after_inside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &Gate,
        _repairing: bool,
        _now: Ms,
        _o: &mut Orders,
    ) {
        let npcs = world
            .ships
            .values()
            .filter(|s| s.npc && s.ship_type != ANCHOR)
            .count();
        let what = if npcs > 0 { "FIGHTING" } else { "ROAMING" };
        let left = if self.left == UNKNOWN {
            String::new()
        } else {
            format!(", {} s left", self.left)
        };
        self.status = Some(format!(
            "In the gate: {what} ({}{left})",
            coins_text(self.coins)
        ));
    }

    fn idle_point(&self, world: &World) -> (i32, i32) {
        self.roam.map_or_else(|| world.middle(), |(at, _)| at)
    }

    /// The anchors, and the Deadly Battleray with "Fight the Deadly Battleray" off.
    fn skip_npcs(&self, world: &World, profile: &Profile, _now: Ms) -> Vec<i32> {
        let boss = !profile.vortex_of_greed.fight_boss;
        (world.ships.values())
            .filter(|s| s.npc && (s.ship_type == ANCHOR || (boss && s.name.contains("Battleray"))))
            .map(|s| s.user_id)
            .collect()
    }

    /// Only the coin boxes (`SAE_…`, or the map info's type).
    const ANY_BOX: bool = true;

    fn skip_boxes(&self, world: &World, _profile: &Profile, _now: Ms) -> Vec<String> {
        let coin = |t: &str| !t.is_empty() && (t.starts_with("SAE_") || t == self.box_type);
        (world.entities.values())
            .filter(|e| e.kind == "box" && !coin(&e.detail))
            .map(|e| e.hash.clone())
            .collect()
    }

    /// No wave portals: any up is left alone.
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

    fn jump_with_npcs(&self) -> bool {
        false
    }

    fn stall_refresh(&self) -> Option<Ms> {
        Some(STALL)
    }

    fn strike_and_exit(&self) -> bool {
        self.strike
    }

    fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Vortex of Greed",
            complete: floor.known_out(),
            resets_daily: false,
            ..Day::default()
        })
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GateSource;
    use crate::api::ModuleKind;
    use crate::game::atlas::Atlas;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::{FleetAsk, Module};
    use crate::game::testing::{gate_tick, hero, marks, spawn, with_hero};
    use crate::game::world::{VogInfo, VogMap};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    const H: i64 = 3600 * 1000;

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userName: "me".into(),
            x: 5000,
            y: 5000,
            speed: 500,
            ..hero(map)
        })
    }

    fn ship(world: &mut World, id: i32, name: &str, kind: &str, npc: bool, at: (i32, i32)) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                typeId: kind.into(),
                npc,
                x: at.0,
                y: at.1,
                ..Default::default()
            },
        );
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::VortexOfGreed,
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

    fn tick(gate: &mut VortexOfGreed, world: &World, setup: &Setup, now: Ms) -> Orders {
        gate_tick(gate, world, &profile(), setup, now)
    }

    fn info(in_session: bool, next_open_s: i32, at: Ms) -> Option<VogInfo> {
        Some(VogInfo {
            in_session,
            next_open_s,
            at,
            coins: 0,
            coin_limit: 5000,
        })
    }

    #[test]
    fn the_plan_evacuates_when_due_and_a_zone_is_known() {
        // Nothing due: farming.
        assert_eq!(plan(600, 100, 250, 90, false, true), Inside::Farm);
        // Enough coins, a zone: evacuating; none known but zones are out: searching.
        assert_eq!(plan(600, 250, 250, 90, false, true), Inside::Evacuate);
        assert_eq!(plan(400, 250, 250, 90, false, false), Inside::FindZone);
        // Zones not out yet (more than 420 s left), or the time not known: farming on.
        assert_eq!(plan(600, 250, 250, 90, false, false), Inside::Farm);
        assert_eq!(plan(UNKNOWN, 250, 250, 90, false, false), Inside::Farm);
        // Late with coins: due; late with none: nothing to keep; coins unknown: by the time.
        assert_eq!(plan(80, 10, 250, 90, false, true), Inside::Evacuate);
        assert_eq!(plan(80, 0, 250, 90, false, true), Inside::Farm);
        assert_eq!(plan(80, -1, 250, 90, false, true), Inside::Evacuate);
        // The Bounty Target goes at once; 0 coins wanted: any.
        assert_eq!(plan(900, 0, 250, 90, true, true), Inside::Evacuate);
        assert_eq!(plan(900, 1, 0, 90, false, true), Inside::Evacuate);
    }

    #[test]
    fn the_plans_helpers() {
        // The trip to the zone and 40 s more, at least the setting.
        assert_eq!(below_sec(90, 30_000.0, 500.0), 100);
        assert_eq!(below_sec(90, 1000.0, 500.0), 90);
        assert_eq!(below_sec(90, -1.0, 500.0), 90);
        assert_eq!(below_sec(90, 1000.0, 0.0), 90);
        // Attackers within 2500, others within the sight distance; 1000 more while keeping away.
        assert!(keep_away(2400.0, true, 0, false));
        assert!(!keep_away(2600.0, true, 0, false));
        assert!(keep_away(2600.0, true, 0, true));
        assert!(!keep_away(1000.0, false, 0, false));
        assert!(keep_away(3900.0, false, 4000, false));
        // 2000 away, off the edges; from the middle when on top.
        assert_eq!(
            away_from((5000, 5000), (4000, 5000), (21000, 13100)),
            (7000, 5000)
        );
        assert_eq!(
            away_from((1000, 600), (3000, 600), (21000, 13100)),
            (500, 600)
        );
        assert_eq!(
            away_from((10500, 6550), (10500, 6550), (21000, 13100)),
            (10500, 6550)
        );
        // Back in with more than the setting and a minute left.
        assert!(worth_reentering(200, 90));
        assert!(!worth_reentering(150, 90));
        assert!(!worth_reentering(UNKNOWN, 90));
        // The Monday reset: 1970-01-05 was one.
        let monday = 4 * DAY;
        assert_eq!(weekly_reset(monday, 0), monday);
        assert_eq!(weekly_reset(monday + DAY, 0), monday + 7 * DAY);
        assert_eq!(weekly_reset(0, 100), 100 + DAY);
    }

    #[test]
    fn outside_it_asks_and_with_no_answer_it_is_out() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(1);
        w.features.insert(FEATURE.into(), true);
        let orders = tick(&mut gate, &w, &setup, 0);
        assert!(orders.requests.contains(&requests::vog_info()));
        assert_eq!(orders.use_buttons, [FEATURE]);
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Asking the server about Vortex of Greed")
        );
        // Not again within 10 s.
        assert!(
            !tick(&mut gate, &w, &setup, 5000)
                .requests
                .contains(&requests::vog_info())
        );
        assert!(
            tick(&mut gate, &w, &setup, 10_000)
                .requests
                .contains(&requests::vog_info())
        );
        // Over 30 s on: out for the recheck, only marked (no "no attempts" action).
        assert!(marks(&tick(&mut gate, &w, &setup, 30_000)).is_empty());
        let mut setup = setup;
        let orders = tick(&mut gate, &w, &setup, 31_000);
        assert_eq!(
            marks(&orders)[0].out.map(|o| o.source),
            Some(GateSource::NoAttempts)
        );
        assert!(!orders.ask.iter().any(|a| matches!(a, FleetAsk::Pause(_))));
        // Then, till the recheck: where it is, saying so.
        setup.gates.apply(marks(&orders)[0], setup.wall);
        let orders = tick(&mut gate, &w, &setup, 32_000);
        assert!(!orders.requests.contains(&requests::vog_info()) && marks(&orders).is_empty());
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some(
                "Vortex of Greed not available on this account or not running; checking again in 60m0s"
            )
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), None);
        assert_eq!(until_text(90_500), "in 1m30s");
        assert_eq!(until_text(1500), "in 1.5s");
    }

    #[test]
    fn answered_it_asks_every_minute_and_enters_meanwhile() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(3);
        w.vog = info(true, 0, 0);
        // Fresh: no asking.
        assert!(
            !tick(&mut gate, &w, &setup, 1000)
                .requests
                .contains(&requests::vog_info())
        );
        // 2 min old: asked again, on its way meanwhile.
        assert!(
            tick(&mut gate, &w, &setup, 121_000)
                .requests
                .contains(&requests::vog_info())
        );
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Travelling to X-1 to enter")
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), Some(1));
        // Then every 60 s; never given up on.
        assert!(
            !tick(&mut gate, &w, &setup, 131_000)
                .requests
                .contains(&requests::vog_info())
        );
        let orders = tick(&mut gate, &w, &setup, 181_000);
        assert!(orders.requests.contains(&requests::vog_info()) && marks(&orders).is_empty());
        assert!(marks(&tick(&mut gate, &w, &setup, 300_000)).is_empty());
    }

    #[test]
    fn closed_it_is_out_until_two_minutes_before_it_opens() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(1);
        w.vog = info(false, 600, 0);
        let orders = tick(&mut gate, &w, &setup, 0);
        let mark = marks(&orders)[0];
        assert_eq!(
            mark.out.map(|o| (o.until, o.source)),
            Some((setup.wall + 480_000, GateSource::ServerCooldown))
        );
        // Only marked: no pause, it waits on X-1 however long.
        assert!(!orders.ask.iter().any(|a| matches!(a, FleetAsk::Pause(_))));
        let mut out = setup.clone();
        out.gates.apply(mark, out.wall);
        let orders = tick(&mut gate, &w, &out, 1000);
        assert!(marks(&orders).is_empty());
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Waiting on X-1 for the session (opens in 9 min)")
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), Some(1));
        // Auto Rotation owning it: left to the rotation, no trip.
        let mut plan = crate::api::RotationPlan::default();
        let mut rule = crate::api::RotationRule::new(crate::api::RuleKind::VortexOfGreed);
        rule.enabled = true;
        plan.rules.push(rule);
        out.plan = Some(plan);
        tick(&mut gate, &w, &out, 2000);
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Closed, opens in 9 min; Auto Rotation picks what is next")
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), None);
        // Within 2 min: waiting on X-1.
        let mut gate = VortexOfGreed::new(1);
        w.vog = info(false, 100, 0);
        assert!(marks(&tick(&mut gate, &w, &setup, 0)).is_empty());
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Waiting on X-1 for the session (opens in 1 min)")
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), Some(1));
    }

    #[test]
    fn the_weekly_cap_puts_it_out_until_monday() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(1);
        w.vog = Some(VogInfo {
            coins: 5000,
            ..info(true, 0, 0).unwrap()
        });
        let orders = tick(&mut gate, &w, &setup, 0);
        // 1970-01-02 (a Friday) → Monday the 5th.
        assert_eq!(marks(&orders)[0].out.map(|o| o.until), Some(4 * DAY));
        // Then it stays where it is, saying so.
        let mut setup = setup;
        setup.gates.apply(marks(&orders)[0], setup.wall);
        assert!(marks(&tick(&mut gate, &w, &setup, 1000)).is_empty());
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Weekly Stellar Coin cap reached (5000/5000)")
        );
        assert_eq!(gate.travel(&w, &profile(), &Atlas::default(), 0), None);
    }

    #[test]
    fn in_session_through_its_portal_on_x1_and_out_20_min_without_entry() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(1);
        w.vog = info(true, 0, 0);
        w.portals.insert(
            7,
            Portal {
                x: 5050,
                y: 5000,
                design: PORTAL,
            },
        );
        assert!(tick(&mut gate, &w, &setup, 1000).jump);
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Entering Vortex of Greed")
        );
        // Still on X-1 over 90 s on: out 20 min.
        let orders = tick(&mut gate, &w, &setup, 92_000);
        assert_eq!(
            marks(&orders)[0].out.map(|o| (o.until, o.source)),
            Some((setup.wall + SESSION_DONE, GateSource::ServerCooldown))
        );
    }

    #[test]
    fn inside_with_the_coins_to_the_nearest_zone_and_held_there() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(483);
        w.vog = info(true, 0, 0);
        w.vog_map = Some(VogMap {
            remaining_s: 600,
            at: 0,
            box_type: "SAE_COIN".into(),
            spotlight: String::new(),
        });
        w.vog_coins = Some(300);
        // Two anchors, the far one an Evacuation Zone; an NPC about.
        ship(&mut w, 50, "", ANCHOR, true, (6000, 5000));
        ship(&mut w, 51, "", ANCHOR, true, (9000, 5000));
        w.effects.entry(51).or_default().insert(EXIT_AREA);
        ship(&mut w, 60, "-=[ Interceptor ]=-", "npc", true, (5200, 5000));
        let orders = tick(&mut gate, &w, &setup, 1000);
        assert_eq!(orders.move_to, Some((9000, 5000)));
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Heading to an Evacuation Zone, 4000u away (300 coins)")
        );
        // The anchors are no NPCs to fight.
        assert!(!gate.kind().holding);
        assert_eq!(gate.kind().skip_npcs(&w, &profile(), 0), [50, 51]);
        // There: held; 30 s on, that zone's left alone and it looks for another.
        w.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(9000, 5000);
        tick(&mut gate, &w, &setup, 2000);
        assert!(
            gate.status(&profile())
                .unwrap()
                .starts_with("Holding in an Evacuation Zone 0/10 s")
        );
        tick(&mut gate, &w, &setup, 32_000);
        // Given up, still counted as held there (left now: evacuated).
        assert!(gate.kind().holding);
        // (No other zone and zones not due yet: the NPC's fought.)
        let orders = tick(&mut gate, &w, &setup, 33_000);
        assert_ne!(orders.move_to, Some((9000, 5000)));
        assert!(gate.status(&profile()).unwrap().starts_with("In the gate"));
    }

    #[test]
    fn inside_away_from_a_player_that_attacked() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(483);
        w.vog_coins = Some(10);
        ship(&mut w, 70, "Raider", "ship", false, (4000, 5000));
        w.ships.get_mut(&70).unwrap().laser_target = Some(1);
        let orders = tick(&mut gate, &w, &setup, 1000);
        assert_eq!(orders.move_to, Some((7000, 5000)));
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Keeping away from Raider, 1000u (10 coins)")
        );
        // Gone quiet, still kept away from for the visit.
        w.ships.get_mut(&70).unwrap().laser_target = None;
        assert!(tick(&mut gate, &w, &setup, 2000).move_to.is_some());
        // With Run from enemies off: nothing.
        let mut profile = profile();
        profile.running.run_from_enemies = false;
        let mut gate = VortexOfGreed::new(1);
        let mut orders = Orders::default();
        gate.gate_floor(&setup);
        gate.tick(&w, &profile, 3000, &mut orders);
        assert!(!gate.status(&profile).unwrap().starts_with("Keeping away"));
    }

    #[test]
    fn revived_by_strike_and_exit_with_time_left_and_done_after_leaving_late() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(483);
        w.vog_map = Some(VogMap {
            remaining_s: 100,
            at: 0,
            box_type: String::new(),
            spotlight: String::new(),
        });
        tick(&mut gate, &w, &setup, 0);
        assert!(gate.strike_and_exit(&w) && gate.revive_in_gate(&w));
        // 60 s on, 40 s left: no longer.
        tick(&mut gate, &w, &setup, 60_000);
        assert!(!gate.strike_and_exit(&w));
        // Out with 30 s left: done until the session's end and 15 s, not marked out.
        let mut home = world(1);
        home.vog = info(true, 0, 60_000);
        let orders = tick(&mut gate, &home, &setup, 70_000);
        assert!(marks(&orders).is_empty());
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Session done; asking when the next one opens in 45 s")
        );
        tick(&mut gate, &home, &setup, 114_000);
        assert_eq!(
            gate.status(&profile()).as_deref(),
            Some("Done with this session")
        );
        // Over: the server asked when the next one opens.
        let orders = tick(&mut gate, &home, &setup, 116_000);
        assert!(!orders.requests.is_empty());
        assert_ne!(
            gate.status(&profile()).as_deref(),
            Some("Done with this session")
        );
    }

    #[test]
    fn done_with_a_session_whose_end_is_not_known_is_out_20_min() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        tick(&mut gate, &world(483), &setup, 0);
        let mut home = world(1);
        home.vog = info(true, 0, 0);
        let orders = tick(&mut gate, &home, &setup, 10_000);
        assert_eq!(
            marks(&orders)[0].out.map(|o| (o.until, o.source)),
            Some((setup.wall + SESSION_DONE, GateSource::ServerCooldown))
        );
    }

    #[test]
    fn its_eleventh_map_is_the_vortex() {
        let gate = VortexOfGreed::new(1);
        assert!(gate.in_gate(&world(493)));
        assert!(!gate.in_gate(&world(494)));
    }

    fn coin_box(w: &mut World, hash: &str, at: (i32, i32)) {
        w.entities.insert(
            hash.into(),
            crate::game::world::Entity {
                kind: "box",
                detail: "SAE_COIN".into(),
                hash: hash.into(),
                x: at.0,
                y: at.1,
                in_sight: true,
                unseen_since: None,
                near_since: None,
                retries: 0,
                collected_until: 0,
                refused_at_cargo: 0,
            },
        );
    }

    #[test]
    fn farming_the_coin_boxes_within_600_come_before_the_npcs() {
        let setup = setup();
        let mut gate = VortexOfGreed::new(1);
        let mut w = world(483);
        w.vog_coins = Some(10);
        ship(&mut w, 60, "-=[ Interceptor ]=-", "npc", true, (5300, 5000));
        coin_box(&mut w, "far", (5000, 5700));
        let orders = tick(&mut gate, &w, &setup, 1000);
        assert_ne!(orders.move_to, Some((5000, 5700)));
        assert_eq!(orders.collect, None);
        coin_box(&mut w, "near", (5000, 5500));
        let orders = tick(&mut gate, &w, &setup, 2000);
        assert_eq!(orders.move_to, Some((5000, 5500)));
    }

    #[test]
    fn stale_map_info_is_no_time_left_known() {
        let m = VogMap {
            remaining_s: 100,
            at: 0,
            box_type: String::new(),
            spotlight: String::new(),
        };
        assert_eq!(remaining(&m, 40_000), 60);
        assert_eq!(remaining(&m, 100_000), 0);
        assert_eq!(remaining(&m, 101_000), UNKNOWN);
    }

    #[test]
    fn only_coin_boxes_and_the_boss_as_set() {
        let mut w = world(483);
        w.vog_map = Some(VogMap {
            remaining_s: 600,
            at: 0,
            box_type: "VOG_BOX".into(),
            spotlight: String::new(),
        });
        let mut gate = VortexOfGreed::new(1);
        tick(&mut gate, &w, &setup(), 0);
        for (hash, detail) in [("a", "SAE_COIN"), ("b", "VOG_BOX"), ("c", "BONUS_BOX")] {
            w.entities.insert(
                hash.into(),
                crate::game::world::Entity {
                    kind: "box",
                    detail: detail.into(),
                    hash: hash.into(),
                    x: 0,
                    y: 0,
                    in_sight: true,
                    unseen_since: None,
                    near_since: None,
                    retries: 0,
                    collected_until: 0,
                    refused_at_cargo: 0,
                },
            );
        }
        assert_eq!(gate.kind().skip_boxes(&w, &profile(), 0), ["c"]);
        ship(&mut w, 9, "-=[ Deadly Battleray ]=-", "npc", true, (0, 0));
        let mut profile = profile();
        assert!(gate.kind().skip_npcs(&w, &profile, 0).is_empty());
        profile.vortex_of_greed.fight_boss = false;
        assert_eq!(gate.kind().skip_npcs(&w, &profile, 0), [9]);
    }
}
