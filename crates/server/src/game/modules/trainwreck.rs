//! Trainwreck: a master (the group leader, the nearest player with the follow tag, or one of the
//! follow ids) followed, and around it, first that applies: the hero defended (with Prioritize
//! defend yourself), the master's target shot (players, NPCs), the master defended from players,
//! the hero defended, enemies near attacked by the shared PvP targeting; boxes near collected out
//! of a fight; then the master followed (Strict mode: right on it, or on where it flies). The
//! master out of sight: on another map by the group panel, travel takes the ship there; destroyed,
//! the hero holds and fights for a while; gone at a portal, it's followed through with Follow via
//! portal jump; with none, Continue without master roams. With Attack CBS the master's clan battle
//! station target is shot too; Copy master formation flies its drone formation out of a fight; Help
//! the leader build places our modules on the free asteroid the master is at (the build block's
//! bounded trip). The leader's map is read from the group panel every Map sync check interval.

use super::base::builder::BuildTrip;
use super::base::{Gun, circle};
use super::collect::{collectable, table_row};
use super::follow::{copy_formation_of, side_angle};
use super::npc_killer::Fight;
use super::pvp::{self, Ammo, Engagement};
use super::{Collect, Patrol};
use crate::api::{Profile, ShipKind};
use crate::game::atlas::{Atlas, GG_MAPS};
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::cbs::{self, Side};
use crate::game::geometry::{Nearest, distance, point};
use crate::game::pathfinder::obstacles;
use crate::game::world::{Hero, Ms, Ship, World, due, secs};

/// Strict mode keeps within this of the master (`diff 50`).
const STRICT: f64 = 50.0;
/// Following: moving when farther than this from the follow point, until this near.
const FOLLOW: f64 = 300.0;
const ARRIVE: f64 = 150.0;
/// The follow point is this far off the master, on a side of its own.
const OFFSET: f64 = 200.0;
/// A master gone this near a portal, this recently, went through it.
const PORTAL_NEAR: f64 = 500.0;
const PORTAL_RECENT: Ms = 15_000;
/// At the portal from this near, it jumps.
const AT_PORTAL: f64 = 150.0;
/// A battle station shot from circling this far off it.
const CBS_RANGE: f64 = 600.0;
/// After a build trip, another isn't started for this long.
const BUILD_REST: Ms = 60_000;
/// The boss boxes taken in the collect mode.
const BOSS_BOXES: [&str; 3] = ["SOLAR_CLASH", "MINDFIRE_BEHEMOTH_BOX_2", "INVOKE_XVI_BOX_2"];

/// What it does this tick, for the status.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Doing {
    Waiting,
    Following,
    Attacking,
    Collecting,
    Alone,
    Building,
}

pub struct Trainwreck {
    engagement: Engagement,
    collect: Collect,
    patrol: Patrol,
    map: Option<u32>,
    /// The master and where it was last seen, when.
    master: Option<i32>,
    last_seen: Option<((i32, i32), Ms)>,
    /// The master destroyed: holding here since.
    dead_since: Option<Ms>,
    /// The last fight's end, for the roam formation's delay.
    fought_at: Option<Ms>,
    /// The portal followed through.
    portal: Option<i32>,
    doing: Doing,
    /// Enable general safety, as last read.
    safety: bool,
    angle: f64,
    seed: u64,
    /// Shooting the master's battle station target.
    gun: Gun,
    /// Helping the leader build, and no trip again until then.
    trip: BuildTrip,
    build_rest: Ms,
    /// The leader's map by the panel, as last read, and when.
    synced: Option<(Option<u32>, Ms)>,
}

/// The follow ids: numbers split on commas, semicolons and blanks.
pub fn parse_ids(text: &str) -> Vec<i32> {
    text.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter_map(|id| id.trim().parse().ok())
        .filter(|&id| id > 0)
        .collect()
}

