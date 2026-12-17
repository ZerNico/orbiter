//! The neural defender at work (Who decides in a fight: Neural): every 0.5 s the network picks a
//! stance (fight in orbit, kite at 450, 650 or 800, run through a portal, run away), a target
//! choice, an item (a special rocket among them), a config, a formation, an ammo and a fire mode,
//! under masks (what isn't owned or ready, no running in Fight style, no fighting in Flee style or
//! against attackers it may not shoot, no switch into a config
//! with no shield unless it wins the race); between decisions the same code moves, fires and
//! flees as the rules do. Running stays at least 3 s, and a change between fighting and running
//! needs two decisions in a row; finish off overrides a run; a run with no escape kites at 800.

use std::collections::BTreeSet;

use super::neural::{
    AMMO, CHOICES, CONFIG, DEFAULT_ACT, FIRE, FORMATION, HEADS, ITEM, Model, OUT, STANCE, TARGET,
    describe, is_run, offset,
};
use super::neural_obs::{self, Enemy, MapKind, Picture, State, Tracker, frac};
use super::tactics::threat;
use super::{
    CLOAKS, DDM, Flee, K300M, LEECH_LASERS, PvpDefense, RIC3, SLM, SMB, SP100X, SR5, allowed,
    first_allowed, flee_mine, flown, laser,
};
use crate::api::{
    DefenseStyle, EscapeMethod, Formation, FormationMode, Profile, PvpDefenseSettings, PvpTech,
    ShipKind, ShipMode, TargetChoice, fraction,
};
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Fire, Orders};
use crate::game::geometry::{Nearest, along, distance};
use crate::game::items::{EMP, ISH, LCB, LEECH, RSB};
use crate::game::modules::npc_killer::{Fight, Host, row_for};
use crate::game::modules::{NpcKiller, npc_key};
use crate::game::pathfinder::obstacles;
use crate::game::world::{Hero, HeroHit, MenuItem, Ms, Ship, World, effect, map_name};
use orbiter_protocol::VisualModifier;

/// A decision this often.
const DECISION: Ms = 500;
/// A run lasts at least this long.
const FLEE_MIN: Ms = 3000;
/// Fled this far from the chaser, or for this long: safe.
const SAFETY_DIST: f64 = 1500.0;
const SAFETY_MS: Ms = 15_000;
/// The nearest enemy this much nearer than at the last decision: closing.
const CLOSING: f64 = 50.0;
/// Kites are pulled in to this while fighting, so the lasers keep hitting.
const FIGHT_KITE_MAX: f64 = 500.0;
/// Orbiting this far off in fight_orbit.
const ORBIT: u32 = 450;
/// A held fire is let go with the target this near (and us not cloaked).
const HOLD_RANGE: f64 = 900.0;
/// A refused item is left out this long.
const ITEM_BACKOFF: Ms = 6000;
/// A mine while kiting a closing chaser this near, this often.
const MINE_RANGE: f64 = 700.0;
const MINE_GAP: Ms = 4000;
/// Switching config waits this long after one.
const CONFIG_GAP: Ms = 5000;
/// A jump takes this long to charge.
const JUMP_CHARGE: Ms = 3250;
/// The base or a portal this near on our own maps: safe.
const SAFE_RADIUS: f64 = 600.0;
/// The lasers' reach.
const LASER_RANGE: f64 = 600.0;

/// The item head's items, by choice (none, the abilities and HP-Link have none).
const NET_ITEMS: [Option<&str>; 15] = [
    None,
    Some(ISH),
    Some(EMP),
    Some(SMB),
    Some(SLM),
    Some(DDM),
    Some(CLOAKS[3]),
    Some(LEECH),
    None,
    None,
    None,
    Some(RIC3),
    Some(K300M),
    Some(SP100X),
    Some(SR5),
];
/// The item head's special rockets (its last four choices) and the attacker's distance each
/// needs.
const NET_ROCKETS: [(&str, f64); 4] =
    [(RIC3, 700.0), (K300M, 500.0), (SP100X, 525.0), (SR5, 525.0)];
const FIRST_ROCKET: usize = 11;

/// What a ship ability does in PvP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Heal,
    Defence,
    Escape,
    Support,
    Offence,
    Inert,
}

/// A ship ability: its item, role, reach (0: on us), whether it roots us or cloaks us.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub id: &'static str,
    pub role: Role,
    pub range: f64,
    pub roots: bool,
    pub cloak: bool,
}

const fn spec(id: &'static str, role: Role, range: f64) -> Spec {
    Spec {
        id,
        role,
        range,
        roots: false,
        cloak: false,
    }
}

/// The abilities known, in the order they are tried.
pub const ABILITIES: [Spec; 65] = {
    use Role::*;
    [
        Spec {
            roots: true,
            ..spec("ability_citadel_fortify", Defence, 0.0)
        },
        spec("ability_citadel-plus_prismatic-endurance", Defence, 0.0),
        spec("ability_citadel_travel", Escape, 0.0),
        spec("ability_citadel_protection", Support, 0.0),
        spec("ability_citadel_draw-fire", Support, 0.0),
        Spec {
            cloak: true,
            ..spec("ability_spearhead_ultimate-cloak", Escape, 0.0)
        },
        spec("ability_spearhead_target-marker", Offence, 600.0),
        spec("ability_spearhead-plus_neutralizing-marker", Offence, 600.0),
        spec("ability_spearhead_jam-x", Offence, 600.0),
        spec("ability_spearhead-plus_jamx-creed", Offence, 600.0),
        spec("ability_spearhead_double-minimap", Inert, 0.0),
        spec("ability_solace-plus_nano-cluster-repairer-plus", Heal, 0.0),
        spec("ability_solace", Heal, 0.0),
        spec("ability_aegis_hp-repair", Heal, 0.0),
        spec("ability_aegis_shield-repair", Heal, 0.0),
        spec("ability_aegis_repair-pod", Heal, 0.0),
        spec("ability_liberator-plus_self-repair", Heal, 0.0),
        spec("ability_spectrum", Defence, 0.0),
        spec("ability_spectrum-plus_prismatic-reflecting", Defence, 0.0),
        spec("ability_sentinel", Defence, 0.0),
        spec("ability_berserker_rvg", Defence, 0.0),
        spec("ability_tempest_volt-backup", Defence, 0.0),
        spec("ability_paladin_ripper", Defence, 0.0),
        spec("ability_tartarus_speed-boost", Escape, 0.0),
        spec("ability_tartarus-plus_speed-boost-plus", Escape, 0.0),
        spec("ability_lightning", Escape, 0.0),
        spec("ability_mimesis_scramble", Escape, 0.0),
        spec("ability_retiarus_spc", Escape, 0.0),
        spec("ability_retiarus-plus_spcp", Escape, 0.0),
        spec("ability_zephyr_mmt", Escape, 0.0),
        spec("ability_pusat-plus_speed-sap", Escape, 600.0),
        spec("ability_goliath-x_frozen-claw", Escape, 600.0),
        spec("ability_hyperion_ga", Escape, 600.0),
        spec("ability_venom", Offence, 600.0),
        spec("ability_diminisher", Offence, 600.0),
        spec("ability_hecate_particle-beam", Offence, 600.0),
        spec("ability_hecate-plus_particle-beam-plus", Offence, 600.0),
        spec("ability_tartarus_rapid-fire", Offence, 600.0),
        spec("ability_tartarus-plus_rapid-fire-plus", Offence, 600.0),
        spec(REDIRECT, Offence, 600.0),
        spec("ability_disruptor_shield-disarray", Offence, 600.0),
        spec("ability_disruptor_ddol", Offence, 600.0),
        spec("ability_berserker_bsk", Offence, 600.0),
        spec("ability_keres_spr", Offence, 600.0),
        spec("ability_keres_sle", Offence, 600.0),
        spec("ability_retiarus_chs", Offence, 600.0),
        spec("ability_retiarus-plus_chsp", Offence, 600.0),
        spec("ability_solaris_inc", Offence, 400.0),
        spec("ability_solaris-plus_incinerate-plus", Offence, 600.0),
        spec("ability_holo_self-reversal", Offence, 600.0),
        spec("ability_holo_enemy-reversal", Offence, 600.0),
        spec("ability_basilisk_noxious-nebula", Offence, 900.0),
        spec("ability_basilisk_heightened-valour", Offence, 600.0),
        spec("ability_tempest_voltage-link", Offence, 600.0),
        spec("ability_tempest_volt-discharge", Offence, 600.0),
        spec("ability_berserker_shl", Support, 0.0),
        spec("ability_hammerclaw-plus_reallocate", Support, 0.0),
        spec("ability_orcus_assimilate", Inert, 0.0),
        spec("ability_hecate-plus_stockpile", Inert, 0.0),
        spec("ability_zephyr_tbr", Inert, 0.0),
        spec("ability_mimesis_hologram", Inert, 0.0),
        spec("ability_mimesis_phase-out", Inert, 0.0),
        spec("ability_admin-ultimate-cloaking", Inert, 0.0),
        spec("ability_paladin_last-stand", Inert, 0.0),
        spec("ability_hyperion_qa", Inert, 0.0),
    ]
};
const REDIRECT: &str = "ability_disruptor_redirect";

