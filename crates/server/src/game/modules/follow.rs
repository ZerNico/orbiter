//! The Follow module: a group member is followed (the master: kept while in sight, else the set id
//! in sight, else the group leader, else any member in sight), at an offset of its own, within a
//! radius. Its target is fought (kept 1.5 s when it switches; broken off when the master gets twice
//! the radius away), players shooting the group are fought when it has none, boxes near it are
//! collected while it's idle. Out of sight: gone to another map (or dead) by a portal near where it
//! was last seen, that portal is jumped (15 s at most); on another map, travel takes the ship
//! there; on this one, to where the group panel has it (joining again if it should be in sight but
//! isn't); else its last place for 30 s, then the nearest portal. Without a group, an invite is
//! taken. ISH and EMP when the hull is low. With Copy formation, the master's drone formation is
//! flown too.

use super::collect::{collectable, table_row};
use super::npc_killer::Fight;
use super::{Collect, NpcKiller};
use crate::api::{FollowSettings, Formation, Profile, Recovery};
use crate::game::atlas::{Atlas, GG_MAPS};
use crate::game::behaviours::group::GroupOrder;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{Nearest, bearing, distance, point};
use crate::game::items::{EMP, ISH};
use crate::game::pathfinder::obstacles;
use crate::game::said::Said;
use crate::game::travel::{GATE_REACH, JUMP_GAP};
use crate::game::world::{Member, Ms, Ship, World, due, map_name};

/// The master's target is kept this long after it switches or drops it.
const TARGET_HOLD: Ms = 1500;
/// A fight is broken off when the master is this many radii away, and taken up again at this.
const BREAK_OFF: f64 = 2.0;
const REJOIN: f64 = 1.5;
/// Following, it moves when farther than the radius, until this share of it.
const ARRIVE: f64 = 0.6;
/// The master's last place held this long; reached when this near.
const LOST_HOLD: Ms = 30_000;
const HOLD_REACH: f64 = 100.0;
/// Waiting at a portal: there when this near, and leaves it when this far.
const PARK_ARRIVE: f64 = 150.0;
const PARK_LEAVE: f64 = 400.0;
/// The panel's place for the master: reached this near; within this, it should be in sight.
const MASTER_REACH: f64 = 150.0;
const MASTER_NEAR: f64 = 500.0;
/// Not in sight there this long: join again, at most this often.
const MISSING_RELOAD: Ms = 10_000;
const RELOAD_GAP: Ms = 60_000;
/// A player shooting the group is fought within this, and given up beyond that.
const DEFEND_ENTER: f64 = 1500.0;
const DEFEND_EXIT: f64 = 2000.0;
/// ISH and EMP at most this often; an invite taken at most this often.
const ISH_GAP: Ms = 20_000;
const EMP_GAP: Ms = 30_000;
const ACCEPT_GAP: Ms = 5000;
/// An invite lapses after this long (as the group automation counts it).
const INVITE_TIMEOUT: Ms = 60_000;
/// The master seen here this recently: there, rather than where the panel has it.
const SIGHTING_HOLD: Ms = 30_000;
/// The follow point is kept this far in from the map's edges.
const EDGE: i32 = 100;
/// Helping, farther than this from the target it flies at it.
const CLOSE_IN: f64 = 600.0;
/// Near an NPC, every `STEP_GAP` it steps to `STEP_RADIUS` from it, `STEP_ANGLE` round from
/// its own side, kept `STEP_EDGE` in from the map's edges; near a player it stays put.
const STEP_GAP: Ms = 1500;
const STEP_RADIUS: f64 = 560.0;
const STEP_ANGLE: f64 = 0.5;
const STEP_EDGE: f64 = 200.0;
/// The portal the master left by: the nearest within this of where it was last seen, jumped for at
/// most this long, then map travel.
const PORTAL_NEAR: f64 = 500.0;
const PORTAL_TIMEOUT: Ms = 15_000;

/// The side of the master kept to, from the seed: an angle in radians.
pub fn side_angle(seed: u64) -> f64 {
    (seed % 6283) as f64 / 1000.0
}