/// The master in sight: the group leader, the nearest player with the tag, a follow id; the group
/// leader first with Prio group master over tag.
fn master(world: &World, profile: &Profile, hero: &Hero, now: Ms) -> Option<i32> {
    let t = &profile.trainwreck;
    let me = hero.user_id;
    let here = hero.motion.at(now);
    let seen = |id: i32| id != me && world.ships.get(&id).is_some_and(|s| !s.npc);
    let leader = || {
        (world.group.as_ref())
            .map(|g| g.leader)
            .filter(|&id| t.group_master_enabled && seen(id))
    };
    let tagged = || {
        (t.player_tag_enabled && t.player_tag.is_some())
            .then(|| {
                (world.ships.values())
                    .filter(|s| !s.npc && s.user_id != me)
                    .filter(|s| pvp::tagged(profile, s.user_id, t.player_tag.as_ref()))
                    .nearest(here, |s| s.motion.at(now))
                    .map(|s| s.user_id)
            })
            .flatten()
    };
    let by_id = || {
        t.id_master_enabled
            .then(|| parse_ids(&t.id_master_ids).into_iter().find(|&id| seen(id)))
            .flatten()
    };
    if t.prioritize_group_master {
        leader().or_else(tagged).or_else(by_id)
    } else {
        tagged().or_else(leader).or_else(by_id)
    }
}

/// Ours: the hero, a group member, our clan or an allied one, our company (not at war).
fn friendly(world: &World, hero: &Hero, ship: &Ship) -> bool {
    ship.user_id == hero.user_id
        || world
            .group
            .as_ref()
            .is_some_and(|g| g.members.contains_key(&ship.user_id))
        || pvp::same_clan(hero, ship)
        || ship.kind(hero.faction) == ShipKind::Ally
}

/// The nearest player shooting `victim` that may be fought back.
fn player_on(world: &World, hero: &Hero, victim: i32, now: Ms) -> Option<i32> {
    let here = hero.motion.at(now);
    (world.ships.values())
        .filter(|s| !s.npc && s.fires_at(victim) && !friendly(world, hero, s))
        .nearest(here, |s| s.motion.at(now))
        .map(|s| s.user_id)
}

/// The nearest NPC shooting the hero.
fn npc_on_hero(world: &World, hero: &Hero, now: Ms) -> Option<i32> {
    let here = hero.motion.at(now);
    (world.ships.values())
        .filter(|s| s.npc && s.fires_at(hero.user_id))
        .nearest(here, |s| s.motion.at(now))
        .map(|s| s.user_id)
}

impl Trainwreck {
    pub fn new(seed: u64) -> Self {
        Self {
            engagement: Engagement::new(seed),
            collect: Collect::new(seed.rotate_left(7)),
            patrol: Patrol::new(seed.rotate_left(13)),
            map: None,
            master: None,
            last_seen: None,
            dead_since: None,
            fought_at: None,
            portal: None,
            doing: Doing::Waiting,
            safety: true,
            angle: side_angle(seed),
            seed,
            gun: Gun::default(),
            trip: BuildTrip::default(),
            build_rest: 0,
            synced: None,
        }
    }

    /// The leader's map by the group panel, when it's elsewhere and the master isn't in sight
    /// (Group leader map sync).
    fn leader_map(&self, world: &World, profile: &Profile, now: Ms) -> Option<u32> {
        let t = &profile.trainwreck;
        let hero = world.hero.as_ref()?;
        if !t.group_leader_map_sync || master(world, profile, hero, now).is_some() {
            return None;
        }
        let group = world.group.as_ref()?;
        let leader = group
            .members
            .get(&group.leader)
            .filter(|_| group.leader != hero.user_id)?;
        let to = Some(leader.map).filter(|&m| m > 0)?;
        (Some(to) != world.map_id && !GG_MAPS.contains(&to) && !leader.in_gate).then_some(to)
    }

    /// Attack CBS: the master's target a hostile battle station's asset, shot circling it.
    fn shoot_station(
        &mut self,
        world: &World,
        profile: &Profile,
        target: i32,
        now: Ms,
        orders: &mut Orders,
    ) {
        let (Some(hero), Some(at)) = (&world.hero, world.stations.get(&target)) else {
            return;
        };
        let at = (at.x, at.y);
        self.doing = Doing::Attacking;
        self.fought_at = Some(now);
        self.gun.shoot(world, target, at, now, orders);
        orders.stop_firing = false;
        orders.move_to = Some(circle(hero.motion.at(now), at, CBS_RANGE));
        orders.mode = Some(profile.configs.offensive);
    }

    /// Help the leader build: the master at a free asteroid here, our modules placed on it (a
    /// bounded build trip); `true` while the trip has the ship.
    fn help_build(
        &mut self,
        world: &World,
        profile: &Profile,
        master_at: Option<(i32, i32)>,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let block = &profile.trainwreck.station_build;
        if !block.enabled || now < self.build_rest {
            return false;
        }
        let at_rock = |at: (i32, i32)| {
            cbs::asteroid(world).is_some_and(|(_, rock, building)| {
                !building && distance(at, (rock.x, rock.y)) <= f64::from(block.ally_radius)
            })
        };
        if !self.trip.running() && !master_at.is_some_and(at_rock) {
            return false;
        }
        if self.trip.tick(world, profile, block, now, orders).is_some() {
            self.doing = Doing::Building;
            return true;
        }
        tracing::info!("trainwreck: {}", self.trip.last());
        self.build_rest = now + BUILD_REST;
        false
    }

