//! The neural defender's observation: 232 numbers from a [`Picture`] of the fight (the hero,
//! its items and place, up to five enemies nearest first, the defense style, the special rockets
//! ready) and a [`Tracker`] of what came before (damage rates, enemies' reaction times and
//! aggression, the last stance). Missing values are
//! NaN (the network reads them as the mean), infinite ones 0; the network clips the rest.
//!
//! Also the masks the picture puts on the heads: no logout, no running away from nobody, no
//! item that isn't there or ready.

use std::collections::BTreeMap;

use super::neural::{HEADS, ITEM, OUT, STANCE, offset};
use crate::api::DefenseStyle;

pub const DIM: usize = 232;
/// Enemies described, nearest first.
pub const MAX_ENEMIES: usize = 5;
/// An enemy within this is "in lock range" for its reaction time.
pub const LOCK_RANGE: f64 = 1000.0;
/// A portal this near: in its radius.
pub const PORTAL_RADIUS: f64 = 500.0;
/// Enemies this near count for presence and aggression.
const PRESENT_RANGE: f64 = 2000.0;

/// The features before the enemies, in order.
pub const GLOBAL: [&str; 95] = [
    "hp_pct",
    "shield_pct",
    "other_cfg_shield_pct",
    "cfg_is_2",
    "ln_max_hp",
    "ln_max_shield",
    "ln_other_cfg_shield",
    "speed",
    "speed_cfg1",
    "speed_cfg2",
    "ln_volley_cfg1",
    "ln_volley_cfg2",
    "absorption",
    "slowed",
    "frozen",
    "snared",
    "untargetable",
    "ish_active",
    "cloaked",
    "leech_on",
    "has_ish",
    "ish_cd",
    "emp_cd",
    "has_smb",
    "smb_cd",
    "mine_cd",
    "has_cloak",
    "has_hp_link",
    "hp_link_cd",
    "ability_ready",
    "mobility_ready",
    "cfg_switch_cd",
    "rsb_cd",
    "hull_offense_ability",
    "hull_defense_ability",
    "hull_mobility_ability",
    "hull_support_ability",
    "hull_pen",
    "premium",
    "since_hit",
    "since_fired",
    "fight_time",
    "in_rate",
    "taken_frac",
    "die_s",
    "map_home",
    "map_enemy",
    "map_farm",
    "map_battle",
    "flee_dx",
    "flee_dy",
    "flee_dist",
    "flee_to_base",
    "portal_dist",
    "in_portal_radius",
    "jump_allowed_now",
    "jump_charge",
    "logout_progress",
    "in_safe_zone",
    "follows",
    "hostile_gates",
    "map_edge",
    "state_defending",
    "state_fleeing",
    "state_safety",
    "prev_fight_orbit",
    "prev_kite_450",
    "prev_kite_650",
    "prev_kite_800",
    "prev_run_portal",
    "prev_run_away",
    "prev_logout",
    "mates",
    "mate_dist",
    "mate_hp",
    "attackers",
    "attackers_seen",
    "attackers_600",
    "attackers_1500",
    "locked_on_us",
    "reaction_known",
    "reaction_min",
    "reaction_mean",
    "bot_like_reaction",
    "aggression",
    "focus_on_us",
    "slowed_seen",
    "any_disruptor",
    "any_cloaked",
    "own_company_attackers",
    "fastest_speed_ratio",
    "enemy_pool_ratio",
    "min_enemy_hp",
    "out_rate",
    "kill_s",
];

/// Each enemy's features (after `e<n>_`).
pub const ENEMY: [&str; 26] = [
    "present",
    "dx",
    "dy",
    "dist",
    "closing",
    "hp_pct",
    "shield_pct",
    "ln_hp_vs_mine",
    "ln_shield_vs_mine",
    "speed",
    "speed_ratio",
    "locks_us",
    "fires_us",
    "threat",
    "cloaked",
    "disruptor",
    "redirecting",
    "own_company",
    "legit_target",
    "is_our_target",
    "ish_active",
    "reaction_known",
    "reaction",
    "aggression",
    "offense_ability",
    "mobility_ability",
];

/// The features after the enemies, in order: the defense style, then each special rocket the
/// item head can fire (R-IC3, K-300M, SP-100X, SR-5) ready.
pub const TAIL: [&str; 7] = [
    "style_mixed",
    "style_flee",
    "style_fight",
    "rocket_ric3_ready",
    "rocket_k300m_ready",
    "rocket_sp100x_ready",
    "rocket_sr5_ready",
];

/// Feature `i`'s name, as the meta file lists them.
pub fn feature(i: usize) -> String {
    let enemies = GLOBAL.len() + MAX_ENEMIES * ENEMY.len();
    match i.checked_sub(GLOBAL.len()) {
        None => GLOBAL[i].to_owned(),
        Some(_) if i >= enemies => TAIL[i - enemies].to_owned(),
        Some(e) => format!("e{}_{}", e / ENEMY.len(), ENEMY[e % ENEMY.len()]),
    }
}