pub struct Follow {
    killer: NpcKiller,
    collect: Collect,
    map: Option<u32>,
    /// The master's target, and since when.
    held: Option<(i32, Ms)>,
    breaking_off: bool,
    moving: bool,
    defend: Option<i32>,
    last_seen: Option<(i32, i32)>,
    /// When it was last in sight.
    seen_at: Option<Ms>,
    lost_at: Option<Ms>,
    park: Option<(i32, bool)>,
    missing_since: Option<Ms>,
    reloaded_at: Option<Ms>,
    ish_at: Option<Ms>,
    emp_at: Option<Ms>,
    accepted_at: Option<Ms>,
    /// The side of the master it keeps to, picked once.
    angle: f64,
    /// When it last stepped round the NPC it helps with.
    stepped_at: Option<Ms>,
    /// The master in sight, kept while it stays there.
    master: Option<i32>,
    /// The portal it follows the master through, since when, and its last jump request.
    portal: Option<(i32, Ms)>,
    jumped_at: Option<Ms>,
    /// What it's at.
    status: Said,
    /// Why it last waited at a portal, logged once.
    parked_why: Option<String>,
}

/// The master in sight: the set id, else the group leader (followed), only them while either is
/// set or known, else out of sight for the panel's place; with neither, the member it follows while
/// still there, else any member in sight.
fn in_sight(world: &World, s: &FollowSettings, me: i32, kept: Option<i32>) -> Option<i32> {
    let group = world.group.as_ref()?;
    let seen = |id: i32| id != me && world.ships.get(&id).is_some_and(|ship| !ship.npc);
    let set = i32::try_from(s.master_id)
        .ok()
        .filter(|&id| id != 0 && id != me);
    let leader =
        (s.follow_group_leader && group.leader != 0 && group.leader != me).then_some(group.leader);
    if let Some(id) = set.or(leader) {
        return Some(id).filter(|&id| seen(id));
    }
    if let Some(id) = kept.filter(|&id| seen(id)) {
        return Some(id);
    }
    group.members.keys().copied().find(|&id| seen(id))
}

/// The master by the group panel: the set id, else the leader, else a live member.
fn panel_master<'w>(world: &'w World, s: &FollowSettings, me: i32) -> Option<(i32, &'w Member)> {
    let group = world.group.as_ref()?;
    let member = |id: i32| group.members.get(&id).map(|m| (id, m));
    if let Some(id) = i32::try_from(s.master_id)
        .ok()
        .filter(|&id| id != 0 && id != me)
    {
        return member(id);
    }
    if s.follow_group_leader && group.leader != me && group.leader != 0 {
        return member(group.leader);
    }
    (group.members.iter())
        .find(|&(&id, m)| id != me && (m.active || m.logged_out))
        .map(|(&id, m)| (id, m))
}

/// The panel's master is in a galaxy gate elsewhere: not logged out, not seen here lately, on
/// another map, a gate's or in a raid gate.
fn in_gate_elsewhere(m: &Member, map: u32, seen_here: bool) -> bool {
    !m.logged_out
        && !seen_here
        && m.map > 0
        && m.map != map
        && (m.in_gate || GG_MAPS.contains(&m.map))
}

impl Follow {
    pub fn new(seed: u64) -> Self {
        Self {
            killer: NpcKiller::new(seed),
            collect: Collect::new(seed.rotate_left(7)),
            map: None,
            held: None,
            breaking_off: false,
            moving: false,
            defend: None,
            last_seen: None,
            seen_at: None,
            lost_at: None,
            park: None,
            missing_since: None,
            reloaded_at: None,
            ish_at: None,
            emp_at: None,
            accepted_at: None,
            angle: side_angle(seed),
            stepped_at: None,
            master: None,
            portal: None,
            jumped_at: None,
            status: Said::default(),
            parked_why: None,
        }
    }

    /// The status, logged when it changes.
    fn show(&mut self, status: String) {
        self.status.say("follow", &status);
    }

    /// The master in sight, kept.
    fn sight(&mut self, world: &World, s: &FollowSettings, me: i32) -> Option<i32> {
        self.master = in_sight(world, s, me, self.master);
        self.master
    }

    /// Seen here since the panel last said where it is: there, rather than where the panel has it.
    fn seen_here(&self, m: &Member, now: Ms) -> Option<(i32, i32)> {
        (self.last_seen.zip(self.seen_at))
            .filter(|&(_, at)| now < at + SIGHTING_HOLD && m.at_since <= at)
            .map(|(place, _)| place)
    }