    /// Fights `target` (`Z(target, pvp)`): a player by the PvP settings, an NPC by the table.
    fn fight(
        &mut self,
        world: &World,
        profile: &Profile,
        target: i32,
        master_at: Option<(i32, i32)>,
        now: Ms,
        orders: &mut Orders,
    ) {
        let t = &profile.trainwreck;
        let Some(ship) = world.ships.get(&target) else {
            return;
        };
        self.doing = Doing::Attacking;
        self.fought_at = Some(now);
        let strict = t.strict_mode && master_at.is_some();
        if ship.npc {
            let e = &mut self.engagement;
            e.fight_npc(
                world,
                profile,
                target,
                Ammo {
                    laser: &t.default_npc_ammo,
                    rsb: t.use_rsb,
                },
                now,
                orders,
            );
        } else {
            let how = if strict { Fight::Still } else { Fight::Orbit };
            let p = &profile.pvp;
            self.engagement.fight_player(
                world,
                profile,
                target,
                Ammo {
                    laser: &t.default_ammo,
                    rsb: p.use_rsb,
                },
                p.radius,
                how,
                now,
                orders,
            );
        }
        if strict && let Some(at) = master_at {
            self.strict_follow(world, profile, at, now, orders);
        }
    }

    /// Strict mode (S-M): on the master's place, or on where it flies.
    fn strict_follow(
        &mut self,
        world: &World,
        profile: &Profile,
        at: (i32, i32),
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let point = match self.master.and_then(|id| world.ships.get(&id)) {
            Some(m) if profile.trainwreck.strict_mode_destination => m.motion.to,
            _ => at,
        };
        if distance(hero.motion.at(now), point) > STRICT && distance(hero.motion.to, point) > STRICT
        {
            orders.move_to = Some(point);
        }
    }

    /// Following the master on the map: to its side when too far, in the roam config once the roam
    /// formation's delay after a fight is over.
    fn follow(
        &mut self,
        world: &World,
        profile: &Profile,
        at: (i32, i32),
        now: Ms,
        orders: &mut Orders,
    ) {
        let t = &profile.trainwreck;
        let Some(hero) = &world.hero else { return };
        if self.doing != Doing::Collecting {
            self.doing = Doing::Following;
        }
        if t.strict_mode {
            self.strict_follow(world, profile, at, now, orders);
        } else {
            let point = point(at, self.angle, OFFSET);
            let away = distance(hero.motion.at(now), point);
            if away > FOLLOW && distance(hero.motion.to, point) > ARRIVE {
                orders.move_to = Some(point);
            }
        }
        self.idle_mode(world, profile, now, orders);
    }

    /// Out of a fight: the attack mode held for the roam formation's delay, then idle.
    fn idle_mode(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let delay = Ms::from(profile.trainwreck.roam_formation_delay_ms);
        if !due(self.fought_at, delay, now) {
            orders.stop_firing = world.attacking.is_some();
            orders.mode = Some(self.engagement.smart.choose(world, profile, now));
            return;
        }
        let collecting = orders.mode.take();
        self.engagement.idle(world, profile, now, orders);
        if collecting.is_some() {
            orders.mode = collecting;
        }
    }

    /// A box near to collect, out of a fight or with Collect while attacking.
    fn collect(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let t = &profile.trainwreck;
        let Some(hero) = &world.hero else {
            return false;
        };
        let waiting = self.collect.waiting(world, now);
        if !t.collect || waiting {
            return waiting;
        }
        let here = hero.motion.at(now);
        let areas = obstacles(world, profile);
        let rows = |kind: &str| table_row(profile, kind);
        let near = (collectable(world, profile, &areas, &rows, now, false, &[]).into_iter())
            .filter(|b| distance(here, (b.x, b.y)) <= f64::from(t.collect_radius))
            .nearest(here, |b| (b.x, b.y));
        let Some(b) = near else { return false };
        if t.boss_box_collect_mode && BOSS_BOXES.iter().any(|k| b.detail.eq_ignore_ascii_case(k)) {
            orders.mode = Some(profile.configs.collect);
        }
        self.doing = Doing::Collecting;
        self.collect.collect(world, profile, &areas, b, now, orders);
        true
    }

