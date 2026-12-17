//! The Labyrinth module: the Frozen Labyrinth farmed side by side, crossing its portals (a key
//! each) to the Synk or an announced Skoll when chased, and the action set while it's closed.
//!
//! The labyrinth is 16 maps (430–445, `ATLAS A` to `Maia`), each cut by walls into four sides
//! (top left, top right, bottom left, bottom right): 64 zones. Each side has a portal in each of
//! its four corners, every one leading to a side of another map and costing a Labyrinth Key, and
//! one in its middle back to the company's X-1 (a way out, free). Which corner leads where comes
//! from a bundled table (`labyrinth_portals.json`, the community's), corrected by what the ship
//! sees after each jump. The way in is the portal of design 83 on the company's X-1.
//!
//! Inside, on the side the ship is on: NPCs and boxes there only (the NPC and box tables), a
//! roam within the side when there's nothing. The goal, by the cheapest way through the portals
//! (a jump into a map or side not allowed costs 100, an allowed one 1): with Chase Synk on, the
//! Synk's zone (where the server says it is, kept 5 s after it stops saying); with Chase Skoll
//! on, the nearest zone a Skoll was announced in (the last 5, forgotten after 30 min, or once
//! there 90 s with none seen, 10 s after the one seen is gone); both on, the one with the lower
//! NPC table priority first, the nearer on a tie. Otherwise the side it's on if allowed, else the
//! nearest allowed. A corner portal missing for 10 s, or not taking the ship in 60 s, is avoided
//! 10 min. Out of keys (the server's "no access key"), it stays on its side 10 min or until a key
//! drops.
//!
//! Closed (the server's time to the next opening), inside: what's on the side is finished for up
//! to 5 min, then out through the side's own exit. Outside, until 2 min before it opens: the
//! action (Pause: at most its time, ending as it opens; Stop; Switch profile; Switch module, back
//! 2 min before it opens; Farm the working map), then on the company's X-1 beside the entrance.
//! Open: to X-1 and through the entrance; no entrance there for 2 min with no time from the
//! server, looked for again in 60 min; at the entrance 60 s without getting in, retried in 10 min.

use std::sync::LazyLock;

use super::KillCollect;
use super::gate::{EXIT_DESIGNS, PortalJump};
use super::npc_killer::npc_key;
use crate::api::{GateSource, LabMap, LabZone, LabyrinthSettings, ModuleKind, Profile};
use crate::game::behaviours::rotation::Setup;
use crate::game::bot::{FleetAsk, Module, Orders};
use crate::game::company::home_map;
use crate::game::gates;
use crate::game::geometry::distance;
use crate::game::pathfinder;
use crate::game::rng::Rng;
use crate::game::world::{Ms, World};

/// Its key in the account's gate availability.
const KEY: &str = "frozen_labyrinth";
/// The labyrinth's first map; the 16 follow on.
const FIRST_MAP: u32 = 430;
const MAPS: usize = 16;
const ZONES: usize = MAPS * 4;
/// The maps' names, as the game says them in upper case.
const MAP_NAMES: [&str; MAPS] = [
    "ATLAS A",
    "ATLAS B",
    "ATLAS C",
    "CYGNI",
    "HELVETIOS",
    "ERIDANI",
    "SIRIUS",
    "SADATONI",
    "PERSEI",
    "VOLANTIS",
    "ALCYONE",
    "AURIGA",
    "BOOTES",
    "AQUILA",
    "ORION",
    "MAIA",
];
const SIDE_KEYS: [&str; 4] = ["TL", "TR", "BL", "BR"];
const SIDE_NAMES: [&str; 4] = ["top left", "top right", "bottom left", "bottom right"];

/// The entrance's design, on the company's X-1.
const ENTRANCE: i32 = 83;
/// The NPCs chased, by their names in the game.
const SYNK: &str = "-x-[ Synk ]-x-";
const SKOLL: &str = "-=[ Skoll ]=-";

/// A Skoll announced is let go after this long; there with none seen this long; seen, gone this long.
const SKOLL_STALE: Ms = 30 * 60_000;
const SKOLL_SEARCH: Ms = 90_000;
const SKOLL_GONE: Ms = 10_000;
/// The Synk's zone kept this long after the server stops saying it.
const SYNK_FORGET: Ms = 5_000;
/// A corner portal not on the map this long, or not letting the ship through this long, is
/// avoided this long.
const PORTAL_MISSING: Ms = 10_000;
const PORTAL_REFUSED: Ms = 60_000;
const PORTAL_BLOCK: Ms = 600_000;
/// Out of keys: on its side this long, unless one drops.
const NO_KEY_RETRY: Ms = 600_000;
/// At a portal within this; beside one within this.
const AT_PORTAL: f64 = 700.0;
const BESIDE_PORTAL: f64 = 500.0;
/// A jump's landing counts for learning within this long.
const JUMP_LANDS_WITHIN: Ms = 30_000;
/// An NPC fought may stray this far past the side's edge.
const DROP_MARGIN: f64 = 400.0;
/// Roaming keeps this far inside the side.
const ROAM_MARGIN: i32 = 300;
/// Closed: what's on the side finished for at most this long before leaving.
const CLOSED_CLEANUP: Ms = 300_000;
/// Back at the entrance this long before it opens.
const OPEN_LEAD: Ms = 120_000;
/// No entrance on X-1 this long with no time from the server: looked for again after an hour.
const NO_ENTRANCE: Ms = 120_000;
const LOOK_AGAIN: Ms = 3_600_000;
/// Waiting, a new place this near, this often.
const WAIT_REACH: i32 = 300;
const WAIT_GAP: Ms = 60_000;
/// An unknown portal destination, and a jump that costs a map or side not allowed.
const UNMAPPED: i16 = -1;
const DETOUR: u32 = 100;

/// The corners' destinations by zone (map × 4 + side) × 4 + corner, as the community's table has
/// them; [`UNMAPPED`] where it says nothing.
static TABLE: LazyLock<[i16; ZONES * 4]> = LazyLock::new(|| {
    let raw: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_str(include_str!("../data/labyrinth_portals.json"))
            .expect("the bundled labyrinth portals");
    let mut table = [UNMAPPED; ZONES * 4];
    for (from, to) in raw {
        let Some(from) = zone_named(&from) else {
            continue;
        };
        for (corner, to) in to.iter().enumerate().take(4) {
            table[from * 4 + corner] = zone_named(to).map_or(UNMAPPED, |z| z as i16);
        }
    }
    table
});