    /// The portal it follows the master through, while it's there and the 15 s aren't up; then
    /// map travel, the master's last place forgotten.
    fn portal(&mut self, world: &World, now: Ms) -> Option<i32> {
        let (id, since) = self.portal?;
        if now > since + PORTAL_TIMEOUT {
            self.show("Portal jump timed out, falling back to map travel".into());
            (self.portal, self.last_seen) = (None, None);
        } else if !world.portals.contains_key(&id) {
            self.portal = None;
        }
        self.portal.map(|(id, _)| id)
    }

    /// ISH and EMP when the hull is low.
    fn items(&mut self, world: &World, s: &FollowSettings, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let hp = hero.hull_share() * 100.0;
        let mut fire = |at: &mut Option<Ms>, item: &str, below: u32, gap: Ms| {
            let ready = world.usable(item);
            if below > 0 && hp <= f64::from(below) && ready && due(*at, gap, now) {
                *at = Some(now);
                orders.use_items.push(item.to_owned());
            }
        };
        fire(&mut self.ish_at, ISH, s.use_ish_at_hp_percent, ISH_GAP);
        fire(&mut self.emp_at, EMP, s.use_emp_at_hp_percent, EMP_GAP);
    }

    /// The master's target, kept a moment when it switches.
    fn helped(&mut self, world: &World, master: i32, me: i32, now: Ms) -> Option<i32> {
        let current = (world.ships.get(&master))
            .and_then(|m| m.laser_target)
            .filter(|&t| t != me && world.ships.contains_key(&t));
        let held = self
            .held
            .filter(|&(id, at)| world.ships.contains_key(&id) && now < at + TARGET_HOLD);
        match (current, held) {
            (None, Some((id, _))) => Some(id),
            (None, None) => {
                self.held = None;
                None
            }
            (Some(cur), Some((id, _))) if cur != id => Some(id),
            (Some(cur), _) => {
                self.held = Some((cur, now));
                Some(cur)
            }
        }
    }

    /// A player shooting the hero or a member, not of the group.
    fn defender(&mut self, world: &World, me: i32, now: Ms) -> Option<i32> {
        let here = world.hero_at(now)?;
        let group = world.group.as_ref();
        let ours = |id: i32| id == me || group.is_some_and(|g| g.members.contains_key(&id));
        let hostile = |id: i32| {
            world
                .ships
                .get(&id)
                .is_some_and(|s| !s.npc && !ours(id) && s.laser_target.is_some_and(ours))
        };
        if let Some(id) = self.defend
            && hostile(id)
            && world
                .ships
                .get(&id)
                .is_some_and(|s| distance(here, s.motion.at(now)) <= DEFEND_EXIT)
        {
            return Some(id);
        }
        self.defend = (world.ships.values())
            .filter(|s| hostile(s.user_id) && distance(here, s.motion.at(now)) <= DEFEND_ENTER)
            .nearest(here, |s| s.motion.at(now))
            .map(|s| s.user_id);
        self.defend
    }

    /// Following on the map: to its side when too far; near it, boxes while it's idle.
    fn follow(
        &mut self,
        world: &World,
        profile: &Profile,
        master: (i32, i32),
        idle: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.follow;
        let Some(hero) = &world.hero else { return };
        self.killer.aim(None);
        let (w, h) = world.size();
        let offset = f64::from(s.follow_offset);
        let mut point = point(master, self.angle, offset);
        if w > 2 * EDGE {
            point.0 = point.0.clamp(EDGE, w - EDGE);
        }
        if h > 2 * EDGE {
            point.1 = point.1.clamp(EDGE, h - EDGE);
        }
        let radius = f64::from(s.follow_radius);
        let away = distance(hero.motion.at(now), point);
        self.moving = if self.moving {
            away > ARRIVE * radius
        } else {
            away > radius
        };
        if self.moving {
            if distance(hero.motion.to, point) > HOLD_REACH.min(ARRIVE * radius / 2.0) {
                orders.move_to = Some(point);
            }
            orders.mode = Some(profile.configs.run);
            let away = distance(hero.motion.at(now), master) as i64;
            self.show(format!("Following master ({away}u away)"));
            return;
        }
        orders.mode = Some(profile.configs.collect);
        self.show("Near master, idle".into());
        if idle && s.collect_while_idle && !self.collect.waiting(world, now) {
            // The box nearest the hero, near the master and within reach.
            let here = hero.motion.at(now);
            let areas = obstacles(world, profile);
            let rows = |kind: &str| table_row(profile, kind);
            let near = (collectable(world, profile, &areas, &rows, now, false, &[]).into_iter())
                .filter(|b| {
                    distance(master, (b.x, b.y)) <= radius
                        && distance(here, (b.x, b.y)) <= f64::from(s.collect_radius)
                })
                .nearest(here, |b| (b.x, b.y));
            if let Some(b) = near {
                self.collect.collect(world, profile, &areas, b, now, orders);
            }
        }
    }

