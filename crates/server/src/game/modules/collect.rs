//! The Collect module: the box collector.

use orbiter_protocol::CollectBoxRequest;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use crate::api::{BoxOrder, BoxSettings, Profile, ShipKind};
use crate::game::behaviours::avoid_npcs;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{Nearest, distance};
use crate::game::items::CLOAK;
use crate::game::pathfinder::{self, Area};
use crate::game::rng::Rng;
use crate::game::world::{Entity, Ms, Ship, World, due, secs};

use super::Patrol;

/// How near the hero must be able to get to a box for it to count.
const REACHABLE: f64 = 200.0;

/// The hero this near a box counts as on it, and is asked for it from, beyond how deep it lies in
/// what the hero flies around (the collector's arrival radius).
const ON_BOX: f64 = 25.0;

/// Box types never collected (`SKIP_TYPES`).
const SKIP_TYPES: [&str; 3] = [
    "POISON_PUSAT_BOX_BLACK",
    "BONUS_BOX_RED",
    "FROM_SHIP_BLOCKED",
];

/// Flying to a box without closing 50 on it for this long, it's given up.
const APPROACH_STALL: Ms = 15_000;
const APPROACH_PROGRESS: f64 = 50.0;

/// The wait at a box after asking, when its row has none, give or take the jitter, and at least the
/// minimum.
const DEFAULT_WAIT: Ms = 250;
const WAIT_JITTER: Ms = 125;
const MIN_WAIT: Ms = 100;

/// The bundled box table: the box types that
/// take longer than the default to open, by the game's wire names.
static WAITS: LazyLock<HashMap<String, u32>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/box_waits.json")).expect("the bundled box waits")
});

/// The wait a box type's row should be seeded with: the bundled one, while the row has none.
pub fn unseeded_wait(kind: &str, wait_ms: u32) -> Option<u32> {
    if wait_ms != 0 {
        return None;
    }
    WAITS.get(kind).copied()
}

/// The cloak CPUs (`equipment_extra_cpu_cl04k-xs`, `-m`…), used at most this often.
const CLOAK_EVERY: Ms = 30_000;

/// "Stay away from enemies": a dangerous enemy this near counts, and its boxes are left…
const DANGER: f64 = 1500.0;
/// …it's kept away from while this near…
const KEEP_AVOIDING: f64 = 1600.0;
/// …to this far.
const FLEE: f64 = 1700.0;

/// The request for a box as the Unity client sends it: the client fills it from Unity's vectors, in
/// which the box's y is the map's y turned round and the ship's (2D) depth is 0, so `boxY` is the
/// box's y negated and `posY` is 0, bumped by one if `boxY + posX + posY` is a multiple of 3.
/// `posX` is the hero's x, or the box's when the hero is on it.
pub(crate) fn collect_request(world: &World, hash: &str, now: Ms) -> Option<CollectBoxRequest> {
    let entity = world.entities.get(hash)?;
    let here = world.hero_at(now)?;
    let on_box = distance(here, (entity.x, entity.y)) < ON_BOX;
    let pos_x = if on_box { entity.x } else { here.0 };
    let box_y = -entity.y;
    let mut pos_y = 0;
    if (box_y + pos_x + pos_y) % 3 == 0 {
        pos_y += 1;
    }
    Some(CollectBoxRequest {
        itemHash: hash.to_owned(),
        boxX: entity.x,
        boxY: box_y,
        posX: pos_x,
        posY: pos_y,
    })
}

/// Collects the boxes the profile's box table wants: the lowest priority, then by the box order
/// (the nearest, the one most worth it, or along a route), staying with the box it's after unless
/// another is much nearer or clearly worth more; flies onto it and asks once on it, then waits the
/// box's wait; with none, it patrols.
pub struct Collect {
    patrol: Patrol,
    /// The box it's after.
    current: Option<String>,
    /// It waits at the box until then.
    waiting_until: Ms,
    /// The boxes planned to collect in order, with "Plan a route", and the map it's for.
    route: Vec<String>,
    route_map: Option<u32>,
    /// "Stay away from enemies": enemies seen firing, until when they count as dangerous, and
    /// the one it's keeping away from.
    marked: BTreeMap<i32, Ms>,
    avoiding: Option<i32>,
    /// When "Auto cloak" last used the cloak CPU.
    cloaked_at: Option<Ms>,
    /// Boxes another module says not to collect now, by hash.
    pub skip: Vec<String>,
    /// Another module says every box counts now, beyond the box table, wherever it lies (Mimesis
    /// Mutiny's sweep).
    pub any_box: bool,
    /// Boxes it gave up on (`abandoned`), left while they're on the map.
    abandoned: BTreeSet<String>,
    /// Flying to a box: which, the nearest it got, when it last closed 50 on it, and when it last
    /// flew to it.
    approach: Option<Approach>,
    /// How far the hero was from each box at its last attempt.
    last_attempt: BTreeMap<String, f64>,
    /// For the wait's jitter.
    rng: Rng,
    /// The owner's box rows in place of the table's.
    pub boxes: Option<BoxFn>,
}

/// An owner's box row for a kind, from the profile and the table's row (`None`: not in it).
pub type BoxFn = Box<dyn Fn(&Profile, &str, Option<&BoxSettings>) -> Option<BoxSettings> + Send>;

/// The box table's row for a kind.
pub fn table_row(profile: &Profile, kind: &str) -> Option<BoxSettings> {
    profile.collect.boxes.get(kind).copied()
}

/// A kind collected on top of the box table: the table's row, collect on.
pub fn forced(table: Option<&BoxSettings>) -> BoxSettings {
    BoxSettings {
        collect: true,
        ..table.copied().unwrap_or_default()
    }
}

/// The owner's rows with `kinds` collected on top of the box table.
pub fn with_boxes(kinds: &'static [&'static str]) -> BoxFn {
    Box::new(move |_, kind, table| {
        if kinds.contains(&kind) {
            Some(forced(table))
        } else {
            table.copied()
        }
    })
}

struct Approach {
    hash: String,
    best: f64,
    progress_at: Ms,
    seen_at: Ms,
}

impl Collect {
    pub fn new(seed: u64) -> Self {
        Self {
            patrol: Patrol::new(seed),
            current: None,
            waiting_until: 0,
            route: Vec::new(),
            route_map: None,
            marked: BTreeMap::new(),
            avoiding: None,
            cloaked_at: None,
            skip: Vec::new(),
            any_box: false,
            abandoned: BTreeSet::new(),
            approach: None,
            last_attempt: BTreeMap::new(),
            rng: Rng::new(seed),
            boxes: None,
        }
    }

    /// The row it collects a box of `kind` by: the owner's, else the table's.
    pub fn box_row(&self, profile: &Profile, kind: &str) -> Option<BoxSettings> {
        let table = profile.collect.boxes.get(kind);
        match &self.boxes {
            Some(row) => row(profile, kind, table),
            None => table.copied(),
        }
    }

