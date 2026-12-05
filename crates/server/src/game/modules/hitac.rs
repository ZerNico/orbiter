//! Hitac Assault: Kill & Collect after the Hitac mothership. Its spawns the server announces
//! (`msg_npc_spawned_map`) are chased while its stay on that map lasts, and its next map on the
//! route is foreseen; the escorts die first, the mothership once none is left and its shield is
//! down; Hitac boxes left behind are come back for within the hour. Between spawns it waits by the
//! nearest gate (or farms, if so set). The names, the route and the stay times are guesses. Pure,
//! like every module.

use std::collections::{BTreeMap, VecDeque};

use super::KillCollect;
use super::collect::collectable;
use super::npc_killer::npc_key;
use crate::api::{BoxSettings, NpcFlag, NpcRow, Profile};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{distance, point};
use crate::game::pathfinder::{Area, obstacles};
use crate::game::rng::Rng;
use crate::game::world::effect::INVINCIBILITY;
use crate::game::world::{Ms, Ship, World, map_name, map_named, secs, since_for};

/// One map of the route and its company (0 none).
struct Stop {
    map: u32,
    faction: i32,
}

/// The X-3 and X-4 maps, and 4-1 to 4-3, each a ring the Hitac hops round.
const LOWER: [Stop; 6] = [
    Stop { map: 3, faction: 1 },
    Stop { map: 4, faction: 1 },
    Stop { map: 7, faction: 2 },
    Stop { map: 8, faction: 2 },
    Stop {
        map: 11,
        faction: 3,
    },
    Stop {
        map: 12,
        faction: 3,
    },
];
const PVP: [Stop; 3] = [
    Stop {
        map: 13,
        faction: 1,
    },
    Stop {
        map: 14,
        faction: 2,
    },
    Stop {
        map: 15,
        faction: 3,
    },
];
/// How long the Hitac stays on a map.
const DWELL: Ms = 600_000;
/// Hitac NPCs are named so; escorts and the event's small ones too.
const HITAC: &str = "Hitac";
const MINION: &str = "Minion";
const UNDERLINGS: [&str; 2] = ["Underling", "Underboss"];
/// Its boxes, collected unless the box table says otherwise, and what they're named.
const BOXES: [&str; 5] = [
    "HITAC",
    "HITAC_MINION",
    "HITAC_EASY",
    "HITAC_MINION_EASY",
    "HITAC_UNDERBOSS",
];
const BOX_PREFIX: &str = "HITAC";
/// The table row of a Hitac the table doesn't have: its radius and priorities.
const SEED_RADIUS: u32 = 600;
const MOTHERSHIP_PRIORITY: i32 = 1;
const ESCORT_PRIORITY: i32 = 0;
/// An escort with no mothership said belongs to the nearest one this near.
const ESCORT_RADIUS: f64 = 1500.0;
/// Idle, a Hitac seen is flown onto beyond this, in the roam config beyond this.
const APPROACH: f64 = 600.0;
const TRAVEL: f64 = 1500.0;
/// Waiting by a gate: a place this near it, a new one this often.
const WAIT_RADIUS: f64 = 400.0;
const DRIFT_EVERY: Ms = 10_000;
/// A sighting of this map not there after this long is dropped.
const SPAWN_WAIT: Ms = 5000;
/// Boxes left on a map are come back for this long.
const BOX_MEMORY: Ms = 3_600_000;

fn stop(map: u32) -> Option<(&'static [Stop], usize)> {
    [&LOWER[..], &PVP[..]]
        .into_iter()
        .find_map(|ring| Some((ring, ring.iter().position(|s| s.map == map)?)))
}

/// The map after `map` on its ring.
fn next_map(map: u32) -> Option<u32> {
    stop(map).map(|(ring, i)| ring[(i + 1) % ring.len()].map)
}

fn is_hitac(name: &str) -> bool {
    name.contains(HITAC)
}

fn is_underling(name: &str) -> bool {
    UNDERLINGS.iter().any(|u| name.contains(u))
}

fn is_minion(name: &str) -> bool {
    is_hitac(name) && name.contains(MINION)
}