/// An ability on the item bar, as the table knows it.
#[derive(Clone, Debug)]
pub struct Ability {
    pub id: String,
    pub spec: Spec,
}

/// The abilities on the item bar, known ones in the table's order; an unknown one that repairs
/// or heals counts as healing.
pub fn owned_abilities(world: &World) -> Vec<Ability> {
    let mut owned: Vec<(usize, Ability)> = (world.menu.iter())
        .filter(|(id, item)| id.starts_with("ability_") && item.available)
        .filter_map(|(id, _)| {
            let (i, spec) = match ABILITIES.iter().position(|s| s.id == id.as_str()) {
                Some(i) => (i, ABILITIES[i]),
                None if id.contains("repair") || id.contains("heal") => {
                    (ABILITIES.len(), spec("", Role::Heal, 0.0))
                }
                None => return None,
            };
            Some((
                i,
                Ability {
                    id: id.clone(),
                    spec,
                },
            ))
        })
        .collect();
    owned.sort_by_key(|(i, _)| *i);
    owned.into_iter().map(|(_, a)| a).collect()
}

/// What the abilities' pick sees.
#[derive(Clone, Copy, Debug, Default)]
pub struct Situation {
    pub hp: f64,
    pub hit: bool,
    pub fleeing: bool,
    pub invisible: bool,
    pub hostile_dist: f64,
    pub target_locked: bool,
    pub target_dist: f64,
    pub target_enemy: bool,
    pub mate_attacked: bool,
    pub heal_running: bool,
}

/// Why `spec` should go now (every role on, below 99% HP, escapes with a chaser within 3000,
/// offence on a target at any HP).
pub fn ability_reason(spec: &Spec, s: &Situation) -> Option<&'static str> {
    let low = s.hp <= 0.99;
    let in_reach = s.target_locked && s.target_dist <= spec.range;
    match spec.role {
        Role::Heal => (low && !s.heal_running).then_some("hp"),
        Role::Defence => (low && s.hit && !(spec.roots && s.fleeing)).then_some("under fire"),
        Role::Escape => (s.fleeing
            && s.hostile_dist <= 3000.0
            && !(spec.cloak && s.invisible)
            && (spec.range <= 0.0 || in_reach))
            .then_some("fleeing"),
        Role::Support => (!s.fleeing && s.mate_attacked).then_some("mate under fire"),
        Role::Offence => {
            (!s.fleeing && in_reach && (spec.id != REDIRECT || (s.target_enemy && s.hit)))
                .then_some("target in reach")
        }
        Role::Inert => None,
    }
}

/// The ability to use: among those `usable`, the first of the most urgent role with a reason.
pub fn pick_ability(
    owned: &[Ability],
    s: &Situation,
    usable: impl Fn(&Ability) -> bool,
) -> Option<Ability> {
    let mut pick: Option<&Ability> = None;
    for a in owned {
        if pick.is_none_or(|p| p.spec.role > a.spec.role)
            && ability_reason(&a.spec, s).is_some()
            && usable(a)
        {
            pick = Some(a);
        }
    }
    pick.cloned()
}

/// The item to use for the net's pick: a mine none without Use mines; running (or kiting a
/// closing chaser) as Mine while fleeing says: none, or a damage mine made slow when there is one.
pub fn mine_choice(pick: usize, away: bool, has_slow: bool, s: &PvpDefenseSettings) -> usize {
    if pick != 4 && pick != 5 {
        return pick;
    }
    if !s.use_mines {
        return 0;
    }
    if !away {
        return pick;
    }
    match s.flee_mine {
        crate::api::FleeMine::None => 0,
        crate::api::FleeMine::Slow if pick == 5 && has_slow => 4,
        _ => pick,
    }
}

/// The hull's ability classes: offence, defence (heals and cloaks too), mobility, support.
pub fn hull_classes(owned: &[Ability]) -> [bool; 4] {
    let mut c = [false; 4];
    for s in owned.iter().map(|a| &a.spec) {
        match s.role {
            Role::Offence => c[0] = true,
            Role::Heal | Role::Defence => c[1] = true,
            Role::Escape if s.cloak => c[1] = true,
            Role::Escape => c[2] = true,
            Role::Support => c[3] = true,
            Role::Inert => {}
        }
    }
    c
}

/// Keeps the stance from flapping: a change between fighting and running needs two decisions
/// in a row, and a run lasts at least [`FLEE_MIN`] unless finishing off.
#[derive(Default, Debug, Clone)]
pub struct StanceGate {
    applied: Option<usize>,
    other_family: u32,
    run_since: Ms,
}

impl StanceGate {
    fn set(&mut self, stance: usize, now: Ms) -> usize {
        let was_run = self.applied.is_some_and(is_run);
        if is_run(stance) && !was_run {
            self.run_since = now;
        }
        if is_run(stance) != was_run {
            self.other_family = 0;
        }
        self.applied = Some(stance);
        stance
    }

    pub fn apply(&mut self, stance: usize, now: Ms, min_run: Ms, finishing: bool) -> usize {
        let Some(applied) = self.applied else {
            return self.set(stance, now);
        };
        let running = is_run(applied);
        if is_run(stance) == running {
            self.other_family = 0;
            return self.set(stance, now);
        }
        if running && finishing {
            return self.set(stance, now);
        }
        self.other_family += 1;
        if (!running || now.saturating_sub(self.run_since) >= min_run) && self.other_family >= 2 {
            return self.set(stance, now);
        }
        applied
    }

    /// A run ended (on the far side, or safe): the next stance applies at once.
    pub fn flee_ended(&mut self) {
        if self.applied.is_some_and(is_run) {
            self.applied = None;
        }
        self.other_family = 0;
    }
}

/// The neural defender's memory over a fight.
#[derive(Default)]
pub struct Neural {
    /// The fight it belongs to (its activation).
    fight: Option<Ms>,
    pub act: Option<[usize; 7]>,
    next: Ms,
    tracker: Tracker,
    gate: StanceGate,
    /// Fled clear of the chaser.
    safety: bool,
    follows: u32,
    map: Option<u32>,
    follow_counted: bool,
    jump_seen: Option<Ms>,
    config: Option<u8>,
    config_changed: Option<Ms>,
    last_fight_stance: usize,
    prev_dist: f64,
    closing: bool,
    backoff: [Ms; HEADS[ITEM]],
    /// The players in this fight (the first attacker, and any that hit us).
    attackers: BTreeSet<i32>,
    last_hit: Option<Ms>,
    last_dealt: Option<Ms>,
    mine_at: Option<Ms>,
}

