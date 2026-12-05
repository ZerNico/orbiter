//! The PvP Module and the PvP pieces it shares with Trainwreck: the targeting (whitelist, blacklist
//! and clan blacklist, train leader and Citadel priority tags, ship priorities), the engagement
//! (who's passed over and why, the pick within the attack radius, the chase distance) and the
//! formation ladder.
//!
//! The module hunts on the working map: the best enemy within the attack radius is fought, orbited
//! at the radius, in the shield ladder's mode (or the offensive config, the run config below the
//! shield set); with none, the shields are refilled and, with Roam when nobody is around, it roams.

use std::collections::BTreeMap;

use super::npc_killer::{Fight, Host, RowFn, row_for};
use super::{NpcKiller, Patrol, npc_key};
use crate::api::{Formation, NpcFlag, NpcRow, Profile, PvpTargetingSettings, ShipKind, ShipMode};
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::{Nearest, distance};
use crate::game::pathfinder::obstacles;
use crate::game::world::effect::{PVP_PROTECTION, REVENGE};
use crate::game::world::{Hero, Ms, Ship, World, due};

/// Never attacked.
pub const NEVER: i32 = i32::MAX;
/// A better target looked for this often while one is held, and this soon after a scan found none
/// (with none held it looks every tick).
const SCAN: Ms = 500;
const SCAN_EMPTY: Ms = 150;
/// A target given up is left alone this long: out of range before the lock, or Berserker's revenge…
const GIVE_UP_SHORT: Ms = 1000;
/// …or the attack stuck, or locked and out of range while it can't be caught.
const GIVE_UP_LONG: Ms = 5000;
/// The attack hurts nothing this long: stuck.
const BUGGED: Ms = 3000;
/// A shield that hasn't risen this long isn't refilling.
const SHIELD_RISE: Ms = 1000;
/// Smart config change: armed again this long after a switch (`RETRY_MS`).
const REARM: Ms = 30_000;
/// The shield is full from this share.
const FULL_SHIELD: f64 = 0.99;

/// Its shield rose within the last second, or is full.
pub fn regenerating(ship: &Ship, now: Ms) -> bool {
    !due(ship.shield_rose_at, SHIELD_RISE, now)
        || (ship.shield)
            .is_some_and(|(s, max)| max > 0 && f64::from(s) / f64::from(max) > FULL_SHIELD)
}

/// Whether the saved player `id` carries `tag` (none set: no).
pub fn tagged(profile: &Profile, id: i32, tag: Option<&String>) -> bool {
    let Some(tag) = tag else { return false };
    (u32::try_from(id).ok())
        .and_then(|id| profile.players.get(&id))
        .is_some_and(|info| info.tags.contains(tag))
}

/// In our clan: the same clan id, else the same tag.
pub fn same_clan(hero: &Hero, ship: &Ship) -> bool {
    if hero.clan_id != 0 && ship.clan_id != 0 {
        return hero.clan_id == ship.clan_id;
    }
    !hero.clan_tag.trim().is_empty()
        && hero
            .clan_tag
            .trim()
            .eq_ignore_ascii_case(ship.clan_tag.trim())
}

/// On the clan blacklist: its clan id, or its tag as `[TAG]` or `TAG`.
pub fn clan_listed(list: &str, ship: &Ship) -> bool {
    list.split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .any(|entry| {
            if let Ok(id) = entry.parse::<i64>() {
                return ship.clan_id != 0 && i64::from(ship.clan_id) == id;
            }
            let tag = entry
                .strip_prefix('[')
                .and_then(|e| e.strip_suffix(']'))
                .unwrap_or(entry);
            !ship.clan_tag.is_empty() && tag.eq_ignore_ascii_case(ship.clan_tag.trim())
        })
}

pub fn train_leader(profile: &Profile, s: &PvpTargetingSettings, id: i32) -> bool {
    tagged(profile, id, s.train_leader_tag.as_ref())
}

/// A blacklisted enemy in sight while others are shot too.
pub fn blacklisted_visible(world: &World, profile: &Profile, s: &PvpTargetingSettings) -> bool {
    let (Some(tag), Some(hero)) = (&s.blacklist_tag, &world.hero) else {
        return false;
    };
    s.shoot_others
        && (world.ships.values()).any(|ship| {
            !ship.npc
                && ship.kind(hero.faction) == ShipKind::Enemy
                && tagged(profile, ship.user_id, Some(tag))
        })
}

/// Through the tags: a train leader unless whitelisted; with no list, anyone; with lists, the
/// blacklisted (by tag or clan), and others only while shooting others and no blacklisted enemy is
/// in sight. A whitelisted player never.
pub fn passes_tags(
    profile: &Profile,
    s: &PvpTargetingSettings,
    ship: &Ship,
    blacklisted_in_sight: bool,
) -> bool {
    let id = ship.user_id;
    let whitelisted = tagged(profile, id, s.whitelist_tag.as_ref());
    if whitelisted {
        return false;
    }
    if train_leader(profile, s, id) {
        return true;
    }
    let tag = s.blacklist_tag.is_some();
    let clans = !s.clan_blacklist.trim().is_empty();
    if !tag && !clans {
        return true;
    }
    let listed = tagged(profile, id, s.blacklist_tag.as_ref())
        || (clans && clan_listed(&s.clan_blacklist, ship));
    listed || (s.shoot_others && !blacklisted_in_sight)
}