    /// The master out of sight on this map: destroyed (hold and fight a while), gone at a portal
    /// (through it, with Follow via portal jump), else its last place a moment, then wait or roam.
    fn absent(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let t = &profile.trainwreck;
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let leader = world.group.as_ref().and_then(|g| g.members.get(&g.leader));
        let dead = leader.is_some_and(|m| !m.active && !m.logged_out);
        if dead {
            let since = *self.dead_since.get_or_insert(now);
            if now < since + secs(t.fight_on_after_leader_dies_s) {
                self.doing = Doing::Waiting;
                return self.idle_mode(world, profile, now, orders);
            }
        } else {
            self.dead_since = None;
        }
        if t.follow_via_portal_jump
            && let Some((at, seen)) = self.last_seen
            && now < seen + PORTAL_RECENT
        {
            let portal = (self.portal)
                .and_then(|id| world.portals.get(&id).map(|p| (id, p)))
                .or_else(|| {
                    (world.portals.iter())
                        .filter(|(_, p)| distance(at, (p.x, p.y)) <= PORTAL_NEAR)
                        .nearest(at, |a| (a.1.x, a.1.y))
                        .map(|(&id, p)| (id, p))
                });
            if let Some((id, p)) = portal {
                if self.portal != Some(id) {
                    tracing::info!("trainwreck: master vanished at a portal, following it through");
                }
                self.portal = Some(id);
                self.doing = Doing::Following;
                if distance(here, (p.x, p.y)) <= AT_PORTAL {
                    orders.jump = true;
                } else if distance(hero.motion.to, (p.x, p.y)) > AT_PORTAL / 2.0 {
                    orders.move_to = Some((p.x, p.y));
                }
                orders.mode = Some(profile.configs.run);
                return;
            }
        }
        if t.continue_without_master {
            self.doing = Doing::Alone;
            if !hero.motion.moving(now) {
                orders.move_to = self.patrol.place(world, profile);
            }
        } else {
            self.doing = Doing::Waiting;
            if let Some((at, _)) = self.last_seen
                && distance(here, at) > ARRIVE
                && distance(hero.motion.to, at) > ARRIVE
            {
                orders.move_to = Some(at);
            }
        }
        self.idle_mode(world, profile, now, orders);
    }
}