    /// Waiting at the box it asked for, while that's still there.
    pub fn waiting(&self, world: &World, now: Ms) -> bool {
        self.current
            .as_ref()
            .is_some_and(|hash| world.entities.contains_key(hash))
            && now <= self.waiting_until
    }

    /// The box to go for: [`Collect::best`] with no radius.
    pub fn find<'w>(
        &self,
        world: &'w World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
    ) -> Option<&'w Entity> {
        self.best(world, profile, areas, now, f64::INFINITY)
    }

    /// The box to go for: of those it can collect, the ones within `radius` first, then the lowest
    /// priority, then the nearest, or with the Smart box order the most worth it ([`value`]; the
    /// radius orders, it doesn't filter); staying with the current one unless it's no longer worth
    /// it or another is much nearer (clearly worth more), and while it waits for the server's
    /// answer about it. `areas`: the obstacles now ([`pathfinder::obstacles`]), as for every fn
    /// here taking them.
    pub fn best<'w>(
        &self,
        world: &'w World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        radius: f64,
    ) -> Option<&'w Entity> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let current = (self.current.as_ref()).and_then(|hash| world.entities.get(hash));
        // Asked for, the lock not lapsed: the server's answer is awaited.
        if let Some(c) = current.filter(|c| now < c.collected_until) {
            return Some(c);
        }
        let current = current.filter(|c| {
            !given_up(world, profile, c) && !self.skip.contains(&c.hash) && !self.abandoned(c)
        });
        let rank = |e: &Entity| {
            let priority = self.box_row(profile, &e.detail).map_or(0, |b| b.priority);
            (distance(here, (e.x, e.y)) > radius, priority)
        };
        let boxes: Vec<&Entity> = collectable(
            world,
            profile,
            areas,
            &|kind| self.box_row(profile, kind),
            now,
            self.any_box,
            &self.dangerous(world, profile, now),
        )
        .into_iter()
        .filter(|e| !self.skip.contains(&e.hash) && !self.abandoned(e))
        .collect();
        if profile.collect.order != BoxOrder::Smart {
            let near = |e: &Entity| distance(here, (e.x, e.y));
            let best = (boxes.into_iter())
                .min_by(|a, b| rank(a).cmp(&rank(b)).then(near(a).total_cmp(&near(b))));
            return match (current, best) {
                (Some(c), Some(b)) if now >= c.collected_until && !better(here, c, b) => Some(c),
                (_, best) => best,
            };
        }
        let speed = f64::from(hero.speed);
        let worth = |e: &Entity| value(world, here, speed, e, &boxes, now);
        let best = (boxes.iter().map(|&e| (e, rank(e), worth(e))))
            .min_by(|a, b| a.1.cmp(&b.1).then(b.2.total_cmp(&a.2)));
        match (current, best) {
            (Some(c), Some((_, rank_b, worth_b)))
                if now >= c.collected_until
                    && rank(c) <= rank_b
                    && worth(c) >= KEEP_SHARE * worth_b =>
            {
                Some(c)
            }
            (_, best) => best.map(|b| b.0),
        }
    }

    /// Given up on, and still on the map.
    fn abandoned(&self, e: &Entity) -> bool {
        self.abandoned.contains(&e.hash)
    }

    /// The next box on the route: planned through every box of the best priority on the map, again
    /// when one joins them; ones gone or taken just drop off.
    pub fn on_route<'w>(
        &mut self,
        world: &'w World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
    ) -> Option<&'w Entity> {
        let here = world.hero_at(now)?;
        if self.route_map != world.map_id {
            self.route_map = world.map_id;
            self.route.clear();
        }
        let priority = |e: &Entity| self.box_row(profile, &e.detail).map_or(0, |b| b.priority);
        let mut boxes = collectable(
            world,
            profile,
            areas,
            &|kind| self.box_row(profile, kind),
            now,
            self.any_box,
            &self.dangerous(world, profile, now),
        );
        boxes.retain(|e| !self.skip.contains(&e.hash) && !self.abandoned(e));
        let tier = boxes.iter().map(|e| priority(e)).min()?;
        let tier: Vec<&Entity> = boxes.into_iter().filter(|e| priority(e) == tier).collect();
        if tier.iter().all(|e| self.route.contains(&e.hash)) {
            self.route
                .retain(|hash| tier.iter().any(|e| &e.hash == hash));
        } else {
            let points: Vec<(i32, i32)> = tier.iter().map(|e| (e.x, e.y)).collect();
            self.route = (plan(here, &points).into_iter())
                .map(|i| tier[i].hash.clone())
                .collect();
        }
        world.entities.get(self.route.first()?)
    }

    /// One collecting tick: routed through the boxes with "Plan a route" when `may_route`.
    pub fn step(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        may_route: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.step_within(world, profile, areas, may_route, f64::INFINITY, now, orders);
    }

    /// A collecting tick going first for the boxes within `radius`.
    #[allow(clippy::too_many_arguments)]
    pub fn step_within(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        may_route: bool,
        radius: f64,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.cloak(world, profile, now, orders);
        // A gate's box sweep minds no danger.
        if self.waiting(world, now)
            || (!self.any_box && self.keep_away(world, profile, now, orders))
        {
            return;
        }
        self.abandoned
            .retain(|hash| world.entities.contains_key(hash));
        self.last_attempt
            .retain(|hash, _| world.entities.contains_key(hash));
        let target = if may_route && profile.collect.order == BoxOrder::Route {
            self.on_route(world, profile, areas, now)
        } else {
            self.route.clear();
            self.best(world, profile, areas, now, radius)
        };
        match target {
            Some(target) => self.collect(world, profile, areas, target, now, orders),
            None => {
                self.current = None;
                self.patrol.tick(world, profile, now, orders);
            }
        }
    }

    /// Spots to search when no box is found; none: the usual roaming.
    pub fn search(&mut self, spots: Vec<[i32; 4]>) {
        self.patrol.spots = spots;
    }

    /// "Auto cloak": visible, and 30 s since it last cloaked, the cloak CPU if there's one left.
    fn cloak(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let rested = due(self.cloaked_at, CLOAK_EVERY, now);
        if !profile.collect.auto_cloak || hero.cloaked || !rested {
            return;
        }
        let cpu = (world.menu.iter())
            .find(|(id, item)| id.starts_with(CLOAK) && item.available && item.count > 0);
        if let Some((id, _)) = cpu {
            orders.use_items.push(id.clone());
            self.cloaked_at = Some(now);
        }
    }

    /// With "Stay away from enemies", where the enemy players are that fire, or fired within
    /// "Remember enemies for" (attacking or blacklisted).
    fn dangerous(&self, world: &World, profile: &Profile, now: Ms) -> Vec<(i32, i32)> {
        let Some(hero) = &world.hero else {
            return Vec::new();
        };
        if !profile.collect.stay_away_from_enemies {
            return Vec::new();
        }
        (world.ships.values())
            .filter(|s| s.kind(hero.faction) == ShipKind::Enemy)
            .filter(|s| {
                s.laser_target.is_some() || self.marked.get(&s.user_id).is_some_and(|&t| now < t)
            })
            .map(|s| s.motion.at(now))
            .collect()
    }

    /// The danger avoided: the nearest dangerous enemy within 1500 (kept while within 1600) is kept
    /// 1700 away, sliding round it once there; `true` while it does, the tick going to that.
    fn keep_away(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        if !profile.collect.stay_away_from_enemies {
            self.avoiding = None;
            return false;
        }
        let here = hero.motion.at(now);
        let remember = secs(profile.running.remember_enemies_s);
        // Who fires now is remembered as dangerous.
        for ship in world.ships.values() {
            if ship.kind(hero.faction) == ShipKind::Enemy && ship.laser_target.is_some() {
                self.marked.insert(ship.user_id, now + remember);
            }
        }
        self.marked.retain(|_, &mut until| now < until);
        let danger = |s: &&Ship| {
            s.kind(hero.faction) == ShipKind::Enemy
                && (s.laser_target.is_some() || self.marked.contains_key(&s.user_id))
        };
        let kept = (self.avoiding)
            .and_then(|id| world.ships.get(&id))
            .filter(|s| danger(s) && distance(here, s.motion.at(now)) <= KEEP_AVOIDING);
        let enemy = kept.or_else(|| {
            (world.ships.values())
                .filter(|s| danger(s) && distance(here, s.motion.at(now)) < DANGER)
                .nearest(here, |s| s.motion.at(now))
        });
        let Some(enemy) = enemy else {
            self.avoiding = None;
            return false;
        };
        if self.avoiding != Some(enemy.user_id) {
            tracing::info!("collect: avoiding {}", enemy.name);
        }
        self.avoiding = Some(enemy.user_id);
        let (ex, ey) = enemy.motion.at(now);
        let away = |angle: f64| {
            (
                ex - (angle.cos() * FLEE) as i32,
                ey - (angle.sin() * FLEE) as i32,
            )
        };
        let mut angle = f64::from(ey - here.1).atan2(f64::from(ex - here.0));
        let slack = f64::from(hero.speed) - distance(here, away(angle));
        if slack > 0.0 {
            angle += slack / 3000.0;
        }
        orders.move_to = Some(away(angle));
        true
    }

    /// Goes for `target`: flies to within 25 of it, or of the edge of what it flies around that it
    /// lies in, and asks from there, then waits the box's wait; asked for, it waits for the
    /// server's answer until the lock lapses. Flying to it 15 s without closing 50 on it, it gives
    /// it up.
    pub fn collect(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        target: &Entity,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        self.current = Some(target.hash.clone());
        let at = (target.x, target.y);
        let far = distance(hero.motion.at(now), at);
        let depth = pathfinder::closest_distance(areas, at, world.size());
        if far > ON_BOX + depth {
            orders.move_to = Some(at);
            self.approach(target, far, now);
            return;
        }
        self.approach = None;
        if now < target.collected_until {
            return;
        }
        // Closer than at the last attempt by more than 25: its retries back.
        let last = self.last_attempt.insert(target.hash.clone(), far);
        if let Some(last) = last
            && target.retries > 0
            && last - far > ON_BOX
        {
            tracing::info!(
                "collect: retry budget back for {}, closed from {}u to {}u since the last attempt",
                target.detail,
                last as i32,
                far as i32
            );
            orders.forget_retries = Some(target.hash.clone());
        }
        orders.collect = Some(target.hash.clone());
        let wait = (self.box_row(profile, &target.detail))
            .map(|b| Ms::from(b.wait_ms))
            .filter(|&w| w > 0)
            .unwrap_or(DEFAULT_WAIT);
        let jitter = self.rng.below(2 * WAIT_JITTER as i32) as Ms;
        self.waiting_until = now + (wait + jitter).saturating_sub(WAIT_JITTER).max(MIN_WAIT);
    }

    /// Flying to `target`, `far` from it: 15 s without closing 50 on it, it's given up, left while
    /// it's on the map.
    fn approach(&mut self, target: &Entity, far: f64, now: Ms) {
        let fresh = Approach {
            hash: target.hash.clone(),
            best: far,
            progress_at: now,
            seen_at: now,
        };
        let a = match &mut self.approach {
            Some(a) if a.hash == target.hash && now <= a.seen_at + 1000 => a,
            slot => {
                *slot = Some(fresh);
                return;
            }
        };
        a.seen_at = now;
        if far < a.best - APPROACH_PROGRESS {
            a.best = far;
            a.progress_at = now;
        } else if now > a.progress_at + APPROACH_STALL {
            tracing::warn!(
                "collect: giving up on {}: no progress for {} s while approaching ({}u out)",
                target.detail,
                (now - a.progress_at) / 1000,
                far as i32
            );
            self.abandoned.insert(target.hash.clone());
            self.approach = None;
            self.current = None;
        }
    }
}