fn is_mothership(name: &str) -> bool {
    is_hitac(name) && !name.contains(MINION) && !is_underling(name)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    Announced,
    Predicted,
}

/// Where the Hitac is or will be, until when.
#[derive(Debug, Clone, PartialEq)]
struct Sighting {
    map: u32,
    expires: Ms,
    source: Source,
}

/// A sighting kept: a foreseen one not over an announced one; the map's others replaced, first if
/// asked or the map was first.
fn record(list: &mut VecDeque<Sighting>, map: u32, expires: Ms, source: Source, front: bool) {
    if source == Source::Predicted
        && list
            .iter()
            .any(|s| s.map == map && s.source == Source::Announced)
    {
        return;
    }
    let was_first = list.front().is_some_and(|s| s.map == map);
    list.retain(|s| s.map != map);
    let sighting = Sighting {
        map,
        expires,
        source,
    };
    if front || was_first {
        list.push_front(sighting);
    } else {
        list.push_back(sighting);
    }
}

/// The rows it works with: a Hitac row as the table makes it for an NPC seen (or none) kills, and
/// every Hitac row fights whoever else does. A row the user changed is kept.
fn hitac_row(_: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    let mut row = table.cloned().unwrap_or_default();
    if !seeded(ship) {
        return row;
    }
    let untouched = NpcRow {
        maps: row.maps.clone(),
        ..NpcRow::default()
    };
    if row == untouched {
        row.kill = true;
        row.radius = SEED_RADIUS;
        row.priority = if is_mothership(&ship.name) {
            MOTHERSHIP_PRIORITY
        } else {
            ESCORT_PRIORITY
        };
    }
    for flag in [NpcFlag::IgnoreOwnership, NpcFlag::IgnoreAttacked] {
        if !row.flags.contains(&flag) {
            row.flags.push(flag);
        }
    }
    row
}

/// A Hitac it seeds a row for: not an underling.
fn seeded(ship: &Ship) -> bool {
    ship.npc && is_hitac(&ship.name) && !is_underling(&ship.name)
}

/// The box rows it works with: a Hitac box row as made for a box seen collects.
fn hitac_box(_: &Profile, kind: &str, table: Option<&BoxSettings>) -> Option<BoxSettings> {
    let row = table.copied();
    if !BOXES.contains(&kind) || row.is_some_and(|r| r != BoxSettings::default()) {
        return row;
    }
    Some(BoxSettings {
        collect: true,
        ..BoxSettings::default()
    })
}

/// The table kills it (a Hitac it doesn't have, it does).
fn kills(profile: &Profile, ship: &Ship) -> bool {
    let table = profile.npc_killer.npcs.get(&npc_key(&ship.name));
    if seeded(ship) {
        hitac_row(profile, ship, table).kill
    } else {
        table.is_none_or(|row| row.kill)
    }
}

pub struct Hitac {
    farm: KillCollect,
    sightings: VecDeque<Sighting>,
    /// The last announcement read.
    heard: u64,
    /// The map it was on last tick, and the Hitac boxes there.
    map: Option<u32>,
    boxes_here: usize,
    /// Maps it left boxes on, until when they're come back for, in the order left; the one
    /// it's going back to.
    pending: Vec<(u32, Ms)>,
    returning: Option<u32>,
    /// Waiting for an announced Hitac on this map, since.
    waiting: Option<(u32, Ms)>,
    /// The map to work on, none for the profile's.
    work: Option<u32>,
    /// The mothership fought, and whether it can be hurt now.
    focus: Option<i32>,
    unlocked: bool,
    /// With "Spread Damage Across Escorts": the escort fought now, and whether some escort's
    /// still short of its hits.
    focus_minion: Option<i32>,
    tagging: bool,
    /// Ships destroyed as last seen: the focus gone with one more is killed.
    destroyed: u32,
    /// The gate to wait by and the place by it, when chosen.
    gate: Option<(i32, i32)>,
    drift: Option<((i32, i32), Ms)>,
    station: String,
    status: String,
    rng: Rng,
}