/// Its place in the order, lower first; [`NEVER`] for an ignored disruptor.
pub fn priority(profile: &Profile, s: &PvpTargetingSettings, ship: &Ship) -> i32 {
    if train_leader(profile, s, ship.user_id) {
        return -1;
    }
    let ship_type = ship.ship_type.as_str();
    if ship_type.contains("ship_disruptor") {
        if s.ignore_disruptor {
            return NEVER;
        }
        if s.disruptor_high != s.disruptor_low {
            return if s.disruptor_high { 0 } else { 2 };
        }
    }
    if (s.solace_first && ship_type.contains("ship_solace"))
        || (s.spearhead_first && ship_type.contains("ship_spearhead"))
    {
        return 0;
    }
    if ship_type.contains("ship_citadel") {
        if s.citadel_priority_tag.is_some()
            && tagged(profile, ship.user_id, s.citadel_priority_tag.as_ref())
        {
            return if s.invert_priority { 2 } else { 0 };
        }
        if s.citadel_first {
            return 0;
        }
    }
    1
}

/// In the hero's group.
fn in_group(world: &World, id: i32) -> bool {
    world
        .group
        .as_ref()
        .is_some_and(|g| g.members.contains_key(&id))
}

/// Why a player isn't fought now, if it isn't.
pub fn skip_reason(world: &World, profile: &Profile, ship: &Ship) -> Option<&'static str> {
    let hero = world.hero.as_ref()?;
    let p = &profile.pvp;
    let s = &p.targeting;
    if ship.npc || ship.user_id == hero.user_id {
        return Some("not a player");
    }
    let shoots = ship.fires_at(hero.user_id);
    if world.blacklisted.contains_key(&ship.user_id) {
        Some("blacklisted")
    } else if in_group(world, ship.user_id) {
        Some("in our group")
    } else if world.has_modifier(ship.user_id, PVP_PROTECTION) {
        // Ignore enemies not in PvP mode reads this effect too, so it never decides.
        Some("PVP_PROTECTION")
    } else if world.has_modifier(ship.user_id, REVENGE) {
        Some("Berserker Revenge")
    } else if s.ignore_disruptor && ship.ship_type.contains("ship_disruptor") {
        Some("a disruptor")
    } else if p.ignore_cloaked_enemies && ship.cloaked {
        Some("cloaked")
    } else if same_clan(hero, ship) {
        Some("our own clan")
    } else if ship.clan_friend == Some(true) {
        Some("allied or under a NAP")
    } else if ship.kind(hero.faction) != ShipKind::Enemy && !(s.respond_to_same_company && shoots) {
        Some("same company and attacking our own company is off")
    } else if s.only_respond && !shoots {
        Some("\"only respond\" is on and they are not shooting us")
    } else if p.avoid_portals
        && !shoots
        && (world.portals.values()).any(|portal| {
            distance((portal.x, portal.y), ship.motion.to) < f64::from(p.portal_avoid_radius)
        })
    {
        Some("too near a portal")
    } else {
        None
    }
}

/// Inside the preferred zone, or none painted on this map, or chasing anywhere.
pub fn may_chase_to(world: &World, profile: &Profile, at: (i32, i32)) -> bool {
    profile.pvp.targeting.chase_enemy
        || world
            .map_id
            .and_then(|m| profile.preferred.get(&m))
            .is_none_or(|zone| zone.is_empty() || zone.contains(at, world.size()))
}

/// How far a target is kept: the attack radius, or with Chase enemy as far as the NPC killer's
/// distance ignore.
pub fn chase_distance(profile: &Profile) -> f64 {
    let attack = f64::from(profile.pvp.attack_radius);
    if profile.pvp.targeting.chase_enemy {
        attack.max(f64::from(profile.npc_killer.ignore_npc_distance))
    } else {
        attack
    }
}

/// The best player to fight within `radius` of `from`: not passed over, through the tags, by
/// priority, then distance, then hull; `zone`: only where it may chase.
pub fn pick(
    world: &World,
    profile: &Profile,
    from: (i32, i32),
    radius: f64,
    zone: bool,
    now: Ms,
) -> Option<i32> {
    pick_but(world, profile, from, radius, zone, now, |_| false)
}

/// [`pick`], passing over those `left` says.
fn pick_but(
    world: &World,
    profile: &Profile,
    from: (i32, i32),
    radius: f64,
    zone: bool,
    now: Ms,
    left: impl Fn(i32) -> bool,
) -> Option<i32> {
    let s = &profile.pvp.targeting;
    let in_sight = blacklisted_visible(world, profile, s);
    (world.ships.values())
        .filter(|ship| !ship.npc && !left(ship.user_id))
        .filter(|ship| skip_reason(world, profile, ship).is_none())
        .filter(|ship| passes_tags(profile, s, ship, in_sight))
        .filter_map(|ship| {
            let at = ship.motion.at(now);
            let away = distance(from, at);
            let rank = priority(profile, s, ship);
            (away <= radius && rank < NEVER && (!zone || may_chase_to(world, profile, at)))
                .then_some(((rank, away, ship.hull_share()), ship.user_id))
        })
        .min_by(|((ra, da, ha), _), ((rb, db, hb), _)| {
            ra.cmp(rb).then(da.total_cmp(db)).then(ha.total_cmp(hb))
        })
        .map(|(_, id)| id)
}