/// The hull's share of a ship, 1 unknown.
fn hull_of(ship: &Ship) -> f64 {
    match ship.hull {
        Some((hp, max)) if max > 0 => frac(hp as f64, (max.max(hp)) as f64),
        _ => 1.0,
    }
}

/// The net's target choice.
fn target_choice(i: usize) -> TargetChoice {
    match i {
        0 => TargetChoice::FirstAttacker,
        1 => TargetChoice::LowestHp,
        2 => TargetChoice::Nearest,
        _ => TargetChoice::Scored,
    }
}

/// The net's formation (dynamic: none, the rules pick).
fn net_formation(i: usize) -> Option<Formation> {
    Some(match i {
        1 => Formation::Pincer,
        2 => Formation::Drill,
        3 => Formation::Moth,
        4 => Formation::Crab,
        5 => Formation::Diamond,
        6 => Formation::Heart,
        _ => return None,
    })
}

impl PvpDefense {
    /// Config `c`'s (1 or 2) maximum shield: 0 with no generator fitted, else as seen.
    fn config_shield_max(&self, world: &World, hero: &Hero, c: u8) -> f64 {
        match Self::fit(world, c) {
            Some((0, _, false)) => 0.0,
            _ => self.seen(hero, c).max_shield,
        }
    }

    /// The players in this fight: those that hit us or target us (the first attacker too).
    fn fight_attacker(&self, ship: &Ship, hero: &Hero) -> bool {
        !ship.npc
            && ship.user_id != hero.user_id
            && (self.neural.attackers.contains(&ship.user_id)
                || self.hit_by.contains(&ship.user_id)
                || ship.fires_at(hero.user_id))
    }

    /// The attackers as the observation sees them, nearest first.
    fn neural_enemies(&self, world: &World, hero: &Hero, now: Ms) -> Vec<Enemy> {
        let here = hero.motion.at(now);
        let mut ships: Vec<&Ship> = (world.ships.values())
            .filter(|s| self.fight_attacker(s, hero))
            .collect();
        ships.sort_by(|a, b| {
            distance(here, a.motion.at(now)).total_cmp(&distance(here, b.motion.at(now)))
        });
        let company = (hero.faction != 0).then_some(hero.faction);
        (ships.into_iter())
            .map(|s| {
                let there = s.motion.at(now);
                let (e_hp, e_shield, max_hp, max_shield, hp_pct, shield_pct);
                match s.hull.filter(|&(_, max)| max > 0) {
                    Some((hp, max)) => {
                        let (sh, sh_max) = s.shield.unwrap_or((0, 0));
                        e_hp = hp as f64;
                        e_shield = f64::from(sh);
                        max_hp = (max as f64).max(e_hp);
                        max_shield = f64::from(sh_max).max(e_shield);
                        hp_pct = frac(e_hp, max_hp);
                        shield_pct = frac(e_shield, max_shield);
                    }
                    None => {
                        max_hp = (hero.hitpoints_max.max(1)) as f64;
                        e_hp = max_hp;
                        max_shield = f64::from(hero.shield_max);
                        e_shield = max_shield;
                        hp_pct = 1.0;
                        shield_pct = if max_shield > 0.0 { 1.0 } else { 0.0 };
                    }
                }
                let locks = s.fires_at(hero.user_id);
                let own_company = company.is_some_and(|c| s.faction == c);
                let ignored = self.ignored.contains_key(&s.user_id);
                let has = |m: VisualModifier| world.has_modifier(s.user_id, m as i16);
                Enemy {
                    id: s.user_id,
                    dx: f64::from(there.0 - here.0),
                    dy: f64::from(there.1 - here.1),
                    dist: distance(here, there),
                    hp_pct,
                    shield_pct,
                    hp: e_hp,
                    shield: e_shield,
                    max_hp,
                    max_shield,
                    speed: s.motion.speed(),
                    threat: (self.threat.get(&s.user_id)).map_or(0.0, |&t| threat(t, now)),
                    locks_us: locks,
                    fires_us: locks,
                    cloaked: s.cloaked,
                    disruptor: s.ship_type.to_lowercase().contains("disruptor"),
                    redirecting: has(VisualModifier::REDIRECT),
                    own_company,
                    legit: !ignored && (!own_company || self.neural.attackers.contains(&s.user_id)),
                    is_our_target: world.selected == Some(s.user_id),
                    ish: world.has_modifier(s.user_id, effect::INVINCIBILITY),
                    ..Enemy::default()
                }
            })
            .collect()
    }

    /// The abilities' situation for `mobility` (escapes) or the rest.
    fn ability_situation(&self, world: &World, hero: &Hero, mobility: bool, now: Ms) -> Situation {
        let here = hero.motion.at(now);
        let target = world.selected.and_then(|id| world.ships.get(&id));
        let owned = owned_abilities(world);
        let running = |id: &str| {
            world.menu.get(id).is_some_and(|i| {
                i.selected || i.timer.is_some_and(|(on, until, _)| on && now < until)
            })
        };
        Situation {
            hp: hero.hull_share(),
            hit: true,
            fleeing: mobility,
            invisible: hero.cloaked,
            hostile_dist: if mobility { 0.0 } else { f64::MAX },
            target_locked: target.is_some(),
            target_dist: target.map_or(f64::MAX, |t| distance(here, t.motion.at(now))),
            target_enemy: target.is_some_and(|t| t.kind(hero.faction) == ShipKind::Enemy),
            mate_attacked: self.mate_attacked(world, hero, 800.0, now),
            heal_running: (owned.iter()).any(|a| a.spec.role == Role::Heal && running(&a.id)),
        }
    }