    /// Out of sight: where the panel has it, its last place, or a portal to wait at.
    fn find(&mut self, world: &World, profile: &Profile, me: i32, now: Ms, orders: &mut Orders) {
        let s = &profile.follow;
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let panel = panel_master(world, s, me);
        let map = world.map_id.unwrap_or(0);
        // Why the panel's word didn't lead to the master, for the status.
        let mut why_not = None;
        if let Some((_, m)) = panel {
            // Seen here since the panel last said where it is: there instead, no reload.
            let seen = self.seen_here(m, now);
            if in_gate_elsewhere(m, map, seen.is_some()) {
                let gate = map_name(m.map);
                return self.park(
                    world,
                    now,
                    orders,
                    &format!("Master is in a galaxy gate ({gate})"),
                );
            }
            let m_map = if seen.is_some() { map } else { m.map };
            // Travel didn't take it there: no way known.
            if s.travel_to_master_map && m_map > 0 && m_map != map {
                let to = map_name(m_map);
                return self.park(
                    world,
                    now,
                    orders,
                    &format!("Can't travel to master's map ({to})"),
                );
            }
            // Not "active" by the panel isn't taken as dead: it's so around every map jump, while
            // the panel still has the old map. Its place is gone to; a revive moves it anyway.
            let at = seen.unwrap_or(m.at);
            if m_map == map && at != (0, 0) {
                (self.park, self.parked_why) = (None, None);
                if distance(here, at) > MASTER_REACH && distance(hero.motion.to, at) > MASTER_REACH
                {
                    orders.move_to = Some(at);
                }
                orders.mode = Some(profile.configs.run);
                self.show(if seen.is_some() {
                    "Moving to where the master was last seen".into()
                } else {
                    "Moving to master's reported position".into()
                });
                // It should be in sight here: join again if it isn't, for a while.
                if s.reload_if_master_missing
                    && seen.is_none()
                    && !m.logged_out
                    && !m.cloaked
                    && distance(here, m.at) < MASTER_NEAR
                {
                    let since = *self.missing_since.get_or_insert(now);
                    if now >= since + MISSING_RELOAD && due(self.reloaded_at, RELOAD_GAP, now) {
                        tracing::info!(
                            "follow: master {} should be in sight but isn't, joining again",
                            m.name
                        );
                        self.reloaded_at = Some(now);
                        self.missing_since = None;
                        orders.recover = Some(Recovery::Reconnect);
                    }
                } else {
                    self.missing_since = None;
                }
                return;
            }
            why_not = Some(if m_map != map {
                format!("the panel has it on {}", map_name(m_map))
            } else {
                "the panel gives no position".to_owned()
            });
        }
        self.missing_since = None;
        if s.keep_at_dead_location
            && let Some(last) = self.last_seen
        {
            let lost = *self.lost_at.get_or_insert(now);
            if now < lost + LOST_HOLD {
                if distance(here, last) > HOLD_REACH && distance(hero.motion.to, last) > HOLD_REACH
                {
                    orders.move_to = Some(last);
                }
                let left = (lost + LOST_HOLD - now) / 1000;
                self.show(format!("Holding master's last position ({left}s)"));
                return;
            }
        }
        let why = match (panel, &why_not) {
            (Some(_), Some(reason)) => format!("Master not visible ({reason})"),
            (Some(_), None) => "Master not visible".to_owned(),
            (None, _) => "No master found".to_owned(),
        };
        if self.parked_why.as_deref() != Some(why.as_str()) {
            tracing::info!("follow: {why}, waiting at a portal");
            self.parked_why = Some(why.clone());
        }
        self.park(world, now, orders, &why);
    }