/// The shield ladder (`SmartFormation`), and with it off the run config below the shield set.
#[derive(Default)]
pub struct SmartFormation {
    /// Smart config change may switch (the shield was seen above its threshold since).
    armed: bool,
    /// The config switched to, and when.
    config: Option<(u8, Ms)>,
}

impl SmartFormation {
    /// The mode to fight in (`choose`).
    pub fn choose(&mut self, world: &World, profile: &Profile, now: Ms) -> ShipMode {
        let p = &profile.pvp;
        let f = &p.formation;
        let Some(hero) = &world.hero else {
            return profile.configs.offensive;
        };
        let no_shield = hero.shield_max <= 0;
        let shield = hero.shield_share() * 100.0;
        let hull = hero.hull_share() * 100.0;
        if !f.smart_formation {
            self.config = None;
            let left = if no_shield { hull } else { shield };
            return if left < f64::from(p.run_below_shield_percent) {
                profile.configs.run
            } else {
                profile.configs.offensive
            };
        }
        let current = (self.config.map(|(c, _)| c))
            .or(world.config)
            .unwrap_or(profile.configs.offensive.config);
        if f.smart_config_change {
            let (left, threshold) = if no_shield {
                let hp = if f.config_change_hp_percent > 0 {
                    f.config_change_hp_percent
                } else {
                    f.config_change_percent
                };
                (hull, f64::from(hp))
            } else {
                (shield, f64::from(f.config_change_percent))
            };
            let rearmed = self.config.is_none_or(|(_, at)| now >= at + REARM);
            if left >= threshold {
                self.armed = true;
            } else if self.armed || rearmed {
                let other = if current == 1 { 2 } else { 1 };
                tracing::info!("pvp: smart config change to config {other}");
                self.config = Some((other, now));
                self.armed = false;
                return ShipMode {
                    config: other,
                    formation: Some(Formation::Ring),
                };
            }
        }
        let formation = if no_shield || shield < f64::from(f.star_to_drill_percent) {
            Formation::Drill
        } else if shield < f64::from(f.heart_to_star_percent) {
            Formation::Star
        } else if shield < f64::from(f.ring_to_heart_percent) {
            Formation::Heart
        } else {
            Formation::Ring
        };
        ShipMode {
            config: current,
            formation: Some(formation),
        }
    }

    /// Out of a fight (`forget`).
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// The ammo a fight takes: the default laser, RSB on it or not.
#[derive(Clone, Copy)]
pub struct Ammo<'a> {
    pub laser: &'a str,
    pub rsb: bool,
}

/// Fighting players (and NPCs) for the PvP modules: the target, the ladder, the shield refill.
pub struct Engagement {
    pub killer: NpcKiller,
    target: Option<i32>,
    next_scan: Ms,
    pub smart: SmartFormation,
    /// Refilling the shields out of a fight in this mode, the offensive or the roam one.
    repairing: Option<ShipMode>,
    /// The hero's shield as last seen, and when it last rose.
    shield: Option<(i32, Ms)>,
    /// The P.E.T. passive now: a disruptor is on the hero.
    pub pet_passive: bool,
    /// Players already said to be passed over, and why.
    said: BTreeMap<i32, &'static str>,
    /// Players given up, left alone until then.
    left: BTreeMap<i32, Ms>,
    /// The last target let go, and why.
    dropped: Option<(i32, String)>,
    seed: u64,
}