impl Hitac {
    pub fn new(seed: u64) -> Self {
        Self {
            farm: {
                let mut farm = KillCollect::new(seed);
                farm.host(Some(Box::new(hitac_row)), Some(Box::new(hitac_box)));
                farm
            },
            sightings: VecDeque::new(),
            heard: 0,
            map: None,
            boxes_here: 0,
            pending: Vec::new(),
            returning: None,
            waiting: None,
            work: None,
            focus: None,
            unlocked: false,
            focus_minion: None,
            tagging: false,
            destroyed: 0,
            gate: None,
            drift: None,
            station: "starting".into(),
            status: String::new(),
            rng: Rng::new(seed),
        }
    }

    fn grace(profile: &Profile) -> Ms {
        secs(profile.hitac.chase_grace_s)
    }

    /// The announcements since the last read: a Hitac's map until its stay ends, and its next map
    /// after.
    fn hear(&mut self, world: &World, profile: &Profile) {
        let grace = Self::grace(profile);
        let heard = self.heard;
        for spawn in world.npc_spawns.iter().filter(|s| s.seq > heard) {
            self.heard = spawn.seq;
            if !is_hitac(&spawn.npc) || is_underling(&spawn.npc) {
                continue;
            }
            let Some(map) = map_named(&spawn.map) else {
                continue;
            };
            let expires = spawn.at + DWELL + grace;
            record(&mut self.sightings, map, expires, Source::Announced, false);
            let next = next_map(map);
            if let Some(next) = next {
                let expires = expires + DWELL + grace;
                record(&mut self.sightings, next, expires, Source::Predicted, false);
            }
            tracing::info!(
                "hitac: {} announced on {}{}",
                spawn.npc,
                spawn.map,
                next.map_or(String::new(), |n| format!(", next {}", map_name(n)))
            );
        }
    }

    /// The Hitac boxes here it would collect.
    fn boxes(world: &World, profile: &Profile, now: Ms) -> usize {
        let rows = |kind: &str| hitac_box(profile, kind, profile.collect.boxes.get(kind));
        let areas = obstacles(world, profile);
        (collectable(world, profile, &areas, &rows, now, false, &[]).into_iter())
            .filter(|e| e.detail.starts_with(BOX_PREFIX))
            .count()
    }

    /// The map's boxes, and the ones left on the map before.
    fn bookkeep(&mut self, world: &World, profile: &Profile, now: Ms) {
        let Some(map) = world.map_id else { return };
        let loaded = !world.portals.is_empty();
        if self.map == Some(map) {
            if loaded {
                self.boxes_here = Self::boxes(world, profile, now);
                if self.boxes_here == 0 {
                    self.pending.retain(|(m, _)| *m != map);
                }
            }
            return;
        }
        if let Some(old) = self.map
            && self.boxes_here > 0
            && stop(old).is_some()
        {
            self.pending.retain(|(m, _)| *m != old);
            self.pending.push((old, now + BOX_MEMORY));
            tracing::info!(
                "hitac: left {} box(es) on {} - will come back",
                self.boxes_here,
                map_name(old)
            );
        }
        if self.returning == Some(map) {
            self.returning = None;
        }
        self.map = Some(map);
        self.waiting = None;
        self.focus = None;
        self.unlocked = false;
        self.boxes_here = if loaded {
            Self::boxes(world, profile, now)
        } else {
            0
        };
    }

    /// Worth chasing: not over, a Hitac map, not a PvP or enemy map unless included.
    fn chaseable(world: &World, profile: &Profile, s: &Sighting, now: Ms) -> bool {
        let Some((ring, i)) = stop(s.map) else {
            return false;
        };
        if now >= s.expires {
            return false;
        }
        if std::ptr::eq(ring, &PVP[..]) && !profile.hitac.pvp_maps {
            return false;
        }
        let owner = ring[i].faction;
        let ours = world.faction();
        profile.hitac.enemy_maps || owner <= 0 || ours <= 0 || owner == ours
    }