    /// Waits at the nearest portal (`park`), saying why.
    fn park(&mut self, world: &World, now: Ms, orders: &mut Orders, why: &str) {
        let Some(hero) = &world.hero else { return };
        self.killer.aim(None);
        let here = hero.motion.at(now);
        let portal = (self.park)
            .and_then(|(id, _)| world.portals.get(&id).map(|p| (id, p)))
            .or_else(|| {
                (world.portals.iter())
                    .nearest(here, |a| (a.1.x, a.1.y))
                    .map(|(&id, p)| (id, p))
            });
        let Some((id, p)) = portal else {
            self.park = None;
            self.show(format!("{why}, waiting (no portal on this map)"));
            return;
        };
        self.show(format!("{why}, waiting at a portal"));
        let was = self
            .park
            .filter(|&(at, _)| at == id)
            .is_some_and(|(_, there)| there);
        let away = distance(here, (p.x, p.y));
        let there = if was {
            away <= PARK_LEAVE
        } else {
            away <= PARK_ARRIVE
        };
        self.park = Some((id, there));
        if !there && distance(hero.motion.to, (p.x, p.y)) > PARK_ARRIVE {
            orders.move_to = Some((p.x, p.y));
        }
    }
}

impl Module for Follow {
    /// Out of sight, gone to another map (or dead) with a portal near where it was last seen: that
    /// portal, the module jumping it; else the master's map by the group panel, when it's elsewhere
    /// and not in a galaxy gate.
    fn travel(&mut self, world: &World, profile: &Profile, _: &Atlas, now: Ms) -> Option<u32> {
        let s = &profile.follow;
        let (Some(map), Some(hero)) = (world.map_id, &world.hero) else {
            return None;
        };
        self.reset_on_map_change(world);
        if self.portal(world, now).is_some()
            || !s.travel_to_master_map
            || self.sight(world, s, hero.user_id).is_some()
        {
            return None;
        }
        let (_, m) = panel_master(world, s, hero.user_id)?;
        let seen = self.seen_here(m, now).is_some();
        if in_gate_elsewhere(m, map, seen) {
            return None;
        }
        let m_map = if seen { map } else { m.map };
        let other = m_map > 0 && m_map != map;
        let dead = !m.active && !m.logged_out;
        if (other || dead)
            && let Some(last) = self.last_seen
            && let Some((&id, _)) = (world.portals.iter())
                .filter(|(_, p)| distance(last, (p.x, p.y)) <= PORTAL_NEAR)
                .nearest(last, |(_, p)| (p.x, p.y))
        {
            self.portal = Some((id, now));
            self.jumped_at = None;
            self.show("Master left, jumping portal".into());
            return None;
        }
        Some(m_map).filter(|&to| other && !GG_MAPS.contains(&to))
    }

    fn status(&self, _: &Profile) -> Option<String> {
        self.status.get().map(str::to_owned)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.follow;
        let Some(hero) = &world.hero else { return };
        let me = hero.user_id;
        self.reset_on_map_change(world);
        self.items(world, s, now, orders);
        // Not fighting this tick, unless it says so below: no firing on.
        orders.stop_firing = world.attacking.is_some();
        // Through the portal the master left by.
        if let Some(id) = self.portal(world, now) {
            return self.jump(world, profile, id, now, orders);
        }
        // No group: an invite taken, else waiting for one.
        if world.group.is_none() {
            if s.accept_group_invites
                && let Some((from, name, _)) =
                    (world.invites.received.iter()).find(|(_, _, at)| now < at + INVITE_TIMEOUT)
            {
                let (from, name) = (*from, name.clone());
                if due(self.accepted_at, ACCEPT_GAP, now) {
                    self.accepted_at = Some(now);
                    orders.group.push(GroupOrder::Accept(from));
                }
                self.show(format!("Accepting invite from {name}"));
            } else {
                self.show("Waiting for group invite".into());
            }
            return;
        }
        let Some(master) = self.sight(world, s, me) else {
            return self.find(world, profile, me, now, orders);
        };
        let Some(ship) = world.ships.get(&master) else {
            return;
        };
        let at = ship.motion.at(now);
        (self.last_seen, self.lost_at, self.park, self.missing_since) =
            (Some(at), None, None, None);
        self.seen_at = Some(now);
        let target = if s.help_attack {
            self.helped(world, master, me, now)
        } else {
            None
        };
        let target = match target {
            Some(t) => {
                self.defend = None;
                Some(t)
            }
            None if s.defend_group => self.defender(world, me, now),
            None => None,
        };
        let Some(target) = target else {
            self.breaking_off = false;
            self.held = None;
            self.follow(world, profile, at, ship.laser_target.is_none(), now, orders);
            return copy_formation(s, ship, orders);
        };
        let radius = f64::from(s.follow_radius);
        let away = distance(hero.motion.at(now), at);
        self.breaking_off = if self.breaking_off {
            away > REJOIN * radius
        } else {
            away > BREAK_OFF * radius
        };
        if self.breaking_off {
            self.held = None;
            self.follow(world, profile, at, false, now, orders);
            return copy_formation(s, ship, orders);
        }
        self.killer.aim(Some(target));
        let name = (world.ships.get(&target))
            .map(|t| t.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("id={target}"));
        self.show(format!("Attacking: {name}"));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        let how = Fight::StillAttackMode;
        self.killer.fight(world, profile, &areas, now, how, orders);
        self.close_in(world, target, now, orders);
        if away > radius {
            orders.mode = Some(profile.configs.run);
        }
    }
}