/// `ATLAS A TL` as a zone.
fn zone_named(text: &str) -> Option<usize> {
    let (map, side) = text.rsplit_once(' ')?;
    Some(map_ordinal(map)? * 4 + SIDE_KEYS.iter().position(|&k| k == side)?)
}

/// A labyrinth map by its name as the game says it (`Orion`, `ATLAS A`, `atlas_a`).
fn map_ordinal(name: &str) -> Option<usize> {
    let name = name.trim().to_uppercase().replace('_', " ");
    MAP_NAMES.iter().position(|&n| n == name)
}

/// The labyrinth map's place (0–15), if `map` is one.
fn lab_map(map: u32) -> Option<usize> {
    let i = map.checked_sub(FIRST_MAP)? as usize;
    (i < MAPS).then_some(i)
}

/// Whether `map` is one of the labyrinth's.
pub fn is_lab_map(map: u32) -> bool {
    lab_map(map).is_some()
}

fn zone_name(zone: usize) -> String {
    format!("{} {}", MAP_NAMES[zone / 4], SIDE_NAMES[zone % 4])
}

/// A labyrinth map's size, from its portals: each side has one in every corner, as far from
/// the edges, and one in its middle, so the nearest and farthest add up to the map's width and
/// height. With fewer than 8 in sight, the atlas's size.
pub fn lab_size(world: &World) -> (i32, i32) {
    let portals = || world.portals.values();
    if portals().count() < 8 {
        return world.size();
    }
    let span = |at: fn(&crate::game::world::Portal) -> i32| {
        portals().map(at).min().unwrap_or(0) + portals().map(at).max().unwrap_or(0)
    };
    (span(|p| p.x), span(|p| p.y))
}

/// The quarter of a `w`×`h` map `at` is in: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
pub fn side_of(at: (i32, i32), (w, h): (i32, i32)) -> usize {
    usize::from(at.0 * 2 > w) + 2 * usize::from(at.1 * 2 > h)
}

/// The corner of its quarter `at` is in, as [`side_of`] counts.
fn corner_in_side(at: (i32, i32), (w, h): (i32, i32)) -> usize {
    let side = side_of(at, (w, h));
    let x = at.0 - if side & 1 == 0 { 0 } else { w / 2 };
    let y = at.1 - if side & 2 == 0 { 0 } else { h / 2 };
    side_of((x, y), (w / 2, h / 2))
}

/// `at` on `side` of a `w`×`h` map, or at most `margin` past its edge.
pub fn on_side(side: usize, at: (i32, i32), (w, h): (i32, i32), margin: f64) -> bool {
    let (x, y) = (f64::from(at.0), f64::from(at.1));
    let (mx, my) = (f64::from(w) / 2.0, f64::from(h) / 2.0);
    let dx = if side & 1 == 0 { x - mx } else { mx - x };
    let dy = if side & 2 == 0 { y - my } else { my - y };
    dx <= margin && dy <= margin
}

/// The zones allowed, as bits.
fn allowed(s: &LabyrinthSettings) -> u64 {
    let sides = (LabZone::ALL.iter().enumerate())
        .filter(|(_, z)| s.zones.contains(z))
        .fold(0u64, |bits, (i, _)| bits | 1 << i);
    (LabMap::ALL.iter().enumerate())
        .filter(|(_, m)| s.lab_maps.contains(m))
        .fold(0, |bits, (i, _)| bits | sides << (i * 4))
}

fn has(bits: u64, zone: Option<usize>) -> bool {
    zone.is_some_and(|z| bits & (1 << z) != 0)
}

/// The ways through the labyrinth from where the ship is: the table's, corrected by what was seen;
/// corners avoided for a while.
struct Routes {
    seen: [i16; ZONES * 4],
    blocked_until: [Ms; ZONES * 4],
    cost: [u32; ZONES],
    first_corner: [usize; ZONES],
    hops: [u32; ZONES],
}

impl Routes {
    fn new() -> Self {
        Self {
            seen: [UNMAPPED; ZONES * 4],
            blocked_until: [0; ZONES * 4],
            cost: [u32::MAX; ZONES],
            first_corner: [0; ZONES],
            hops: [0; ZONES],
        }
    }

    /// Where `zone`'s `corner` leads, if known.
    fn leads_to(&self, zone: usize, corner: usize) -> Option<usize> {
        let i = zone * 4 + corner;
        let to = if self.seen[i] != UNMAPPED {
            self.seen[i]
        } else {
            TABLE[i]
        };
        usize::try_from(to).ok()
    }

    /// Seen: `zone`'s `corner` leads to `to`; whether that's news.
    fn learn(&mut self, zone: usize, corner: usize, to: usize) -> bool {
        let i = zone * 4 + corner;
        let news = self.seen[i] != to as i16;
        self.seen[i] = to as i16;
        news
    }

    fn block(&mut self, zone: usize, corner: usize, until: Ms) {
        self.blocked_until[zone * 4 + corner] = until;
    }

    /// The cheapest ways from `from`.
    fn solve(&mut self, from: usize, allowed: u64, now: Ms) {
        self.cost = [u32::MAX; ZONES];
        let mut settled = [false; ZONES];
        self.cost[from] = 0;
        self.hops[from] = 0;
        let mut next = Some(from);
        while let Some(z) = next {
            settled[z] = true;
            for corner in 0..4 {
                let Some(to) = self.leads_to(z, corner) else {
                    continue;
                };
                if now < self.blocked_until[z * 4 + corner] {
                    continue;
                }
                let step = if has(allowed, Some(to)) { 1 } else { DETOUR };
                let cost = self.cost[z] + step;
                if cost < self.cost[to] {
                    self.cost[to] = cost;
                    self.hops[to] = self.hops[z] + 1;
                    self.first_corner[to] = if z == from {
                        corner
                    } else {
                        self.first_corner[z]
                    };
                }
            }
            next = (0..ZONES)
                .filter(|&z| !settled[z] && self.cost[z] != u32::MAX)
                .min_by_key(|&z| self.cost[z]);
        }
    }

    fn reaches(&self, zone: Option<usize>) -> bool {
        zone.is_some_and(|z| self.cost[z] != u32::MAX)
    }