    /// Where to work: where a Hitac is, then where one is announced, then the boxes here or left
    /// behind; else the profile's map.
    fn station(&mut self, world: &World, profile: &Profile, now: Ms) {
        let Some(map) = world.map_id else { return };
        let grace = Self::grace(profile);
        let hitac_here =
            (world.ships.values()).any(|s| s.npc && is_hitac(&s.name) && kills(profile, s));
        if hitac_here {
            self.sightings.retain(|s| s.map != map);
            self.waiting = None;
            let mothership = (world.ships.values())
                .any(|s| s.npc && is_mothership(&s.name) && kills(profile, s));
            if let Some(next) = next_map(map).filter(|_| mothership) {
                let expires = now + 2 * DWELL + grace;
                record(&mut self.sightings, next, expires, Source::Predicted, true);
            }
            self.work = Some(map);
            self.station = "fighting".into();
            return;
        }
        while let Some(s) = self.sightings.pop_front() {
            if !Self::chaseable(world, profile, &s, now) {
                continue;
            }
            if s.map == map {
                let since = since_for(&mut self.waiting, map, now);
                if now >= since + SPAWN_WAIT {
                    self.waiting = None;
                    continue;
                }
                self.sightings.push_front(s);
                self.work = Some(map);
                let left = (since + SPAWN_WAIT - now).div_ceil(1000);
                self.station = format!("waiting for Hitac on {} ({left}s)", map_name(map));
                return;
            }
            let to = s.map;
            self.sightings.push_front(s);
            self.work = Some(to);
            let queued = self.sightings.len() - 1;
            let more = if queued > 0 {
                format!(" (+{queued} queued)")
            } else {
                String::new()
            };
            self.station = format!("chasing {}{more}", map_name(to));
            return;
        }
        if self.boxes_here > 0 {
            self.work = Some(map);
            let s = if self.boxes_here == 1 { "" } else { "es" };
            self.station = format!("collecting {} Hitac box{s}", self.boxes_here);
            return;
        }
        self.pending.retain(|(_, until)| now < *until);
        if self
            .returning
            .is_some_and(|m| !self.pending.iter().any(|(p, _)| *p == m))
        {
            self.returning = None;
        }
        if self.returning.is_none() {
            self.returning = self.pending.first().map(|(m, _)| *m);
        }
        if let Some(back) = self.returning {
            self.work = Some(back);
            self.station = format!("returning for boxes on {}", map_name(back));
            return;
        }
        self.work = None;
        self.station = format!("waiting on {}", map_name(map));
    }