impl Follow {
    /// A new map: what it knew of the last one goes.
    fn reset_on_map_change(&mut self, world: &World) {
        if world.map_id != self.map {
            self.map = world.map_id;
            (self.held, self.breaking_off, self.last_seen) = (None, false, None);
            (self.defend, self.park, self.missing_since) = (None, None, None);
            (self.master, self.portal) = (None, None);
        }
    }

    /// Flies to the portal and, stopped there, jumps.
    fn jump(&mut self, world: &World, profile: &Profile, id: i32, now: Ms, orders: &mut Orders) {
        let (Some(hero), Some(p)) = (&world.hero, world.portals.get(&id)) else {
            return;
        };
        self.killer.aim(None);
        self.show("Jumping portal to follow master".into());
        orders.mode = Some(profile.configs.run);
        let gate = (p.x, p.y);
        if hero.motion.moving(now) || distance(hero.motion.at(now), gate) > GATE_REACH {
            if distance(hero.motion.to, gate) > GATE_REACH / 2.0 {
                orders.move_to = Some(gate);
            }
            return;
        }
        if due(self.jumped_at, JUMP_GAP, now) {
            self.jumped_at = Some(now);
            orders.jump = true;
        }
    }

    /// Helping, it closes in on the target itself, not on an orbit: at it when far, else a step
    /// round an NPC now and then, so it stays in firing range.
    fn close_in(&mut self, world: &World, target: i32, now: Ms, orders: &mut Orders) {
        let (Some(hero), Some(ship)) = (&world.hero, world.ships.get(&target)) else {
            return;
        };
        let (here, there) = (hero.motion.at(now), ship.motion.at(now));
        if distance(here, there) > CLOSE_IN {
            if distance(hero.motion.to, there) > 1.0 {
                orders.move_to = Some(there);
            }
            return;
        }
        if !ship.npc || !due(self.stepped_at, STEP_GAP, now) {
            return;
        }
        self.stepped_at = Some(now);
        let (w, h) = world.size();
        let angle = bearing(there, here) + STEP_ANGLE;
        let clamp = |v: f64, max: i32| v.clamp(STEP_EDGE, f64::from(max) - STEP_EDGE) as i32;
        let x = clamp(f64::from(there.0) + STEP_RADIUS * angle.cos(), w);
        let y = clamp(f64::from(there.1) + STEP_RADIUS * angle.sin(), h);
        orders.move_to = Some((x, y));
    }
}

/// Following, Copy formation flies the master's drone formation, in the config it's in: its
/// formation id; not the standard one (0).
fn copy_formation(s: &FollowSettings, master: &Ship, orders: &mut Orders) {
    if s.copy_formation && master.formation.is_some_and(|f| f != 0) {
        copy_formation_of(master, orders);
    }
}

