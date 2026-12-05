//! The clan battle station modules: Base Builder, Base Defend and Base Destroyer, and what they
//! share: shooting a player or a station, the ring's geometry, and the care of our own station
//! (repair, restock, opening). Pure, like every module.

pub mod builder;
pub mod defend;
pub mod destroyer;

pub use builder::BaseBuilder;
pub use defend::BaseDefend;
pub use destroyer::BaseDestroyer;

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::ModuleType;

use super::npc_killer::Fight;
use super::pvp::{self, Ammo, Engagement};
use crate::api::{Profile, PvpSettings, ShipKind};
use crate::api::{StationOpeningSettings, StationRepairSettings, StationRestockSettings};
use crate::clock::in_window;
use crate::game::atlas::Atlas;
use crate::game::bot::{Fire, Orders, Select};
use crate::game::cbs::{self, Base, CbsOrder, Module, Policy};
use crate::game::geometry::{bearing, distance, point};
use crate::game::world::effect::PVP_PROTECTION;
use crate::game::world::{Ms, Ship, World, due};

/// Lock and fire at most this often, from this near (as the NPC killer).
const ATTACK_GAP: Ms = 500;
const LOCK_RANGE: f64 = 800.0;
const FIRE_RANGE: f64 = 750.0;
/// A map left on a tour (nothing to do there) stays out of it this long.
pub(crate) const SKIP_FOR: Ms = 600_000;
/// A station's window is asked for from this near, again after this, and is good this long.
pub(crate) const WINDOW_RANGE: f64 = 600.0;
const WINDOW_GAP: Ms = 5000;
const WINDOW_FRESH: Ms = 60_000;
/// Asked this many times without an answer, or with nothing to do, the station is left alone
/// this long.
const WINDOW_ASKS: u32 = 5;
const REST: Ms = 60_000;
/// A request to a station waits this long for its answer before the next.
const REQUEST_GAP: Ms = 3000;

/// Lock and fire at `target` (a ship or a station's asset) where it is.
#[derive(Debug, Clone, Default)]
pub(crate) struct Gun {
    locked_at: Option<Ms>,
    fired_at: Option<Ms>,
}

impl Gun {
    pub fn shoot(
        &mut self,
        world: &World,
        target: i32,
        at: (i32, i32),
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let away = distance(here, at);
        if world.selected != Some(target)
            && away <= LOCK_RANGE
            && due(self.locked_at, ATTACK_GAP, now)
        {
            orders.select = Some(Select::click(here, target, at, (0, 0)));
            self.locked_at = Some(now);
        }
        if world.attacking != Some(target)
            && away <= FIRE_RANGE
            && due(self.fired_at, ATTACK_GAP, now)
        {
            orders.fire = Some(Fire {
                target,
                x: at.0,
                y: at.1,
            });
            self.fired_at = Some(now);
        }
    }
}

/// The next point circling `centre` at `r` from `here`, a step on.
pub(crate) fn circle(here: (i32, i32), centre: (i32, i32), r: f64) -> (i32, i32) {
    let angle = bearing(centre, here) + 0.35;
    point(centre, angle, r)
}

/// Enemy players within `radius` of `centre`.
pub(crate) fn enemies(world: &World, centre: (i32, i32), radius: f64, now: Ms) -> Vec<&Ship> {
    let faction = world.faction();
    (world.ships.values())
        .filter(|s| s.kind(faction) == ShipKind::Enemy)
        .filter(|s| distance(s.motion.at(now), centre) <= radius)
        .collect()
}

/// The enemy to fight among `enemies`: one firing at the hero or at `protect` (the base's assets)
/// first when asked, then the nearest.
pub(crate) fn pick_enemy<'w>(
    world: &World,
    enemies: &[&'w Ship],
    protect: &BTreeSet<i32>,
    protect_first: bool,
    now: Ms,
) -> Option<&'w Ship> {
    let hero = world.hero.as_ref()?;
    let here = hero.motion.at(now);
    enemies
        .iter()
        .min_by(|a, b| {
            let key = |s: &Ship| {
                let hitting = s
                    .laser_target
                    .is_some_and(|t| t == hero.user_id || protect.contains(&t));
                (
                    !(protect_first && hitting),
                    distance(here, s.motion.at(now)),
                )
            };
            let (ka, kb) = (key(a), key(b));
            ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
        })
        .copied()
}