/// A map's kind, by its name and the hero's company: our company's (home), another company's
/// (enemy), x-5 and the Black Light maps (farm), the rest (battle: x-4, galaxy gates…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    Home,
    Enemy,
    Farm,
    Battle,
}

impl MapKind {
    pub fn of(name: Option<&str>, faction: i32) -> Self {
        let Some(name) = name else {
            return Self::Battle;
        };
        let (prefix, suffix) = name.split_once('-').unwrap_or(("0", name));
        let company: i32 = match prefix {
            "1" | "2" | "3" => prefix.parse().unwrap_or(0),
            _ => 0,
        };
        if company == 0 {
            return if name.starts_with("5-") {
                Self::Farm
            } else {
                Self::Battle
            };
        }
        if suffix == "BL" {
            Self::Farm
        } else if company == faction {
            Self::Home
        } else {
            Self::Enemy
        }
    }
}

/// What the defender is doing: fighting, fleeing, or fled clear of the chaser (safety).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Defending,
    Fleeing,
    Safety,
}

/// An enemy as the observation sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Enemy {
    pub id: i32,
    pub dx: f64,
    pub dy: f64,
    pub dist: f64,
    pub hp_pct: f64,
    pub shield_pct: f64,
    pub hp: f64,
    pub shield: f64,
    pub max_hp: f64,
    pub max_shield: f64,
    pub speed: f64,
    /// Its hits on us, decayed over 5 s.
    pub threat: f64,
    pub locks_us: bool,
    pub fires_us: bool,
    pub cloaked: bool,
    pub disruptor: bool,
    pub redirecting: bool,
    pub own_company: bool,
    /// Not ignored by anti-push, and not our company unless it attacked us.
    pub legit: bool,
    pub is_our_target: bool,
    pub ish: bool,
    pub offense_ability: f64,
    pub mobility_ability: f64,
}

impl Default for Enemy {
    fn default() -> Self {
        Self {
            id: 0,
            dx: 0.0,
            dy: 0.0,
            dist: 0.0,
            hp_pct: 0.0,
            shield_pct: 0.0,
            hp: 0.0,
            shield: 0.0,
            max_hp: 0.0,
            max_shield: 0.0,
            speed: 0.0,
            threat: 0.0,
            locks_us: false,
            fires_us: false,
            cloaked: false,
            disruptor: false,
            redirecting: false,
            own_company: false,
            legit: false,
            is_our_target: false,
            ish: false,
            offense_ability: f64::NAN,
            mobility_ability: f64::NAN,
        }
    }
}

/// The fight now, as the observation sees it. Times in seconds; NaN: not known.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub t: f64,
    pub hp_pct: f64,
    pub shield_pct: f64,
    pub hp: f64,
    pub shield: f64,
    pub max_hp: f64,
    pub max_shield: f64,
    /// In config 2.
    pub cfg2: bool,
    pub speed: f64,
    pub frozen: bool,
    pub snared: bool,
    pub untargetable: bool,
    pub ish_active: bool,
    pub cloaked: bool,
    pub leech_on: bool,
    pub has_ish: bool,
    pub has_smb: bool,
    pub has_cloak: bool,
    pub has_hp_link: bool,
    pub premium: bool,
    pub has_emp: bool,
    pub has_slow_mine: bool,
    pub has_damage_mine: bool,
    /// Seconds to wait before each can be used again.
    pub ish_cd: f64,
    pub emp_cd: f64,
    pub smb_cd: f64,
    pub mine_cd: f64,
    pub hp_link_cd: f64,
    pub cfg_switch_cd: f64,
    pub rsb_cd: f64,
    pub ability_ready: bool,
    pub mobility_ready: bool,
    /// The hull's abilities by class.
    pub hull_offense: bool,
    pub hull_defense: bool,
    pub hull_mobility: bool,
    pub hull_support: bool,
    /// Damage taken from and dealt to players since the fight began.
    pub taken: f64,
    pub dealt: f64,
    pub map_kind: MapKind,
    pub flee_to_base: bool,
    pub in_safe_zone: bool,
    /// The jump under way's share done (0 to 1).
    pub jump_charge: f64,
    pub logout_progress: f64,
    /// Maps an attacker followed us to.
    pub follows: u32,
    /// Maps we fled with attackers on our heels.
    pub hostile_gates: u32,
    pub state: State,
    pub mates: u32,
    pub mate_hp: f64,
    pub other_cfg_shield_pct: f64,
    pub other_max_shield: f64,
    pub base_speed: f64,
    pub speed_cfg1: f64,
    pub speed_cfg2: f64,
    pub volley_cfg1: f64,
    pub volley_cfg2: f64,
    pub absorption: f64,
    pub hull_pen: f64,
    /// When we were last hit by, and last hit, a player.
    pub last_hit: f64,
    pub last_dealt: f64,
    /// Toward where a flee would go (a portal or the base).
    pub flee_dx: f64,
    pub flee_dy: f64,
    pub flee_dist: f64,
    pub portal_dist: f64,
    /// The distance to the map's nearest edge.
    pub map_edge: f64,
    pub jump_allowed: bool,
    pub mate_dist: f64,
    /// The attackers, nearest first.
    pub enemies: Vec<Enemy>,
    /// The defense style the page sets.
    pub style: DefenseStyle,
    /// R-IC3, K-300M, SP-100X and SR-5: allowed, owned, ready and the attacker within its reach.
    pub rocket_ready: [bool; 4],
}