impl Engagement {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            killer: NpcKiller::new(seed),
            target: None,
            next_scan: 0,
            smart: SmartFormation::default(),
            repairing: None,
            shield: None,
            pet_passive: false,
            said: BTreeMap::new(),
            left: BTreeMap::new(),
            dropped: None,
        }
    }

    pub fn target(&self) -> Option<i32> {
        self.target
    }

    /// A new connection: nothing fought, nothing left alone, as new.
    pub fn joined(&mut self) {
        *self = Self::new(self.seed);
    }

    /// Why the last target was let go, if one was since the last pick.
    pub fn drop_reason(&self) -> Option<&str> {
        self.dropped.as_ref().map(|(_, why)| why.as_str())
    }

    /// Lets the target go; the next scan comes at once.
    pub fn drop_target(&mut self, why: &str, world: &World) {
        if let Some(id) = self.target.take() {
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            tracing::info!("pvp: letting {name} ({id}) go: {why}");
            self.dropped = Some((id, why.to_owned()));
        }
        self.next_scan = 0;
        self.killer.aim(None);
    }

    /// Gives up a target it can't fight: for a second on Berserker's revenge, or out of the attack
    /// radius before the lock; for 5 s locked when the attack is stuck, beyond the chase distance,
    /// or out of the attack radius with over 90% hull, or standing there out of it with its shield
    /// rising or full. Whether it did.
    pub fn give_up(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let (Some(id), Some(hero)) = (self.target, &world.hero) else {
            return false;
        };
        let Some(ship) = world.ships.get(&id) else {
            return false;
        };
        let away = distance(hero.motion.at(now), ship.motion.at(now));
        let attack = f64::from(profile.pvp.attack_radius);
        let out = away > attack;
        let (time, why) = if world.has_modifier(id, REVENGE) {
            orders.stop_firing = world.attacking.is_some();
            (GIVE_UP_SHORT, "Berserker Revenge")
        } else if world.selected != Some(id) {
            if !out {
                return false;
            }
            (GIVE_UP_SHORT, "out of range before the lock")
        } else if bugged(world, ship, now) {
            (GIVE_UP_LONG, "the attack is stuck")
        } else if away > chase_distance(profile) {
            (GIVE_UP_LONG, "out of chase range")
        } else if out && ship.hull_share() > 0.9 {
            (GIVE_UP_LONG, "out of range with its hull nearly full")
        } else if out && !ship.motion.moving(now) && regenerating(ship, now) {
            (GIVE_UP_LONG, "out of range and regenerating")
        } else {
            return false;
        };
        self.left.insert(id, now + time);
        self.drop_target(why, world);
        true
    }

    /// A disruptor targeting the hero puts the P.E.T. on passive.
    pub fn note_disruptor(&mut self, world: &World, profile: &Profile) {
        let Some(hero) = &world.hero else { return };
        self.pet_passive = profile.pvp.targeting.pet_passive_on_disruptor
            && (world.ships.values()).any(|s| {
                !s.npc && s.ship_type.contains("ship_disruptor") && s.fires_at(hero.user_id)
            });
    }

    /// The player to fight: the current one while it's still fair game (a player the hero already
    /// fires at, the module's, counts as it: the target is shared), a better one looked for every
    /// half second while one's held, at once after one's let go; `zone`: only where it may chase.
    pub fn find(&mut self, world: &World, profile: &Profile, zone: bool, now: Ms) -> Option<i32> {
        self.find_but(world, profile, zone, now, &|_| false)
    }

    /// [`Self::find`] as if the `hidden` ships weren't there (Black Light's clan whitelist).
    pub fn find_but(
        &mut self,
        world: &World,
        profile: &Profile,
        zone: bool,
        now: Ms,
        hidden: &dyn Fn(&Ship) -> bool,
    ) -> Option<i32> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let seen = |id: &i32| world.ships.get(id).filter(|s| !hidden(s));
        self.left.retain(|_, until| now < *until);
        let dropped = self.dropped.as_ref().map(|(id, _)| *id);
        if self.target.is_none()
            && let Some(id) = world.attacking.filter(|&id| Some(id) != dropped)
            && seen(&id).is_some_and(|s| !s.npc && s.user_id != hero.user_id)
        {
            self.target = Some(id);
        }
        if let Some(id) = self.target {
            let why = match seen(&id) {
                None => Some("gone".to_owned()),
                Some(ship) => match skip_reason(world, profile, ship) {
                    Some(_) => Some("no longer attackable".to_owned()),
                    None => {
                        let away = distance(here, ship.motion.at(now));
                        if away > chase_distance(profile) {
                            Some(format!("out of chase range ({}u)", away as i64))
                        } else if zone && !may_chase_to(world, profile, ship.motion.at(now)) {
                            Some("outside the preferred zone and Chase Enemy is off".to_owned())
                        } else {
                            None
                        }
                    }
                },
            };
            if let Some(why) = why {
                self.drop_target(&why, world);
            } else if now < self.next_scan {
                return self.target;
            }
        }
        self.say_passed_over(world, profile, here, now, hidden);
        let radius = f64::from(profile.pvp.attack_radius);
        let left = |id| self.left.contains_key(&id) || seen(&id).is_none();
        let best = pick_but(world, profile, here, radius, zone, now, left);
        let s = &profile.pvp.targeting;
        let rank = |id: Option<i32>| {
            id.and_then(|id| world.ships.get(&id))
                .map_or(NEVER, |ship| priority(profile, s, ship))
        };
        // A new one only when it ranks higher than the one fought.
        if best.is_some() && (self.target.is_none() || rank(best) < rank(self.target)) {
            if best != self.target
                && let Some(ship) = best.and_then(|id| world.ships.get(&id))
            {
                tracing::info!("pvp: attacking {} ({})", ship.name, ship.user_id);
            }
            self.target = best;
            self.dropped = None;
        }
        self.next_scan = now
            + if self.target.is_some() {
                SCAN
            } else {
                SCAN_EMPTY
            };
        self.target
    }

    /// Off the working map: the nearest player shooting at the hero (not passed over) is locked and
    /// fired at, else, with Chase enemy, the best enemy around. With Chase enemy it's fought there
    /// (the fight mode, orbiting; `true`: the trip waits); without, the trip goes on in its config,
    /// firing on the way.
    pub fn on_the_way(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        let p = &profile.pvp;
        let chase = p.targeting.chase_enemy;
        let here = hero.motion.at(now);
        let shooter = (world.ships.values())
            .filter(|s| s.fires_at(hero.user_id) && skip_reason(world, profile, s).is_none())
            .nearest(here, |s| s.motion.at(now))
            .map(|s| s.user_id);
        let target = match shooter {
            Some(id) => {
                if self.target != Some(id) {
                    let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
                    tracing::info!("pvp: {name} ({id}) is shooting at us on the way: firing back");
                }
                self.target = Some(id);
                Some(id)
            }
            None if chase => self.find(world, profile, false, now),
            None => None,
        };
        let Some(target) = target else {
            if self.target.is_some() {
                self.drop_target("no one shooting on the way", world);
                orders.stop_firing = world.attacking.is_some();
            }
            return false;
        };
        let travel = (orders.move_to, orders.mode);
        let how = if chase { Fight::Orbit } else { Fight::Still };
        let ammo = Ammo {
            laser: &p.default_ammo,
            rsb: p.use_rsb,
        };
        self.fight_player(world, profile, target, ammo, p.radius, how, now, orders);
        if !chase {
            (orders.move_to, orders.mode) = travel;
        }
        chase
    }

    /// Players within the attack radius passed over, said once for each reason.
    fn say_passed_over(
        &mut self,
        world: &World,
        profile: &Profile,
        here: (i32, i32),
        now: Ms,
        hidden: &dyn Fn(&Ship) -> bool,
    ) {
        let radius = f64::from(profile.pvp.attack_radius);
        let seen = |s: &&Ship| !hidden(s);
        self.said
            .retain(|id, _| world.ships.get(id).is_some_and(|s| seen(&s)));
        for ship in world.ships.values().filter(|s| !s.npc && seen(s)) {
            if distance(here, ship.motion.at(now)) > radius {
                continue;
            }
            match skip_reason(world, profile, ship) {
                Some("not a player") | None => {
                    self.said.remove(&ship.user_id);
                }
                Some(why) => {
                    if self.said.insert(ship.user_id, why) != Some(why) {
                        tracing::debug!("pvp: passing over {} ({why})", ship.name);
                    }
                }
            }
        }
    }

    /// Fights `target`: `ammo` and RSB, orbiting at `radius` (or `how`), in the ladder's mode.
    #[allow(clippy::too_many_arguments)]
    pub fn fight_player(
        &mut self,
        world: &World,
        profile: &Profile,
        target: i32,
        Ammo { laser: ammo, rsb }: Ammo,
        radius: u32,
        how: Fight,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(ship) = world.ships.get(&target) else {
            return;
        };
        self.target = Some(target);
        self.repairing = None;
        let mut flags = vec![NpcFlag::NoSab];
        if rsb {
            flags.push(NpcFlag::UseRsb);
        }
        let fought = NpcRow {
            kill: true,
            radius,
            laser: Some(ammo.to_owned()),
            flags,
            ..NpcRow::default()
        };
        self.killer.host = Host {
            row: Some(row_for(npc_key(&ship.name), fought)),
            rsb: Some(rsb),
            ..Host::default()
        };
        self.killer.aim(Some(target));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        self.killer.fight(world, profile, &areas, now, how, orders);
        orders.mode = Some(self.smart.choose(world, profile, now));
    }

    /// Fights the NPC `target` by the NPC table, with `ammo` as the default and RSB on it.
    pub fn fight_npc(
        &mut self,
        world: &World,
        profile: &Profile,
        target: i32,
        Ammo { laser: ammo, rsb }: Ammo,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(ship) = world.ships.get(&target) else {
            return;
        };
        self.target = Some(target);
        self.repairing = None;
        let key = npc_key(&ship.name);
        let row: Option<RowFn> = rsb.then(|| {
            Box::new(move |_: &Profile, s: &Ship, table: Option<&NpcRow>| {
                let mut row = table.cloned().unwrap_or_default();
                if npc_key(&s.name) == key && !row.flags.contains(&NpcFlag::UseRsb) {
                    row.flags.push(NpcFlag::UseRsb);
                }
                row
            }) as RowFn
        });
        self.killer.host = Host {
            row,
            laser: Some(ammo.to_owned()),
            rsb: rsb.then_some(true),
            ..Host::default()
        };
        self.killer.aim(Some(target));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        (self.killer).fight(world, profile, &areas, now, Fight::Orbit, orders);
    }

    /// Out of a fight: the target let go and firing stopped, the shield refilled with Smart shield
    /// repair, else the roam config.
    pub fn idle(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if let Some(id) = self.target.take() {
            tracing::info!("pvp: no target, {id} let go");
            self.killer.aim(None);
        }
        self.smart.forget();
        orders.stop_firing = world.attacking.is_some();
        self.repair_shield(world, profile, now, orders);
        if self.repairing.is_none() {
            orders.mode = Some(profile.configs.roam);
        }
    }

    /// With Smart shield repair, the shield refilled under 99%: in the offensive mode, its
    /// formation too; the shield not rising for a second, the other of the offensive and the roam
    /// mode than the ship is in. The mode left alone otherwise.
    pub fn repair_shield(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else {
            self.repairing = None;
            return;
        };
        let rose = match self.shield {
            Some((was, at)) if hero.shield <= was => at,
            _ => now,
        };
        self.shield = Some((hero.shield, rose));
        let (offensive, roam) = (profile.configs.offensive, profile.configs.roam);
        let full = hero.shield_max <= 0 || hero.shield_share() >= FULL_SHIELD;
        let mode = if !profile.pvp.smart_shield_repair || full {
            None
        } else {
            match self.repairing {
                None => Some(offensive),
                Some(_) if now >= rose + SHIELD_RISE => Some(if in_mode(world, offensive) {
                    roam
                } else {
                    offensive
                }),
                held => held,
            }
        };
        if mode.is_some() && self.repairing.is_none() {
            // Started: the rise counted from now.
            self.shield = Some((hero.shield, now));
        }
        self.repairing = mode;
        if mode.is_some() {
            orders.mode = mode;
        }
    }

    pub fn repairing(&self) -> bool {
        self.repairing.is_some()
    }
}