    /// The first corner to take towards `zone` (none: it's here, or out of reach).
    fn corner_towards(&self, zone: usize) -> Option<usize> {
        (self.reaches(Some(zone)) && self.cost[zone] > 0).then(|| self.first_corner[zone])
    }

    fn jumps_to(&self, zone: usize) -> u32 {
        if self.reaches(Some(zone)) {
            self.hops[zone]
        } else {
            0
        }
    }

    /// The allowed zone nearest by cost.
    fn nearest(&self, allowed: u64) -> Option<usize> {
        (0..ZONES)
            .filter(|&z| has(allowed, Some(z)) && self.reaches(Some(z)))
            .min_by_key(|&z| self.cost[z])
    }
}

/// What it's at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    NoFaction,
    ToEntrance,
    WaitingEntrance,
    Entering,
    Refused,
    Leaving,
    Closed,
    Farming,
    Moving,
    Working,
}

impl Phase {
    fn text(self) -> &'static str {
        match self {
            Self::NoFaction => "Waiting for the ship's company",
            Self::ToEntrance => "Travelling to the entrance",
            Self::WaitingEntrance => "At the entrance, waiting for the Labyrinth portal",
            Self::Entering => "Entering the Labyrinth",
            Self::Refused => {
                "The Labyrinth portal does not let the ship in (no keys?), trying again later"
            }
            Self::Leaving => "closed, leaving",
            Self::Closed => "closed",
            Self::Farming => "closed, farming the working map",
            Self::Moving => "Travelling",
            Self::Working => "Working",
        }
    }
}

/// A Skoll chased: its zone and when it was announced.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Skoll {
    zone: usize,
    at: Ms,
}

pub struct Labyrinth {
    farm: KillCollect,
    jump: PortalJump,
    rng: Rng,
    routes: Routes,
    phase: Phase,
    /// The zone it's in, and the one it's going to.
    here: Option<usize>,
    goal: Option<usize>,
    chasing: Option<&'static str>,
    synk: Option<usize>,
    synk_seen_at: Ms,
    skolls: Vec<Skoll>,
    /// The Skolls announced taken in (the world's number).
    skolls_read: u64,
    /// Since when it's been looking for the Skoll on its zone, and whether it saw it there.
    skoll_clock: Ms,
    skoll_seen: bool,
    /// The Skoll's sides counted from 0 or 1, once a 0 or a 4 told.
    skoll_base: Option<usize>,
    /// Out of keys since then; the last "no key" taken in.
    no_key_since: Option<Ms>,
    no_key_read: Option<Ms>,
    /// When it opens next (none: open, or not known), and since when it's been closed.
    opens_at: Option<Ms>,
    closed_since: Option<Ms>,
    /// The action while closed: paused until then (wall clock), done (what it said), farming.
    paused_until: i64,
    acted: Option<String>,
    farming: bool,
    /// The corner portal wanted, since when, and since when at it.
    portal_corner: Option<usize>,
    portal_wanted_since: Ms,
    at_portal_since: Option<Ms>,
    /// The jump last asked for: from which zone, by which corner, when.
    jumped: Option<(usize, usize, Ms)>,
    last_zone: Option<usize>,
    /// At the entrance since then; refused until then; no entrance since then.
    at_entrance_since: Option<Ms>,
    refused_until: Ms,
    no_entrance_since: Option<Ms>,
    roam: Option<((i32, i32), Ms)>,
    /// The account's view: the wall clock and the profiles there are.
    wall: i64,
    profiles: Vec<String>,
    status: Option<String>,
}

impl Labyrinth {
    pub fn new(seed: u64) -> Self {
        Self {
            farm: KillCollect::new(seed),
            jump: PortalJump::default(),
            rng: Rng::new(seed.rotate_left(29)),
            routes: Routes::new(),
            phase: Phase::Working,
            here: None,
            goal: None,
            chasing: None,
            synk: None,
            synk_seen_at: 0,
            skolls: Vec::new(),
            skolls_read: 0,
            skoll_clock: 0,
            skoll_seen: false,
            skoll_base: None,
            no_key_since: None,
            no_key_read: None,
            opens_at: None,
            closed_since: None,
            paused_until: 0,
            acted: None,
            farming: false,
            portal_corner: None,
            portal_wanted_since: 0,
            at_portal_since: None,
            jumped: None,
            last_zone: None,
            at_entrance_since: None,
            refused_until: 0,
            no_entrance_since: None,
            roam: None,
            wall: 0,
            profiles: Vec::new(),
            status: None,
        }
    }

    /// When it opens, as the server last said; 2 min before then it's time to wait at the entrance.
    fn update_times(&mut self, world: &World, now: Ms) {
        let lab = &world.labyrinth;
        let next = lab.opens_in(now);
        if lab.open(now) {
            self.opens_at = None;
        } else if next > 0 {
            self.opens_at = Some(now + next as Ms * 1000);
        } else if self.opens_at.is_some_and(|at| now >= at) {
            self.opens_at = None;
        }
        match self.opens_at {
            None => {
                self.closed_since = None;
                (self.paused_until, self.acted, self.farming) = (0, None, false);
            }
            Some(_) => {
                self.closed_since.get_or_insert(now);
            }
        }
    }

    /// Within 2 min of opening.
    fn opening(&self, now: Ms) -> bool {
        self.opens_at.is_some_and(|at| at <= now + OPEN_LEAD)
    }

    /// The Skolls announced since last read, and out of keys.
    fn read_news(&mut self, world: &World, now: Ms) {
        let lab = &world.labyrinth;
        let read = self.skolls_read;
        for news in lab.skolls.iter().filter(|s| s.seq > read) {
            self.skolls_read = news.seq;
            let map = map_ordinal(&news.map);
            let side = self.skoll_side(&news.zone);
            let (Some(map), Some(side)) = (map, side) else {
                tracing::info!(
                    "labyrinth: Skoll on '{}' zone '{}': not a zone this knows",
                    news.map,
                    news.zone
                );
                continue;
            };
            let zone = map * 4 + side;
            tracing::info!("labyrinth: Skoll announced in {}", zone_name(zone));
            self.skolls.retain(|s| s.zone != zone);
            self.skolls.push(Skoll { zone, at: news.at });
            if self.skolls.len() > 5 {
                self.skolls.remove(0);
            }
        }
        if lab.no_key_at.is_some() && lab.no_key_at != self.no_key_read {
            self.no_key_read = lab.no_key_at;
            if self.no_key_since.is_none() {
                tracing::info!(
                    "labyrinth: out of Labyrinth keys, staying on this side until one drops"
                );
            }
            self.no_key_since = Some(now);
        }
    }