/// The profile a base module fights players by: its own PvP settings for the shared ones.
pub(crate) fn with_pvp(profile: &Profile, pvp: &PvpSettings) -> Profile {
    let mut p = profile.clone();
    p.pvp = pvp.clone();
    p
}

/// Players within `radius` of `centre` the PvP settings (in `profile`) would fight: not passed
/// over, through the tags, not an ignored disruptor.
pub(crate) fn foes<'w>(
    world: &'w World,
    profile: &Profile,
    centre: (i32, i32),
    radius: f64,
    now: Ms,
) -> Vec<&'w Ship> {
    let s = &profile.pvp.targeting;
    let in_sight = pvp::blacklisted_visible(world, profile, s);
    (world.ships.values())
        .filter(|ship| !ship.npc && pvp::skip_reason(world, profile, ship).is_none())
        .filter(|ship| pvp::passes_tags(profile, s, ship, in_sight))
        .filter(|ship| pvp::priority(profile, s, ship) < pvp::NEVER)
        .filter(|ship| distance(ship.motion.at(now), centre) <= radius)
        .collect()
}

/// Fight an enemy player as the PvP module does: its ammo and RSB, the shield ladder, orbiting it
/// at the radius; `profile` holds the module's own PvP settings.
pub(crate) fn fight_player(
    engagement: &mut Engagement,
    world: &World,
    profile: &Profile,
    enemy: &Ship,
    now: Ms,
    orders: &mut Orders,
) {
    let p = &profile.pvp;
    engagement.fight_player(
        world,
        profile,
        enemy.user_id,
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

/// Enemy players near our station that keep it shut: within the opening's radius of `centre`, not
/// in our group, under PvP protection only when PvE players count, of the blocking clans when any
/// are named.
fn opening_enemies(
    world: &World,
    o: &StationOpeningSettings,
    centre: (i32, i32),
    now: Ms,
) -> usize {
    let tags: BTreeSet<String> = (o.blocking_clan_tags.split(','))
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let protected = |id: i32| world.has_modifier(id, PVP_PROTECTION);
    let grouped = |id: i32| (world.group.as_ref()).is_some_and(|g| g.members.contains_key(&id));
    enemies(world, centre, f64::from(o.enemy_radius), now)
        .into_iter()
        .filter(|s| !s.npc && !grouped(s.user_id))
        .filter(|s| !(o.ignore_pve_mode_players && protected(s.user_id)))
        .filter(|s| tags.is_empty() || tags.contains(&s.clan_tag.trim().to_lowercase()))
        .count()
}

/// The map among `maps` the fewest jumps from `from` (unreachable ones last).
pub(crate) fn nearest_map(atlas: &Atlas, from: Option<u32>, maps: &[u32]) -> Option<u32> {
    let jumps = |m: u32| from.and_then(|f| atlas.jumps_through(f, m, |_| true));
    maps.iter()
        .copied()
        .min_by_key(|&m| (jumps(m).is_none(), jumps(m).unwrap_or(0), m))
}

/// A tour of maps (Cycle maps automatically, Hunt next asteroid): the map gone to, and the maps
/// left out of it until then.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tour {
    pub goal: Option<u32>,
    skip: BTreeMap<u32, Ms>,
}

impl Tour {
    /// `map` left out until `until`, and no longer gone to.
    pub fn leave(&mut self, map: u32, until: Ms) {
        self.skip.insert(map, until);
        if self.goal == Some(map) {
            self.goal = None;
        }
    }

    /// Left out (until the next pick drops the time that's up).
    pub fn skipped(&self, map: u32) -> bool {
        self.skip.contains_key(&map)
    }

    /// The goal kept while it's among `maps` and not left out, else the nearest of them from
    /// `from`: that one when it's picked anew.
    pub fn pick(&mut self, atlas: &Atlas, from: Option<u32>, maps: &[u32], now: Ms) -> Option<u32> {
        self.skip.retain(|_, until| *until > now);
        let tour: Vec<u32> = (maps.iter().copied())
            .filter(|m| !self.skip.contains_key(m))
            .collect();
        if self.goal.is_some_and(|g| tour.contains(&g)) {
            return None;
        }
        self.goal = nearest_map(atlas, from, &tour);
        self.goal
    }
}

/// The care of our own station, beside it (repair, restock, opening): its management window asked
/// for, then one request at a time.
#[derive(Debug, Clone, Default)]
pub(crate) struct Care {
    asked_at: Option<Ms>,
    /// Asks unanswered in a row; nothing asked of the station until then (it didn't answer, or
    /// there was nothing to do).
    asks: u32,
    rest_until: Ms,
    sent_at: Option<Ms>,
    /// Uridium committed to repairs and modules placed, this session.
    uridium: i64,
    placed: u32,
    /// The deflector taken down by us, and when.
    pub opened_at: Option<Ms>,
    /// Items sent to be placed, not sent again this session (a refusal isn't told apart).
    rejected: BTreeSet<i32>,
}

/// The station blocks one module's settings hold.
pub(crate) struct Blocks<'a> {
    pub repair: &'a StationRepairSettings,
    pub restock: &'a StationRestockSettings,
    pub opening: &'a StationOpeningSettings,
}