    /// A company mate within `range` is targeted by an attacker or an enemy.
    fn mate_attacked(&self, world: &World, hero: &Hero, range: f64, now: Ms) -> bool {
        if hero.faction == 0 {
            return false;
        }
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|m| {
                !m.npc
                    && m.user_id != hero.user_id
                    && m.faction == hero.faction
                    && m.kind(hero.faction) != ShipKind::Enemy
                    && distance(here, m.motion.at(now)) <= range
            })
            .any(|m| {
                (world.ships.values()).any(|p| {
                    p.fires_at(m.user_id)
                        && (self.fight_attacker(p, hero) || p.kind(hero.faction) == ShipKind::Enemy)
                })
            })
    }

    /// The ability the net's item head would use: an escape one (`mobility`) or another.
    fn neural_ability(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        mobility: bool,
        now: Ms,
    ) -> Option<Ability> {
        let owned: Vec<Ability> = (owned_abilities(world).into_iter())
            .filter(|a| (a.spec.role == Role::Escape) == mobility && a.spec.role != Role::Inert)
            .collect();
        if owned.is_empty() {
            return None;
        }
        let situation = self.ability_situation(world, hero, mobility, now);
        let here = hero.motion.at(now);
        let running = mobility || self.neural.act.is_some_and(|a| a[STANCE] != 0);
        let root_ok = || {
            let (hostile, mine) = (
                self.nearest_hostile(world, hero, now),
                self.enemy_mine(world, here, false),
            );
            super::tactics::root_ok(s, hostile, mine, running)
        };
        let usable = |a: &Ability| {
            let on = world.menu.get(&a.id).is_some_and(|i| {
                i.selected || i.timer.is_some_and(|(on, until, _)| on && now < until)
            });
            !on && world.ready(&a.id) && (!a.spec.roots || root_ok())
        };
        pick_ability(&owned, &situation, usable)
    }

    /// The picture of the fight now.
    fn neural_picture(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        enemies: Vec<Enemy>,
        now: Ms,
    ) -> Picture {
        let n = &self.neural;
        let here = hero.motion.at(now);
        let cfg = world
            .config
            .filter(|&c| c == 1 || c == 2)
            .map(|c| usize::from(c - 1));
        let mut p = Picture {
            t: now as f64 / 1000.0,
            hp: hero.hitpoints as f64,
            shield: f64::from(hero.shield),
            max_hp: (hero.hitpoints_max.max(hero.hitpoints).max(1)) as f64,
            ..Picture::default()
        };
        let live_max = f64::from(hero.shield_max);
        let learned = cfg.map_or(f64::NAN, |c| {
            self.config_shield_max(world, hero, c as u8 + 1)
        });
        p.max_shield = if hero.shield_max > 0 || cfg.is_none() {
            live_max
        } else if learned.is_nan() {
            0.0
        } else {
            learned
        }
        .max(p.shield);
        p.hp_pct = frac(p.hp, p.max_hp);
        p.shield_pct = frac(p.shield, p.max_shield);
        p.cfg2 = cfg == Some(1);
        if let Some(c) = cfg {
            let other = self.config_shield_max(world, hero, 2 - c as u8);
            p.other_max_shield = if other.is_nan() { p.max_shield } else { other };
            p.other_cfg_shield_pct = if p.other_max_shield <= 0.0 {
                0.0
            } else if self.config_shield[1 - c].is_nan() {
                1.0
            } else {
                self.config_shield[1 - c]
            };
            p.base_speed = self.seen(hero, c as u8 + 1).speed;
        }
        let (c1, c2) = (self.seen(hero, 1), self.seen(hero, 2));
        p.speed = f64::from(hero.speed);
        (p.speed_cfg1, p.speed_cfg2) = (c1.speed, c2.speed);
        (p.volley_cfg1, p.volley_cfg2) = (c1.volley, c2.volley);
        // Frozen, snared and the hero's own Insta-shield come from effects the game no longer
        // sends: never on.
        p.untargetable = world.has_modifier(hero.user_id, effect::INVINCIBILITY);
        p.cloaked = hero.cloaked;
        p.leech_on = world
            .menu
            .get(LEECH)
            .is_some_and(|i| i.available && i.selected);
        let owned = |id: &str| -> Option<&MenuItem> {
            let item = world.menu.get(id)?;
            let spent = id.starts_with("tech_") || id.starts_with("ammunition_");
            (item.available && !(spent && item.count <= 0)).then_some(item)
        };
        let cooldown = |item: Option<&MenuItem>| {
            item.map_or(0.0, |i| match i.timer {
                Some((_, until, _)) => (until.saturating_sub(now)) as f64 / 1000.0,
                None => 0.0,
            })
        };
        let (ish, emp, smb) = (owned(ISH), owned(EMP), owned(SMB));
        let (slm, ddm) = (owned(SLM), owned(DDM));
        p.has_ish = ish.is_some();
        p.ish_cd = cooldown(ish);
        p.has_emp = emp.is_some();
        p.emp_cd = cooldown(emp);
        p.has_smb = smb.is_some();
        p.smb_cd = cooldown(smb);
        p.has_slow_mine = slm.is_some();
        p.has_damage_mine = ddm.is_some();
        p.mine_cd = cooldown(slm.or(ddm));
        p.has_cloak = CLOAKS.iter().any(|c| owned(c).is_some());
        p.has_hp_link = world.pet.gears.contains_key(&gear::HP_LINK);
        let link_cooling =
            (world.pet.cooldowns.get(&gear::HP_LINK_COOLDOWN)).is_some_and(|&until| now < until);
        p.hp_link_cd = if p.has_hp_link && link_cooling {
            f64::NAN
        } else {
            0.0
        };
        p.cfg_switch_cd = n.config_changed.map_or(0.0, |at| {
            (CONFIG_GAP.saturating_sub(now.saturating_sub(at))) as f64 / 1000.0
        });
        p.rsb_cd = if world.menu.get(RSB).is_some_and(|i| !i.activatable) {
            f64::NAN
        } else {
            0.0
        };
        p.ability_ready = self.neural_ability(world, hero, s, false, now).is_some();
        p.mobility_ready = self.neural_ability(world, hero, s, true, now).is_some();
        [
            p.hull_offense,
            p.hull_defense,
            p.hull_mobility,
            p.hull_support,
        ] = hull_classes(&owned_abilities(world));
        p.premium = hero.premium;
        p.last_hit = n.last_hit.map_or(f64::NAN, |at| at as f64 / 1000.0);
        p.last_dealt = n.last_dealt.map_or(f64::NAN, |at| at as f64 / 1000.0);
        p.taken = self.taken;
        p.dealt = self.dealt;
        let name = world.map_id.map(map_name);
        p.map_kind = MapKind::of(name.as_deref(), hero.faction);
        let chaser = self
            .nearest_attacker(world, hero, now)
            .map(|s| s.motion.at(now));
        if let Some((to, portal)) = self.escape(world, hero, chaser, now) {
            p.flee_dx = f64::from(to.0 - here.0);
            p.flee_dy = f64::from(to.1 - here.1);
            p.flee_dist = p.flee_dx.hypot(p.flee_dy);
            p.flee_to_base = !portal;
        }
        p.portal_dist = (world.portals.values())
            .map(|g| distance(here, (g.x, g.y)))
            .fold(f64::NAN, |a, b| if a.is_nan() { b } else { a.min(b) });
        let ago = |at: Option<Ms>| at.map_or(Ms::MAX, |at| now.saturating_sub(at));
        p.jump_allowed = p.map_kind != MapKind::Battle
            || (ago(n.last_hit) > 10_000 && ago(n.last_dealt) > 10_000);
        p.jump_charge = n
            .jump_seen
            .map_or(0.0, |at| now.saturating_sub(at) as f64 / JUMP_CHARGE as f64);
        let base = Self::own_base(world, hero, here).map(|b| distance(here, b));
        p.in_safe_zone = p.map_kind == MapKind::Home
            && (base.is_some_and(|d| d <= SAFE_RADIUS) || p.portal_dist <= SAFE_RADIUS);
        p.follows = n.follows;
        p.hostile_gates = self.hostile_maps.len() as u32;
        if world.map_id.is_some() {
            let (w, h) = world.size();
            let (x, y) = (f64::from(here.0), f64::from(here.1));
            p.map_edge = x.min(y).min((f64::from(w) - x).min(f64::from(h) - y));
        }
        p.state = match (self.flee.is_some(), n.safety) {
            (false, _) => State::Defending,
            (true, false) => State::Fleeing,
            (true, true) => State::Safety,
        };
        if hero.faction != 0 {
            for m in (world.ships.values()).filter(|m| {
                !m.npc
                    && m.user_id != hero.user_id
                    && !self.fight_attacker(m, hero)
                    && m.faction == hero.faction
            }) {
                p.mates += 1;
                let d = distance(here, m.motion.at(now));
                if p.mate_dist.is_nan() || d < p.mate_dist {
                    p.mate_dist = d;
                    p.mate_hp = hull_of(m);
                }
            }
        }
        p.enemies = enemies;
        p.style = s.style;
        let foe = self.attacker.and_then(|id| world.ships.get(&id));
        for (ready, (item, reach)) in p.rocket_ready.iter_mut().zip(NET_ROCKETS) {
            *ready = allowed(&s.rockets, item)
                && foe.is_some_and(|f| distance(here, f.motion.at(now)) <= reach)
                && world.ready(item);
        }
        p
    }

    /// The nearest player in this fight.
    fn nearest_attacker<'a>(&self, world: &'a World, hero: &Hero, now: Ms) -> Option<&'a Ship> {
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|s| self.fight_attacker(s, hero))
            .nearest(here, |s| s.motion.at(now))
    }

    /// Our base on our own X-1 or X-8.
    fn own_base(world: &World, hero: &Hero, here: (i32, i32)) -> Option<(i32, i32)> {
        let map = world.map_id?;
        let own = [1, 8].map(|slot| crate::game::company::company_map(slot, hero.faction));
        if !own.contains(&Some(map)) {
            return None;
        }
        crate::game::behaviours::safety::bases(world).nearest(here, |&b| b)
    }

    /// Every tick while defending with Who decides in a fight at Neural: keeps the picture's
    /// memory, decides every 0.5 s, and acts. `true` while it has the ship.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn neural_tick(
        &mut self,
        model: &Model,
        world: &World,
        profile: &Profile,
        hero: &Hero,
        hits: &[HeroHit],
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.pvp_defense;
        self.neural_reset(world);
        self.neural_note(world, hero, hits, now);
        let enemies = self.neural_enemies(world, hero, now);
        self.neural.tracker.watch(now as f64 / 1000.0, &enemies);
        if self.neural.act.is_none() || now >= self.neural.next {
            self.neural_decide(model, world, hero, enemies, s, now, orders);
        }
        self.neural_act(world, profile, hero, now, orders)
    }

    /// A new fight (activation): the net's memory forgotten (the threats, scorer and hostile
    /// maps are kept as the rules keep them).
    fn neural_reset(&mut self, world: &World) {
        if self.neural.fight == Some(self.since) {
            return;
        }
        self.neural = Neural {
            fight: Some(self.since),
            map: world.map_id,
            follow_counted: true,
            prev_dist: f64::NAN,
            config: world.config,
            ..Default::default()
        };
        self.neural.attackers.extend(self.attacker);
    }

    /// The fight's news: hits (threat, last hit and fired), config switches, jumps, maps the
    /// attackers followed us to, and safety once fled clear.
    fn neural_note(&mut self, world: &World, hero: &Hero, hits: &[HeroHit], now: Ms) {
        let player = |id: i32| world.ships.get(&id).is_some_and(|s| !s.npc);
        for h in hits.iter().filter(|h| h.at >= self.since) {
            if h.victim == hero.user_id
                && player(h.attacker)
                && !self.ignored.contains_key(&h.attacker)
            {
                self.neural.last_hit = Some(h.at);
                self.neural.attackers.insert(h.attacker);
            } else if h.attacker == hero.user_id && player(h.victim) {
                self.neural.last_dealt = Some(h.at);
            }
        }
        if let Some(c) = world.config.filter(|&c| c == 1 || c == 2) {
            self.config_shield[usize::from(c - 1)] = hero.shield_share();
        }
        let n = &mut self.neural;
        if world.config != n.config {
            if n.config.is_some() {
                n.config_changed = Some(now);
            }
            n.config = world.config;
        }
        let jumping = self
            .flee
            .as_ref()
            .and_then(|f| f.jumped_at)
            .is_some_and(|at| now.saturating_sub(at) <= JUMP_CHARGE);
        n.jump_seen = if jumping {
            n.jump_seen.or(Some(now))
        } else {
            None
        };
        if world.map_id != n.map {
            n.map = world.map_id;
            n.follow_counted = false;
        }
        let here = hero.motion.at(now);
        if !n.follow_counted
            && (world.ships.values()).any(|s| !s.npc && n.attackers.contains(&s.user_id))
        {
            n.follows += 1;
            n.follow_counted = true;
        }
        if let Some(flee) = &self.flee
            && !self.neural.safety
        {
            let targeted = super::targeted(world, hero);
            let chaser = self.nearest_attacker(world, hero, now);
            let close = chaser.is_some_and(|c| distance(here, c.motion.at(now)) <= SAFETY_DIST);
            if !(targeted && close && now.saturating_sub(flee.since) <= SAFETY_MS) {
                self.neural.safety = true;
            }
        }
    }

    /// A decision: the picture, the masks, the net, and the overrides.
    #[allow(clippy::too_many_arguments)]
    fn neural_decide(
        &mut self,
        model: &Model,
        world: &World,
        hero: &Hero,
        enemies: Vec<Enemy>,
        s: &PvpDefenseSettings,
        now: Ms,
        orders: &mut Orders,
    ) {
        let picture = self.neural_picture(world, hero, s, enemies, now);
        self.neural.tracker.update(&picture);
        let obs = neural_obs::build(&picture, &self.neural.tracker);
        let mut mask = neural_obs::mask(&picture);
        self.neural_item_masks(world, s, &mut mask, now);
        let fleeing = self.flee.is_some();
        for (i, to) in [1u8, 2].into_iter().enumerate() {
            let from = world.config.filter(|&c| (c == 1 || c == 2) && c != to);
            if let Some(from) = from
                && let Some(why) = self.guard(world, hero, s, to, from, fleeing, now)
            {
                mask[offset(CONFIG) + i] = false;
                tracing::debug!("pvp defense: neural: config {to} masked ({why:?})");
            }
        }
        let run_only = self.run_only(world, hero, s, now);
        if s.style != DefenseStyle::Mixed || run_only {
            let flee = run_only || s.style == DefenseStyle::Flee;
            for i in 0..HEADS[STANCE] {
                if is_run(i) != flee {
                    mask[offset(STANCE) + i] = false;
                }
            }
        }
        let mut act = model.act(&obs, &mask);
        let finishing = s.style != DefenseStyle::Flee
            && !run_only
            && self.neural_finish_off(world, hero, s, &mut act, now);
        if is_run(act[STANCE]) && self.escape(world, hero, None, now).is_none() {
            tracing::debug!("pvp defense: neural: no escape, kiting");
            act[STANCE] = 3;
        }
        act[STANCE] = self
            .neural
            .gate
            .apply(act[STANCE], now, FLEE_MIN, finishing);
        let d = picture.enemies.first().map_or(f64::NAN, |e| e.dist);
        self.neural.closing = self.neural.prev_dist - d > CLOSING;
        self.neural.prev_dist = d;
        self.neural.tracker.after(&picture, act[STANCE]);
        let was = self.neural.act.replace(act);
        self.neural.next = now + DECISION;
        if was.is_some_and(|w| w[TARGET] != act[TARGET]) {
            self.retarget_at = 0;
        }
        let item = self.neural_item(world, hero, s, act[ITEM], now, orders);
        let line = format!(
            "{} state={:?} attackers={} hp={:.0}% sh={:.0}%{}",
            describe(&act),
            picture.state,
            picture.enemies.len(),
            picture.hp_pct * 100.0,
            picture.shield_pct * 100.0,
            item.map_or(String::new(), |i| format!(" item {i}"))
        );
        if was.is_none_or(|w| w[STANCE] != act[STANCE]) {
            tracing::info!("pvp defense: neural {line}");
        } else {
            tracing::debug!("pvp defense: neural {line}");
        }
    }

    /// Finish off over a run: the stance goes back to the last fighting one (and a held fire
    /// lets go). `true` when it did.
    fn neural_finish_off(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        act: &mut [usize; 7],
        now: Ms,
    ) -> bool {
        if !is_run(act[STANCE]) {
            self.neural.last_fight_stance = act[STANCE];
            return false;
        }
        if hero.hull_share() <= fraction(s.flee_hp_percent) || !self.finishing(world, hero, s, now)
        {
            return false;
        }
        tracing::info!(
            "pvp defense: neural: finishing off instead of {}",
            CHOICES[STANCE][act[STANCE]]
        );
        act[STANCE] = self.neural.last_fight_stance;
        if act[FIRE] >= 2 {
            act[FIRE] = 0;
        }
        true
    }

    /// The item head's masks beyond the picture's: refused items for a while, mines without Use
    /// mines, Energy Leech unticked, anything not ready.
    fn neural_item_masks(
        &self,
        world: &World,
        s: &PvpDefenseSettings,
        mask: &mut [bool; OUT],
        now: Ms,
    ) {
        let at = offset(ITEM);
        for i in 1..HEADS[ITEM] {
            if now < self.neural.backoff[i] || (!s.use_mines && (i == 4 || i == 5)) {
                mask[at + i] = false;
                continue;
            }
            let Some(item) = NET_ITEMS.get(i).copied().flatten() else {
                continue;
            };
            let allowed = item != LEECH || s.techs.contains(&PvpTech::EnergyLeech);
            let ready = if i == 6 {
                CLOAKS.iter().any(|c| world.ready(c))
            } else {
                world.ready(item)
            };
            if !allowed || !ready {
                mask[at + i] = false;
            }
        }
    }

    /// Uses the item head's pick: a mine turns slow (or none) while running or kiting a closing
    /// chaser, as Mine while fleeing says. What it did, for the log.
    fn neural_item(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        pick: usize,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        if pick == 0 {
            return None;
        }
        let stance = self.neural.act.map_or(0, |a| a[STANCE]);
        let away = is_run(stance) || ((1..=3).contains(&stance) && self.neural.closing);
        let choice = mine_choice(pick, away, world.ready(SLM), s);
        if choice == 0 {
            return Some(format!("{} -> none (fleeing)", CHOICES[ITEM][pick]));
        }
        let item: Option<String> = match choice {
            1..=5 | 7 | FIRST_ROCKET.. => {
                NET_ITEMS.get(choice).copied().flatten().map(str::to_owned)
            }
            6 => CLOAKS
                .iter()
                .find(|c| world.ready(c))
                .map(|c| (*c).to_owned()),
            8 | 9 => self
                .neural_ability(world, hero, s, choice == 9, now)
                .map(|a| a.id),
            _ => None,
        };
        let used = match (choice, item) {
            (10, _) => {
                (self.gear, self.pet_at) = (Some(gear::HP_LINK), Some(now));
                true
            }
            (_, Some(item)) if world.ready(&item) => {
                orders.use_items.push(item);
                self.item_at = Some(now);
                if choice == 2 {
                    self.emp_at = Some(now);
                }
                true
            }
            _ => false,
        };
        let name = CHOICES[ITEM][choice];
        if used {
            Some(name.to_owned())
        } else {
            self.neural.backoff[choice] = now + ITEM_BACKOFF;
            Some(format!(
                "{name} (refused, out for {} s)",
                ITEM_BACKOFF / 1000
            ))
        }
    }

    /// Acts on the decision: a run flees (through a portal, or away for run_away); else it
    /// fights the net's target in its config, formation and ammo, orbiting or kiting, firing as
    /// its fire head says.
    fn neural_act(
        &mut self,
        world: &World,
        profile: &Profile,
        hero: &Hero,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.pvp_defense;
        let act = self.neural.act.unwrap_or(DEFAULT_ACT);
        let stance = act[STANCE];
        if is_run(stance) {
            if self.flee.is_none() {
                let why = format!("neural {}", CHOICES[STANCE][stance]);
                tracing::info!("pvp defense: fleeing ({why})");
                (self.point, self.moved_at, self.mine_at) = (None, None, None);
                self.flee = Some(Flee {
                    since: now,
                    map: world.map_id,
                    why,
                    to: None,
                    jumped_at: None,
                    by: if stance == 5 {
                        EscapeMethod::Away
                    } else {
                        EscapeMethod::Portal
                    },
                });
                self.neural.safety = false;
            }
            let held = self.fleeing(world, profile, hero, now, orders);
            if s.switch_config
                && let Some(mode) = &mut orders.mode
            {
                mode.config = if act[CONFIG] == 1 { 2 } else { 1 };
            }
            if self.flee.is_none() {
                self.neural.gate.flee_ended();
            } else if act[FIRE] >= 1 {
                self.neural_fire_fleeing(world, hero, now, orders);
            }
            return held;
        }
        if let Some(flee) = self.flee.take() {
            tracing::info!(
                "pvp defense: neural {}: back to the fight ({})",
                CHOICES[STANCE][stance],
                flee.why
            );
            self.neural.safety = false;
            self.since = now;
            self.neural.fight = Some(now);
        }
        if self.stand_down_due(world, hero, now) {
            self.stand_down("no attacks", Some((s, now)));
            return self.hold.is_some();
        }
        let mut aim = s.clone();
        aim.target_choice = target_choice(act[TARGET]);
        let Some(id) = self.target(world, hero, &aim, now) else {
            if now < self.since + super::GRACE {
                return true;
            }
            self.stand_down("the attacker is gone", Some((s, now)));
            return self.hold.is_some();
        };
        self.attacker = Some(id);
        self.neural.attackers.insert(id);
        let (here, there) = (hero.motion.at(now), world.ships[&id].motion.at(now));
        if now >= self.since + super::SETTLE
            && distance(here, there) > super::MAX_ENGAGE_RANGE
            && !super::targeted(world, hero)
        {
            self.stand_down("beyond the maximum engage range", Some((s, now)));
            return self.hold.is_some();
        }
        self.neural_fight(world, profile, id, act, now, orders);
        true
    }

    /// Fights `id` as the net said.
    fn neural_fight(
        &mut self,
        world: &World,
        profile: &Profile,
        id: i32,
        act: [usize; 7],
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let s = &profile.behaviours.pvp_defense;
        // Hold fire on a Disruptor redirect: another attacker, or no fire until it ends.
        let holding = self.hold_fire(world, hero, s, now);
        let id = self.attacker.unwrap_or(id);
        let ship = &world.ships[&id];
        let (here, there) = (hero.motion.at(now), ship.motion.at(now));
        let away = distance(here, there);
        let stance = act[STANCE];
        // The formation: the net's (dynamic: the rules'), raced by the optimizer unless Who
        // picks the formation is Neural.
        let wanted = net_formation(act[FORMATION])
            .unwrap_or_else(|| self.rules_formation(hero, s, Some(ship), now));
        let formation = match s.formation_mode {
            FormationMode::Neural => wanted,
            FormationMode::Optimize => self.race_formation(world, hero, ship, wanted, now),
        };
        let config = if act[CONFIG] == 1 { 2 } else { 1 };
        orders.mode = Some(ShipMode {
            config: if s.switch_config {
                config
            } else {
                world.config.unwrap_or(config)
            },
            formation: Some(formation),
        });
        // A mine behind us while kiting a closing chaser.
        if (1..=3).contains(&stance)
            && self.neural.closing
            && away <= MINE_RANGE
            && self.neural.mine_at.is_none_or(|at| now >= at + MINE_GAP)
            && let Some(mine) = flee_mine(world, s)
        {
            orders.use_items.push(mine.to_owned());
            self.neural.mine_at = Some(now);
        }
        let mut fought = self.ammo_row(world, hero, s, ship, now);
        fought.radius = ORBIT;
        if let Some(laser) = self.neural_laser(world, hero, s, act[AMMO], ship) {
            fought.laser = Some(laser);
        }
        // HP-Link only by the net; Guard as the page says.
        if crate::game::world::due(self.pet_at, super::PET_GAP, now) && s.pet_guard_on_attack {
            (self.gear, self.pet_at) = (Some(gear::GUARD), Some(now));
        }
        // Movement every 500 ms: DIAMOND holds off, kites zig-zag at their distance, orbit 450.
        let orbit = stance == 0 && formation != Formation::Diamond;
        if !orbit && crate::game::world::due(self.moved_at, super::MOVE_GAP, now) {
            self.moved_at = Some(now);
            self.point = Some(
                if formation == Formation::Diamond || flown(world) == Some(Formation::Diamond) {
                    let rsb = world
                        .menu
                        .get(RSB)
                        .is_some_and(|i| i.count >= 1 && i.activatable);
                    along(there, here, if rsb { super::KITE_RSB } else { super::KITE })
                } else {
                    let kite: f64 = match stance {
                        1 => 450.0,
                        2 => 650.0,
                        _ => 800.0,
                    };
                    self.zig_zag(here, there, now, kite.min(FIGHT_KITE_MAX))
                },
            );
        }
        if !orbit {
            orders.move_to = self.point;
        }
        // Fire: held fire is let go with the target near and us seen.
        let mut fire = act[FIRE];
        if fire >= 2 && !hero.cloaked && away <= HOLD_RANGE {
            fire = 0;
        }
        if holding {
            fire = 3;
        }
        let laser = fought.laser.clone();
        let killer = self
            .killer
            .get_or_insert_with(|| NpcKiller::new(u64::from(id.unsigned_abs())));
        killer.host = Host {
            row: Some(row_for(npc_key(&ship.name), fought)),
            laser,
            rsb: Some(false),
            ..Host::default()
        };
        killer.aim((fire != 3).then_some(id));
        match fire {
            2 => {
                // Rockets only.
                orders.stop_firing = true;
                if world.attacking == Some(id) || world.selected == Some(id) {
                    orders.rocket = Some(Fire {
                        target: id,
                        x: there.0,
                        y: there.1,
                    });
                }
            }
            3 => orders.stop_firing = true,
            _ => {
                orders.stop_firing = false;
                let areas = obstacles(world, profile);
                let how = if orbit { Fight::Orbit } else { Fight::Still };
                let saved = orders.move_to;
                killer.fight(world, profile, &areas, now, how, orders);
                if !orbit {
                    orders.move_to = saved;
                }
            }
        }
    }

    /// The laser by the ammo head, within the laser list: x1 LCB-10; x4 the rules' pick without
    /// RSB and SAB (IDB-125, RB-214, UCB-100); x4_rsb RSB-75 while it's ready (Use RSB on);
    /// x4_rsb_sab CBO-100 or SAB-50 on a shielded target too. `None`: the rules' laser.
    fn neural_laser(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        ammo: usize,
        target: &Ship,
    ) -> Option<String> {
        let list = &s.laser_ammo;
        let shielded = target.shield.is_some_and(|(sh, _)| sh > 0);
        let rsb = s.use_rsb
            && world
                .menu
                .get(RSB)
                .is_some_and(|i| i.count >= 1 && i.activatable);
        let pick = match ammo {
            0 => first_allowed(world, list, &[LCB]),
            _ if ammo >= 2 && rsb => first_allowed(world, list, &[RSB]),
            3 if shielded => first_allowed(world, list, &LEECH_LASERS),
            _ => None,
        };
        pick.map(str::to_owned).or_else(|| {
            let plain = PvpDefenseSettings {
                use_rsb: false,
                use_sab: false,
                ..s.clone()
            };
            laser(world, &plain, hero.shield_share(), Some(target))
        })
    }

    /// Fire while fleeing (the fire head's 1 and up): at the chaser in the lasers' reach.
    fn neural_fire_fleeing(&self, world: &World, hero: &Hero, now: Ms, orders: &mut Orders) {
        let here = hero.motion.at(now);
        if let Some(ship) = self.attacker.and_then(|id| world.ships.get(&id))
            && distance(here, ship.motion.at(now)) <= LASER_RANGE
        {
            let there = ship.motion.at(now);
            orders.stop_firing = false;
            orders.fire = Some(Fire {
                target: ship.user_id,
                x: there.0,
                y: there.1,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DecisionMode;
    use crate::game::testing::world_with;

    fn neural(style: DefenseStyle) -> Profile {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.pvp_defense;
        s.enabled = true;
        s.post_fight_hold_s = 0;
        s.style = style;
        s.decision_mode = DecisionMode::Neural;
        profile
    }

    /// The hero on 1-1 (1000, 1000), an enemy 500 off firing at it, a company mate 200 off.
    fn attacked() -> World {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (3, 1200, "ship_goliath", 1)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.ships.get_mut(&2).unwrap().hull = Some((50_000, 100_000));
        world.config = Some(1);
        world
    }

    #[test]
    fn decides_every_half_second_and_fights_in_its_pick() {
        let world = attacked();
        let profile = neural(DefenseStyle::Fight);
        let mut d = PvpDefense::default();
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        let act = d.neural.act.expect("a decision");
        assert!(!is_run(act[STANCE]), "Fight style never runs");
        assert!(d.flee.is_none());
        let mode = orders.mode.expect("a config and formation");
        assert_eq!(mode.config, if act[CONFIG] == 1 { 2 } else { 1 });
        assert_eq!(d.neural.next, 500);
        assert!(d.tick(&world, &profile, 200, &mut Orders::default()));
        assert_eq!(d.neural.next, 500, "no new decision before 500 ms");
        assert!(d.tick(&world, &profile, 500, &mut Orders::default()));
        assert_eq!(d.neural.next, 1000);
        assert_eq!(d.neural.tracker.prev_stance, d.neural.act.unwrap()[STANCE]);
    }

    #[test]
    fn flee_style_only_runs_and_kites_with_no_escape() {
        let mut world = attacked();
        let profile = neural(DefenseStyle::Flee);
        let mut d = PvpDefense::default();
        // No portal, no base: a run kites at 800 instead.
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert_eq!(d.neural.act.unwrap()[STANCE], 3);
        assert!(d.flee.is_none());
        crate::game::testing::gate(&mut world, 10, (18_500, 11_500), 1);
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert!(is_run(d.neural.act.unwrap()[STANCE]));
        assert!(d.flee.is_some());
        assert!(d.doing().contains("fleeing"));
    }

    #[test]
    fn rules_unless_neural() {
        let world = attacked();
        let mut profile = neural(DefenseStyle::Fight);
        profile.behaviours.pvp_defense.decision_mode = DecisionMode::Rules;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert!(d.neural.act.is_none());
    }

    #[test]
    fn the_picture_reads_the_world() {
        let mut world = attacked();
        world.hero.as_mut().unwrap().ship_type = "ship".into();
        world.hero.as_mut().unwrap().speed = 300;
        let profile = neural(DefenseStyle::Fight);
        let mut d = PvpDefense::default();
        // Config 1 seen: a 1000 shield at 300 u/s, a 5000 volley.
        let seen = super::super::ConfigSeen {
            max_shield: 1000.0,
            speed: 300.0,
            volley: 5000.0,
        };
        d.configs.insert(("ship".into(), 1), seen);
        d.tick(&world, &profile, 0, &mut Orders::default());
        // A hit by the enemy: a threat, the last hit.
        world.note_hero_hit(2, 1, 10_000, None, 100);
        d.tick(&world, &profile, 100, &mut Orders::default());
        let hero = world.hero.clone().unwrap();
        let enemies = d.neural_enemies(&world, &hero, 100);
        assert_eq!(enemies.len(), 1, "the mate isn't an attacker");
        let e = &enemies[0];
        assert_eq!((e.id, e.dist, e.hp_pct), (2, 500.0, 0.5));
        assert!(e.locks_us && e.legit && !e.own_company);
        assert!((e.threat - 10_000.0).abs() < 1e-6);
        let p = d.neural_picture(&world, &hero, &profile.behaviours.pvp_defense, enemies, 100);
        assert_eq!(p.max_shield, 1000.0);
        assert!(!p.cfg2);
        assert_eq!((p.speed_cfg1, p.volley_cfg1), (300.0, 5000.0));
        assert!(p.speed_cfg2.is_nan());
        assert_eq!(p.base_speed, 300.0);
        assert_eq!(p.last_hit, 0.1);
        assert_eq!(p.taken, 10_000.0);
        assert_eq!((p.mates, p.mate_dist), (1, 200.0));
        assert_eq!(p.map_kind, MapKind::Home);
        assert_eq!(p.state, State::Defending);
        assert_eq!(p.map_edge, 1000.0);
        let obs = neural_obs::build(&p, &d.neural.tracker);
        assert!(obs.iter().all(|v| v.is_nan() || v.is_finite()));
    }

    fn give(world: &mut World, item: &str, count: i64) {
        world.menu.insert(
            item.into(),
            MenuItem {
                available: true,
                activatable: true,
                count,
                ..MenuItem::default()
            },
        );
    }

    #[test]
    fn the_target_head_maps_scored_to_the_scorer() {
        assert_eq!(target_choice(0), TargetChoice::FirstAttacker);
        assert_eq!(target_choice(1), TargetChoice::LowestHp);
        assert_eq!(target_choice(2), TargetChoice::Nearest);
        assert_eq!(target_choice(3), TargetChoice::Scored);
    }

    #[test]
    fn the_ammo_head_keeps_to_the_laser_list() {
        let mut world = attacked();
        world.ships.get_mut(&2).unwrap().shield = Some((5000, 10_000));
        for item in [
            LCB,
            RSB,
            "ammunition_laser_sab-50",
            "ammunition_laser_ucb-100",
        ] {
            give(&mut world, item, 5000);
        }
        let hero = world.hero.clone().unwrap();
        let ship = world.ships[&2].clone();
        let d = PvpDefense::default();
        let mut s = PvpDefenseSettings::default();
        let laser = |s: &PvpDefenseSettings, ammo| d.neural_laser(&world, &hero, s, ammo, &ship);
        assert_eq!(laser(&s, 0).as_deref(), Some(LCB));
        assert_eq!(laser(&s, 2).as_deref(), Some(RSB));
        assert_eq!(laser(&s, 1).as_deref(), Some("ammunition_laser_ucb-100"));
        // RSB with Use RSB only; SAB on a shielded target; nothing the list leaves out.
        s.use_rsb = false;
        assert_eq!(laser(&s, 2).as_deref(), Some("ammunition_laser_ucb-100"));
        assert_eq!(laser(&s, 3).as_deref(), Some("ammunition_laser_sab-50"));
        s.laser_ammo
            .retain(|l| l != LCB && l != "ammunition_laser_sab-50");
        assert_eq!(laser(&s, 0).as_deref(), Some("ammunition_laser_ucb-100"));
        assert_eq!(laser(&s, 3).as_deref(), Some("ammunition_laser_ucb-100"));
    }

    #[test]
    fn a_strict_guard_masks_the_no_shield_config() {
        use crate::api::ConfigGuard;
        let mut world = attacked();
        world.hero.as_mut().unwrap().ship_type = "ship".into();
        let mut profile = neural(DefenseStyle::Fight);
        profile.behaviours.pvp_defense.config_guard = ConfigGuard::Strict;
        let mut d = PvpDefense::default();
        let seen = |shield| super::super::ConfigSeen {
            max_shield: shield,
            speed: 300.0,
            volley: 5000.0,
        };
        d.configs.insert(("ship".into(), 1), seen(10_000.0));
        d.configs.insert(("ship".into(), 2), seen(0.0));
        let hero = world.hero.clone().unwrap();
        let s = &profile.behaviours.pvp_defense;
        assert!(d.guard(&world, &hero, s, 2, 1, false, 0).is_some());
        for at in (0..5000).step_by(500) {
            let mut orders = Orders::default();
            d.tick(&world, &profile, at, &mut orders);
            assert_eq!(d.neural.act.unwrap()[CONFIG], 0, "config 2 never picked");
            assert_eq!(orders.mode.map(|m| m.config), Some(1));
        }
    }

    #[test]
    fn mines_turn_slow_or_none_while_running() {
        let s = PvpDefenseSettings::default();
        assert_eq!(mine_choice(5, false, true, &s), 5);
        assert_eq!(mine_choice(5, true, true, &s), 4);
        assert_eq!(mine_choice(5, true, false, &s), 5);
        assert_eq!(mine_choice(2, true, true, &s), 2);
        let none = PvpDefenseSettings {
            flee_mine: crate::api::FleeMine::None,
            ..PvpDefenseSettings::default()
        };
        assert_eq!(mine_choice(4, true, true, &none), 0);
        let off = PvpDefenseSettings {
            use_mines: false,
            ..PvpDefenseSettings::default()
        };
        assert_eq!(mine_choice(4, false, true, &off), 0);
    }

    #[test]
    fn the_stance_gate_needs_two_decisions_and_holds_a_run() {
        let mut g = StanceGate::default();
        assert_eq!(g.apply(0, 0, FLEE_MIN, false), 0);
        assert_eq!(g.apply(2, 500, FLEE_MIN, false), 2, "same family: at once");
        assert_eq!(g.apply(4, 1000, FLEE_MIN, false), 2, "one run decision");
        assert_eq!(g.apply(4, 1500, FLEE_MIN, false), 4, "two in a row");
        assert_eq!(g.apply(0, 2000, FLEE_MIN, false), 4);
        assert_eq!(g.apply(0, 2500, FLEE_MIN, false), 4, "a run lasts 3 s");
        assert_eq!(g.apply(0, 4500, FLEE_MIN, false), 0);
        assert_eq!(g.apply(5, 5000, FLEE_MIN, false), 0);
        assert_eq!(g.apply(5, 5500, FLEE_MIN, false), 5);
        assert_eq!(
            g.apply(1, 6000, FLEE_MIN, true),
            1,
            "finishing off ends a run"
        );
        g.apply(4, 6500, FLEE_MIN, false);
        g.apply(4, 7000, FLEE_MIN, false);
        g.flee_ended();
        assert_eq!(
            g.apply(0, 7500, FLEE_MIN, false),
            0,
            "after a flee: at once"
        );
    }

    #[test]
    fn abilities_by_role() {
        let find = |id: &str| ABILITIES.iter().find(|s| s.id == id).copied().unwrap();
        let spectrum = &find("ability_spectrum");
        let fortify = ABILITIES[0];
        let travel = ABILITIES[2];
        let venom = &find("ability_venom");
        let own = |s: &Spec| Ability {
            id: s.id.to_owned(),
            spec: *s,
        };
        let mut s = Situation {
            hp: 0.5,
            hit: true,
            hostile_dist: f64::MAX,
            target_dist: f64::MAX,
            ..Situation::default()
        };
        assert!(ability_reason(spectrum, &s).is_some());
        assert!(ability_reason(&travel, &s).is_none(), "escape only fleeing");
        assert!(ability_reason(venom, &s).is_none(), "nothing locked");
        s.target_locked = true;
        s.target_dist = 500.0;
        assert!(ability_reason(venom, &s).is_some());
        // Defence before offence, whatever the order.
        let pick = pick_ability(&[own(venom), own(spectrum)], &s, |_| true).unwrap();
        assert_eq!(pick.id, "ability_spectrum");
        s.fleeing = true;
        s.hostile_dist = 0.0;
        assert!(
            ability_reason(&fortify, &s).is_none(),
            "no rooting while fleeing"
        );
        assert!(ability_reason(&travel, &s).is_some());
        let hull = [own(&fortify), own(&travel), own(venom)];
        assert_eq!(hull_classes(&hull), [true, true, true, false]);
        assert_eq!(
            hull_classes(&[own(&ABILITIES[5])]),
            [false, true, false, false]
        );
    }
}