    /// A Skoll's side as announced: counted from 1 unless a 0 was seen (then from 0).
    fn skoll_side(&mut self, zone: &str) -> Option<usize> {
        let n: usize = zone.trim().parse().ok().filter(|&n| n <= 4)?;
        match n {
            0 => self.skoll_base = Some(0),
            4 => self.skoll_base = Some(1),
            _ => {}
        }
        n.checked_sub(self.skoll_base.unwrap_or(1))
            .filter(|&s| s < 4)
    }

    /// Out of keys and staying: 10 min, or until the server gives keys again.
    fn waiting_for_key(&mut self, world: &World, now: Ms) -> bool {
        let Some(since) = self.no_key_since else {
            return false;
        };
        if now < since + NO_KEY_RETRY && world.labyrinth.keys.unwrap_or(0) == 0 {
            return true;
        }
        self.no_key_since = None;
        tracing::info!(
            "labyrinth: trying the portals again (keys: {})",
            world.labyrinth.keys.unwrap_or(0)
        );
        false
    }

    /// The Synk's zone, kept a little after the server stops saying.
    fn update_synk(&mut self, world: &World, now: Ms) {
        let said = world.labyrinth.synk.as_ref().and_then(|s| {
            let side = usize::try_from(s.zone)
                .ok()?
                .checked_sub(1)
                .filter(|&z| z < 4)?;
            Some(map_ordinal(&s.map)? * 4 + side)
        });
        if said.is_some() {
            self.synk_seen_at = now;
        } else if now < self.synk_seen_at + SYNK_FORGET {
            return;
        }
        if said != self.synk {
            self.synk = said;
            match said {
                Some(z) => tracing::info!("labyrinth: Synk is in {}", zone_name(z)),
                None => tracing::info!("labyrinth: Synk is gone"),
            }
        }
    }

    /// The nearest Skoll worth chasing, letting go of the stale ones.
    fn skoll_goal(&mut self, world: &World, allowed: u64, now: Ms) -> Option<usize> {
        let here = self.here;
        let seen_here = here.is_some_and(|h| self.skoll_on_side(world, h % 4, now));
        let mut best: Option<usize> = None;
        let mut keep = Vec::new();
        for skoll in std::mem::take(&mut self.skolls) {
            let mut stale = now > skoll.at + SKOLL_STALE;
            if Some(skoll.zone) == here {
                self.skoll_seen |= seen_here;
                stale &= !self.skoll_seen;
                if seen_here {
                    self.skoll_clock = now;
                }
                let wait = if self.skoll_seen {
                    SKOLL_GONE
                } else {
                    SKOLL_SEARCH
                };
                stale |= now > self.skoll_clock + wait;
            }
            if stale {
                tracing::info!(
                    "labyrinth: no longer after the Skoll in {}",
                    zone_name(skoll.zone)
                );
                continue;
            }
            if has(allowed, Some(skoll.zone))
                && self.routes.reaches(Some(skoll.zone))
                && best.is_none_or(|b| self.routes.jumps_to(skoll.zone) < self.routes.jumps_to(b))
            {
                best = Some(skoll.zone);
            }
            keep.push(skoll);
        }
        self.skolls = keep;
        best
    }

    fn skoll_on_side(&self, world: &World, side: usize, now: Ms) -> bool {
        let size = lab_size(world);
        (world.ships.values())
            .any(|s| s.npc && s.name == SKOLL && on_side(side, s.motion.at(now), size, 0.0))
    }

    /// The Synk before the Skoll: the NPC table's lower priority, else the nearer.
    fn synk_first(&self, profile: &Profile, skoll: usize) -> bool {
        let priority =
            |name: &str| (profile.npc_killer.npcs.get(&npc_key(name))).map_or(0, |r| r.priority);
        let (synk, skoll_p) = (priority(SYNK), priority(SKOLL));
        if synk != skoll_p {
            return synk < skoll_p;
        }
        self.synk
            .is_some_and(|s| self.routes.jumps_to(s) <= self.routes.jumps_to(skoll))
    }

    /// Where to go: a chase, else the side it's on if allowed, else the nearest allowed.
    fn pick_goal(
        &mut self,
        world: &World,
        profile: &Profile,
        allowed: u64,
        now: Ms,
    ) -> Option<usize> {
        let s = &profile.labyrinth;
        self.update_synk(world, now);
        let skoll = if s.chase_skoll {
            self.skoll_goal(world, allowed, now)
        } else {
            None
        };
        let synk = self.synk;
        if s.chase_synk
            && has(allowed, synk)
            && self.routes.reaches(synk)
            && skoll.is_none_or(|k| self.synk_first(profile, k))
        {
            self.chasing = Some("Synk");
            return synk;
        }
        self.chasing = skoll.map(|_| "Skoll");
        if skoll.is_some() {
            return skoll;
        }
        if has(allowed, self.here) {
            return self.here;
        }
        if has(allowed, self.goal) && self.routes.reaches(self.goal) {
            return self.goal;
        }
        self.routes.nearest(allowed)
    }