impl Care {
    pub fn joined(&mut self) {
        self.asked_at = None;
        self.sent_at = None;
        self.asks = 0;
        self.rest_until = 0;
    }

    /// Something to do for `base` (ours): `Some(what)` while it works, after asking its window
    /// when needed; flies to the hull for it.
    pub fn tick(
        &mut self,
        world: &World,
        base: &Base,
        blocks: &Blocks,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let opening_on = blocks.opening.enabled || blocks.opening.open_below_shield_min > 0;
        if !(blocks.repair.enabled || blocks.restock.enabled || opening_on) || now < self.rest_until
        {
            return None;
        }
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let hull = (base.x, base.y);
        let fresh = |at: Ms| now.saturating_sub(at) <= WINDOW_FRESH;
        let window = (world.cbs.manage.as_ref()).filter(|w| w.asset == base.hull && fresh(w.at));
        let status = (world.cbs.status.get(&base.hull)).filter(|s| fresh(s.at));
        let (Some(window), Some(status)) = (window, status) else {
            if distance(here, hull) > WINDOW_RANGE {
                orders.move_to = Some(hull);
                return Some("Closing on the station to read it".into());
            }
            if due(self.asked_at, WINDOW_GAP, now) {
                if self.asks >= WINDOW_ASKS {
                    self.asks = 0;
                    self.rest_until = now + REST;
                    return None;
                }
                orders.cbs.push(CbsOrder::Open(base.hull));
                self.asked_at = Some(now);
                self.asks += 1;
            }
            return Some("Asking the station for its state".into());
        };
        self.asks = 0;
        if !due(self.sent_at, REQUEST_GAP, now) {
            return Some("Waiting on the station".into());
        }
        // Repairs: the weakest under the threshold, within the prices; wanting to open with Repair
        // up to that health first, up to the opening's module health.
        let o = blocks.opening;
        let floor = if opening_on
            && o.repair_to_open
            && opening_minutes(o, status, window, world, now).is_some()
        {
            o.min_module_health_percent
        } else {
            0
        };
        if blocks.repair.enabled || floor > 0 {
            let r = blocks.repair;
            let below = f64::from(if blocks.repair.enabled {
                r.repair_below_percent.max(floor)
            } else {
                floor
            });
            let budget = i64::from(r.session_uridium_budget);
            let worst = (status.modules.iter())
                .filter(|m| m.kind != ModuleType::NONE && m.kind != ModuleType::DESTROYED)
                .filter(|m| m.health() * 100.0 < below && m.repair_secs <= 0)
                .filter(|m| {
                    r.max_uridium_per_module == 0
                        || m.repair_cost <= r.max_uridium_per_module as i32
                })
                .filter(|m| budget == 0 || self.uridium + i64::from(m.repair_cost) <= budget)
                .filter(|m| hero.uridium >= i64::from(m.repair_cost))
                .min_by(|a, b| a.health().total_cmp(&b.health()));
            if let Some(m) = worst {
                orders.cbs.push(CbsOrder::Repair {
                    station: status.station,
                    slot: m.slot,
                });
                self.uridium += i64::from(m.repair_cost);
                self.sent_at = Some(now);
                return Some(format!("Repairing slot {}", m.slot));
            }
        }
        // Restock: an empty slot filled from our stock, or a module swapped for a better one.
        if blocks.restock.enabled
            && (blocks.restock.max_modules_per_session == 0
                || self.placed < blocks.restock.max_modules_per_session)
            && let Some((item, slot, replace)) = self.restock(status, &window.stock, blocks.restock)
        {
            orders.cbs.push(CbsOrder::Equip {
                station: status.station,
                item,
                slot,
                replace,
            });
            self.placed += 1;
            self.rejected.insert(item);
            self.sent_at = Some(now);
            return Some(format!("Restocking slot {slot}"));
        }
        // Opening: the deflector down in the window, or before the shield runs out.
        let near = || opening_enemies(world, blocks.opening, hull, now);
        if let Some(minutes) = opening(blocks.opening, status, window, world, near, now)
            && due(self.opened_at, 60_000, now)
        {
            orders.cbs.push(CbsOrder::OpenDeflector {
                station: status.station,
                minutes,
            });
            self.opened_at = Some(now);
            self.sent_at = Some(now);
            return Some(format!("Opening the station for {minutes} min"));
        }
        self.rest_until = now + REST;
        None
    }