/// The mode ordered flown in `ship`'s drone formation, once the server said it.
pub(crate) fn copy_formation_of(ship: &Ship, orders: &mut Orders) {
    let formation = (ship.formation)
        .and_then(|id| usize::try_from(id).ok())
        .and_then(|id| Formation::ALL.get(id).copied());
    if let (Some(formation), Some(mode)) = (formation, orders.mode.as_mut()) {
        mode.formation = Some(formation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::Group;
    use orbiter_protocol::{Message, ShipCreateCommand, ShipInitializationCommand};

    #[test]
    fn follows_the_leader_in_sight_and_travels_to_its_map_when_not() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 1,
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        let leader = Member {
            name: "Lead".into(),
            map: 2,
            active: true,
            ..Member::default()
        };
        world.group = Some(Group {
            leader: 2,
            max_size: 8,
            open: false,
            members: [(1, Member::default()), (2, leader)].into_iter().collect(),
        });
        let profile = Profile::default();
        let mut follow = Follow::new(1);
        let atlas = Atlas::known();
        // Not in sight, on 1-2 by the panel: travel there.
        assert_eq!(follow.travel(&world, &profile, &atlas, 0), Some(2));
        // In sight, 2000 away: after it, off to its side.
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 2,
                x: 3000,
                y: 1000,
                npc: false,
                ..Default::default()
            },
        );
        assert_eq!(follow.travel(&world, &profile, &atlas, 0), None);
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 100, &mut orders);
        let to = orders.move_to.expect("moves");
        assert!(distance(to, (3000, 1000)) <= 300.5);
        assert_eq!(orders.mode, Some(profile.configs.run));
        // Copy formation: the master's, once the server says it, in the same config.
        let mut profile = profile;
        profile.follow.copy_formation = true;
        world.apply(
            &Message::DroneFormationChangeCommand(orbiter_protocol::DroneFormationChangeCommand {
                uid: 2,
                selectedFormationId: 2,
            }),
            0,
        );
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 200, &mut orders);
        let mode = orders.mode.expect("a mode");
        assert_eq!(mode.config, profile.configs.run.config);
        assert_eq!(mode.formation, Some(Formation::Arrow));
    }

    fn grouped(map: u32, members: &[(i32, Member)]) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map as i32,
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        world.group = Some(Group {
            leader: 2,
            max_size: 8,
            open: false,
            members: (members.iter().cloned())
                .chain([(1, Member::default())])
                .collect(),
        });
        world
    }

    fn player(world: &mut World, id: i32, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                x,
                y: 1000,
                npc: false,
                ..Default::default()
            },
        );
    }

    #[test]
    fn follows_the_master_through_the_portal_it_left_by_for_15_s() {
        let on = |map| Member {
            map,
            active: true,
            ..Member::default()
        };
        let mut world = grouped(1, &[(2, on(1))]);
        world.portals.insert(
            5,
            crate::game::world::Portal {
                x: 2200,
                y: 1000,
                design: 1,
            },
        );
        player(&mut world, 2, 2000);
        let (profile, atlas) = (Profile::default(), Atlas::known());
        let mut follow = Follow::new(1);
        assert_eq!(follow.travel(&world, &profile, &atlas, 100), None);
        follow.tick(&world, &profile, 100, &mut Orders::default());
        // Gone, the panel then has it on 1-2: the portal it was by, not map travel.
        world.ships.remove(&2);
        let leader = world.group.as_mut().unwrap().members.get_mut(&2).unwrap();
        (leader.map, leader.at_since) = (2, 200);
        assert_eq!(follow.travel(&world, &profile, &atlas, 300), None);
        assert_eq!(follow.status.get(), Some("Master left, jumping portal"));
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 300, &mut orders);
        assert_eq!(orders.move_to, Some((2200, 1000)));
        // There and stopped: it jumps.
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(2200, 1000);
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 400, &mut orders);
        assert!(orders.jump);
        // Still here after 15 s: map travel.
        assert_eq!(follow.travel(&world, &profile, &atlas, 15_400), Some(2));
    }

    #[test]
    fn in_the_masters_galaxy_gate_it_flies_to_the_panels_place_elsewhere_it_parks() {
        let master = |map| Member {
            map,
            active: true,
            in_gate: true,
            at: (5000, 5000),
            ..Member::default()
        };
        let profile = Profile::default();
        let mut world = grouped(51, &[(2, master(51))]);
        let mut follow = Follow::new(1);
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 100, &mut orders);
        assert_eq!(orders.move_to, Some((5000, 5000)));
        assert_eq!(
            follow.status.get(),
            Some("Moving to master's reported position")
        );
        // In another gate: waits at a portal, none here.
        world.group.as_mut().unwrap().members.insert(2, master(52));
        follow.tick(&world, &profile, 200, &mut Orders::default());
        let status = follow.status.get().unwrap().to_owned();
        assert!(
            status.starts_with("Master is in a galaxy gate (")
                && status.ends_with("), waiting (no portal on this map)"),
            "{status}"
        );
    }

    #[test]
    fn waiting_at_a_portal_says_what_the_panel_gave() {
        // The set master on this map, alive, but the panel gives no place for it.
        let on = Member {
            map: 1,
            active: true,
            ..Member::default()
        };
        let mut world = grouped(1, &[(2, on)]);
        world.portals.insert(
            5,
            crate::game::world::Portal {
                x: 1500,
                y: 1500,
                design: 1,
            },
        );
        let mut profile = Profile::default();
        profile.follow.master_id = 2;
        profile.follow.keep_at_dead_location = false;
        let mut follow = Follow::new(1);
        follow.tick(&world, &profile, 100, &mut Orders::default());
        let said = follow.status.get().unwrap_or_default().to_owned();
        assert!(said.contains("the panel gives no position"), "{said}");
        // Not "active" by the panel (it's so around a map jump) with a place: gone to, not parked.
        let m = world.group.as_mut().unwrap().members.get_mut(&2).unwrap();
        (m.active, m.at, m.at_since) = (false, (5000, 5000), 150);
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 200, &mut orders);
        assert_eq!(orders.move_to, Some((5000, 5000)));
        assert_eq!(
            follow.status.get(),
            Some("Moving to master's reported position")
        );
    }

    #[test]
    fn the_set_master_or_leader_is_followed_never_another_member() {
        let on = Member {
            map: 1,
            active: true,
            ..Member::default()
        };
        let mut world = grouped(1, &[(2, on.clone()), (4, on)]);
        let mut profile = Profile::default();
        profile.follow.master_id = 2;
        // Only member 4 in sight: not followed (the set master's place by the panel instead).
        player(&mut world, 4, 1500);
        let mut follow = Follow::new(1);
        follow.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!(follow.master, None);
        // The set master comes into sight: followed at once.
        player(&mut world, 2, 1200);
        follow.tick(&world, &profile, 200, &mut Orders::default());
        assert_eq!(follow.master, Some(2));
        assert_eq!(follow.status.get(), Some("Following master (200u away)"));
        // No set master, the leader (2) followed: the same.
        profile.follow.master_id = 0;
        profile.follow.follow_group_leader = true;
        world.group.as_mut().unwrap().leader = 2;
        world.ships.remove(&2);
        follow.tick(&world, &profile, 300, &mut Orders::default());
        assert_eq!(follow.master, None);
        // Neither set nor a leader followed: a member in sight, kept.
        profile.follow.follow_group_leader = false;
        follow.tick(&world, &profile, 400, &mut Orders::default());
        assert_eq!(follow.master, Some(4));
    }

    #[test]
    fn helping_closes_in_on_the_target_and_steps_round_an_npc() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 1,
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        world.group = Some(Group {
            leader: 2,
            max_size: 8,
            open: false,
            members: [(1, Member::default()), (2, Member::default())]
                .into_iter()
                .collect(),
        });
        for (id, x, npc) in [(2, 1200, false), (3, 2500, true)] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    x,
                    y: 1000,
                    npc,
                    ..Default::default()
                },
            );
        }
        world.ships.get_mut(&2).unwrap().laser_target = Some(3);
        let profile = Profile::default();
        let mut follow = Follow::new(1);
        // 1500 from the NPC: straight at it, not round it.
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 100, &mut orders);
        assert_eq!(orders.move_to, Some((2500, 1000)));
        // 400 from it: in firing range, a step to 560 from it, half a radian round.
        world.ships.get_mut(&3).unwrap().motion = crate::game::world::Motion::still(1400, 1000);
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 200, &mut orders);
        assert!(orders.fire.is_some(), "fires");
        let to = orders.move_to.expect("steps");
        assert!((distance(to, (1400, 1000)) - 560.0).abs() < 2.0, "{to:?}");
        assert!(to.1 < 1000, "round from its own side: {to:?}");
        // Not again within 1.5 s.
        let mut orders = Orders::default();
        follow.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.move_to, None);
    }
}