    /// A portal on the side it's on taking the ship somewhere in the labyrinth (not a way out).
    fn corner_portals<'w>(
        &self,
        world: &'w World,
    ) -> impl Iterator<Item = &'w crate::game::world::Portal> {
        let (size, side) = (lab_size(world), self.here.map(|h| h % 4));
        (world.portals.values()).filter(move |p| {
            !EXIT_DESIGNS.contains(&p.design)
                && side.is_some_and(|s| on_side(s, (p.x, p.y), size, 0.0))
        })
    }

    /// The side's way out.
    fn exit_portal<'w>(&self, world: &'w World) -> Option<&'w crate::game::world::Portal> {
        let (size, side) = (lab_size(world), self.here.map(|h| h % 4));
        (world.portals.values()).find(|p| {
            EXIT_DESIGNS.contains(&p.design)
                && side.is_some_and(|s| on_side(s, (p.x, p.y), size, 0.0))
        })
    }

    /// A jump landed in another zone (another map, or another side of this one, past its
    /// walls): where the corner jumped leads, learned.
    fn landed(&mut self, world: &World, now: Ms) {
        // Just landed, the map's portals not in yet: its size, so the side, isn't known.
        if world.map_id.is_some_and(is_lab_map) && world.portals.len() < 8 {
            return;
        }
        let zone = (world.map_id.and_then(lab_map))
            .zip(world.hero_at(now))
            .map(|(ordinal, hero)| ordinal * 4 + side_of(hero, lab_size(world)));
        if zone == self.last_zone {
            return;
        }
        self.last_zone = zone;
        let Some((from, corner, at)) = self.jumped.take() else {
            return;
        };
        let Some(to) = zone.filter(|_| now <= at + JUMP_LANDS_WITHIN) else {
            return;
        };
        if to == from || !self.routes.learn(from, corner, to) {
            return;
        }
        let table = TABLE[from * 4 + corner];
        let note = if table == to as i16 {
            " (as in the table)".to_owned()
        } else if table == UNMAPPED {
            " (new: not in the table)".to_owned()
        } else {
            format!(" (different: the table says {})", zone_name(table as usize))
        };
        tracing::info!(
            "labyrinth: portal map: {}, {} portal -> {}{note}",
            zone_name(from),
            SIDE_NAMES[corner],
            zone_name(to)
        );
    }

    /// Farms the side it's on: its NPCs and boxes only, a roam within it when there's nothing.
    fn farm_side(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(side) = self.here.map(|h| h % 4) else {
            return;
        };
        let size = lab_size(world);
        let target = self.farm.target();
        let skip = (world.ships.values())
            .filter(|s| s.npc)
            .filter(|s| {
                let margin = if Some(s.user_id) == target {
                    DROP_MARGIN
                } else {
                    0.0
                };
                !on_side(side, s.motion.at(now), size, margin)
            })
            .map(|s| s.user_id)
            .collect();
        self.farm.skip(skip);
        let boxes = (world.entities.values())
            .filter(|e| !on_side(side, (e.x, e.y), size, 0.0))
            .map(|e| e.hash.clone())
            .collect();
        self.farm.skip_boxes(boxes);
        let areas = pathfinder::obstacles(world, profile);
        if self.farm.busy(world, profile, &areas, now) {
            self.roam = None;
            self.farm.step(world, profile, &areas, now, orders);
            return;
        }
        // Nothing here: somewhere else on the side.
        let Some(hero) = &world.hero else { return };
        let arrived = self.roam.is_none_or(|(to, _)| {
            !hero.motion.moving(now) || distance(hero.motion.at(now), to) < 50.0
        });
        if arrived {
            let (hw, hh) = (size.0 / 2, size.1 / 2);
            let x0 = if side & 1 == 0 { 0 } else { hw };
            let y0 = if side & 2 == 0 { 0 } else { hh };
            let to = (
                x0 + ROAM_MARGIN + self.rng.below((hw - 2 * ROAM_MARGIN).max(1)),
                y0 + ROAM_MARGIN + self.rng.below((hh - 2 * ROAM_MARGIN).max(1)),
            );
            self.roam = Some((to, now));
        }
        orders.move_to = self.roam.map(|(to, _)| to);
        orders.mode = Some(profile.configs.roam);
    }

    /// To the side's `corner` portal and through it.
    fn take_corner(
        &mut self,
        world: &World,
        profile: &Profile,
        corner: usize,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.phase = Phase::Moving;
        let Some(here) = self.here else { return };
        if self.portal_corner != Some(corner) {
            self.portal_corner = Some(corner);
            (self.portal_wanted_since, self.at_portal_since) = (now, None);
        }
        orders.mode = Some(profile.configs.run);
        let size = lab_size(world);
        let portal = self
            .corner_portals(world)
            .find(|p| corner_in_side((p.x, p.y), size) == corner);
        let Some(portal) = portal else {
            if now > self.portal_wanted_since + PORTAL_MISSING {
                self.avoid(here, corner, "is not on the map", now);
            }
            return;
        };
        let at = (portal.x, portal.y);
        let near = world
            .hero_at(now)
            .is_some_and(|h| distance(h, at) <= AT_PORTAL);
        if !near {
            self.at_portal_since = None;
        } else if *self.at_portal_since.get_or_insert(now) + PORTAL_REFUSED < now {
            self.avoid(here, corner, "does not let the ship through", now);
            return;
        }
        if world.hero_at(now).is_some_and(|h| distance(h, at) <= 200.0) {
            self.jumped = Some((here, corner, now));
        }
        self.jump.jump(world, at, now, orders);
    }

    fn avoid(&mut self, here: usize, corner: usize, why: &str, now: Ms) {
        tracing::warn!(
            "labyrinth: the {} portal of {} {why}, finding another way for 10 min",
            SIDE_NAMES[corner],
            zone_name(here)
        );
        self.routes.block(here, corner, now + PORTAL_BLOCK);
        (self.portal_corner, self.at_portal_since) = (None, None);
    }

    /// On a labyrinth map.
    fn inside(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let (Some(map), Some(hero)) = (world.map_id.and_then(lab_map), world.hero_at(now)) else {
            return;
        };
        let here = map * 4 + side_of(hero, lab_size(world));
        if self.here != Some(here) {
            self.here = Some(here);
            (self.skoll_clock, self.skoll_seen) = (now, false);
            (self.portal_corner, self.at_portal_since) = (None, None);
        }
        if self.opens_at.is_some() {
            self.leave(world, profile, now, orders);
            return;
        }
        let allowed = allowed(&profile.labyrinth);
        self.routes.solve(here, allowed, now);
        self.goal = self.pick_goal(world, profile, allowed, now);
        let corner = self.goal.and_then(|g| self.routes.corner_towards(g));
        match corner {
            Some(corner) if !self.waiting_for_key(world, now) => {
                self.take_corner(world, profile, corner, now, orders);
            }
            _ => {
                self.portal_corner = None;
                self.phase = Phase::Working;
                self.farm_side(world, profile, now, orders);
            }
        }
    }

    /// Closed, inside: what's on the side finished (5 min at most), then out by its exit.
    fn leave(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        (self.goal, self.chasing) = (self.here, None);
        let cleaning = self
            .closed_since
            .is_some_and(|since| now < since + CLOSED_CLEANUP);
        if cleaning {
            let areas = pathfinder::obstacles(world, profile);
            if self.farm.busy(world, profile, &areas, now) {
                self.phase = Phase::Closed;
                self.farm_side(world, profile, now, orders);
                return;
            }
        }
        self.phase = Phase::Leaving;
        orders.mode = Some(profile.configs.run);
        if let Some(exit) = self.exit_portal(world) {
            let at = (exit.x, exit.y);
            self.jump.jump(world, at, now, orders);
        }
    }

    /// Off the labyrinth: the action while it's closed, else in through the entrance on X-1.
    fn outside(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        (self.here, self.goal, self.chasing, self.portal_corner) = (None, None, None, None);
        let entrance_since = self.at_entrance_since.take();
        if self.farming && self.opens_at.is_some() && !self.opening(now) {
            self.phase = Phase::Farming;
            self.farm.tick(world, profile, now, orders);
            return;
        }
        self.farming = false;
        let Some(home) = world.hero.as_ref().and_then(|h| home_map(h.faction)) else {
            self.phase = Phase::NoFaction;
            return;
        };
        let entrance = (world.portals.values()).find(|p| p.design == ENTRANCE);
        if self.opens_at.is_some() {
            self.closed(world, profile, entrance.map(|p| (p.x, p.y)), now, orders);
            return;
        }
        if entrance.is_some() {
            self.no_entrance_since = None;
        }
        let here = world.hero_at(now);
        if let Some(p) = entrance
            && now >= self.refused_until
            && here.is_some_and(|h| distance(h, (p.x, p.y)) <= AT_PORTAL)
        {
            self.at_entrance_since = Some(entrance_since.unwrap_or(now));
        }
        if self
            .at_entrance_since
            .is_some_and(|since| now > since + PORTAL_REFUSED)
        {
            self.at_entrance_since = None;
            self.refused_until = now + PORTAL_BLOCK;
            tracing::warn!(
                "labyrinth: the entrance does not let the ship in (keys: {}), trying again in 10 min",
                world.labyrinth.keys.unwrap_or(0)
            );
        }
        match entrance {
            Some(_) if now < self.refused_until => {
                self.phase = Phase::Refused;
                self.wait_near(world, here, now, orders);
            }
            None if world.map_id != Some(home) => self.phase = Phase::ToEntrance,
            None => {
                self.phase = Phase::WaitingEntrance;
                let since = *self.no_entrance_since.get_or_insert(now);
                if now > since + NO_ENTRANCE {
                    self.no_entrance_since = None;
                    self.opens_at = Some(now + LOOK_AGAIN);
                    tracing::info!(
                        "labyrinth: no entrance on X-1 and no opening time from the server, looking again in 60 min"
                    );
                    return;
                }
                self.wait_near(world, here, now, orders);
            }
            Some(p) => {
                self.phase = Phase::Entering;
                orders.mode = Some(profile.configs.run);
                let at = (p.x, p.y);
                self.jump.jump(world, at, now, orders);
            }
        }
    }

    /// Closed, outside: the action (once, or each time a pause ends), else beside the entrance.
    fn closed(
        &mut self,
        world: &World,
        profile: &Profile,
        entrance: Option<(i32, i32)>,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.phase = Phase::Closed;
        let config = &profile.labyrinth.when_closed;
        let opens_at = self.opens_at.unwrap_or(now);
        // Back 2 min before it opens, on the wall clock.
        let back_wall = self.wall + (opens_at.saturating_sub(OPEN_LEAD + now)) as i64;
        let pause_over = self.wall >= self.paused_until;
        let act = !self.opening(now)
            && self.acted.is_none()
            && (pause_over || config.fallback.action != crate::api::NoAttemptsAction::Pause);
        if act {
            let (fallback, status) = gates::fallback(
                config,
                "The Labyrinth is closed",
                ModuleKind::Labyrinth,
                false,
                back_wall,
                &self.profiles,
                self.wall,
            );
            let minutes = opens_at.saturating_sub(now) / 60_000;
            tracing::info!("labyrinth: {status} (opens in {minutes} min)");
            let mark =
                gates::unavailable_until(KEY, back_wall, GateSource::ServerCooldown, self.wall);
            orders.ask.push(FleetAsk::Gate(mark));
            gates::ask(
                &fallback,
                &status,
                KEY,
                ModuleKind::Labyrinth,
                &mut orders.ask,
            );
            match fallback {
                gates::Fallback::Paused(_) => {
                    let pause = i64::from(config.pause_s.max(60)) * 1000;
                    self.paused_until = (self.wall + pause).min(back_wall);
                }
                gates::Fallback::Farming => {
                    self.farming = true;
                    self.phase = Phase::Farming;
                    self.farm.tick(world, profile, now, orders);
                    return;
                }
                gates::Fallback::Routed => {}
                gates::Fallback::Stopped
                | gates::Fallback::Profile(_)
                | gates::Fallback::Module(_) => self.acted = Some(status),
            }
        }
        // Beside the entrance (travel brings it to X-1), or about where it is.
        let here = world.hero_at(now);
        match entrance {
            Some(at) if here.is_some_and(|h| distance(h, at) > BESIDE_PORTAL) => {
                orders.move_to = Some(at);
            }
            _ => self.wait_near(world, here, now, orders),
        }
    }

    /// About where it is, a new place now and then.
    fn wait_near(&mut self, world: &World, here: Option<(i32, i32)>, now: Ms, orders: &mut Orders) {
        let Some(here) = here else { return };
        let moving = world.hero.as_ref().is_some_and(|h| h.motion.moving(now));
        if moving || self.roam.is_some_and(|(_, at)| now < at + WAIT_GAP) {
            return;
        }
        let to = super::gate::around(&mut self.rng, here, WAIT_REACH);
        self.roam = Some((to, now));
        orders.move_to = Some(to);
    }

    fn keys_text(world: &World) -> String {
        match world.labyrinth.keys.unwrap_or(0) {
            1 => "1 key".to_owned(),
            n => format!("{n} keys"),
        }
    }
}