    /// The module for an empty (destroyed) slot, or an upgrade of a placed one.
    fn restock(
        &self,
        status: &cbs::Status,
        stock: &[Module],
        r: &StationRestockSettings,
    ) -> Option<(i32, i32, bool)> {
        let stock: Vec<Module> = (stock.iter())
            .filter(|m| !self.rejected.contains(&m.item))
            .cloned()
            .collect();
        let policy = Policy::from(&r.policy);
        // The slots still standing; a destroyed one's free again.
        let standing: Vec<Module> = (status.modules.iter())
            .filter(|m| m.kind != ModuleType::DESTROYED && m.kind != ModuleType::NONE)
            .cloned()
            .collect();
        if standing.len() < status.modules.len() {
            let empty: BTreeSet<i32> = (status.modules.iter())
                .filter(|m| m.kind == ModuleType::DESTROYED || m.kind == ModuleType::NONE)
                .map(|m| m.slot)
                .collect();
            // Only into the slots emptied: a slot the status doesn't list stays out.
            let mut taken = standing.clone();
            for slot in 0..=cbs::LAST_SLOT {
                if !empty.contains(&slot) && !taken.iter().any(|m| m.slot == slot) {
                    taken.push(unknown_slot(slot));
                }
            }
            if let Some(p) = cbs::next_placement(&taken, &stock, &BTreeSet::new(), policy) {
                return Some((p.item, p.slot, false));
            }
        }
        if r.upgrade_lower_level_modules {
            for placed in &standing {
                if r.keep_centre_modules && cbs::hub(placed.kind) {
                    continue;
                }
                if let Some(better) = (stock.iter())
                    .filter(|m| m.kind == placed.kind && m.usable() && m.level > placed.level)
                    .max_by_key(|m| m.level)
                {
                    return Some((better.item, placed.slot, true));
                }
            }
        }
        None
    }
}

/// A slot the station didn't list, held as taken.
fn unknown_slot(slot: i32) -> Module {
    Module {
        item: -1,
        slot,
        kind: ModuleType::REPAIR,
        hp: 1,
        hp_max: 1,
        level: 0,
        owner: String::new(),
        installing_secs: 0,
        repair_secs: 0,
        repair_cost: 0,
    }
}

/// The minutes to take our deflector down for now, if it should be: it wants to
/// ([`opening_minutes`]), no more enemies `near` than allowed and every module healthy enough.
fn opening(
    o: &StationOpeningSettings,
    status: &cbs::Status,
    window: &cbs::ManageWindow,
    world: &World,
    near: impl Fn() -> usize,
    now: Ms,
) -> Option<i32> {
    let minutes = opening_minutes(o, status, window, world, now)?;
    if near() > o.max_enemies_nearby as usize {
        return None;
    }
    let weakest = (status.modules.iter())
        .filter(|m| m.kind != ModuleType::NONE)
        .map(Module::health)
        .fold(1.0, f64::min);
    if weakest * 100.0 < f64::from(o.min_module_health_percent) {
        return None;
    }
    Some(minutes)
}