impl Default for Picture {
    fn default() -> Self {
        let na = f64::NAN;
        Self {
            t: 0.0,
            hp_pct: 0.0,
            shield_pct: 0.0,
            hp: 0.0,
            shield: 0.0,
            max_hp: 0.0,
            max_shield: 0.0,
            cfg2: false,
            speed: 0.0,
            frozen: false,
            snared: false,
            untargetable: false,
            ish_active: false,
            cloaked: false,
            leech_on: false,
            has_ish: false,
            has_smb: false,
            has_cloak: false,
            has_hp_link: false,
            premium: false,
            has_emp: false,
            has_slow_mine: false,
            has_damage_mine: false,
            ish_cd: 0.0,
            emp_cd: 0.0,
            smb_cd: 0.0,
            mine_cd: 0.0,
            hp_link_cd: 0.0,
            cfg_switch_cd: 0.0,
            rsb_cd: 0.0,
            ability_ready: false,
            mobility_ready: false,
            hull_offense: false,
            hull_defense: false,
            hull_mobility: false,
            hull_support: false,
            taken: 0.0,
            dealt: 0.0,
            map_kind: MapKind::Home,
            flee_to_base: false,
            in_safe_zone: false,
            jump_charge: 0.0,
            logout_progress: 0.0,
            follows: 0,
            hostile_gates: 0,
            state: State::Defending,
            mates: 0,
            mate_hp: 0.0,
            other_cfg_shield_pct: na,
            other_max_shield: na,
            base_speed: na,
            speed_cfg1: na,
            speed_cfg2: na,
            volley_cfg1: na,
            volley_cfg2: na,
            absorption: na,
            hull_pen: na,
            last_hit: na,
            last_dealt: na,
            flee_dx: na,
            flee_dy: na,
            flee_dist: na,
            portal_dist: na,
            map_edge: na,
            jump_allowed: true,
            mate_dist: na,
            enemies: Vec::new(),
            style: DefenseStyle::Mixed,
            rocket_ready: [false; 4],
        }
    }
}

/// What the observation remembers between decisions.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    prev_taken: f64,
    prev_dealt: f64,
    /// Damage per second taken and dealt, smoothed.
    pub in_rate: f64,
    pub out_rate: f64,
    pub max_seen: usize,
    pub snared_seen: bool,
    pub prev_stance: usize,
    pub last_t: f64,
    pub fight_start: f64,
    /// Each enemy's distance at the last decision.
    pub prev_dist: BTreeMap<i32, f64>,
    /// When each enemy first came within lock range, and first locked us.
    pub in_range_at: BTreeMap<i32, f64>,
    pub locked_at: BTreeMap<i32, f64>,
    /// Seconds each enemy was within 2000, and firing at us.
    pub present_s: BTreeMap<i32, f64>,
    pub firing_s: BTreeMap<i32, f64>,
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            prev_taken: 0.0,
            prev_dealt: 0.0,
            in_rate: 0.0,
            out_rate: 0.0,
            max_seen: 0,
            snared_seen: false,
            prev_stance: 0,
            last_t: f64::NAN,
            fight_start: f64::NAN,
            prev_dist: BTreeMap::new(),
            in_range_at: BTreeMap::new(),
            locked_at: BTreeMap::new(),
            present_s: BTreeMap::new(),
            firing_s: BTreeMap::new(),
        }
    }
}

impl Tracker {
    /// Every tick: when each enemy first came within lock range, and first locked us.
    pub fn watch(&mut self, t: f64, enemies: &[Enemy]) {
        for e in enemies {
            if e.dist <= LOCK_RANGE {
                self.in_range_at.entry(e.id).or_insert(t);
            }
            if e.locks_us {
                self.locked_at.entry(e.id).or_insert(t);
            }
        }
    }

    /// Before a decision: the damage rates (smoothed over about 2 s), and the enemies' time
    /// near and firing.
    pub fn update(&mut self, p: &Picture) {
        let t = p.t;
        let mut dt = if self.last_t.is_nan() {
            0.0
        } else {
            t - self.last_t
        }
        .max(1e-6);
        if self.fight_start.is_nan() {
            self.fight_start = t;
            self.prev_taken = p.taken;
            self.prev_dealt = p.dealt;
            if self.last_t.is_nan() {
                dt = 1e-6;
            }
        }
        let k = (dt / 2.0).min(1.0);
        self.in_rate += k * ((p.taken - self.prev_taken) / dt - self.in_rate);
        self.out_rate += k * ((p.dealt - self.prev_dealt) / dt - self.out_rate);
        self.prev_taken = p.taken;
        self.prev_dealt = p.dealt;
        if p.snared {
            self.snared_seen = true;
        }
        for e in p.enemies.iter().filter(|e| e.dist <= PRESENT_RANGE) {
            *self.present_s.entry(e.id).or_default() += dt;
            if e.fires_us {
                *self.firing_s.entry(e.id).or_default() += dt;
            }
        }
        self.max_seen = self.max_seen.max(p.enemies.len());
    }