impl Module for Labyrinth {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if world.hero.is_none() || world.map_id.is_none() {
            return;
        }
        self.update_times(world, now);
        self.read_news(world, now);
        self.landed(world, now);
        if world.map_id.is_some_and(is_lab_map) {
            self.inside(world, profile, now, orders);
        } else {
            self.outside(world, profile, now, orders);
        }
        self.status = Some(self.line(world, now));
    }

    fn travel(
        &mut self,
        world: &World,
        profile: &Profile,
        _atlas: &crate::game::atlas::Atlas,
        now: Ms,
    ) -> Option<u32> {
        if world.map_id.is_some_and(is_lab_map) {
            return None;
        }
        if self.farming && self.opens_at.is_some() && !self.opening(now) {
            return profile.working_map;
        }
        if self.acted.is_some() {
            return None;
        }
        world.hero.as_ref().and_then(|h| home_map(h.faction))
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        self.status.clone()
    }

    fn gate_floor(&mut self, setup: &Setup) {
        self.wall = setup.wall;
        self.profiles.clone_from(&setup.profiles);
    }

    fn joined(&mut self) {
        // A new connection numbers the news from the start again.
        (self.jumped, self.last_zone) = (None, None);
        (self.skolls_read, self.no_key_read) = (0, None);
    }
}