    /// The mothership to fight: the one with the fewest escorts, then the nearest; it can be hurt
    /// once no escort is with it and its shield is down. The motherships not to fight.
    fn focus(&mut self, world: &World, profile: &Profile, now: Ms) -> Vec<i32> {
        let here = world.hero_at(now);
        let motherships: Vec<&Ship> = (world.ships.values())
            .filter(|s| s.npc && is_mothership(&s.name))
            .collect();
        // The focus gone: killed (one more ship destroyed), its foreseen next map dropped
        // unless another mothership is here.
        if let Some(id) = self.focus
            && !motherships.iter().any(|s| s.user_id == id)
        {
            if world.destroyed > self.destroyed
                && motherships.is_empty()
                && let Some(next) = world.map_id.and_then(next_map)
            {
                let before = self.sightings.len();
                self.sightings
                    .retain(|s| !(s.map == next && s.source == Source::Predicted));
                if self.sightings.len() < before {
                    tracing::info!(
                        "hitac: mothership killed - dropped the predicted hop to {}",
                        map_name(next)
                    );
                }
            }
            self.focus = None;
            self.unlocked = false;
        }
        self.destroyed = world.destroyed;
        // Escorts by mothership: the one it says, else the nearest within reach.
        let mut escorts: BTreeMap<i32, usize> = BTreeMap::new();
        for minion in (world.ships.values()).filter(|s| s.npc && is_minion(&s.name)) {
            let at = minion.motion.at(now);
            let owner = (minion.mother_ship != 0)
                .then_some(minion.mother_ship)
                .or_else(|| {
                    (motherships.iter())
                        .map(|m| (distance(at, m.motion.at(now)), m.user_id))
                        .filter(|(d, _)| *d <= ESCORT_RADIUS)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, id)| id)
                });
            if let Some(owner) = owner {
                *escorts.entry(owner).or_default() += 1;
            }
        }
        let count = |id: i32| escorts.get(&id).copied().unwrap_or(0);
        if self.focus.is_none() {
            let best = (motherships.iter())
                .filter(|s| kills(profile, s))
                .min_by(|a, b| {
                    let away = |s: &Ship| here.map_or(0.0, |h| distance(h, s.motion.at(now)));
                    count(a.user_id)
                        .cmp(&count(b.user_id))
                        .then(away(a).total_cmp(&away(b)))
                });
            if let Some(best) = best {
                if motherships.len() > 1 {
                    tracing::info!(
                        "hitac: two motherships up - committing to {} ({} escorts left)",
                        best.name,
                        count(best.user_id)
                    );
                }
                self.focus = Some(best.user_id);
            }
        }
        if let Some(id) = self.focus
            && !self.unlocked
            && count(id) == 0
            && !world.has_modifier(id, INVINCIBILITY)
        {
            self.unlocked = true;
            tracing::info!("hitac: escorts down - the mothership is attackable");
        }
        let mut skip: Vec<i32> = (motherships.iter())
            .filter(|s| !(Some(s.user_id) == self.focus && self.unlocked))
            .map(|s| s.user_id)
            .collect();
        skip.extend(self.tag(world, profile, here, now));
        skip
    }

    /// "Spread Damage Across Escorts": while some escort has fewer than "Hits Per Escort" landed,
    /// one at a time is hit, the nearest short of its hits (the focused mothership's first), left
    /// for the next once it has them or is below a quarter of its hull; all tagged, one's killed.
    /// The escorts not to fight now.
    fn tag(
        &mut self,
        world: &World,
        profile: &Profile,
        here: Option<(i32, i32)>,
        now: Ms,
    ) -> Vec<i32> {
        let s = &profile.hitac;
        if !s.tag_minions {
            (self.focus_minion, self.tagging) = (None, false);
            return Vec::new();
        }
        let minions: Vec<&Ship> = (world.ships.values())
            .filter(|s| s.npc && is_minion(&s.name))
            .collect();
        let tagged = |m: &Ship| m.hero_hits >= s.tag_hits;
        let low = |m: &Ship| m.hull.is_some_and(|(hp, max)| max > 0 && hp * 4 < max);
        self.tagging = minions.iter().any(|m| !tagged(m));
        let current = (self.focus_minion).and_then(|id| minions.iter().find(|m| m.user_id == id));
        let keep = current.is_some_and(|m| !(self.tagging && (tagged(m) || low(m))));
        if !keep {
            let away = |m: &Ship| here.map_or(0.0, |h| distance(h, m.motion.at(now)));
            self.focus_minion = (minions.iter())
                .filter(|m| !(self.tagging && tagged(m)))
                .min_by(|a, b| {
                    let theirs = |m: &Ship| Some(m.mother_ship) != self.focus;
                    theirs(a).cmp(&theirs(b)).then(away(a).total_cmp(&away(b)))
                })
                .map(|m| m.user_id);
        }
        (minions.iter())
            .filter(|m| self.focus_minion.is_some_and(|id| id != m.user_id))
            .map(|m| m.user_id)
            .collect()
    }

    /// Nothing to fight or collect: onto a Hitac seen, else farming if so set, else by the gate.
    fn idle(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        skip: &[i32],
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let near = (world.ships.values())
            .filter(|s| {
                s.npc && is_hitac(&s.name) && kills(profile, s) && !skip.contains(&s.user_id)
            })
            .map(|s| (distance(here, s.motion.at(now)), s))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((away, npc)) = near {
            orders.mode = Some(if away > TRAVEL {
                profile.configs.roam
            } else {
                profile.configs.offensive
            });
            if away > APPROACH {
                orders.move_to = Some(npc.motion.at(now));
            }
            self.station = format!("closing on {}", npc.name);
            return;
        }
        if profile.hitac.farm_while_waiting {
            self.farm.step(world, profile, areas, now, orders);
            return;
        }
        let Some(gate) = self.gate else { return };
        orders.mode = Some(profile.configs.roam);
        let due = self.drift.is_none_or(|(at, since)| {
            now >= since + DRIFT_EVERY || distance(at, gate) > WAIT_RADIUS
        });
        if due {
            let angle = self.rng.unit() * std::f64::consts::TAU;
            let r = self.rng.unit() * WAIT_RADIUS;
            let at = point(gate, angle, r);
            self.drift = Some((at, now));
            orders.move_to = Some(at);
        }
        if let Some(map) = world.map_id {
            self.station = format!("waiting at gate on {}", map_name(map));
        }
    }
}