    /// After a decision: the distances, its time, the stance taken.
    pub fn after(&mut self, p: &Picture, stance: usize) {
        for e in &p.enemies {
            self.prev_dist.insert(e.id, e.dist);
        }
        self.last_t = p.t;
        self.prev_stance = stance;
    }

    /// The share of its time near that the enemy fired at us (after a second near).
    pub fn aggression(&self, id: i32) -> f64 {
        let present = self.present_s.get(&id).copied().unwrap_or(0.0);
        if present > 1.0 {
            self.firing_s.get(&id).copied().unwrap_or(0.0) / present
        } else {
            0.0
        }
    }

    /// Seconds from the enemy coming within lock range to locking us, when both were seen.
    pub fn reaction(&self, id: i32) -> Option<f64> {
        let near = self.in_range_at.get(&id)?;
        let locked = self.locked_at.get(&id)?;
        Some((locked - near).max(0.0))
    }
}

/// `Math.max`/`min` on doubles: NaN if either is.
fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `v` within `lo..=hi`; NaN stays NaN, an infinity becomes `hi`.
pub fn clip(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_nan() {
        v
    } else if v.is_infinite() {
        hi
    } else {
        jmax(lo, jmin(hi, v))
    }
}

/// A share within 0 and 1; 0 of nothing.
pub fn frac(v: f64, of: f64) -> f64 {
    if of > 0.0 {
        clip(v / of, 0.0, 1.0)
    } else {
        0.0
    }
}

fn ln14(v: f64) -> f64 {
    (1.0 + v.max(0.0)).ln() / 14.0
}

/// A cooldown as a share of its usual length.
fn cd(v: f64, of: f64) -> f64 {
    clip(v / of, 0.0, 1.0)
}