/// The boxes it may go for: wanted, with its retries, cargo refusals and memory, never a type it
/// skips; then, unless a gate's sweep takes `any_box`, only in the preferred zones with "Only kill
/// in preferred zones", none in an avoided, no-access or radiation zone, none near `danger`, only
/// one the hero can get within 200 of, around what it flies around, and none another player gets to
/// first.
pub(crate) fn collectable<'w>(
    world: &'w World,
    profile: &Profile,
    areas: &[Area],
    rows: &dyn Fn(&str) -> Option<BoxSettings>,
    now: Ms,
    any_box: bool,
    danger: &[(i32, i32)],
) -> Vec<&'w Entity> {
    let Some(hero) = world.hero.as_ref() else {
        return Vec::new();
    };
    let settings = &profile.collect;
    let here = hero.motion.at(now);
    let zones = pathfinder::zones(world);
    let size = world.size();
    let preferred = (world.map_id)
        .and_then(|m| profile.preferred.get(&m))
        .filter(|z| !z.is_empty());
    let avoided = world.map_id.and_then(|m| profile.avoided.get(&m));
    let can_collect = |e: &&Entity| {
        let at = (e.x, e.y);
        let wanted = rows(&e.detail).is_some_and(|b| b.collect);
        let sweep = any_box && e.kind == "box";
        let basics = (e.kind == "box" || e.kind == "ore")
            && now >= e.collected_until
            && !given_up(world, profile, e)
            && !SKIP_TYPES.contains(&e.detail.as_str())
            && (wanted || sweep)
            && (e.in_sight || settings.remember_out_of_view);
        if !basics {
            return false;
        }
        if sweep {
            return true;
        }
        let ours = distance(here, at);
        let point = (f64::from(at.0), f64::from(at.1));
        (!profile.roaming.only_kill_preferred || preferred.is_none_or(|z| z.contains(at, size)))
            && !avoided.is_some_and(|z| z.contains(at, size))
            && !zones.iter().any(|z| z.contains(point))
            && !danger.iter().any(|&d| distance(d, at) < DANGER)
            && !avoid_npcs::near_avoided(world, profile, at)
            && pathfinder::closest_distance(areas, at, size) <= REACHABLE
            && !(settings.ignore_contested && contested(world, at, ours, hero.speed, now))
    };
    world.entities.values().filter(can_collect).collect()
}