impl Labyrinth {
    /// What it's at, for the UI.
    fn line(&self, world: &World, now: Ms) -> String {
        let keys = Self::keys_text(world);
        let phase = self.phase;
        match phase {
            Phase::Moving => {
                let to = match (self.chasing, self.goal) {
                    (Some(chasing), _) => format!("chasing {chasing}"),
                    (None, Some(goal)) => format!("going to {}", zone_name(goal)),
                    (None, None) => phase.text().to_owned(),
                };
                let jumps = self.goal.map_or(0, |g| self.routes.jumps_to(g));
                format!("{keys} | {to}, {jumps} jump(s) left")
            }
            Phase::Closed | Phase::Leaving | Phase::Farming => {
                let min = self
                    .opens_at
                    .map_or(0, |at| at.saturating_sub(now) / 60_000);
                let text = self.acted.as_deref().unwrap_or(phase.text());
                format!("{keys} | {text}, opens in {}h {}m", min / 60, min % 60)
            }
            Phase::Working => match (self.here, self.goal) {
                (Some(_), None) => format!("{keys} | no allowed map and side in reach"),
                (Some(here), Some(goal)) if goal != here && self.no_key_since.is_some() => {
                    format!("{keys} | farming for a key")
                }
                (Some(here), _) => match self.chasing {
                    Some(chasing) => format!("{keys} | {}, chasing {chasing}", zone_name(here)),
                    None => format!("{keys} | {}", zone_name(here)),
                },
                (None, _) => format!("{keys} | {}", phase.text()),
            },
            _ => format!("{keys} | {}", phase.text()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{NoAttemptsAction, NpcRow};
    use crate::game::testing::{gate, gate_tick, hero, marks, npc, with_hero};
    use orbiter_protocol::{
        FrozenLabyrinthSynkInfoCommand, FrozenLabyrinthTimeInfoCommand, Message,
        ShipInitializationCommand,
    };

    const H: i64 = 3_600_000;

    fn profile() -> Profile {
        let mut profile = Profile {
            module: ModuleKind::Labyrinth,
            ..Profile::default()
        };
        for name in ["-=[ Frozen Icy ]=-", SYNK, SKOLL] {
            let row = NpcRow {
                kill: true,
                ..NpcRow::default()
            };
            profile.npc_killer.npcs.insert(npc_key(name), row);
        }
        profile
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            ..Setup::default()
        }
    }

    /// The hero on `map` at `at`.
    fn at(map: i32, at: (i32, i32)) -> World {
        with_hero(ShipInitializationCommand {
            x: at.0,
            y: at.1,
            ..hero(map)
        })
    }

    fn tick(module: &mut Labyrinth, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(module, world, profile, &setup(), now)
    }

    fn synk_in_volantis_br(world: &mut World) {
        world.apply(
            &Message::FrozenLabyrinthSynkInfoCommand(FrozenLabyrinthSynkInfoCommand {
                isGateActive: true,
                respawnInSeconds: -1,
                mapName: "Volantis".into(),
                zone: 4,
            }),
            0,
        );
    }

    fn opens_in_2h(world: &mut World) {
        world.apply(
            &Message::FrozenLabyrinthTimeInfoCommand(FrozenLabyrinthTimeInfoCommand {
                timeToNextLabyrinth: 7200,
                timeToEndLabyrinth: 0,
            }),
            0,
        );
    }

    #[test]
    fn the_table_maps_every_corner_of_every_side() {
        assert_eq!(zone_named("ATLAS A TL"), Some(0));
        assert_eq!(zone_named("MAIA BR"), Some(63));
        assert!(TABLE.iter().all(|&z| (0..64).contains(&z)));
        // ATLAS A's top left side: its top left corner leads to Volantis's bottom right.
        assert_eq!(Routes::new().leads_to(0, 0), zone_named("VOLANTIS BR"));
        assert_eq!(map_ordinal("Orion"), Some(14));
        assert_eq!(map_ordinal("atlas_b"), Some(1));
    }

    #[test]
    fn sides_and_corners_are_the_quarters_of_the_map() {
        let size = (42000, 27000);
        assert_eq!(side_of((1000, 1000), size), 0);
        assert_eq!(side_of((30000, 1000), size), 1);
        assert_eq!(side_of((1000, 20000), size), 2);
        assert_eq!(side_of((30000, 20000), size), 3);
        // The top right side's bottom left corner.
        assert_eq!(corner_in_side((22800, 11700), size), 2);
        assert!(on_side(0, (21300, 100), size, 400.0));
        assert!(!on_side(0, (21300, 100), size, 0.0));
    }

    #[test]
    fn a_way_through_disallowed_zones_costs_more() {
        let mut routes = Routes::new();
        routes.solve(0, u64::MAX, 0);
        assert!((0..64).all(|z| routes.reaches(Some(z))));
        let to = zone_named("VOLANTIS BR").unwrap();
        assert_eq!(
            (routes.corner_towards(to), routes.jumps_to(to)),
            (Some(0), 1)
        );
        // That corner avoided: another way.
        routes.block(0, 0, 1000);
        routes.solve(0, u64::MAX, 0);
        assert_ne!(routes.corner_towards(to), Some(0));
        // Only ATLAS A's top left allowed: everything else is a detour.
        routes.solve(0, 1, 2000);
        assert_eq!(routes.nearest(1), Some(0));
        assert!(routes.cost[to] >= DETOUR);
    }

    #[test]
    fn it_enters_through_the_portal_on_x1_while_open() {
        let mut module = Labyrinth::new(1);
        let mut world = at(1, (1000, 1000));
        gate(&mut world, 7, (1500, 1000), ENTRANCE);
        let profile = profile();
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(1));
        let orders = tick(&mut module, &world, &profile, 0);
        assert_eq!(module.phase, Phase::Entering);
        assert_eq!(orders.move_to, Some((1500, 1000)));
    }

    #[test]
    fn it_farms_its_own_side_only() {
        let mut module = Labyrinth::new(1);
        let mut world = at(430, (1000, 1000));
        npc(&mut world, 2, "-=[ Frozen Icy ]=-", (25000, 1500));
        npc(&mut world, 3, "-=[ Frozen Icy ]=-", (4000, 3000));
        let profile = profile();
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(module.travel(&world, &profile, &atlas, 0), None);
        tick(&mut module, &world, &profile, 0);
        assert_eq!((module.phase, module.here), (Phase::Working, Some(0)));
        assert_eq!(module.farm.target(), Some(3));
    }

    #[test]
    fn it_chases_the_synk_through_the_corner_towards_it() {
        let mut module = Labyrinth::new(1);
        let mut world = at(430, (1000, 1000));
        synk_in_volantis_br(&mut world);
        gate(&mut world, 8, (1800, 1800), 83);
        gate(&mut world, 9, (19200, 1800), 83);
        let mut profile = profile();
        // Off: it farms where it is.
        tick(&mut module, &world, &profile, 0);
        assert_eq!(module.phase, Phase::Working);
        profile.labyrinth.chase_synk = true;
        let orders = tick(&mut module, &world, &profile, 1000);
        assert_eq!(module.goal, zone_named("VOLANTIS BR"));
        assert_eq!(
            (module.phase, module.chasing),
            (Phase::Moving, Some("Synk"))
        );
        assert_eq!(orders.move_to, Some((1800, 1800)));
        assert_eq!(
            module.line(&world, 1000),
            "0 keys | chasing Synk, 1 jump(s) left"
        );
        // Not an allowed map: farming here.
        profile
            .labyrinth
            .lab_maps
            .retain(|&m| m != LabMap::Volantis);
        tick(&mut module, &world, &profile, 2000);
        assert_eq!((module.phase, module.goal), (Phase::Working, Some(0)));
    }

    #[test]
    fn a_jump_teaches_where_the_corner_leads() {
        let mut module = Labyrinth::new(1);
        let mut profile = profile();
        profile.labyrinth.chase_synk = true;
        let mut world = at(430, (1800, 1800));
        synk_in_volantis_br(&mut world);
        gate(&mut world, 8, (1800, 1800), 83);
        let orders = tick(&mut module, &world, &profile, 0);
        assert!(orders.jump);
        // Landed on Maia's bottom right instead: known once its portals are in.
        let mut world = at(445, (30000, 20000));
        tick(&mut module, &world, &profile, 4000);
        assert_eq!(module.routes.leads_to(0, 0), zone_named("VOLANTIS BR"));
        let mut id = 10;
        for x in [1800, 19200, 22800, 40200] {
            for y in [1800, 25200] {
                id += 1;
                gate(&mut world, id, (x, y), 83);
            }
        }
        tick(&mut module, &world, &profile, 5000);
        assert_eq!(module.routes.leads_to(0, 0), Some(63));
    }

    #[test]
    fn closed_it_pauses_then_waits_beside_the_entrance() {
        let mut module = Labyrinth::new(1);
        let mut world = at(1, (8000, 8000));
        gate(&mut world, 7, (1500, 1000), ENTRANCE);
        opens_in_2h(&mut world);
        let profile = profile();
        let orders = tick(&mut module, &world, &profile, 0);
        assert_eq!(module.phase, Phase::Closed);
        let marks_now = marks(&orders);
        assert_eq!(marks_now.len(), 1);
        assert_eq!(marks_now[0].out.unwrap().until, 12 * H - 120_000);
        // Paused an hour (its default): beside the entrance meanwhile, no new action.
        assert_eq!(module.paused_until, 11 * H);
        assert_eq!(orders.move_to, Some((1500, 1000)));
        let orders = tick(&mut module, &world, &profile, 1000);
        assert!(marks(&orders).is_empty());
        assert!(
            module
                .line(&world, 1000)
                .ends_with("closed, opens in 1h 59m")
        );
    }

    #[test]
    fn closed_with_switch_module_it_hands_over_once() {
        let mut module = Labyrinth::new(1);
        let mut world = at(1, (8000, 8000));
        opens_in_2h(&mut world);
        let mut profile = profile();
        profile.labyrinth.when_closed.fallback.action = NoAttemptsAction::SwitchModule;
        profile.labyrinth.when_closed.fallback.module = Some(ModuleKind::KillCollect);
        let orders = tick(&mut module, &world, &profile, 0);
        let handed = |orders: &Orders| {
            (orders.ask.iter()).any(|a| {
                matches!(a, FleetAsk::Module(i) if i.module == ModuleKind::KillCollect && i.gate == KEY)
            })
        };
        assert!(handed(&orders));
        let orders = tick(&mut module, &world, &profile, 1000);
        assert!(!handed(&orders));
    }

    #[test]
    fn closed_inside_it_leaves_by_its_sides_exit() {
        let mut module = Labyrinth::new(1);
        let mut world = at(430, (1000, 1000));
        opens_in_2h(&mut world);
        gate(&mut world, 5, (10500, 6750), 1);
        gate(&mut world, 6, (31500, 6750), 1);
        let orders = tick(&mut module, &world, &profile(), 0);
        assert_eq!(module.phase, Phase::Leaving);
        assert_eq!(orders.move_to, Some((10500, 6750)));
    }

    #[test]
    fn the_map_size_comes_from_its_portals() {
        let mut world = at(430, (1000, 1000));
        assert_eq!(lab_size(&world), world.size());
        // A 21000×13100 map's corner portals, 1800 in from each side's edges.
        let mut id = 0;
        for (x, y) in [(1800, 1800), (8700, 1800), (12300, 1800), (19200, 1800)] {
            for y in [y, 13100 - y] {
                id += 1;
                gate(&mut world, id, (x, y), 83);
            }
        }
        assert_eq!(lab_size(&world), (21000, 13100));
    }

    #[test]
    fn a_skoll_side_counts_from_one_unless_a_zero_is_seen() {
        let mut module = Labyrinth::new(1);
        assert_eq!(module.skoll_side("1"), Some(0));
        assert_eq!(module.skoll_side("4"), Some(3));
        assert_eq!(module.skoll_side("0"), Some(0));
        assert_eq!(module.skoll_side("3"), Some(3));
        assert_eq!(module.skoll_side("x"), None);
    }
}