impl Module for Hitac {
    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        self.hear(world, profile);
        self.bookkeep(world, profile, now);
        self.station(world, profile, now);
        // The gate to wait by: the nearest, one to a Hitac map first.
        self.gate = match (world.map_id, &world.hero) {
            (Some(map), Some(hero)) => {
                let here = hero.motion.at(now);
                (world.portals.values())
                    .map(|p| {
                        let to_hitac = atlas.leads_to(map, p.x, p.y).and_then(stop).is_some();
                        (!to_hitac, distance(here, (p.x, p.y)), (p.x, p.y))
                    })
                    .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
                    .map(|(_, _, at)| at)
            }
            _ => None,
        };
        self.work.or(profile.working_map)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let skip = self.focus(world, profile, now);
        self.farm.skip(skip.clone());
        let areas = obstacles(world, profile);
        if self.farm.busy(world, profile, &areas, now) {
            self.farm.step(world, profile, &areas, now, orders);
        } else {
            self.idle(world, profile, &areas, &skip, now, orders);
        }
        let fighting =
            (world.attacking.and_then(|id| world.ships.get(&id))).filter(|s| is_hitac(&s.name));
        self.status = match fighting {
            Some(s) if is_mothership(&s.name) => "killing the mothership".into(),
            Some(_) => {
                let left = (world.ships.values())
                    .filter(|s| s.npc && is_minion(&s.name))
                    .count();
                format!("killing escorts ({left} left)")
            }
            None => self.station.clone(),
        };
    }

    fn status(&self, _: &Profile) -> Option<String> {
        (!self.status.is_empty()).then(|| self.status.clone())
    }

    fn joined(&mut self) {
        self.heard = 0;
        self.map = None;
        self.boxes_here = 0;
        self.waiting = None;
        self.focus = None;
        self.unlocked = false;
        self.destroyed = 0;
        self.drift = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        LegacyModule, Message, ShipCreateCommand, ShipInitializationCommand, VisualModifier,
        VisualModifierCommand,
    };

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: 1,
            x: 5000,
            y: 5000,
            ..Default::default()
        })
    }

    fn npc(world: &mut World, id: i32, name: &str, mother: i32, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                npc: true,
                motherShipId: mother,
                x,
                y: 5000,
                ..Default::default()
            },
        );
    }

    fn announce(world: &mut World, npc: &str, map: &str, now: Ms) {
        let message =
            format!("0|n|s|0|0|msg_npc_spawned_map|{{k:%NPC_NAME%,v:{npc}}}{{k:%MAP%,v:{map}}}");
        world.apply(&Message::LegacyModule(LegacyModule { message }), now);
    }

    fn travel(module: &mut Hitac, world: &World, profile: &Profile, now: Ms) -> Option<u32> {
        module.travel(world, profile, &Atlas::known(), now)
    }

    #[test]
    fn an_announced_hitac_is_chased_and_its_next_map_foreseen() {
        let profile = Profile::default();
        let mut module = Hitac::new(1);
        let mut w = world(3);
        assert_eq!(w.npc_spawns.len(), 0);
        announce(&mut w, "-=[ Hitac 2.0 ]=-", "2-3", 0);
        assert_eq!(w.npc_spawns[0].map, "2-3");
        assert_eq!(travel(&mut module, &w, &profile, 1000), Some(7));
        assert_eq!(module.station, "chasing 2-3 (+1 queued)");
        // An underling isn't, and a sighting past its stay is dropped.
        announce(&mut w, "-=[ Hitac-Underling ]=-", "1-4", 2000);
        let later = DWELL + Hitac::grace(&profile) + 1;
        assert_eq!(travel(&mut module, &w, &profile, later), Some(8));
        assert_eq!(module.station, "chasing 2-4");
        assert_eq!(travel(&mut module, &w, &profile, 3 * later), None);
        assert_eq!(module.station, "waiting on 1-3");
    }

    #[test]
    fn enemy_and_pvp_maps_only_when_included() {
        let mut profile = Profile::default();
        profile.hitac.enemy_maps = false;
        let mut module = Hitac::new(1);
        let mut w = world(3);
        announce(&mut w, "-=[ Hitac 2.0 ]=-", "4-3", 0);
        assert_eq!(travel(&mut module, &w, &profile, 10), None);
        profile.hitac.enemy_maps = true;
        let mut module = Hitac::new(1);
        assert_eq!(travel(&mut module, &w, &profile, 10), None);
        profile.hitac.pvp_maps = true;
        let mut module = Hitac::new(1);
        assert_eq!(travel(&mut module, &w, &profile, 10), Some(15));
    }

    #[test]
    fn a_sighting_here_is_waited_for_a_while() {
        let profile = Profile::default();
        let mut module = Hitac::new(1);
        let mut w = world(3);
        announce(&mut w, "-=[ Hitac 2.0 ]=-", "1-3", 0);
        assert_eq!(travel(&mut module, &w, &profile, 100), Some(3));
        assert_eq!(module.station, "waiting for Hitac on 1-3 (5s)");
        // Not there after 5 s: on to the foreseen next map.
        assert_eq!(travel(&mut module, &w, &profile, 5200), Some(4));
    }

    #[test]
    fn spreading_damage_each_escort_gets_its_hits_before_one_is_killed() {
        use orbiter_protocol::AttackHitCommand;
        let mut profile = Profile::default();
        (profile.hitac.tag_minions, profile.hitac.tag_hits) = (true, 2);
        let mut module = Hitac::new(1);
        let mut w = world(3);
        npc(&mut w, 10, "-=[ Hitac 2.0 ]=-", 0, 5300);
        npc(&mut w, 11, "-=[ Hitac-Minion 2.0 ]=-", 10, 5400);
        npc(&mut w, 12, "-=[ Hitac-Minion 2.0 ]=-", 10, 5800);
        let hit = |w: &mut World, victim, damage| {
            w.apply(
                &Message::AttackHitCommand(AttackHitCommand {
                    attackerId: 1,
                    victimId: victim,
                    victimHitpoints: 90_000,
                    damage,
                    ..Default::default()
                }),
                0,
            );
        };
        // The nearest first; the other left.
        assert_eq!(module.focus(&w, &profile, 0), vec![10, 12]);
        // A miss doesn't count; two hits tag it: on to the next.
        hit(&mut w, 11, 0);
        hit(&mut w, 11, 500);
        assert_eq!(module.focus(&w, &profile, 0), vec![10, 12]);
        hit(&mut w, 11, 500);
        assert_eq!(module.focus(&w, &profile, 0), vec![10, 11]);
        // All tagged: one's kept and killed.
        hit(&mut w, 12, 500);
        hit(&mut w, 12, 500);
        assert_eq!(module.focus(&w, &profile, 0), vec![10, 11]);
        assert!(!module.tagging);
        // Off: none held back.
        profile.hitac.tag_minions = false;
        assert_eq!(module.focus(&w, &profile, 0), vec![10]);
    }

    #[test]
    fn the_mothership_waits_until_its_escorts_are_down_and_its_shield_off() {
        let profile = Profile::default();
        let mut module = Hitac::new(1);
        let mut w = world(3);
        npc(&mut w, 10, "-=[ Hitac 2.0 ]=-", 0, 5300);
        npc(&mut w, 11, "-=[ Hitac-Minion 2.0 ]=-", 10, 5400);
        // Unattributed, but near it.
        npc(&mut w, 12, "-=[ Hitac-Minion 2.0 ]=-", 0, 6000);
        assert_eq!(travel(&mut module, &w, &profile, 0), Some(3));
        assert_eq!(module.station, "fighting");
        assert_eq!(module.focus(&w, &profile, 0), vec![10]);
        let row = &row_of(&w, &profile, 10);
        assert!(row.kill && row.flags.contains(&NpcFlag::IgnoreOwnership));
        w.ships.remove(&11);
        w.ships.remove(&12);
        w.apply(
            &Message::VisualModifierCommand(VisualModifierCommand {
                userId: 10,
                modifier: VisualModifier::INVINCIBILITY,
                activated: true,
                ..Default::default()
            }),
            0,
        );
        assert_eq!(module.focus(&w, &profile, 0), vec![10]);
        w.effects.clear();
        assert!(module.focus(&w, &profile, 0).is_empty());
        // Fighting it, its next map is foreseen; killed, that's dropped again.
        assert_eq!(module.sightings.front().map(|s| s.map), Some(4));
        w.ships.remove(&10);
        w.destroyed += 1;
        module.focus(&w, &profile, 0);
        assert!(module.sightings.is_empty());
    }

    /// The row ship `id` is fought by.
    fn row_of(w: &World, profile: &Profile, id: i32) -> NpcRow {
        let ship = &w.ships[&id];
        hitac_row(
            profile,
            ship,
            profile.npc_killer.npcs.get(&npc_key(&ship.name)),
        )
    }

    #[test]
    fn rows_as_the_table_makes_them_are_seeded_and_changed_ones_kept() {
        let mut profile = Profile::default();
        let mut w = world(3);
        npc(&mut w, 10, "-=[ Hitac 2.0 ]=-", 0, 5300);
        npc(&mut w, 11, "-=[ Hitac-Minion 2.0 ]=-", 10, 5400);
        // Seen: rows to choose from, not killed or collected (`saw_npc`, `saw_box_type`).
        (profile.npc_killer.npcs).insert(
            npc_key("-=[ Hitac 2.0 ]=-"),
            NpcRow {
                maps: vec![3],
                ..NpcRow::default()
            },
        );
        profile
            .collect
            .boxes
            .insert("HITAC".into(), BoxSettings::default());
        // Changed by the user: not killed, kept so, its flags put back.
        (profile.npc_killer.npcs).insert(
            npc_key("-=[ Hitac-Minion 2.0 ]=-"),
            NpcRow {
                priority: 5,
                ..NpcRow::default()
            },
        );
        let mothership = &row_of(&w, &profile, 10);
        assert!(mothership.kill);
        assert_eq!(mothership.radius, SEED_RADIUS);
        assert_eq!(mothership.priority, MOTHERSHIP_PRIORITY);
        let minion = &row_of(&w, &profile, 11);
        assert!(!minion.kill && minion.flags.contains(&NpcFlag::IgnoreAttacked));
        let box_row = |kind: &str| hitac_box(&profile, kind, profile.collect.boxes.get(kind));
        assert!(box_row("HITAC").is_some_and(|b| b.collect));
        assert!(box_row("HITAC_EASY").is_some_and(|b| b.collect));
    }

    #[test]
    fn records_keep_announced_over_predicted() {
        let mut list = VecDeque::new();
        record(&mut list, 4, 100, Source::Announced, false);
        record(&mut list, 4, 200, Source::Predicted, true);
        assert_eq!(list[0].source, Source::Announced);
        record(&mut list, 7, 100, Source::Predicted, false);
        record(&mut list, 4, 300, Source::Announced, false);
        assert_eq!(list.iter().map(|s| s.map).collect::<Vec<_>>(), vec![4, 7]);
        assert_eq!(next_map(12), Some(3));
        assert_eq!(next_map(15), Some(13));
        assert_eq!(next_map(16), None);
    }
}