/// A box no longer worth going for, even the one it's on: asked for more than the retries allow,
/// refused at this much cargo, or one that needs room in a full cargo.
pub(crate) fn given_up(world: &World, profile: &Profile, e: &Entity) -> bool {
    let Some(hero) = world.hero.as_ref() else {
        return true;
    };
    let needs_cargo = e.kind == "ore" || e.detail == "FROM_SHIP" || e.detail == "PROSPEROUS_CARGO";
    let full = hero.cargo_max > 0 && hero.cargo >= hero.cargo_max;
    (needs_cargo && full)
        || e.retries > profile.collect.max_retries
        || (e.refused_at_cargo > 0 && hero.cargo >= e.refused_at_cargo)
}

/// The sweep's route: an order through `points` from `start`, nearest first, then shortened by
/// 2-opt (at most 50 passes), the end left free.
fn plan(start: (i32, i32), points: &[(i32, i32)]) -> Vec<usize> {
    let n = points.len();
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut at = start;
    for _ in 0..n {
        let next = (0..n)
            .filter(|i| !order.contains(i))
            .nearest(at, |&a| points[a]);
        let Some(next) = next else { break };
        order.push(next);
        at = points[next];
    }
    for _ in 0..50 {
        let mut improved = false;
        for i in 0..n.saturating_sub(1) {
            for j in i + 1..n {
                let a = if i == 0 { start } else { points[order[i - 1]] };
                let (b, c) = (points[order[i]], points[order[j]]);
                let d = (j + 1 < n).then(|| points[order[j + 1]]);
                let before = distance(a, b) + d.map_or(0.0, |d| distance(c, d));
                let after = distance(a, c) + d.map_or(0.0, |d| distance(b, d));
                if after < before - 1e-6 {
                    order[i..=j].reverse();
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
    order
}

impl Module for Collect {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let areas = pathfinder::obstacles(world, profile);
        self.step(world, profile, &areas, true, now, orders);
    }
}

/// Another box is better: the current box is over 100 away and the other over 150 nearer.
fn better(here: (i32, i32), current: &Entity, other: &Entity) -> bool {
    let current = distance(here, (current.x, current.y));
    current > 100.0 && current - 150.0 > distance(here, (other.x, other.y))
}

/// A box out of sight this long is worth 1/e of one in sight: in a contested field it's soon taken.
const STALE: f64 = 10_000.0;
/// Players are taken to fly this fast.
const RIVAL_SPEED: f64 = 500.0;
/// Another wanted box this near adds to a box's worth, less the farther.
const CLUSTER: f64 = 600.0;
/// The current box is kept while worth this much of the best.
const KEEP_SHARE: f64 = 0.8;

/// How much a box is worth going for now: the chance it's still there and ours, with a bonus for
/// wanted ones near it, over the seconds to get onto it (a quarter of a second on it). A box out of
/// sight fades with how long it's been ([`STALE`]); one a player flies to and gets to first is
/// worth a tenth, and one a player gets to in well under our time 0.6.
fn value(
    world: &World,
    here: (i32, i32),
    speed: f64,
    e: &Entity,
    boxes: &[&Entity],
    now: Ms,
) -> f64 {
    let at = (e.x, e.y);
    let fresh = |e: &Entity| {
        e.unseen_since
            .map_or(1.0, |t| (-(now.saturating_sub(t) as f64) / STALE).exp())
    };
    let ours = distance(here, at) / speed.max(1.0) + 0.25;
    let hero = world.hero_id();
    let mut chance = fresh(e);
    for ship in (world.ships.values()).filter(|s| !s.npc && Some(s.user_id) != hero) {
        let theirs = distance(ship.motion.at(now), at) / RIVAL_SPEED;
        let heading = ship.motion.moving(now) && distance(ship.motion.to, at) < 150.0;
        if heading && theirs < ours {
            chance *= 0.1;
        } else if theirs < 0.6 * ours {
            chance *= 0.6;
        }
    }
    let cluster: f64 = (boxes.iter())
        .filter(|o| o.hash != e.hash)
        .map(|o| (distance((o.x, o.y), at), o))
        .filter(|(d, _)| *d < CLUSTER)
        .map(|(d, o)| fresh(o) * (-d / 300.0).exp())
        .sum();
    chance * (1.0 + 0.5 * cluster) / ours
}

/// Another player gets there first: one (not an NPC) flying to within 100 of the box, who at 400 a
/// second gets there before us at half our speed.
fn contested(world: &World, at: (i32, i32), ours: f64, speed: i32, now: Ms) -> bool {
    let our_time = if speed > 0 {
        ours / f64::from(speed) * 2.0
    } else {
        9999.0
    };
    let hero = world.hero_id();
    world.ships.values().any(|ship| {
        !ship.npc
            && Some(ship.user_id) != hero
            && ship.motion.moving(now)
            && distance(ship.motion.to, at) < 100.0
            && distance(ship.motion.at(now), at) / 400.0 < our_time
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::bot::step;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        AddBoxCommand, Message, RemoveCollectableCommand, ShipInitializationCommand,
    };

    #[test]
    fn the_bundled_table_seeds_a_box_rows_wait() {
        assert_eq!(unseeded_wait("PIRATE_BOOTY", 0), Some(5500));
        assert_eq!(unseeded_wait("Palladium", 0), Some(750));
        // A type the table doesn't know, or a row already set: nothing to seed.
        assert_eq!(unseeded_wait("BONUS_BOX", 0), None);
        assert_eq!(unseeded_wait("PIRATE_BOOTY", 1000), None);
    }

    fn add_box(world: &mut World, hash: &str, kind: &str, x: i32, now: Ms) {
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: hash.into(),
                boxType: kind.into(),
                x,
                y: 0,
            }),
            now,
        );
    }

    /// Steps `module` until the hero has arrived, from `now`; gives back the arrival time.
    fn fly(module: &mut dyn Module, world: &mut World, profile: &Profile, now: Ms) -> Ms {
        step(module, world, profile, now);
        let motion = &world.hero.as_ref().unwrap().motion;
        motion.start + motion.duration
    }

    #[test]
    fn the_box_it_is_on_is_left_for_another_once_its_retries_are_spent() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "on", "BONUS_BOX", 1000, 0);
        add_box(&mut world, "near", "BONUS_BOX", 1300, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        collect.current = Some("on".into());
        let found = |collect: &Collect, world: &World| {
            collect
                .find(world, &profile, &pathfinder::obstacles(world, &profile), 0)
                .map(|e| e.hash.clone())
        };
        assert_eq!(found(&collect, &world).as_deref(), Some("on"));
        world.entities.get_mut("on").unwrap().retries = profile.collect.max_retries + 1;
        assert_eq!(found(&collect, &world).as_deref(), Some("near"));
    }

    #[test]
    fn a_box_just_beyond_the_last_one_is_flown_onto() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "first", "BONUS_BOX", 1500, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        let arrived = fly(&mut collect, &mut world, &profile, 0);
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand { x: 1500, y: 0 }),
            arrived,
        );
        let sent = step(&mut collect, &mut world, &profile, arrived);
        assert!(
            matches!(sent.as_slice(), [Message::CollectBoxRequest(r)] if r.itemHash == "first"),
            "{sent:?}"
        );
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "first".into(),
                collected: true,
            }),
            arrived + 500,
        );
        // The next 40 on, within the way kept to the last: flown onto, not stopped 40 short.
        add_box(&mut world, "next", "BONUS_BOX", 1540, arrived + 500);
        step(&mut collect, &mut world, &profile, arrived + 1000);
        assert_eq!(world.hero.as_ref().unwrap().motion.to, (1540, 0));
    }

    #[test]
    fn any_box_counts_beyond_the_box_table_when_asked() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "b", "MIMESIS_AI_RAIDER_BOX", 1200, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        assert!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0
                )
                .is_none()
        );
        collect.any_box = true;
        assert_eq!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0
                )
                .map(|e| e.hash.as_str()),
            Some("b")
        );
    }

    #[test]
    fn ores_are_harvested_once_ticked_and_wait_for_room_in_the_cargo() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            speed: 500,
            cargoSpace: 10,
            cargoSpaceMax: 100,
            ..Default::default()
        });
        world.apply(
            &Message::AddOreCommand(orbiter_protocol::AddOreCommand {
                hash: "ore".into(),
                x: 1000,
                y: 0,
                oreType: Some(Box::new(orbiter_protocol::OreTypeModule {
                    typeValue: orbiter_protocol::OreType::PROMETIUM,
                })),
            }),
            0,
        );
        assert_eq!(world.entities["ore"].detail, "Prometium");
        let mut profile = Profile::default();
        let mut collect = Collect::new(1);
        // Not ticked in the box table: left.
        assert!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0
                )
                .is_none()
        );
        profile
            .collect
            .boxes
            .entry("Prometium".into())
            .or_default()
            .collect = true;
        let sent = step(&mut collect, &mut world, &profile, 0);
        assert!(
            matches!(sent.as_slice(), [Message::HarvestRequest(h)] if h.itemHash == "ore"),
            "{sent:?}"
        );
        // A full cargo: no room for it.
        world.hero.as_mut().unwrap().cargo = 100;
        assert!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    5000
                )
                .is_none()
        );
    }

    #[test]
    fn staying_away_from_a_firing_enemy_and_its_boxes() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            factionId: 1,
            x: 5000,
            y: 0,
            speed: 300,
            ..Default::default()
        });
        add_box(&mut world, "near", "BONUS_BOX", 5300, 0);
        world.apply(
            &Message::ShipCreateCommand(orbiter_protocol::ShipCreateCommand {
                userId: 9,
                userName: "Foe".into(),
                factionId: 2,
                x: 6000,
                y: 0,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.collect.stay_away_from_enemies = true;
        profile.collect.search_radius = 10_000;
        let mut collect = Collect::new(1);
        // Not firing: no danger, the box is fair game.
        assert!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0
                )
                .is_some()
        );
        // Firing at someone: off to 1700 from it, on our side; its box is left.
        world.apply(
            &Message::AttackLaserRunCommand(orbiter_protocol::AttackLaserRunCommand {
                attackerId: 9,
                targetId: 3,
                ..Default::default()
            }),
            0,
        );
        let mut orders = Orders::default();
        collect.step(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            true,
            0,
            &mut orders,
        );
        assert_eq!(orders.move_to, Some((4300, 0)));
        assert!(
            collect
                .find(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0
                )
                .is_none()
        );
    }

    #[test]
    fn auto_cloak_uses_the_cloak_cpu_while_visible_every_30_s() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        world.menu.insert(
            "equipment_extra_cpu_cl04k-m".into(),
            crate::game::world::MenuItem {
                available: true,
                count: 3,
                ..Default::default()
            },
        );
        let mut profile = Profile::default();
        let mut collect = Collect::new(1);
        let mut cloaks = |world: &World, profile: &Profile, now| {
            let mut orders = Orders::default();
            collect.step(
                world,
                profile,
                &pathfinder::obstacles(world, profile),
                true,
                now,
                &mut orders,
            );
            orders.use_items == ["equipment_extra_cpu_cl04k-m"]
        };
        assert!(!cloaks(&world, &profile, 0));
        profile.collect.auto_cloak = true;
        assert!(cloaks(&world, &profile, 0));
        assert!(!cloaks(&world, &profile, 10_000));
        // Seen again after 30 s: once more; cloaked, not.
        assert!(cloaks(&world, &profile, 30_000));
        world.apply(
            &Message::MapEventCloakStateCommand(orbiter_protocol::MapEventCloakStateCommand {
                shipId: 7,
                visible: false,
            }),
            60_000,
        );
        assert!(!cloaks(&world, &profile, 60_000));
    }

    #[test]
    fn a_planned_route_beats_nearest_first() {
        // Nearest first goes 100, -150, 400 (900); the plan -150, 100, 400 (700).
        let points = [(100, 0), (-150, 0), (400, 0)];
        assert_eq!(plan((0, 0), &points), vec![1, 0, 2]);
        assert!(plan((0, 0), &[]).is_empty());

        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            speed: 500,
            ..Default::default()
        });
        for (hash, x) in [("a", 1100), ("b", 850), ("c", 1400)] {
            add_box(&mut world, hash, "BONUS_BOX", x, 0);
        }
        let mut profile = Profile::default();
        profile.collect.order = BoxOrder::Route;
        let mut collect = Collect::new(1);
        fly(&mut collect, &mut world, &profile, 0);
        assert_eq!(world.hero.as_ref().unwrap().motion.to, (850, 0));
        assert_eq!(collect.route, ["b", "a", "c"]);
        // A box gone drops off; a new one plans again.
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "a".into(),
                collected: true,
            }),
            0,
        );
        collect.on_route(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            0,
        );
        assert_eq!(collect.route, ["b", "c"]);
        add_box(&mut world, "d", "BONUS_BOX", 900, 0);
        collect.on_route(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            0,
        );
        assert_eq!(collect.route, ["d", "b", "c"]);
    }

    #[test]
    fn collects_the_nearest_wanted_box_as_the_client_does() {
        let mut world = with_hero(ShipInitializationCommand {
            speed: 500,
            ..Default::default()
        });
        // A booty box is nearer, but only bonus boxes are wanted.
        add_box(&mut world, "booty", "ASTRAL_BOOTY_BOX", 100, 0);
        add_box(&mut world, "bonus", "BONUS_BOX", 300, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);

        let arrival = fly(&mut collect, &mut world, &profile, 0);
        assert_eq!(world.hero.as_ref().unwrap().motion.to, (300, 0));
        let sent = step(&mut collect, &mut world, &profile, arrival);
        let [Message::CollectBoxRequest(request)] = sent.as_slice() else {
            panic!("not one collect: {sent:?}");
        };
        assert_eq!(
            (request.itemHash.as_str(), request.boxX, request.boxY),
            ("bonus", 300, 0)
        );
        // On the box: posX is its x; posY the 2D depth, 0, bumped as -0 + 300 + 0 is a multiple
        // of 3; boxY is the box's y turned round.
        assert_eq!((request.posX, request.posY), (300, 1));

        // Waiting for the server; then asked again while its retries are no more than the maximum,
        // so four times, and on to patrolling.
        assert!(step(&mut collect, &mut world, &profile, arrival + 100).is_empty());
        let (mut asked, mut moved) = (1, false);
        for t in 1..10 {
            let now = arrival + t * crate::game::world::COLLECT_LOCK;
            for message in step(&mut collect, &mut world, &profile, now) {
                match message {
                    Message::CollectBoxRequest(_) => asked += 1,
                    Message::MoveRequest(_) => moved = true,
                    _ => {}
                }
            }
        }
        assert_eq!((asked, moved), (4, true));
    }

    #[test]
    fn a_box_is_asked_for_once_the_ship_is_on_it() {
        let mut world = with_hero(ShipInitializationCommand {
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "bonus", "BONUS_BOX", 60, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        let sent = step(&mut collect, &mut world, &profile, 0);
        assert!(
            matches!(sent.as_slice(), [Message::MoveRequest(_)]),
            "{sent:?}"
        );
        let motion = &world.hero.as_ref().unwrap().motion;
        let arrival = motion.start + motion.duration;
        let sent = step(&mut collect, &mut world, &profile, arrival);
        assert!(
            matches!(sent.as_slice(), [Message::CollectBoxRequest(_)]),
            "{sent:?}"
        );
    }

    #[test]
    fn priority_contested_boxes_and_waiting() {
        use crate::api::BoxSettings;
        use orbiter_protocol::ShipCreateCommand;
        let mut world = with_hero(ShipInitializationCommand {
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "near", "BONUS_BOX", 200, 0);
        add_box(&mut world, "first", "PIRATE_BOOTY", 500, 0);
        let mut profile = Profile::default();
        let row = |collect, priority, wait_ms| BoxSettings {
            collect,
            priority,
            wait_ms,
        };
        profile
            .collect
            .boxes
            .insert("PIRATE_BOOTY".into(), row(true, -1, 5000));
        let target = |world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            Collect::new(1).tick(world, profile, 0, &mut orders);
            orders.move_to
        };
        // A lower priority first, though farther.
        assert_eq!(target(&world, &profile), Some((500, 0)));

        // A player flying right to it, there sooner than half our time: contested, so left for
        // the next one. (An NPC there, or a player standing by it, wouldn't be.)
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                x: 520,
                y: 0,
                ..Default::default()
            },
        );
        assert_eq!(target(&world, &profile), Some((500, 0)));
        world.apply(
            &Message::MoveCommand(orbiter_protocol::MoveCommand {
                userId: 9,
                x: 500,
                y: 0,
                timeToTarget: 40,
            }),
            0,
        );
        assert_eq!(target(&world, &profile), Some((200, 0)));
        profile.collect.ignore_contested = false;
        assert_eq!(target(&world, &profile), Some((500, 0)));

        // At it, it stays the box's wait, give or take 125 ms, before asking again.
        let mut collect = Collect::new(1);
        let arrival = fly(&mut collect, &mut world, &profile, 0);
        assert_eq!(step(&mut collect, &mut world, &profile, arrival).len(), 1);
        assert!(step(&mut collect, &mut world, &profile, arrival + 4800).is_empty());
        assert_eq!(
            step(&mut collect, &mut world, &profile, arrival + 5200).len(),
            1
        );
    }

    #[test]
    fn asks_for_a_box_within_25_and_flies_onto_one_further() {
        for (x, asks) in [(20, true), (30, false)] {
            let mut world = with_hero(ShipInitializationCommand {
                speed: 500,
                ..Default::default()
            });
            add_box(&mut world, "bonus", "BONUS_BOX", x, 0);
            let sent = step(&mut Collect::new(1), &mut world, &Profile::default(), 0);
            let asked = sent
                .iter()
                .any(|m| matches!(m, Message::CollectBoxRequest(_)));
            assert_eq!(asked, asks, "{x}: {sent:?}");
        }
    }

    #[test]
    fn asks_from_where_the_hero_is_unless_on_the_box() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 2000,
            ..Default::default()
        });
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "box".into(),
                boxType: "BONUS_BOX".into(),
                x: 1050,
                y: 2010,
            }),
            0,
        );
        let request = collect_request(&world, "box", 0).unwrap();
        // -2010 + 1000 + 0 = -1010, not a multiple of 3: posY stays 0.
        assert_eq!(
            (request.boxX, request.boxY, request.posX, request.posY),
            (1050, -2010, 1000, 0)
        );
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand { x: 1040, y: 2000 }),
            0,
        );
        let request = collect_request(&world, "box", 0).unwrap();
        // Within 25: on it, so posX is the box's; -2010 + 1050 = -960, a multiple of 3.
        assert_eq!((request.posX, request.posY), (1050, 1));
    }

    #[test]
    fn flies_back_for_a_box_out_of_sight() {
        let mut world = with_hero(ShipInitializationCommand {
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "bonus", "BONUS_BOX", 700, 0);
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "bonus".into(),
                collected: false,
            }),
            0,
        );
        let mut profile = Profile::default();
        let mut collect = Collect::new(1);
        step(&mut collect, &mut world, &profile, 0);
        assert_eq!(world.hero.as_ref().unwrap().motion.to, (700, 0));

        // Unless told not to.
        profile.collect.remember_out_of_view = false;
        let mut orders = Orders::default();
        Collect::new(1).tick(&world, &profile, 0, &mut orders);
        assert_eq!(orders.move_to, None, "flying, the patrol waits to arrive");
        let mut orders = Orders::default();
        let arrived = World {
            hero: world.hero.clone().map(|mut h| {
                h.motion = crate::game::world::Motion::still(0, 0);
                h
            }),
            ..world.clone()
        };
        Collect::new(1).tick(&arrived, &profile, 0, &mut orders);
        assert_ne!(orders.move_to, Some((700, 0)));
    }

    #[test]
    fn leaves_boxes_in_avoided_zones() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 7,
            speed: 500,
            ..Default::default()
        });
        add_box(&mut world, "inside", "BONUS_BOX", 600, 0);
        let mut profile = Profile::default();
        let target = |world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            Collect::new(1).tick(world, profile, 0, &mut orders);
            orders.move_to
        };
        assert_eq!(target(&world, &profile), Some((600, 0)));
        // A zone around the box, a few cells wide: out of reach, so left (patrolling instead).
        let mut avoided = crate::api::ZoneGrid::new(30);
        avoided.paint((0, 0), (2, 2), true);
        profile.avoided.insert(7, avoided);
        assert_ne!(target(&world, &profile), Some((600, 0)));
    }

    /// The hero at 0/0 at speed 500.
    fn hero_at_origin() -> World {
        with_hero(ShipInitializationCommand {
            userId: 7,
            mapId: 7,
            speed: 500,
            ..Default::default()
        })
    }

    fn found(collect: &Collect, world: &World, profile: &Profile, now: Ms) -> Option<String> {
        collect
            .find(world, profile, &pathfinder::obstacles(world, profile), now)
            .map(|e| e.hash.clone())
    }

    #[test]
    fn a_box_beyond_the_search_radius_is_still_gone_for_the_radius_only_ordering() {
        let mut world = hero_at_origin();
        add_box(&mut world, "far", "BONUS_BOX", 5000, 0);
        let mut profile = Profile::default();
        profile.collect.search_radius = 800;
        let collect = Collect::new(1);
        assert_eq!(found(&collect, &world, &profile, 0).as_deref(), Some("far"));
        // Within the radius first, though of a later priority.
        add_box(&mut world, "near", "PIRATE_BOOTY", 600, 0);
        profile.collect.boxes.insert(
            "PIRATE_BOOTY".into(),
            crate::api::BoxSettings {
                collect: true,
                priority: 9,
                wait_ms: 0,
            },
        );
        let best = |radius| {
            collect
                .best(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    0,
                    radius,
                )
                .map(|e| e.hash.clone())
        };
        assert_eq!(best(800.0).as_deref(), Some("near"));
        assert_eq!(best(f64::INFINITY).as_deref(), Some("far"));
    }

    /// A box 50 from a mine's centre lies 150 deep in it: asked for from 175 (25 beyond the
    /// mine's edge), where the hero can get.
    #[test]
    fn a_box_inside_a_mine_is_asked_for_from_the_mine_s_edge() {
        let mut world = hero_at_origin();
        world.apply(
            &Message::AddMineCommand(orbiter_protocol::AddMineCommand {
                hash: "m".into(),
                x: 1050,
                y: 0,
                ..Default::default()
            }),
            0,
        );
        add_box(&mut world, "b", "BONUS_BOX", 1000, 0);
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand { x: 830, y: 0 }),
            0,
        );
        let profile = Profile::default();
        let sent = step(&mut Collect::new(1), &mut world, &profile, 0);
        assert!(
            matches!(sent.as_slice(), [Message::CollectBoxRequest(_)]),
            "{sent:?}"
        );
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand { x: 820, y: 0 }),
            0,
        );
        let mut orders = Orders::default();
        Collect::new(1).tick(&world, &profile, 2000, &mut orders);
        assert_eq!((orders.collect, orders.move_to), (None, Some((1000, 0))));
    }

    #[test]
    fn a_box_it_gets_no_nearer_to_for_15_s_is_given_up_while_it_is_there() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 600, 0);
        add_box(&mut world, "c", "BONUS_BOX", 1500, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        // The hero never moves (the orders aren't carried out).
        for now in (0..=15_000).step_by(500) {
            let mut orders = Orders::default();
            collect.step(
                &world,
                &profile,
                &pathfinder::obstacles(&world, &profile),
                false,
                now,
                &mut orders,
            );
            assert_eq!(orders.move_to, Some((600, 0)), "{now}");
        }
        let mut orders = Orders::default();
        collect.step(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            false,
            15_500,
            &mut orders,
        );
        assert_eq!(
            found(&collect, &world, &profile, 15_500).as_deref(),
            Some("c")
        );
        // Gone and back: fair game again.
        world.entities.remove("b");
        collect.step(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            false,
            16_000,
            &mut Orders::default(),
        );
        add_box(&mut world, "b", "BONUS_BOX", 600, 0);
        assert_eq!(
            found(&collect, &world, &profile, 16_000).as_deref(),
            Some("b")
        );
    }

    #[test]
    fn its_retries_come_back_once_the_hero_got_25_nearer_than_at_the_last_attempt() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 10, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        world.entities.get_mut("b").unwrap().retries = 2;
        collect.last_attempt.insert("b".into(), 30.0);
        let mut orders = Orders::default();
        collect.step(
            &world,
            &profile,
            &pathfinder::obstacles(&world, &profile),
            false,
            0,
            &mut orders,
        );
        assert_eq!(orders.forget_retries, None, "20 nearer");
        collect.last_attempt.insert("b".into(), 40.0);
        step(&mut collect, &mut world, &profile, 10_000);
        assert_eq!(
            world.entities["b"].retries, 1,
            "back to none, then this attempt"
        );
    }

    #[test]
    fn asked_for_it_waits_for_the_server_until_the_lock_lapses() {
        let mut world = hero_at_origin();
        add_box(&mut world, "on", "BONUS_BOX", 10, 0);
        add_box(&mut world, "other", "BONUS_BOX", 400, 0);
        let profile = Profile::default();
        let mut collect = Collect::new(1);
        assert_eq!(step(&mut collect, &mut world, &profile, 0).len(), 1);
        // Its wait over, no answer yet: it stays, neither flying off nor asking again.
        assert!(step(&mut collect, &mut world, &profile, 1000).is_empty());
        assert_eq!(collect.current.as_deref(), Some("on"));
        // The lock lapsed: asked again.
        let sent = step(&mut collect, &mut world, &profile, 1500);
        assert!(
            matches!(sent.as_slice(), [Message::CollectBoxRequest(r)] if r.itemHash == "on"),
            "{sent:?}"
        );
    }

    #[test]
    fn the_wait_is_the_box_s_or_250_give_or_take_125_and_at_least_100() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 0, 0);
        let mut profile = Profile::default();
        for (wait_ms, low, high) in [(0, 125, 375), (5000, 4875, 5125), (50, 100, 175)] {
            profile.collect.boxes.get_mut("BONUS_BOX").unwrap().wait_ms = wait_ms;
            for seed in 1..40 {
                let mut collect = Collect::new(seed);
                let mut orders = Orders::default();
                collect.step(
                    &world,
                    &profile,
                    &pathfinder::obstacles(&world, &profile),
                    false,
                    0,
                    &mut orders,
                );
                assert!(orders.collect.is_some());
                let wait = collect.waiting_until;
                assert!((low..=high).contains(&wait), "{wait_ms}: {wait}");
            }
        }
    }

    #[test]
    fn contested_by_a_player_flying_to_within_100_of_it() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 1000, 0);
        world.apply(
            &Message::ShipCreateCommand(orbiter_protocol::ShipCreateCommand {
                userId: 9,
                x: 1300,
                y: 0,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.collect.search_radius = 10_000;
        let collect = Collect::new(1);
        let fly_to = |world: &mut World, x| {
            world.apply(
                &Message::MoveCommand(orbiter_protocol::MoveCommand {
                    userId: 9,
                    x,
                    y: 0,
                    timeToTarget: 5000,
                }),
                0,
            );
        };
        // To 80 off it, 300 away (0.75 s at 400) against our 4 s: contested.
        fly_to(&mut world, 1080);
        assert!(found(&collect, &world, &profile, 0).is_none());
        // To 120 off it: not.
        fly_to(&mut world, 1120);
        assert!(found(&collect, &world, &profile, 0).is_some());
    }

    /// A profile with the Smart box order.
    fn smart() -> Profile {
        let mut profile = Profile::default();
        profile.collect.order = BoxOrder::Smart;
        profile
    }

    fn add_at(world: &mut World, hash: &str, x: i32, y: i32) {
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: hash.into(),
                boxType: "BONUS_BOX".into(),
                x,
                y,
            }),
            0,
        );
    }

    #[test]
    fn a_box_long_out_of_sight_loses_to_a_farther_one_in_sight() {
        let mut world = hero_at_origin();
        add_at(&mut world, "remembered", 300, 0);
        add_at(&mut world, "seen", 0, 700);
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "remembered".into(),
                collected: false,
            }),
            0,
        );
        let profile = smart();
        let collect = Collect::new(1);
        // Just out of sight, it's still the one.
        assert_eq!(
            found(&collect, &world, &profile, 0).as_deref(),
            Some("remembered")
        );
        // 20 s on, it's most likely taken.
        assert_eq!(
            found(&collect, &world, &profile, 20_000).as_deref(),
            Some("seen")
        );
        // Back in sight: fresh again.
        add_at(&mut world, "remembered", 300, 0);
        assert_eq!(
            found(&collect, &world, &profile, 20_000).as_deref(),
            Some("remembered")
        );
    }

    #[test]
    fn a_box_among_others_beats_a_lone_one_a_little_nearer() {
        let mut world = hero_at_origin();
        add_at(&mut world, "lone", 400, 0);
        for (hash, x, y) in [("a", 0, 450), ("b", 0, 480), ("c", 30, 470)] {
            add_at(&mut world, hash, x, y);
        }
        let found = found(&Collect::new(1), &world, &smart(), 0);
        assert_eq!(found.as_deref(), Some("a"));
    }

    #[test]
    fn a_box_a_player_gets_to_well_before_us_is_worth_less() {
        let mut world = hero_at_origin();
        add_at(&mut world, "theirs", 500, 0);
        add_at(&mut world, "ours", 0, 600);
        let mut profile = smart();
        // A player standing by it, not flying to it: not contested, but there long before us.
        spawn(
            &mut world,
            orbiter_protocol::ShipCreateCommand {
                userId: 9,
                x: 520,
                y: 0,
                ..Default::default()
            },
        );
        profile.collect.ignore_contested = false;
        assert_eq!(
            found(&Collect::new(1), &world, &profile, 0).as_deref(),
            Some("ours")
        );
    }

    #[test]
    fn the_box_it_is_after_is_kept_unless_another_is_clearly_worth_more() {
        let mut world = hero_at_origin();
        add_at(&mut world, "current", 600, 0);
        add_at(&mut world, "slightly", 0, 500);
        let profile = smart();
        let mut collect = Collect::new(1);
        collect.current = Some("current".into());
        assert_eq!(
            found(&collect, &world, &profile, 0).as_deref(),
            Some("current")
        );
        add_at(&mut world, "much", 0, 200);
        assert_eq!(
            found(&collect, &world, &profile, 0).as_deref(),
            Some("much")
        );
    }

    #[test]
    fn only_in_the_preferred_zones_with_only_kill_in_preferred_zones() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 600, 0);
        let mut profile = Profile::default();
        let mut preferred = crate::api::ZoneGrid::new(30);
        preferred.paint((20, 20), (22, 22), true);
        profile.preferred.insert(7, preferred);
        let collect = Collect::new(1);
        assert!(found(&collect, &world, &profile, 0).is_some());
        profile.roaming.only_kill_preferred = true;
        assert!(found(&collect, &world, &profile, 0).is_none());
    }

    #[test]
    fn never_in_a_radiation_or_no_access_zone_however_shallow() {
        let mut world = hero_at_origin();
        add_box(&mut world, "b", "BONUS_BOX", 600, 0);
        let profile = Profile::default();
        let collect = Collect::new(1);
        assert!(found(&collect, &world, &profile, 0).is_some());
        world.zones.insert(
            "z".into(),
            crate::game::world::Zone {
                kind: "radiation".into(),
                shape: crate::api::ZoneShape::Circle {
                    x: 650,
                    y: 0,
                    radius: 60,
                },
                active: true,
                inverted: false,
            },
        );
        assert!(found(&collect, &world, &profile, 0).is_none());
    }

    #[test]
    fn some_types_are_never_collected_and_a_gate_s_sweep_takes_any_box_anywhere() {
        let mut world = hero_at_origin();
        add_box(&mut world, "red", "BONUS_BOX_RED", 600, 0);
        let mut profile = Profile::default();
        profile
            .collect
            .boxes
            .entry("BONUS_BOX_RED".into())
            .or_default()
            .collect = true;
        let mut collect = Collect::new(1);
        assert!(found(&collect, &world, &profile, 0).is_none());
        collect.any_box = true;
        assert!(
            found(&collect, &world, &profile, 0).is_none(),
            "skipped all the same"
        );

        add_box(&mut world, "loot", "BONUS_BOX", 700, 0);
        let mut avoided = crate::api::ZoneGrid::new(30);
        avoided.paint((0, 0), (29, 29), true);
        profile.avoided.insert(7, avoided);
        assert_eq!(
            found(&collect, &world, &profile, 0).as_deref(),
            Some("loot")
        );
        collect.any_box = false;
        assert!(found(&collect, &world, &profile, 0).is_none());
    }
}