/// The minutes our deflector wants down for: shielded, the server allowing it; inside the window
/// with less than the hours stacked, or outside it with the shield below its minutes. Clamped to
/// the server's bounds.
fn opening_minutes(
    o: &StationOpeningSettings,
    status: &cbs::Status,
    window: &cbs::ManageWindow,
    world: &World,
    now: Ms,
) -> Option<i32> {
    if !status.shielded || !window.can_open {
        return None;
    }
    let left = status.secs_left(now);
    let minutes = if opening_prime(o, world, now) {
        (left < i64::from(o.stack_below_h) * 3600).then_some(o.open_for_min)
    } else if o.open_below_shield_min > 0 {
        (left < i64::from(o.open_below_shield_min) * 60).then_some(o.low_shield_open_for_min)
    } else {
        None
    }?;
    Some(fit_minutes(minutes as i32, window.open_minutes))
}

/// The opening's window on, and the server's clock inside it.
pub(crate) fn opening_prime(o: &StationOpeningSettings, world: &World, now: Ms) -> bool {
    let start = o.window_start_hour * 60 + o.window_start_minute;
    let end = o.window_end_hour * 60 + o.window_end_minute;
    o.enabled && (world.server_minute(now)).is_some_and(|m| in_window(m, (start, end)))
}

/// `wanted` minutes within a window's least, most and step, as the server states them (no most:
/// as wanted).
pub(crate) fn fit_minutes(wanted: i32, (min, max, step): (i32, i32, i32)) -> i32 {
    if max <= 0 {
        return wanted;
    }
    let m = wanted.clamp(min.max(1), max);
    if step > 1 { m - (m - min) % step } else { m }
}

/// Worlds for the base modules' tests.
#[cfg(test)]
pub(crate) mod testing {
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::World;
    use orbiter_protocol::{
        AssetCreateCommand, AssetType, AssetTypeModule, ClanRelationModule, ClanRelationModuleType,
        Message, ShipCreateCommand, ShipInitializationCommand,
    };

    /// The hero (id 1, clan 5, MMO) at `x`/`y` on `map`.
    pub fn world(map: i32, x: i32, y: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: 1,
            clanId: 5,
            x,
            y,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        })
    }

    /// An asset of `kind` named `name`, of clan `clan`, at `x`/`y`.
    pub fn asset(
        world: &mut World,
        id: i32,
        kind: AssetType,
        name: &str,
        clan: i32,
        x: i32,
        y: i32,
    ) {
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: id,
                r#type: Some(Box::new(AssetTypeModule { typeValue: kind })),
                userName: name.into(),
                clanId: clan,
                clanRelation: Some(Box::new(ClanRelationModule {
                    r#type: ClanRelationModuleType::NONE,
                })),
                posX: x,
                posY: y,
                ..Default::default()
            }),
            0,
        );
    }

    /// An enemy player (VRU) at `x`/`y`.
    pub fn enemy(world: &mut World, id: i32, x: i32, y: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: format!("enemy{id}"),
                factionId: 3,
                x,
                y,
                ..Default::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_in_pve_mode_and_of_other_clans_need_not_keep_the_station_shut() {
        let mut w = testing::world(3, 5000, 5000);
        testing::enemy(&mut w, 90, 5100, 5000);
        testing::enemy(&mut w, 91, 5200, 5000);
        testing::enemy(&mut w, 92, 12000, 5000);
        w.ships.get_mut(&90).unwrap().clan_tag = "FOE".into();
        w.ships.get_mut(&91).unwrap().clan_tag = "Other".into();
        let mut o = StationOpeningSettings::default();
        assert_eq!(opening_enemies(&w, &o, (5000, 5000), 0), 2);
        w.effects.entry(91).or_default().insert(PVP_PROTECTION);
        assert_eq!(opening_enemies(&w, &o, (5000, 5000), 0), 1);
        o.ignore_pve_mode_players = false;
        assert_eq!(opening_enemies(&w, &o, (5000, 5000), 0), 2);
        o.blocking_clan_tags = " foe , x".into();
        assert_eq!(opening_enemies(&w, &o, (5000, 5000), 0), 1);
    }

    #[test]
    fn minutes_fit_the_least_most_and_step_the_server_states() {
        assert_eq!(fit_minutes(30, (10, 120, 10)), 30);
        assert_eq!(fit_minutes(35, (10, 120, 10)), 30);
        assert_eq!(fit_minutes(5, (10, 120, 10)), 10);
        assert_eq!(fit_minutes(500, (10, 120, 10)), 120);
        assert_eq!(fit_minutes(30, (0, 0, 0)), 30);
    }
}