/// The ship's in `mode`: its config, and its formation when it says one.
fn in_mode(world: &World, mode: ShipMode) -> bool {
    world.config == Some(mode.config)
        && mode
            .formation
            .is_none_or(|f| world.formation.as_deref() == Some(f.item()))
}

/// Firing at `ship` in range, not hurting it for a while: hurt last that long ago, or never and the
/// attack confirmed that long ago.
fn bugged(world: &World, ship: &Ship, now: Ms) -> bool {
    world.attacking == Some(ship.user_id)
        && now >= world.out_of_range_until
        && due(ship.hurt_at, BUGGED, now)
        && (ship.hurt_at.is_some() || world.fired_at.is_some_and(|at| now >= at + BUGGED))
}

pub struct Pvp {
    engagement: Engagement,
    patrol: Patrol,
}

impl Pvp {
    pub fn new(seed: u64) -> Self {
        Self {
            engagement: Engagement::new(seed),
            patrol: Patrol::new(seed.rotate_left(11)),
        }
    }
}

impl Module for Pvp {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let e = &mut self.engagement;
        e.note_disruptor(world, profile);
        let p = &profile.pvp;
        if let Some(target) = e.find(world, profile, true, now) {
            if !e.give_up(world, profile, now, orders) {
                e.fight_player(
                    world,
                    profile,
                    target,
                    Ammo {
                        laser: &p.default_ammo,
                        rsb: p.use_rsb,
                    },
                    p.radius,
                    Fight::Orbit,
                    now,
                    orders,
                );
            }
            return;
        }
        e.idle(world, profile, now, orders);
        if p.roam_when_empty && !hero.motion.moving(now) {
            orders.move_to = self.patrol.place(world, profile);
        }
    }

    fn on_the_way(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let e = &mut self.engagement;
        e.note_disruptor(world, profile);
        e.on_the_way(world, profile, now, orders)
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        Some(
            match (self.engagement.target(), self.engagement.repairing()) {
                (Some(_), _) => "Attacking".into(),
                (None, true) => "Repairing shield".into(),
                (None, false) => "Hunting".into(),
            },
        )
    }

    fn pet_gear(&self) -> Option<i16> {
        self.engagement.pet_passive.then_some(gear::PASSIVE)
    }

    fn joined(&mut self) {
        self.engagement.joined();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::PlayerTag;
    use crate::game::testing::world_with;

    fn tag(profile: &mut Profile, id: u32, tag: &str) {
        profile.player_tags.push(PlayerTag {
            name: tag.into(),
            color: "#e53935".into(),
        });
        profile.players.entry(id).or_default().tags.push(tag.into());
    }

    #[test]
    fn picks_by_priority_then_distance_and_passes_over_friends() {
        let world = world_with(&[
            (2, 1200, "ship_goliath", 2),
            (3, 1900, "ship_citadel", 3),
            (4, 1100, "ship_goliath", 1),
            (5, 1050, "ship_goliath", 2),
        ]);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let here = (1000, 1000);
        // Same company (4) passed over; the nearest enemy.
        assert_eq!(
            skip_reason(&world, &profile, &world.ships[&4]),
            Some("same company and attacking our own company is off")
        );
        assert_eq!(pick(&world, &profile, here, 1250.0, false, 0), Some(5));
        // Citadels first.
        profile.pvp.targeting.citadel_first = true;
        assert_eq!(pick(&world, &profile, here, 1250.0, false, 0), Some(3));
        // Out of the attack radius: not.
        assert_eq!(pick(&world, &profile, here, 500.0, false, 0), Some(5));
        // A train leader before anyone; a whitelisted one never.
        tag(&mut profile, 2, "leader");
        profile.pvp.targeting.train_leader_tag = Some("leader".into());
        assert_eq!(pick(&world, &profile, here, 1250.0, false, 0), Some(2));
        tag(&mut profile, 2, "friends");
        profile.pvp.targeting.whitelist_tag = Some("friends".into());
        assert_eq!(pick(&world, &profile, here, 1250.0, false, 0), Some(3));
    }

    #[test]
    fn the_blacklist_focuses_and_shoot_others_waits_for_it_to_go() {
        let world = world_with(&[(2, 1200, "ship_goliath", 2), (3, 1300, "ship_goliath", 2)]);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let s = &mut profile.pvp.targeting;
        s.blacklist_tag = Some("bad".into());
        assert_eq!(pick(&world, &profile, (1000, 1000), 1250.0, false, 0), None);
        tag(&mut profile, 3, "bad");
        assert_eq!(
            pick(&world, &profile, (1000, 1000), 1250.0, false, 0),
            Some(3)
        );
        profile.pvp.targeting.shoot_others = true;
        // A blacklisted one in sight: still only it.
        assert!(!passes_tags(
            &profile,
            &profile.pvp.targeting,
            &world.ships[&2],
            true
        ));
        assert!(passes_tags(
            &profile,
            &profile.pvp.targeting,
            &world.ships[&2],
            false
        ));
    }

    #[test]
    fn clan_blacklist_takes_tags_and_ids() {
        let mut world = world_with(&[(2, 1200, "ship_goliath", 2)]);
        let ship = world.ships.get_mut(&2).unwrap();
        ship.clan_id = 77;
        ship.clan_tag = "Foo".into();
        let ship = &world.ships[&2];
        assert!(clan_listed("[FOO]", ship));
        assert!(clan_listed("bar, foo", ship));
        assert!(clan_listed("1, 77", ship));
        assert!(!clan_listed("[BAR],78", ship));
        assert!(!clan_listed("", ship));
    }

    #[test]
    fn the_ladder_and_the_run_config() {
        let mut world = world_with(&[]);
        let mut profile = Profile::default();
        profile.configs.offensive = ShipMode::new(1, Formation::Standard);
        profile.configs.run = ShipMode::new(2, Formation::Arrow);
        let mut smart = SmartFormation::default();
        let shield = |world: &mut World, s: i32| world.hero.as_mut().unwrap().shield = s;
        shield(&mut world, 200);
        assert_eq!(smart.choose(&world, &profile, 0), profile.configs.run);
        shield(&mut world, 900);
        assert_eq!(smart.choose(&world, &profile, 0), profile.configs.offensive);
        profile.pvp.formation.smart_formation = true;
        let f =
            |smart: &mut SmartFormation, world: &World| smart.choose(world, &profile, 0).formation;
        assert_eq!(f(&mut smart, &world), Some(Formation::Ring));
        shield(&mut world, 620);
        assert_eq!(f(&mut smart, &world), Some(Formation::Heart));
        shield(&mut world, 500);
        assert_eq!(f(&mut smart, &world), Some(Formation::Star));
        shield(&mut world, 300);
        assert_eq!(f(&mut smart, &world), Some(Formation::Drill));
        // Smart config change: the other config in Ring, once.
        profile.pvp.formation.smart_config_change = true;
        world.config = Some(1);
        shield(&mut world, 200);
        let mode = smart.choose(&world, &profile, 1000);
        assert_eq!((mode.config, mode.formation), (2, Some(Formation::Ring)));
        assert_eq!(smart.choose(&world, &profile, 2000).config, 2);
    }

    #[test]
    fn the_module_attacks_the_enemy_and_roams_without_one() {
        let mut world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let mut pvp = Pvp::new(1);
        let mut orders = Orders::default();
        pvp.tick(&world, &profile, 100, &mut orders);
        assert_eq!(pvp.engagement.target(), Some(2));
        assert!(orders.select.is_some() || orders.fire.is_some());
        world.ships.remove(&2);
        let mut orders = Orders::default();
        pvp.tick(&world, &profile, 200, &mut orders);
        assert_eq!(pvp.engagement.target(), None);
        assert!(orders.move_to.is_some());
    }

    fn quiet() -> Profile {
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        profile
    }

    #[test]
    fn rescans_every_half_second_holding_and_soon_after_none() {
        let mut world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = quiet();
        profile.pvp.targeting.citadel_first = true;
        let mut e = Engagement::new(1);
        assert_eq!(e.find(&world, &profile, false, 100), Some(2));
        // A Citadel shows up: picked over p2 at the next scan, half a second on.
        let citadel = world_with(&[(3, 1200, "ship_citadel", 2)]).ships[&3].clone();
        world.ships.insert(3, citadel.clone());
        assert_eq!(e.find(&world, &profile, false, 500), Some(2));
        assert_eq!(e.find(&world, &profile, false, 600), Some(3));
        // Nobody: looked for again on the next tick, as with none held.
        let mut world = world_with(&[]);
        let mut e = Engagement::new(1);
        assert_eq!(e.find(&world, &profile, false, 100), None);
        world.ships.insert(3, citadel);
        assert_eq!(e.find(&world, &profile, false, 110), Some(3));
        // Let go: the next scan at once, not half a second on.
        world.ships.get_mut(&3).unwrap().ship_type = "ship_goliath".into();
        world.ships.insert(
            4,
            world_with(&[(4, 1100, "ship_citadel", 2)]).ships[&4].clone(),
        );
        assert_eq!(e.find(&world, &profile, false, 120), Some(3));
        e.drop_target("test", &world);
        assert_eq!(e.find(&world, &profile, false, 130), Some(4));
    }

    #[test]
    fn gives_up_what_it_cant_fight_for_a_while() {
        let mut world = world_with(&[(2, 2000, "ship_goliath", 2)]);
        let profile = quiet();
        let mut e = Engagement::new(1);
        assert_eq!(e.find(&world, &profile, false, 100), Some(2));
        // Not locked yet, gone out of the attack radius: left alone for a second.
        world.ships.get_mut(&2).unwrap().motion = world_with(&[(2, 2400, "ship_goliath", 2)]).ships
            [&2]
            .motion
            .clone();
        let mut orders = Orders::default();
        assert!(e.give_up(&world, &profile, 200, &mut orders));
        assert_eq!(e.drop_reason(), Some("out of range before the lock"));
        assert_eq!(e.find(&world, &profile, false, 1100), None);
        // Back in range: picked again once the second is over.
        world.ships.get_mut(&2).unwrap().motion = world_with(&[(2, 2000, "ship_goliath", 2)]).ships
            [&2]
            .motion
            .clone();
        assert_eq!(e.find(&world, &profile, false, 1100), None);
        assert_eq!(e.find(&world, &profile, false, 1250), Some(2));
        // Locked, firing and hurting nothing for 3 s: stuck, left alone for 5 s.
        world.selected = Some(2);
        world.attacking = Some(2);
        world.fired_at = Some(1300);
        assert!(!e.give_up(&world, &profile, 4000, &mut orders));
        assert!(e.give_up(&world, &profile, 4300, &mut orders));
        assert_eq!(e.drop_reason(), Some("the attack is stuck"));
        assert_eq!(e.find(&world, &profile, false, 9200), None);
        assert_eq!(e.find(&world, &profile, false, 9400), Some(2));
        // Locked out of the attack radius with its hull nearly full (unknown: full).
        let mut profile = profile;
        profile.pvp.targeting.chase_enemy = true;
        profile.npc_killer.ignore_npc_distance = 3000;
        world.fired_at = None;
        world.ships.get_mut(&2).unwrap().motion = world_with(&[(2, 2400, "ship_goliath", 2)]).ships
            [&2]
            .motion
            .clone();
        assert!(e.give_up(&world, &profile, 9500, &mut orders));
        assert_eq!(
            e.drop_reason(),
            Some("out of range with its hull nearly full")
        );
    }

    #[test]
    fn hurt_once_long_ago_the_attack_is_stuck_however_newly_confirmed() {
        let mut world = world_with(&[(2, 2000, "ship_goliath", 2)]);
        world.attacking = Some(2);
        world.ships.get_mut(&2).unwrap().hurt_at = Some(1000);
        world.fired_at = Some(3500);
        let ship = world.ships[&2].clone();
        assert!(!bugged(&world, &ship, 3900));
        assert!(bugged(&world, &ship, 4100));
    }

    #[test]
    fn shield_repair_swaps_offensive_and_roam_while_it_doesnt_rise() {
        let mut world = world_with(&[]);
        let mut profile = quiet();
        profile.configs.offensive = ShipMode::new(1, Formation::Diamond);
        profile.configs.roam = ShipMode::new(2, Formation::Arrow);
        world.hero.as_mut().unwrap().shield = 500;
        let mut e = Engagement::new(1);
        let repair = |e: &mut Engagement, world: &World, now| {
            let mut orders = Orders::default();
            e.repair_shield(world, &profile, now, &mut orders);
            orders.mode
        };
        // The offensive mode, formation and all.
        assert_eq!(repair(&mut e, &world, 0), Some(profile.configs.offensive));
        world.config = Some(1);
        world.formation = Some(Formation::Diamond.item().into());
        assert_eq!(repair(&mut e, &world, 500), Some(profile.configs.offensive));
        // A second without rising, in the offensive mode: roam.
        assert_eq!(repair(&mut e, &world, 1000), Some(profile.configs.roam));
        // In roam, still not rising: back to the offensive mode.
        world.config = Some(2);
        world.formation = Some(Formation::Arrow.item().into());
        assert_eq!(
            repair(&mut e, &world, 1100),
            Some(profile.configs.offensive)
        );
        // Rising: the mode held.
        world.hero.as_mut().unwrap().shield = 600;
        assert_eq!(
            repair(&mut e, &world, 1200),
            Some(profile.configs.offensive)
        );
        assert_eq!(
            repair(&mut e, &world, 1900),
            Some(profile.configs.offensive)
        );
        // Full: done, the mode left alone.
        world.hero.as_mut().unwrap().shield = 995;
        assert_eq!(repair(&mut e, &world, 2000), None);
        assert!(!e.repairing());
    }

    #[test]
    fn on_the_way_it_fires_back_and_with_chase_enemy_stops_to_fight() {
        let mut world = world_with(&[(2, 1300, "ship_goliath", 2), (3, 1200, "ship_goliath", 2)]);
        let mut profile = Profile::default();
        profile.pvp.avoid_portals = false;
        let mut pvp = Pvp::new(1);
        let travel = || Orders {
            move_to: Some((9000, 9000)),
            ..Orders::default()
        };
        // Nobody shooting: the trip goes on, nothing fired at.
        let mut orders = travel();
        assert!(!pvp.on_the_way(&world, &profile, 100, &mut orders));
        assert!(orders.select.is_none() && orders.fire.is_none());
        // p2 shoots (p3 is nearer but doesn't): fired back at, still travelling.
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut orders = travel();
        assert!(!pvp.on_the_way(&world, &profile, 200, &mut orders));
        assert_eq!(pvp.engagement.target(), Some(2));
        assert!(orders.select.is_some() || orders.fire.is_some());
        assert_eq!((orders.move_to, orders.mode), (Some((9000, 9000)), None));
        // With Chase enemy, it's fought there: the trip waits.
        profile.pvp.targeting.chase_enemy = true;
        let mut orders = travel();
        assert!(pvp.on_the_way(&world, &profile, 300, &mut orders));
        assert!(orders.mode.is_some());
        // Chase enemy, nobody shooting: the best enemy around is fought.
        world.ships.get_mut(&2).unwrap().laser_target = None;
        world.ships.remove(&2);
        let mut orders = travel();
        assert!(pvp.on_the_way(&world, &profile, 1500, &mut orders));
        assert_eq!(pvp.engagement.target(), Some(3));
    }
}