impl Module for Trainwreck {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let t = &profile.trainwreck;
        self.safety = t.enable_safety;
        if world.map_id != self.map {
            self.map = world.map_id;
            (self.last_seen, self.portal) = (None, None);
            self.engagement.drop_target("map changed", world);
        }
        self.engagement.note_disruptor(world, profile);
        let me = hero.user_id;
        let here = hero.motion.at(now);
        self.master = master(world, profile, hero, now);
        let master_ship = self.master.and_then(|id| world.ships.get(&id));
        let master_at = master_ship.map(|m| m.motion.at(now));
        if let Some(at) = master_at {
            (self.last_seen, self.dead_since, self.portal) = (Some((at, now)), None, None);
        }
        self.doing = Doing::Waiting;
        // The target kept while it's fair game, within the attack radius (with Chase escaping
        // enemies, as far as the distance ignore).
        let keep = if t.chase_enemy && !t.strict_mode {
            f64::from(t.attack_radius).max(f64::from(profile.npc_killer.ignore_npc_distance))
        } else {
            f64::from(t.attack_radius)
        };
        let current = (self.engagement.target())
            .and_then(|id| world.ships.get(&id))
            .filter(|s| distance(here, s.motion.at(now)) <= keep)
            .filter(|s| s.npc || pvp::skip_reason(world, profile, s).is_none())
            .map(|s| s.user_id);
        if current.is_none() && self.engagement.target().is_some() {
            self.engagement.drop_target("gone or out of range", world);
        }
        let mine = || {
            t.defend_yourself
                .then(|| player_on(world, hero, me, now))
                .flatten()
                .or_else(|| {
                    t.alien_defend_yourself
                        .then(|| npc_on_hero(world, hero, now))
                        .flatten()
                })
        };
        let masters = || {
            master_ship.and_then(|m| m.laser_target).filter(|&id| {
                world.ships.get(&id).is_some_and(|s| {
                    if s.npc {
                        t.attack_npc
                    } else {
                        t.attack_player && !friendly(world, hero, s)
                    }
                })
            })
        };
        let on_master = || {
            (t.defend_master)
                .then(|| self.master.and_then(|m| player_on(world, hero, m, now)))
                .flatten()
        };
        let mut target = None;
        if t.prioritize_defend_yourself {
            target = mine();
        }
        if target.is_none() && t.prioritize_defend_master {
            target = on_master();
        }
        target = target.or_else(masters).or_else(on_master).or_else(mine);
        if target.is_none() && t.auto_attack_enemies {
            target = current.filter(|&id| world.ships.get(&id).is_some_and(|s| !s.npc));
            if target.is_none() {
                let from = if t.strict_mode {
                    master_at.unwrap_or(here)
                } else {
                    here
                };
                target = pvp::pick(
                    world,
                    profile,
                    from,
                    f64::from(t.auto_attack_radius),
                    false,
                    now,
                );
            }
        }
        // Attack CBS: the master's target a hostile station's hull or module.
        let station = (t.attack_cbs && target.is_none())
            .then(|| master_ship.and_then(|m| m.laser_target))
            .flatten()
            .filter(|id| !world.ships.contains_key(id) && world.stations.contains_key(id))
            .filter(|&id| {
                cbs::bases(world)
                    .iter()
                    .any(|b| b.side == Side::Hostile && (b.hull == id || b.modules.contains(&id)))
            });
        if let Some(id) = station {
            self.engagement
                .drop_target("shooting the master's station target", world);
            self.shoot_station(world, profile, id, now, orders);
            return;
        }
        let in_fight = target.is_some();
        if let Some(id) = target {
            self.fight(world, profile, id, master_at, now, orders);
        }
        if (!in_fight || t.collect_while_attacking) && self.collect(world, profile, now, orders) {
            if !in_fight {
                self.idle_mode(world, profile, now, orders);
            }
            return;
        }
        if in_fight {
            return;
        }
        if self.help_build(world, profile, master_at, now, orders) {
            return;
        }
        match master_at {
            Some(at) => self.follow(world, profile, at, now, orders),
            None => self.absent(world, profile, now, orders),
        }
        if t.copy_master_formation
            && let Some(m) = master_ship
        {
            copy_formation_of(m, orders);
        }
    }

    /// The master's map by the group panel, when it's elsewhere (Group leader map sync); else
    /// wherever the ship is.
    fn travel(&mut self, world: &World, profile: &Profile, _atlas: &Atlas, now: Ms) -> Option<u32> {
        let every = secs(profile.trainwreck.map_sync_check_interval_s.max(1));
        match self.synced {
            Some((map, at)) if now < at + every && map != world.map_id => map,
            _ => {
                let map = self.leader_map(world, profile, now);
                self.synced = Some((map, now));
                map
            }
        }
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        Some(
            match self.doing {
                Doing::Waiting => "Waiting for master",
                Doing::Following => "Following",
                Doing::Attacking => "Attacking",
                Doing::Collecting => "Collecting",
                Doing::Alone => "Hunting alone (no master)",
                Doing::Building => "Helping the leader build",
            }
            .into(),
        )
    }

    fn safety(&self, _world: &World) -> bool {
        self.safety
    }

    fn pet_gear(&self) -> Option<i16> {
        self.engagement.pet_passive.then_some(gear::PASSIVE)
    }

    fn joined(&mut self) {
        *self = Self::new(self.seed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::world_with;
    use crate::game::world::{Group, Member};

    fn grouped(world: &mut World, leader: i32) {
        world.group = Some(Group {
            leader,
            max_size: 8,
            open: false,
            members: [
                (1, Member::default()),
                (
                    leader,
                    Member {
                        active: true,
                        map: 1,
                        ..Member::default()
                    },
                ),
            ]
            .into_iter()
            .collect(),
        });
    }

    #[test]
    fn follow_ids_split_on_commas_semicolons_and_blanks() {
        assert_eq!(parse_ids("12345, 67890;42 x 0"), vec![12345, 67890, 42]);
    }

    #[test]
    fn follows_the_leader_and_shoots_its_target() {
        // The leader (2) far off, same company; an enemy (3) it shoots.
        let mut world = world_with(&[(2, 3000, "ship_goliath", 1), (3, 3400, "ship_goliath", 2)]);
        grouped(&mut world, 2);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let mut tw = Trainwreck::new(1);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100, &mut orders);
        assert_eq!(tw.doing, Doing::Following);
        let to = orders.move_to.expect("follows");
        assert!(distance(to, (3000, 1000)) <= OFFSET + 1.0);
        // It fires at 3: so do we.
        world.ships.get_mut(&2).unwrap().laser_target = Some(3);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 200, &mut orders);
        assert_eq!(tw.doing, Doing::Attacking);
        assert_eq!(tw.engagement.target(), Some(3));
    }

    #[test]
    fn defends_itself_and_the_master_and_auto_attacks_near() {
        let mut world = world_with(&[(2, 1100, "ship_goliath", 1), (3, 1500, "ship_goliath", 2)]);
        grouped(&mut world, 2);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let mut tw = Trainwreck::new(1);
        // 3 is 500 off, inside the auto-attack radius (800).
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100, &mut orders);
        assert_eq!(tw.engagement.target(), Some(3));
        // Off: only when it shoots the master.
        profile.trainwreck.auto_attack_enemies = false;
        let mut tw = Trainwreck::new(1);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100, &mut orders);
        assert_eq!(tw.engagement.target(), None);
        world.ships.get_mut(&3).unwrap().laser_target = Some(2);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 200, &mut orders);
        assert_eq!(tw.engagement.target(), Some(3));
    }

    #[test]
    fn travels_to_the_leaders_map_by_the_panel() {
        let mut world = world_with(&[]);
        grouped(&mut world, 2);
        world
            .group
            .as_mut()
            .unwrap()
            .members
            .get_mut(&2)
            .unwrap()
            .map = 3;
        let profile = Profile::default();
        let mut tw = Trainwreck::new(1);
        assert_eq!(tw.travel(&world, &profile, &Atlas::default(), 0), Some(3));
        // The panel read again only every 5 s.
        let leader = |w: &mut World| w.group.as_mut().unwrap().members.get_mut(&2).unwrap().map = 4;
        leader(&mut world);
        assert_eq!(
            tw.travel(&world, &profile, &Atlas::default(), 4000),
            Some(3)
        );
        assert_eq!(
            tw.travel(&world, &profile, &Atlas::default(), 5000),
            Some(4)
        );
    }

    #[test]
    fn shoots_the_masters_station_target_with_attack_cbs() {
        use crate::game::modules::base::testing::asset;
        use orbiter_protocol::AssetType;
        let mut world = world_with(&[(2, 1100, "ship_goliath", 1)]);
        grouped(&mut world, 2);
        asset(
            &mut world,
            60,
            AssetType::BATTLESTATION,
            "Foe",
            9,
            1500,
            1000,
        );
        world.ships.get_mut(&2).unwrap().laser_target = Some(60);
        let mut profile = Profile::default();
        let mut tw = Trainwreck::new(1);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100, &mut orders);
        assert_eq!(tw.doing, Doing::Following);
        profile.trainwreck.attack_cbs = true;
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 200, &mut orders);
        assert_eq!(tw.doing, Doing::Attacking);
        assert_eq!(orders.select.map(|s| s.target), Some(60));
    }

    #[test]
    fn copies_the_masters_formation_out_of_a_fight() {
        let mut world = world_with(&[(2, 3000, "ship_goliath", 1)]);
        grouped(&mut world, 2);
        world.ships.get_mut(&2).unwrap().formation = Some(
            crate::api::Formation::ALL
                .iter()
                .position(|f| *f == crate::api::Formation::Diamond)
                .unwrap() as i32,
        );
        let mut profile = Profile::default();
        profile.trainwreck.copy_master_formation = true;
        let mut tw = Trainwreck::new(1);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100_000, &mut orders);
        assert_eq!(
            orders.mode.and_then(|m| m.formation),
            Some(crate::api::Formation::Diamond)
        );
    }

    #[test]
    fn helps_the_leader_build_the_asteroid_it_is_at() {
        use crate::game::cbs::CbsOrder;
        use crate::game::modules::base::testing::asset;
        use orbiter_protocol::AssetType;
        let mut world = world_with(&[(2, 1300, "ship_goliath", 1)]);
        grouped(&mut world, 2);
        asset(&mut world, 7, AssetType::ASTEROID, "", 0, 1400, 1000);
        let mut profile = Profile::default();
        profile.trainwreck.station_build.enabled = true;
        let mut tw = Trainwreck::new(1);
        let mut orders = Orders::default();
        tw.tick(&world, &profile, 100, &mut orders);
        assert_eq!(tw.doing, Doing::Building);
        assert_eq!(orders.cbs, vec![CbsOrder::Open(7)]);
    }
}