fn flag(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// The observation being written, name by name.
struct Out {
    v: [f32; DIM],
    n: usize,
    pre: String,
}

impl Out {
    fn put(&mut self, name: &str, v: f64) {
        debug_assert_eq!(format!("{}{name}", self.pre), feature(self.n));
        self.v[self.n] = if v.is_nan() {
            f32::NAN
        } else if v.is_infinite() {
            0.0
        } else {
            v as f32
        };
        self.n += 1;
    }

    fn b(&mut self, name: &str, v: bool) {
        self.put(name, flag(v));
    }
}

/// The observation for a picture.
pub fn build(p: &Picture, tr: &Tracker) -> [f32; DIM] {
    let mut o = Out {
        v: [0.0; DIM],
        n: 0,
        pre: String::new(),
    };
    let t = p.t;
    let pool = (p.max_hp + p.max_shield).max(1.0);
    let speed = p.speed;
    let ln_known = |v: f64| if v.is_nan() { f64::NAN } else { ln14(v) };
    let since = |at: f64| {
        if at.is_nan() {
            1.0
        } else {
            clip((t - at) / 15.0, 0.0, 1.0)
        }
    };
    o.put("hp_pct", clip(p.hp_pct, 0.0, 1.0));
    o.put("shield_pct", clip(p.shield_pct, 0.0, 1.0));
    o.put("other_cfg_shield_pct", p.other_cfg_shield_pct);
    o.b("cfg_is_2", p.cfg2);
    o.put("ln_max_hp", ln14(p.max_hp));
    o.put("ln_max_shield", ln14(p.max_shield));
    o.put("ln_other_cfg_shield", ln_known(p.other_max_shield));
    o.put("speed", speed / 600.0);
    o.put("speed_cfg1", p.speed_cfg1 / 600.0);
    o.put("speed_cfg2", p.speed_cfg2 / 600.0);
    o.put("ln_volley_cfg1", ln_known(p.volley_cfg1));
    o.put("ln_volley_cfg2", ln_known(p.volley_cfg2));
    o.put("absorption", p.absorption);
    let slowed = if p.base_speed.is_nan() {
        f64::NAN
    } else {
        clip(1.0 - speed / p.base_speed.max(1.0), 0.0, 1.0)
    };
    o.put("slowed", slowed);
    o.b("frozen", p.frozen);
    o.b("snared", p.snared);
    o.b("untargetable", p.untargetable);
    o.b("ish_active", p.ish_active);
    o.b("cloaked", p.cloaked);
    o.b("leech_on", p.leech_on);
    o.b("has_ish", p.has_ish);
    o.put("ish_cd", cd(p.ish_cd, 30.0));
    o.put("emp_cd", cd(p.emp_cd, 35.0));
    o.b("has_smb", p.has_smb);
    o.put("smb_cd", cd(p.smb_cd, 30.0));
    o.put("mine_cd", cd(p.mine_cd, 30.0));
    o.b("has_cloak", p.has_cloak);
    o.b("has_hp_link", p.has_hp_link);
    o.put("hp_link_cd", cd(p.hp_link_cd, 60.0));
    o.b("ability_ready", p.ability_ready);
    o.b("mobility_ready", p.mobility_ready);
    o.put("cfg_switch_cd", cd(p.cfg_switch_cd, 5.0));
    o.put("rsb_cd", cd(p.rsb_cd, 3.0));
    o.b("hull_offense_ability", p.hull_offense);
    o.b("hull_defense_ability", p.hull_defense);
    o.b("hull_mobility_ability", p.hull_mobility);
    o.b("hull_support_ability", p.hull_support);
    o.put("hull_pen", p.hull_pen);
    o.b("premium", p.premium);
    o.put("since_hit", since(p.last_hit));
    o.put("since_fired", since(p.last_dealt));
    let start = if tr.fight_start.is_nan() {
        t
    } else {
        tr.fight_start
    };
    o.put("fight_time", clip((t - start) / 60.0, 0.0, 3.0));
    o.put("in_rate", clip(tr.in_rate / pool * 10.0, 0.0, 5.0));
    o.put("taken_frac", clip(p.taken / pool, 0.0, 5.0));
    o.put(
        "die_s",
        clip((p.hp + p.shield) / tr.in_rate.max(1.0) / 30.0, 0.0, 2.0),
    );
    let kinds = [
        ("map_home", MapKind::Home),
        ("map_enemy", MapKind::Enemy),
        ("map_farm", MapKind::Farm),
        ("map_battle", MapKind::Battle),
    ];
    for (name, kind) in kinds {
        o.b(name, p.map_kind == kind);
    }
    o.put("flee_dx", p.flee_dx / 5000.0);
    o.put("flee_dy", p.flee_dy / 5000.0);
    o.put("flee_dist", clip(p.flee_dist / 5000.0, 0.0, 4.0));
    o.b("flee_to_base", p.flee_to_base);
    o.put("portal_dist", clip(p.portal_dist / 5000.0, 0.0, 4.0));
    o.b("in_portal_radius", p.portal_dist <= PORTAL_RADIUS);
    o.b("jump_allowed_now", p.jump_allowed);
    o.put("jump_charge", clip(p.jump_charge, 0.0, 1.0));
    o.put("logout_progress", clip(p.logout_progress, 0.0, 1.0));
    o.b("in_safe_zone", p.in_safe_zone);
    o.put("follows", clip(f64::from(p.follows) / 3.0, 0.0, 2.0));
    o.put(
        "hostile_gates",
        clip(f64::from(p.hostile_gates) / 3.0, 0.0, 2.0),
    );
    o.put("map_edge", clip(p.map_edge / 2000.0, 0.0, 1.0));
    let states = [
        ("state_defending", State::Defending),
        ("state_fleeing", State::Fleeing),
        ("state_safety", State::Safety),
    ];
    for (name, state) in states {
        o.b(name, p.state == state);
    }
    for (i, stance) in super::neural::CHOICES[STANCE].iter().enumerate() {
        o.b(&format!("prev_{stance}"), tr.prev_stance == i);
    }
    o.put("mates", f64::from(p.mates) / 2.0);
    let mate_dist = if p.mate_dist.is_nan() {
        1.0
    } else {
        clip(p.mate_dist / 2000.0, 0.0, 1.0)
    };
    o.put("mate_dist", mate_dist);
    o.put(
        "mate_hp",
        if p.mate_dist.is_nan() { 0.0 } else { p.mate_hp },
    );
    let es = &p.enemies;
    let n = es.len() as f64;
    let count = |f: &dyn Fn(&Enemy) -> bool| es.iter().filter(|e| f(e)).count() as f64;
    o.put("attackers", n / 5.0);
    o.put("attackers_seen", tr.max_seen as f64 / 5.0);
    o.put("attackers_600", count(&|e| e.dist <= 600.0) / 5.0);
    o.put("attackers_1500", count(&|e| e.dist <= 1500.0) / 5.0);
    o.put("locked_on_us", count(&|e| e.locks_us) / 5.0);
    let reactions: Vec<f64> = (tr.in_range_at.keys())
        .filter_map(|&id| tr.reaction(id))
        .collect();
    o.put("reaction_known", reactions.len() as f64 / 5.0);
    o.put(
        "reaction_min",
        reactions.iter().copied().fold(2.0, jmin) / 2.0,
    );
    let mean = if reactions.is_empty() {
        1.0
    } else {
        clip(
            reactions.iter().sum::<f64>() / reactions.len() as f64 / 2.0,
            0.0,
            1.0,
        )
    };
    o.put("reaction_mean", mean);
    o.b("bot_like_reaction", reactions.iter().any(|&r| r < 0.25));
    let aggression: Vec<f64> = (es.iter())
        .filter(|e| tr.present_s.get(&e.id).copied().unwrap_or(0.0) > 1.0)
        .map(|e| tr.aggression(e.id))
        .collect();
    let aggression_mean = if aggression.is_empty() {
        0.0
    } else {
        aggression.iter().sum::<f64>() / aggression.len() as f64
    };
    o.put("aggression", aggression_mean);
    o.put(
        "focus_on_us",
        if es.is_empty() {
            0.0
        } else {
            count(&|e| e.locks_us) / n
        },
    );
    o.b("slowed_seen", tr.snared_seen);
    o.b("any_disruptor", es.iter().any(|e| e.disruptor));
    o.b("any_cloaked", es.iter().any(|e| e.cloaked));
    o.put("own_company_attackers", count(&|e| e.own_company) / 5.0);
    let fastest = es.iter().map(|e| e.speed).fold(0.0, jmax);
    o.put(
        "fastest_speed_ratio",
        clip(fastest / speed.max(50.0), 0.0, 3.0),
    );
    let enemy_pool: f64 = es.iter().map(|e| e.hp + e.shield).sum();
    o.put(
        "enemy_pool_ratio",
        clip(enemy_pool / (p.hp + p.shield).max(1.0) / 5.0, 0.0, 4.0),
    );
    o.put("min_enemy_hp", es.iter().map(|e| e.hp_pct).fold(1.0, jmin));
    o.put(
        "out_rate",
        clip(tr.out_rate / enemy_pool.max(1.0) * 10.0, 0.0, 5.0),
    );
    let weakest = (es.iter().map(|e| e.hp + e.shield)).fold(f64::INFINITY, jmin);
    o.put(
        "kill_s",
        clip(weakest / tr.out_rate.max(1.0) / 30.0, 0.0, 2.0),
    );
    let dt = if tr.last_t.is_nan() {
        0.0
    } else {
        t - tr.last_t
    }
    .max(0.1);
    for i in 0..MAX_ENEMIES {
        o.pre = format!("e{i}_");
        let Some(e) = es.get(i) else {
            for name in ENEMY {
                o.put(name, 0.0);
            }
            continue;
        };
        let closing = tr
            .prev_dist
            .get(&e.id)
            .map_or(0.0, |was| clip((was - e.dist) / dt / 600.0, -2.0, 2.0));
        let reaction = tr.reaction(e.id);
        let values = [
            1.0,
            e.dx / 2000.0,
            e.dy / 2000.0,
            clip(e.dist / 2000.0, 0.0, 3.0),
            closing,
            e.hp_pct,
            e.shield_pct,
            clip((e.max_hp / p.max_hp.max(1.0)).ln(), -2.0, 2.0),
            clip(
                ((1.0 + e.max_shield) / (1.0 + p.max_shield)).ln(),
                -3.0,
                3.0,
            ),
            e.speed / 600.0,
            clip(e.speed / speed.max(50.0), 0.0, 3.0),
            flag(e.locks_us),
            flag(e.fires_us),
            clip(e.threat / pool * 5.0, 0.0, 3.0),
            flag(e.cloaked),
            flag(e.disruptor),
            flag(e.redirecting),
            flag(e.own_company),
            flag(e.legit),
            flag(e.is_our_target),
            flag(e.ish),
            flag(reaction.is_some()),
            reaction.map_or(1.0, |r| clip(r / 2.0, 0.0, 1.0)),
            tr.aggression(e.id),
            e.offense_ability,
            e.mobility_ability,
        ];
        for (name, v) in ENEMY.into_iter().zip(values) {
            o.put(name, v);
        }
    }
    o.pre = String::new();
    o.b("style_mixed", p.style == DefenseStyle::Mixed);
    o.b("style_flee", p.style == DefenseStyle::Flee);
    o.b("style_fight", p.style == DefenseStyle::Fight);
    for (name, ready) in ["ric3", "k300m", "sp100x", "sr5"]
        .iter()
        .zip(p.rocket_ready)
    {
        o.b(&format!("rocket_{name}_ready"), ready);
    }
    assert_eq!(o.n, DIM, "observation has {} features, want {DIM}", o.n);
    o.v
}

/// The picture's masks on the heads: logout never, running away only from someone; items only
/// when owned and ready (a cloak when not cloaked, Energy Leech when off, a special rocket when
/// ready for the attacker).
pub fn mask(p: &Picture) -> [bool; OUT] {
    let mut m = [true; OUT];
    let stance = offset(STANCE);
    m[stance + 6] = false;
    m[stance + 5] = !p.enemies.is_empty();
    let ready = |has: bool, cd: f64| has && cd <= 0.0;
    let items = [
        true,
        ready(p.has_ish, p.ish_cd),
        ready(p.has_emp, p.emp_cd),
        ready(p.has_smb, p.smb_cd),
        ready(p.has_slow_mine, p.mine_cd),
        ready(p.has_damage_mine, p.mine_cd),
        p.has_cloak && !p.cloaked,
        !p.leech_on,
        p.ability_ready,
        p.mobility_ready,
        ready(p.has_hp_link, p.hp_link_cd),
        p.rocket_ready[0],
        p.rocket_ready[1],
        p.rocket_ready[2],
        p.rocket_ready[3],
    ];
    debug_assert_eq!(items.len(), HEADS[ITEM]);
    m[offset(ITEM)..offset(ITEM) + items.len()].copy_from_slice(&items);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(o: &[f32; DIM], name: &str) -> f32 {
        o[(0..DIM).position(|i| feature(i) == name).unwrap()]
    }

    #[test]
    fn names_the_232_features_in_the_meta_files_order() {
        assert_eq!(GLOBAL.len() + MAX_ENEMIES * ENEMY.len() + TAIL.len(), DIM);
        assert_eq!(feature(0), "hp_pct");
        assert_eq!(feature(95), "e0_present");
        assert_eq!(feature(224), "e4_mobility_ability");
        assert_eq!(feature(225), "style_mixed");
        assert_eq!(feature(231), "rocket_sr5_ready");
        // Every name the builder writes is checked against these as it goes (debug builds).
        build(&Picture::default(), &Tracker::default());
    }

    #[test]
    fn map_kinds() {
        assert_eq!(MapKind::of(Some("1-3"), 1), MapKind::Home);
        assert_eq!(MapKind::of(Some("1-8"), 1), MapKind::Home);
        assert_eq!(MapKind::of(Some("2-3"), 1), MapKind::Enemy);
        assert_eq!(MapKind::of(Some("1-BL"), 1), MapKind::Farm);
        assert_eq!(MapKind::of(Some("5-2"), 1), MapKind::Farm);
        assert_eq!(MapKind::of(Some("4-4"), 1), MapKind::Battle);
        assert_eq!(MapKind::of(Some("GG α"), 1), MapKind::Battle);
        assert_eq!(MapKind::of(None, 1), MapKind::Battle);
    }

    /// The hero at 60% HP and 50% shield in config 2 on 1-3, an enemy 800 away that locked us a
    /// second after coming in range, closing at 300 u/s.
    fn fight() -> (Picture, Tracker) {
        let enemy = Enemy {
            id: 7,
            dx: 800.0,
            dy: 0.0,
            dist: 800.0,
            hp_pct: 0.5,
            shield_pct: 0.25,
            hp: 100_000.0,
            shield: 50_000.0,
            max_hp: 200_000.0,
            max_shield: 200_000.0,
            speed: 450.0,
            threat: 30_000.0,
            locks_us: true,
            fires_us: true,
            legit: true,
            ..Enemy::default()
        };
        let p = Picture {
            t: 100.0,
            hp_pct: 0.6,
            shield_pct: 0.5,
            hp: 120_000.0,
            shield: 100_000.0,
            max_hp: 200_000.0,
            max_shield: 200_000.0,
            cfg2: true,
            speed: 300.0,
            base_speed: 400.0,
            volley_cfg2: 10_000.0,
            taken: 80_000.0,
            dealt: 40_000.0,
            map_kind: MapKind::Home,
            portal_dist: 400.0,
            last_hit: 99.0,
            enemies: vec![enemy],
            ..Picture::default()
        };
        let mut tr = Tracker::default();
        tr.watch(
            95.0,
            &[Enemy {
                locks_us: false,
                ..p.enemies[0].clone()
            }],
        );
        tr.watch(96.0, &p.enemies);
        tr.update(&Picture {
            t: 99.5,
            taken: 70_000.0,
            dealt: 35_000.0,
            enemies: vec![Enemy {
                dist: 950.0,
                ..p.enemies[0].clone()
            }],
            ..p.clone()
        });
        tr.after(
            &Picture {
                t: 99.5,
                enemies: vec![Enemy {
                    dist: 950.0,
                    ..p.enemies[0].clone()
                }],
                ..p.clone()
            },
            2,
        );
        tr.update(&p);
        (p, tr)
    }

    #[test]
    fn a_fight_reads_as_the_reference_reads_it() {
        let (p, tr) = fight();
        let o = build(&p, &tr);
        assert_eq!(at(&o, "hp_pct"), 0.6);
        assert_eq!(at(&o, "cfg_is_2"), 1.0);
        assert_eq!(at(&o, "ln_max_hp"), ((200_001.0f64).ln() / 14.0) as f32);
        assert!(at(&o, "ln_volley_cfg1").is_nan());
        assert_eq!(at(&o, "ln_volley_cfg2"), ((10_001.0f64).ln() / 14.0) as f32);
        assert!(at(&o, "speed_cfg1").is_nan());
        assert_eq!(at(&o, "slowed"), 0.25);
        assert!(at(&o, "absorption").is_nan());
        assert_eq!(at(&o, "since_hit"), (1.0 / 15.0) as f32);
        assert_eq!(at(&o, "since_fired"), 1.0);
        assert_eq!(at(&o, "map_home"), 1.0);
        assert_eq!(at(&o, "in_portal_radius"), 1.0);
        assert_eq!(at(&o, "portal_dist"), (400.0 / 5000.0) as f32);
        assert!(at(&o, "flee_dx").is_nan());
        assert_eq!(at(&o, "prev_kite_650"), 1.0);
        assert_eq!(at(&o, "state_defending"), 1.0);
        assert_eq!(at(&o, "mate_dist"), 1.0);
        assert_eq!(at(&o, "attackers"), 0.2);
        assert_eq!(at(&o, "attackers_1500"), 0.2);
        assert_eq!(at(&o, "attackers_600"), 0.0);
        // Locked a second after coming within 1000: known, 0.5 of the 2 s scale.
        assert_eq!(at(&o, "reaction_known"), 0.2);
        assert_eq!(at(&o, "reaction_min"), 0.5);
        assert_eq!(at(&o, "reaction_mean"), 0.5);
        assert_eq!(at(&o, "bot_like_reaction"), 0.0);
        assert_eq!(at(&o, "focus_on_us"), 1.0);
        assert_eq!(at(&o, "fastest_speed_ratio"), 1.5);
        assert_eq!(at(&o, "min_enemy_hp"), 0.5);
        // The enemy: 150 closer in half a second.
        assert_eq!(at(&o, "e0_present"), 1.0);
        assert_eq!(at(&o, "e0_dist"), 0.4);
        assert_eq!(at(&o, "e0_closing"), 0.5);
        assert_eq!(at(&o, "e0_ln_hp_vs_mine"), 0.0);
        assert_eq!(at(&o, "e0_speed_ratio"), 1.5);
        assert_eq!(at(&o, "e0_threat"), 0.375);
        assert_eq!(at(&o, "e0_reaction"), 0.5);
        assert!(at(&o, "e0_offense_ability").is_nan());
        assert_eq!(at(&o, "e1_present"), 0.0);
        assert_eq!(at(&o, "e4_mobility_ability"), 0.0);
        assert_eq!(at(&o, "style_mixed"), 1.0);
        assert_eq!(at(&o, "style_fight"), 0.0);
        assert_eq!(at(&o, "rocket_ric3_ready"), 0.0);
        let o = build(
            &Picture {
                style: DefenseStyle::Fight,
                rocket_ready: [false, true, false, false],
                ..p
            },
            &tr,
        );
        assert_eq!(at(&o, "style_mixed"), 0.0);
        assert_eq!(at(&o, "style_fight"), 1.0);
        assert_eq!(at(&o, "rocket_k300m_ready"), 1.0);
    }

    #[test]
    fn rates_are_smoothed_from_the_damage_between_decisions() {
        let (p, tr) = fight();
        // First update: the fight begins (rates 0); second, 0.5 s later: 10k taken, 5k dealt,
        // a quarter of the way to 20k/s and 10k/s.
        assert_eq!(tr.fight_start, 99.5);
        assert!((tr.in_rate - 5000.0).abs() < 1e-6);
        assert!((tr.out_rate - 2500.0).abs() < 1e-6);
        let o = build(&p, &tr);
        assert_eq!(at(&o, "in_rate"), 0.125);
        assert_eq!(at(&o, "fight_time"), (0.5 / 60.0) as f32);
        // An enemy near for over a second, firing all along.
        let mut tr = tr;
        tr.update(&Picture {
            t: 101.0,
            ..p.clone()
        });
        assert!((tr.aggression(7) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn masks_what_cannot_be_done() {
        let (mut p, _) = fight();
        let m = mask(&p);
        assert!(!m[6], "logout");
        assert!(m[5], "run away from an enemy");
        assert!(m[offset(ITEM)], "no item");
        assert!(!m[offset(ITEM) + 1], "no ISH");
        assert!(m[offset(ITEM) + 7], "leech off");
        p.has_ish = true;
        p.ish_cd = 3.0;
        p.leech_on = true;
        p.enemies.clear();
        let m = mask(&p);
        assert!(!m[5], "nobody to run from");
        assert!(!m[offset(ITEM) + 1], "ISH cooling down");
        assert!(!m[offset(ITEM) + 7], "leech on");
        p.ish_cd = 0.0;
        p.has_hp_link = true;
        p.hp_link_cd = f64::NAN;
        let m = mask(&p);
        assert!(m[offset(ITEM) + 1]);
        assert!(!m[offset(ITEM) + 10], "HP-Link cooling down");
        assert!(!m[offset(ITEM) + 11], "no R-IC3 ready");
        p.rocket_ready[3] = true;
        assert!(mask(&p)[offset(ITEM) + 14], "SR-5 ready");
        assert!(m[OUT - 1], "the fire head is never masked");
    }
}
