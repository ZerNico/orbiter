//! PvP Defense: an enemy player opening fire on the hero (or hitting it) takes the module slot
//! ("Taking over the module slot to fight back"), at most once every 3 s. When attacked
//! decides: Flee runs at once, Fight fights and never runs, Mixed fights and runs at Flee below
//! HP, at Flee at this many attackers (players that hit or target us within 1500) unless clearly
//! winning the damage race, or once losing it (from 5 s on: the time to die over the time to
//! kill below 0.45). Finish off instead of fleeing keeps a Mixed fight on against one nearly dead
//! attacker while we're healthy.
//!
//! Fighting: the target by Target to shoot (re-picked every second; Scored by time to kill,
//! threat and distance), none running Disruptor's Redirect (Hold fire on a Disruptor redirect:
//! another attacker, or no fire until it ends); the fight config (the flee config at 14% HP, the
//! other one once ours is below 17% shield and the other's fuller), never into a config with
//! (almost) no shield but for a damage burst it would win; a formation raced each tick among
//! those owned (the time to kill against the time to die, from the last 30 s of damage), the
//! rules' pick until there is damage both ways; the ammo allowed: RSB, SAB or CBO while our
//! shield is low, IDB, RB-214, x4, the damage rocket and DCR-250 in turn, the best launcher and
//! particle slugs; its items and techs under their HP or distance; Fortify only with no enemy
//! within 700 and no mine within 400; the P.E.T. on Guard or HP-Link; zig-zagging 560 off the
//! attacker, or holding off it in DIAMOND.
//!
//! Fleeing (WHEEL, the flee config; an EMP and a cloak first, a mine behind it): through a portal
//! toward home (the base on our own X-1 and X-8), never back where attackers were left, flying on
//! past it while the jump charges; or straight away for up to 15 s. Over, or after the fight, it
//! holds still for Hold after a fight for with no hostile player within 3000 and HP (and shield)
//! back at half, then hands back; a hostile hitting it resumes the fight. An attacker that kills
//! the hero 3 times is ignored for 2 minutes (Use anti-push).
//!
//! With Who decides in a fight at Neural, the bundled neural defender takes these decisions
//! instead (`neural_play`).

mod formations;
mod neural;
mod neural_obs;
mod neural_play;
mod tactics;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::api::{
    ConfigGuard, DecisionMode, DefenseStyle, EscapeMethod, FleeMine, Formation, NpcFlag, NpcRow,
    Profile, PvpDefenseSettings, PvpTech, ShipEffect, ShipKind, ShipMode, TargetChoice, fraction,
};
use crate::game::atlas::Atlas;
use crate::game::behaviours::pet::gear;
use crate::game::behaviours::safety;
use crate::game::bot::Orders;
use crate::game::company;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::items::{EMP, ISH, LEECH, ORCUS, PLD8, RSB};
use crate::game::modules::npc_killer::{Fight, Host, row_for};
use crate::game::modules::{NpcKiller, npc_key};
use crate::game::pathfinder::obstacles;
use crate::game::rng::Rng;
use crate::game::world::{Hero, HeroHit, Ms, Ship, World, due, effect, secs};
use formations::{SWITCH_GAIN, choose};
use tactics::{
    Cand, Gate, HoldStep, Refusal, Scorer, Threat, finish_off, flee_reason, group, hold_step,
    pick_gate, prefer_base,
};

/// Between two activations.
const ACTIVATION_COOLDOWN: Ms = 3000;
/// The attacker lost this soon after the activation: waited for.
const GRACE: Ms = 3000;
/// No stand-down this soon after the activation, nor beyond the engage range.
const SETTLE: Ms = 5000;
/// Stand down after this many quiet counts, one a second.
const STAND_DOWN: u32 = 8;
const COUNT_GAP: Ms = 1000;
const MAX_ENGAGE_RANGE: f64 = 2000.0;
/// The attacker's HP fell this recently: our damage lands.
const LANDING: Ms = 1500;
/// Attackers counted for fleeing this near, for finishing off this near.
const ATTACKER_RANGE: f64 = 1500.0;
const FINISH_RANGE: f64 = 2000.0;
/// The target re-picked this often.
const RETARGET: Ms = 1000;
/// The damage race's window.
const RACE_WINDOW: Ms = 30_000;
/// The flee config below this HP.
const FLEE_MODE_HP: f64 = 0.14;
/// Items under these HP shares.
const ISH_HP: f64 = 0.65;
const LEECH_HP: f64 = 0.75;
const ORCUS_HP: f64 = 0.5;
const ABILITY_HP: f64 = 0.58;
const HP_LINK_HP: f64 = 0.75;
const REPAIR_BOT_HP: f64 = 0.5;
/// Shield Backup at this shield share or below.
const BACKUP_SHIELD: f64 = 0.15;
/// Between two items, two EMPs, two P.E.T. orders, two moves.
const ITEM_GAP: Ms = 600;
const EMP_GAP: Ms = 30_000;
const PET_GAP: Ms = 5000;
const MOVE_GAP: Ms = 500;
/// PLD-8 at most this often.
const PLD_GAP: Ms = 500;
/// DCR-250 and PLT-3030 swap this often.
const ROCKET_SWAP: Ms = 5000;
/// The hero's HP fell this recently: under fire.
const HURT: Ms = 3000;
/// The hero's shield fell this recently.
const SHIELD_FALLING: Ms = 2000;
const ISH_RANGE: f64 = 800.0;
const EMP_RANGE: f64 = 700.0;
const SMB_RANGE: f64 = 400.0;
/// Chain Impulse, the blob, K-300M and SP-100X within the lasers' range; SR-5 this near against
/// a target with 30% shield while ours is below 70%; R-IC3 this near on a runner or a target at
/// Finish off's 35% HP.
const LASER_RANGE: f64 = 600.0;
const SR5_RANGE: f64 = 525.0;
const SR5_ENEMY_SHIELD: f64 = 0.3;
const SR5_OWN_SHIELD: f64 = 0.7;
const RIC_RANGE: f64 = 800.0;
const RIC_ENEMY_HP: f64 = 0.35;
/// A target 20 farther than last tick and beyond this runs.
const RUNNER: f64 = 550.0;
/// Speed Burst and Burning Trail with a chaser this near.
const CHASER_RANGE: f64 = 700.0;
/// The Anti-mine Transmitter with an enemy damage mine this near (not under the Insta-shield).
const ANTI_MINE_RANGE: f64 = 400.0;
/// The same tech or special ammo at most this often.
const TECH_GAP: Ms = 500;
/// Mines we laid are remembered this long (to tell them from the enemy's).
const OWN_MINE_KEPT: Ms = 3000;
/// Players attacking us this near are targets; one this near when we jump leaves the map hostile.
const TARGET_RANGE: f64 = 2000.0;
/// A config's shield at most and speed are noted once it's flown this long.
const CONFIG_SETTLE: Ms = 3000;
/// The other config for its shield at most this often.
const SHIELD_SWITCH_GAP: Ms = 5000;
/// The no-shield config's burst: our shield spent to 15%, the race won by 10%.
const BURST_SHIELD_SPENT: f64 = 0.15;
const BURST_RACE_MARGIN: f64 = 0.9;
/// A learned volley moves a tenth of the way to each new one.
const VOLLEY_ALPHA: f64 = 0.1;
const FORTIFY: &str = "ability_citadel_fortify";
/// A shield this strong counts as strong.
const STRONG: i32 = 50_000;
/// RSB-75 only while this many are left.
const RSB_MIN: i64 = 200;
/// The zig-zag this far off the attacker, this wide, turning this often.
const ZIG_ZAG: f64 = 560.0;
const ZIG_ZAG_WIDTH: f64 = 300.0;
const ZIG_ZAG_TURN: Ms = 1200;
/// The NPC Killer's orbit radius while fighting.
const RADIUS: u32 = 450;
/// DIAMOND holds this far off the attacker, RSB usable or not.
const KITE_RSB: f64 = 400.0;
const KITE: f64 = 700.0;
/// Fleeing away: this far straight away each step, done this far or this long.
const FLEE_STEP: f64 = 1000.0;
const SAFE: f64 = 1500.0;
const FLEE_TIMEOUT: Ms = 15_000;
/// Fleeing to a portal or the base: given up after this long.
const ESCAPE_TIMEOUT: Ms = 60_000;
/// A mine this often while fleeing.
const MINE_GAP: Ms = 4000;
/// Jumping within this of the portal, asking again this often; while the jump charges (this
/// long), flying on this far past it, away from the chaser; near it, circling this close.
const JUMP_RANGE: f64 = 500.0;
const JUMP_RETRY: Ms = 3000;
const JUMP_CHARGE: Ms = 3500;
const RUN_THROUGH: f64 = 1500.0;
const PORTAL_CIRCLE: f64 = 150.0;
/// Holding: a hostile player this near keeps it holding; one targeting us this near after the
/// hold's first second resumes the fight.
const HOLD_CLEAR: f64 = 3000.0;
const HOLD_REENGAGE: f64 = 1500.0;
const HOLD_MIN: Ms = 1000;
/// A hold never outlasts its quiet time by more than this (the safety may want to repair).
const HOLD_CAP: Ms = 60_000;
/// Anti-push: an attacker that killed us this often is ignored this long.
const ANTI_PUSH_DEATHS: u32 = 3;
const ANTI_PUSH_IGNORE: Ms = 120_000;
/// Lasers: RB-214 only while more than 1000 are left, IDB-125 while 1000 are; SAB-50's
/// CBO-100 first; the ones fallen back on when the pick isn't allowed, best first.
const RB: &str = "ammunition_laser_rb-214";
const IDB: &str = "ammunition_laser_idb-125";
const UCB: &str = "ammunition_laser_ucb-100";
const RB_MIN: i64 = 1000;
const LEECH_LASERS: [&str; 2] = ["ammunition_laser_cbo-100", "ammunition_laser_sab-50"];
const LASER_FALLBACK: [&str; 6] = [
    IDB,
    UCB,
    RB,
    "ammunition_laser_mcb-50",
    "ammunition_laser_mcb-25",
    "ammunition_laser_lcb-10",
];
/// A laser's damage multiplier, for its volley per config (0: not learned from).
fn laser_multiplier(item: &str) -> u32 {
    match item.strip_prefix("ammunition_laser_") {
        Some("lcb-10") => 1,
        Some("mcb-25") => 2,
        Some("mcb-50") => 3,
        Some("ucb-100") => 4,
        _ => 0,
    }
}
/// Rockets: the damage ones best first, DCR-250 in turn with it, the specials fired when ready.
const DAMAGE_ROCKETS: [&str; 4] = [
    "ammunition_rocket_plt-3030",
    "ammunition_rocket_plt-2021",
    "ammunition_rocket_plt-2026",
    "ammunition_rocket_r-310",
];
const DCR: &str = "ammunition_specialammo_dcr-250";
const RIC3: &str = "ammunition_specialammo_r-ic3";
const K300M: &str = "ammunition_specialammo_k-300m";
const SP100X: &str = "ammunition_specialammo_sp-100x";
const SR5: &str = "ammunition_specialammo_sr-5";
/// Rocket launcher ammo, best first.
const LAUNCHERS: [&str; 8] = [
    "ammunition_rocketlauncher_hstrm-01",
    "ammunition_rocketlauncher_sar-02",
    "ammunition_rocketlauncher_cbr",
    "ammunition_rocketlauncher_bdr1212",
    "ammunition_rocketlauncher_eco-10",
    "ammunition_rocketlauncher_sar-01",
    "ammunition_rocketlauncher_ubr-100",
    "ammunition_rocketlauncher_pir-100",
];
/// Particle slugs, highest tier first: against one, corrosive first; two or more hostiles
/// within 1000, thermal and electro first; aurum only when none of the others is in stock.
fn slugs(group: bool) -> Vec<String> {
    let kinds = if group {
        ["ths", "els", "cos", "aus"]
    } else {
        ["cos", "ths", "els", "aus"]
    };
    (kinds.iter())
        .flat_map(|k| ["a04", "b03", "c02", "d01"].map(|t| format!("ammunition_slug_{k}-{t}")))
        .collect()
}
const GROUP_RANGE: f64 = 1000.0;
const SMB: &str = "equipment_extra_cpu_smb-01";
const SPECTRUM: &str = "ability_spectrum";
const SLM: &str = "ammunition_mine_slm-01";
const DDM: &str = "ammunition_mine_ddm-01";
const CLOAKS: [&str; 4] = [
    "equipment_extra_cpu_cl04k-xs",
    "equipment_extra_cpu_cl04k-m",
    "equipment_extra_cpu_cl04k-xl",
    "equipment_extra_cpu_cl04k",
];

/// A tech's items on the item bar.
fn tech_items(tech: PvpTech) -> &'static [&'static str] {
    match tech {
        PvpTech::EnergyLeech => &[LEECH],
        PvpTech::BackupShields => &["tech_backup-shields", "tech_shield-backup2"],
        PvpTech::BattleRepairBot => &["tech_battle-repair-bot", "tech_battle-repair-bot2"],
        PvpTech::PrecisionTargeter => &["tech_precision-targeter"],
        PvpTech::ChainImpulse => &["tech_chain-impulse"],
        PvpTech::ExplosiveChargingBlob => &["tech_explosive-charging-blob"],
        PvpTech::SpeedBurst => &["tech_speed-burst"],
        PvpTech::BurningTrail => &["tech_burning-trail"],
        PvpTech::AntiMineTransmitter => &["tech_anti-mine-transmitter"],
    }
}

/// A value tick to tick, and when it last fell.
#[derive(Default)]
struct Trend {
    last: Option<i64>,
    fell_at: Option<Ms>,
}

impl Trend {
    fn note(&mut self, value: i64, now: Ms) {
        if self.last.is_some_and(|was| value < was) {
            self.fell_at = Some(now);
        }
        self.last = Some(value);
    }

    fn fell(&self, now: Ms, within: Ms) -> bool {
        !due(self.fell_at, within, now)
    }
}

/// Damage in the race's window: taken, dealt by lasers, dealt otherwise.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    In,
    Laser,
    Other,
}

/// A flee: since when, why, from which map, how, where to (picked on its first tick; `None`
/// inside: straight away), and the jump asked last.
struct Flee {
    since: Ms,
    map: Option<u32>,
    why: String,
    by: EscapeMethod,
    to: Option<Option<((i32, i32), bool)>>,
    jumped_at: Option<Ms>,
}

/// A post-fight hold: since when, quiet (no hostile near) since when, and the hero stopped.
struct Hold {
    since: Ms,
    quiet_since: Ms,
    stopped: bool,
}

/// What a config showed while flown (by ship type and config): its shield at most and speed
/// (NaN before), and its laser volley (a hit over the ammo's multiplier, NaN before).
#[derive(Clone, Copy)]
struct ConfigSeen {
    max_shield: f64,
    speed: f64,
    volley: f64,
}

impl Default for ConfigSeen {
    fn default() -> Self {
        Self {
            max_shield: f64::NAN,
            speed: f64::NAN,
            volley: f64::NAN,
        }
    }
}

#[derive(Default)]
pub struct PvpDefense {
    killer: Option<NpcKiller>,
    /// Fighting this attacker, activated then; the last activation, for the cooldown.
    attacker: Option<i32>,
    since: Ms,
    activated_at: Option<Ms>,
    /// The stand-down's count, counted next then.
    counter: u32,
    next_count: Ms,
    /// Deaths by attacker, and attackers ignored until then.
    deaths: BTreeMap<i32, u32>,
    ignored: BTreeMap<i32, Ms>,
    /// When each player last hit the hero, kept 8 s.
    hit_at: BTreeMap<i32, Ms>,
    seen_death: Option<Ms>,
    /// The last item, EMP, PLD-8, P.E.T. order.
    item_at: Option<Ms>,
    emp_at: Option<Ms>,
    pld_at: Option<Ms>,
    pet_at: Option<Ms>,
    /// The P.E.T. gear wanted while defending.
    gear: Option<i16>,
    /// On DCR-250 (else PLT-3030), since; none before the first.
    rocket: Option<(bool, Ms)>,
    /// The last move, where to, the zig-zag's side.
    moved_at: Option<Ms>,
    point: Option<(i32, i32)>,
    zig_left: bool,
    flee: Option<Flee>,
    mine_at: Option<Ms>,
    hold: Option<Hold>,
    /// The hero's HP and shield, the attacker's HP (and whose).
    hp: Trend,
    shield: Trend,
    foe: (i32, Trend),
    /// The world's hits read up to this one; the players that hit us in this fight, the latest
    /// and when.
    seen_hit: u64,
    hit_by: BTreeSet<i32>,
    last_hit: Option<(i32, Ms)>,
    /// Damage taken from players and dealt to them since the activation; all of it in the last
    /// 30 s.
    taken: f64,
    dealt: f64,
    race: VecDeque<(Ms, f64, Side)>,
    retarget_at: Ms,
    /// Each player's threat (its damage on us, decaying), the scorer, and holding fire on a
    /// Redirect.
    threat: BTreeMap<i32, Threat>,
    scorer: Scorer,
    held_on_redirect: bool,
    /// Each config's shield share this fight (NaN unseen), the one switched to for its shield
    /// and when; what each config showed, and the config flown since when.
    config_shield: [f64; 2],
    shield_config: Option<u8>,
    shield_switch_at: Option<Ms>,
    /// The race's last pick logged, so a switch the game hasn't made yet is said once.
    told_formation: Option<Formation>,
    configs: BTreeMap<(String, u8), ConfigSeen>,
    flown: Option<(u8, Ms)>,
    /// Maps fled from with attackers left there, the one we came from, an attacker near now.
    hostile_maps: BTreeSet<u32>,
    came_from: Option<u32>,
    hostile_near: bool,
    /// Techs and special ammo asked for, by item; the target's distance last tick.
    asked: BTreeMap<&'static str, Ms>,
    target_dist: Option<f64>,
    /// Mines we laid (when, where), and the mines on the map by hash: ours or not.
    drops: Vec<(Ms, (i32, i32))>,
    mines: BTreeMap<String, bool>,
    rng: Rng,
    /// The neural defender's memory (Who decides in a fight: Neural).
    neural: neural_play::Neural,
}

/// Any player targets the hero.
fn targeted(world: &World, hero: &Hero) -> bool {
    (world.ships.values()).any(|s| !s.npc && s.fires_at(hero.user_id))
}

/// A share, 0 with no whole.
fn ratio(now: i64, max: i64) -> f64 {
    if max > 0 {
        now as f64 / max as f64
    } else {
        0.0
    }
}

/// A ship's HP and shield together, as a share of both at most; 1 while not known.
fn health(ship: &Ship) -> f64 {
    let (hp, hp_max) = ship.hull.unwrap_or((0, 0));
    let (shield, shield_max) = ship
        .shield
        .map_or((0, 0), |(s, m)| (i64::from(s), i64::from(m)));
    if hp_max + shield_max > 0 {
        ratio(hp + shield, hp_max + shield_max).min(1.0)
    } else {
        1.0
    }
}

/// The hero's HP and shield together, as a share.
fn own_health(hero: &Hero) -> f64 {
    ratio(
        hero.hitpoints + i64::from(hero.shield),
        hero.hitpoints_max + i64::from(hero.shield_max),
    )
    .min(1.0)
}

/// An ammo the list allows (`list` holds item ids).
fn allowed(list: &[String], item: &str) -> bool {
    list.iter().any(|i| i == item)
}

/// The first of `order` the list allows and we have.
fn first_allowed<'a>(world: &World, list: &[String], order: &[&'a str]) -> Option<&'a str> {
    (order.iter().copied()).find(|item| {
        allowed(list, item) && (world.menu.get(*item)).is_some_and(|i| i.count > 0 && i.available)
    })
}

/// The loaded item whose id starts so.
fn loaded(world: &World, prefix: &str) -> Option<String> {
    (world.menu.iter())
        .find(|(id, i)| i.selected && id.starts_with(prefix))
        .map(|(id, _)| id.clone())
}

/// The laser: RSB-75 while 200 are left and it's ready; CBO-100 or SAB-50 when Use SAB says;
/// IDB-125 while 1000 are left, RB-214 while more are, else x4. One not allowed: the best allowed
/// one we have. `None`: none allowed, the loaded one stays.
fn laser(
    world: &World,
    s: &PvpDefenseSettings,
    own_shield: f64,
    foe: Option<&Ship>,
) -> Option<String> {
    let item = |id| world.menu.get(id);
    let count = |id| item(id).map_or(0, |i| i.count);
    let list = &s.laser_ammo;
    let foe_shield = |f: &Ship| {
        f.shield
            .map_or(0.0, |(sh, max)| ratio(sh.into(), max.max(sh).into()))
    };
    let pick = if s.use_rsb && item(RSB).is_some_and(|i| i.count >= RSB_MIN && i.activatable) {
        Some(RSB)
    } else {
        None
    }
    .or_else(|| {
        foe.filter(|f| tactics::want_sab(own_shield, foe_shield(f), s))
            .and_then(|_| first_allowed(world, list, &LEECH_LASERS))
    })
    .or_else(|| first_allowed(world, list, &[IDB]).filter(|&l| count(l) >= RB_MIN))
    .unwrap_or(if count(RB) > RB_MIN { RB } else { UCB });
    if allowed(list, pick) {
        Some(pick.to_owned())
    } else {
        first_allowed(world, list, &LASER_FALLBACK).map(str::to_owned)
    }
}

/// The damage rocket the list allows and we have, best first.
fn damage_rocket(world: &World, s: &PvpDefenseSettings) -> Option<&'static str> {
    first_allowed(world, &s.rockets, &DAMAGE_ROCKETS)
}

/// The formation flown now, by its item.
fn flown(world: &World) -> Option<Formation> {
    let item = world.formation.as_deref()?;
    Formation::ALL.into_iter().find(|f| f.item() == item)
}

/// The mine to lay fleeing: none without Use mines or with Mine while fleeing at none; the slow
/// one first (else the damage one), or the damage one first.
fn flee_mine(world: &World, s: &PvpDefenseSettings) -> Option<&'static str> {
    let order = match (s.use_mines, s.flee_mine) {
        (false, _) | (_, FleeMine::None) => return None,
        (_, FleeMine::Slow) => [SLM, DDM],
        (_, FleeMine::Damage) => [DDM, SLM],
    };
    order.into_iter().find(|m| world.ready(m))
}

/// The tech's first ready item, when it's ticked.
fn tech(world: &World, s: &PvpDefenseSettings, which: PvpTech) -> Option<&'static str> {
    if !s.techs.contains(&which) {
        return None;
    }
    tech_items(which).iter().copied().find(|i| world.ready(i))
}

impl PvpDefense {
    /// The P.E.T. gear it wants now, over the module's.
    pub fn pet_gear(&self) -> Option<i16> {
        self.attacker.and(self.gear)
    }

    /// Defending now (`state != IDLE`).
    pub fn active(&self) -> bool {
        self.attacker.is_some()
    }

    /// The P.E.T. sent out, whatever the page says, while fighting.
    pub fn pet_out(&self) -> bool {
        self.attacker.is_some() && self.flee.is_none()
    }

    /// What it does, for the status line.
    pub fn doing(&self) -> &'static str {
        if self.flee.is_some() {
            "PvP Defense: fleeing"
        } else if self.hold.is_some() {
            "PvP Defense: holding"
        } else {
            "PvP Defense"
        }
    }

    /// A death while defending, counted against the attacker.
    pub fn note_death(&mut self, world: &World, profile: &Profile, now: Ms) {
        let s = &profile.behaviours.pvp_defense;
        let Some(death) = &world.death else { return };
        if self.seen_death == Some(death.at) {
            return;
        }
        self.seen_death = Some(death.at);
        self.hold = None;
        if let Some(id) = self.attacker.take() {
            tracing::info!(
                "pvp defense: destroyed fighting {id} after {} ms",
                now.saturating_sub(self.since)
            );
            self.flee = None;
            if s.enabled && s.anti_push {
                let deaths = self.deaths.entry(id).or_default();
                *deaths += 1;
                if *deaths >= ANTI_PUSH_DEATHS {
                    tracing::warn!(
                        "pvp defense: anti-push: ignoring {id} for {} s",
                        ANTI_PUSH_IGNORE / 1000
                    );
                    self.ignored.insert(id, now + ANTI_PUSH_IGNORE);
                    self.deaths.remove(&id);
                }
            }
        }
    }

    /// Back to idle, holding first after a fight with Hold after a fight for.
    fn stand_down(&mut self, why: &str, hold: Option<(&PvpDefenseSettings, Ms)>) {
        if let Some(id) = self.attacker.take() {
            tracing::info!("pvp defense: standing down from {id}: {why}");
            if let Some((s, now)) = hold.filter(|(s, _)| s.post_fight_hold_s > 0) {
                self.hold = Some(Hold {
                    since: now,
                    quiet_since: now,
                    stopped: false,
                });
                tracing::info!(
                    "pvp defense: holding for {} s before handing back",
                    s.post_fight_hold_s
                );
            }
        }
        (self.flee, self.gear, self.rocket, self.point) = (None, None, None, None);
        self.counter = 0;
        if let Some(killer) = &mut self.killer {
            killer.aim(None);
        }
    }

    /// Fighting `id` from now: a random zig-zag side, the race and the config shields afresh;
    /// from idle (not back from a hold) the threats, the scorer and the maps fled from too.
    fn activate(&mut self, id: i32, now: Ms, fresh: bool) {
        if self.rng.unseeded() {
            self.rng = Rng::new(now.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
        (self.attacker, self.since, self.activated_at) = (Some(id), now, Some(now));
        (self.counter, self.next_count) = (0, now);
        (self.flee, self.rocket, self.point, self.moved_at) = (None, None, None, None);
        (self.taken, self.dealt, self.retarget_at) = (0.0, 0.0, now);
        self.hit_by.clear();
        self.race.clear();
        self.hold = None;
        self.zig_left = self.rng.unit() < 0.5;
        (self.config_shield, self.shield_config) = ([f64::NAN; 2], None);
        (self.held_on_redirect, self.target_dist) = (false, None);
        if fresh {
            self.threat.clear();
            self.scorer = Scorer::default();
            self.hostile_maps.clear();
            self.came_from = None;
        }
    }

    /// The hits since the last tick (all again after a new world).
    fn new_hits(&mut self, world: &World) -> Vec<HeroHit> {
        if (world.hero_hits.back()).is_none_or(|h| h.seq < self.seen_hit) {
            self.seen_hit = 0;
        }
        let fresh: Vec<HeroHit> = (world.hero_hits.iter())
            .filter(|h| h.seq > self.seen_hit)
            .copied()
            .collect();
        if let Some(last) = fresh.last() {
            self.seen_hit = last.seq;
        }
        fresh
    }

    /// How long ago `id` last hit the hero, if within the last 8 s.
    fn hit_ago(&self, id: i32, now: Ms) -> Option<Ms> {
        self.hit_at.get(&id).map(|&at| now.saturating_sub(at))
    }

    /// A player PvP Defense takes on (Respond to attacks from, or it hit us lately), not
    /// ignored.
    fn hostile(&self, ship: &Ship, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        !ship.npc
            && ship.user_id != hero.user_id
            && (self.ignored.get(&ship.user_id)).is_none_or(|&until| now >= until)
            && tactics::hostile(group(ship, hero), s, self.hit_ago(ship.user_id, now))
    }

    /// A player PvP Defense may shoot: its group ticked in Respond to attacks from, and our
    /// company or a friend only while it keeps hitting us.
    fn may_shoot(&self, ship: &Ship, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        tactics::may_shoot(group(ship, hero), s, self.hit_ago(ship.user_id, now))
    }

    /// A hostile player firing at the hero, the nearest.
    fn first_attacker(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        now: Ms,
    ) -> Option<i32> {
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|o| self.hostile(o, hero, s, now) && o.fires_at(hero.user_id))
            .nearest(here, |o| o.motion.at(now))
            .map(|o| o.user_id)
    }

    /// The newest hit on the hero by a hostile player, lately.
    fn hit_by_enemy(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        hits: &[HeroHit],
        now: Ms,
    ) -> Option<i32> {
        (hits.iter().rev())
            .filter(|h| h.victim == hero.user_id && now.saturating_sub(h.at) <= HURT)
            .find(|h| (world.ships.get(&h.attacker)).is_some_and(|o| self.hostile(o, hero, s, now)))
            .map(|h| h.attacker)
    }

    /// The attacker may not be shot: the nearest one that may becomes the attacker; with none,
    /// `true`: only running is left.
    fn run_only(&mut self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        let Some(ship) = self.attacker.and_then(|id| world.ships.get(&id)) else {
            return false;
        };
        if self.may_shoot(ship, hero, s, now) {
            return false;
        }
        let here = hero.motion.at(now);
        let other = (self.targets(world, hero, s, now))
            .nearest(here, |o| o.motion.at(now))
            .map(|o| o.user_id);
        match other {
            Some(id) => {
                tracing::info!("pvp defense: may not shoot {}, shooting {id}", ship.user_id);
                (self.attacker, self.retarget_at) = (Some(id), now);
                false
            }
            None => true,
        }
    }

    /// Our laser hits learned as the flown config's volley (a hit over the ammo's multiplier),
    /// whatever we fight.
    fn learn_volleys(&mut self, world: &World, hero: &Hero, hits: &[HeroHit]) {
        let multiplier = loaded(world, "ammunition_laser_").map_or(0, |l| laser_multiplier(&l));
        let Some(config) = world.config.filter(|_| multiplier > 0) else {
            return;
        };
        for h in hits {
            if h.attacker == hero.user_id && h.laser && h.damage > 0 {
                let volley = f64::from(h.damage) / f64::from(multiplier);
                let seen = (self.configs)
                    .entry((hero.ship_type.clone(), config))
                    .or_default();
                seen.volley = if seen.volley.is_nan() {
                    volley
                } else {
                    seen.volley + VOLLEY_ALPHA * (volley - seen.volley)
                };
            }
        }
    }

    /// The flown config's shield at most and speed, once it's flown 3 s.
    fn note_config(&mut self, world: &World, hero: &Hero, now: Ms) {
        let Some(config) = world.config else { return };
        let since = match self.flown {
            Some((c, since)) if c == config => since,
            _ => {
                self.flown = Some((config, now));
                now
            }
        };
        if now >= since + CONFIG_SETTLE {
            let seen = (self.configs)
                .entry((hero.ship_type.clone(), config))
                .or_default();
            (seen.max_shield, seen.speed) = (hero.shield_max.into(), hero.speed.into());
        }
    }

    /// The mines on the map: ours (laid within 400 of where we dropped one around then) or not.
    fn note_mines(&mut self, world: &World, now: Ms) {
        self.drops.retain(|&(at, _)| at + OWN_MINE_KEPT > now);
        let (drops, mines) = (&self.drops, &mut self.mines);
        mines.retain(|hash, _| world.entities.contains_key(hash));
        for e in world.entities.values().filter(|e| e.kind == "mine") {
            (mines.entry(e.hash.clone()))
                .or_insert_with(|| tactics::own_mine((e.x, e.y), now, drops));
        }
    }

    /// The nearest enemy mine (damage ones only, or any), from `here`.
    fn enemy_mine(&self, world: &World, here: (i32, i32), damage_only: bool) -> f64 {
        (world.entities.values())
            .filter(|e| e.kind == "mine" && self.mines.get(&e.hash) == Some(&false))
            .filter(|e| !damage_only || e.detail.parse().is_ok_and(tactics::damage_mine))
            .map(|e| distance(here, (e.x, e.y)))
            .fold(f64::MAX, f64::min)
    }

    /// A mine of ours asked for now, to tell it from the enemy's.
    fn drop_mine(&mut self, mine: &str, here: (i32, i32), now: Ms, orders: &mut Orders) {
        orders.use_items.push(mine.to_owned());
        self.drops.push((now, here));
    }

    /// The fight's hits counted: players hitting us (and their threat), damage taken (any hit
    /// counts in the race's window) and dealt to players.
    fn count(&mut self, world: &World, hero: &Hero, hits: &[HeroHit], now: Ms) {
        let player = |id| world.ships.get(&id).is_some_and(|s| !s.npc);
        for h in hits.iter().filter(|h| h.at >= self.since) {
            let damage = f64::from(h.damage);
            if h.victim == hero.user_id {
                if player(h.attacker) && !self.ignored.contains_key(&h.attacker) {
                    self.hit_by.insert(h.attacker);
                    self.last_hit = Some((h.attacker, h.at));
                    self.taken += damage;
                    let was = self.threat.get(&h.attacker).copied();
                    (self.threat).insert(h.attacker, tactics::add_threat(was, damage, h.at));
                }
                self.race.push_back((h.at, damage, Side::In));
            } else if player(h.victim) {
                self.dealt += damage;
                let side = if h.laser { Side::Laser } else { Side::Other };
                self.race.push_back((h.at, damage, side));
            }
        }
        while (self.race.front()).is_some_and(|&(at, ..)| at + RACE_WINDOW < now) {
            self.race.pop_front();
        }
    }

    /// The players attacking us (that hit us this fight or target us) within `range`.
    fn attackers<'a>(
        &'a self,
        world: &'a World,
        hero: &'a Hero,
        range: f64,
        now: Ms,
    ) -> impl Iterator<Item = &'a Ship> + 'a {
        let here = hero.motion.at(now);
        (world.ships.values()).filter(move |s| {
            !s.npc
                && (self.hit_by.contains(&s.user_id) || s.fires_at(hero.user_id))
                && !self.ignored.contains_key(&s.user_id)
                && distance(here, s.motion.at(now)) <= range
        })
    }

    /// The damage race: time to die over time to kill; NaN in the first 5 s or not knowing the
    /// attacker's HP.
    fn race_ratio(&self, world: &World, hero: &Hero, now: Ms) -> f64 {
        let secs = now.saturating_sub(self.since) as f64 / 1000.0;
        let Some(ship) = self.attacker.and_then(|id| world.ships.get(&id)) else {
            return f64::NAN;
        };
        let Some((hp, _)) = ship.hull.filter(|_| secs >= tactics::RACE_SETTLE_S) else {
            return f64::NAN;
        };
        let enemy = (hp + ship.shield.map_or(0, |(s, _)| i64::from(s))) as f64;
        let own = (hero.hitpoints + i64::from(hero.shield)) as f64;
        tactics::ttk_ratio(own, self.taken, enemy, self.dealt, secs)
    }

    /// Finish off instead of fleeing: one attacker near, nearly dead.
    fn finishing(&self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        let near: Vec<&Ship> = self.attackers(world, hero, FINISH_RANGE, now).collect();
        let enemy = near.iter().map(|s| health(s)).fold(0.0, f64::max);
        finish_off(near.len(), enemy, own_health(hero), s)
    }

    /// `true` while it has the ship (in the module slot).
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let s = &profile.behaviours.pvp_defense;
        let hits = self.new_hits(world);
        let Some(hero) = world
            .hero
            .as_ref()
            .filter(|_| s.enabled && world.death.is_none())
        else {
            self.hold = None;
            self.stand_down("off or destroyed", None);
            return false;
        };
        if s.skip_gg_maps && world.in_galaxy_gate() {
            self.hold = None;
            self.stand_down("on a galaxy-gate map with Skip galaxy gate maps", None);
            return false;
        }
        self.hp.note(hero.hitpoints, now);
        self.shield.note(hero.shield.into(), now);
        self.ignored.retain(|_, until| now < *until);
        for h in hits.iter().filter(|h| h.victim == hero.user_id) {
            self.hit_at.insert(h.attacker, h.at);
        }
        self.hit_at
            .retain(|_, at| now.saturating_sub(*at) < tactics::HONOR_SAFE);
        self.learn_volleys(world, hero, &hits);
        self.note_config(world, hero, now);
        self.note_mines(world, now);
        if self.hold.is_some() && self.holding(world, hero, s, &hits, now, orders) {
            return true;
        }
        if self.attacker.is_none() {
            let Some(id) = (self.first_attacker(world, hero, s, now))
                .or_else(|| self.hit_by_enemy(world, hero, s, &hits, now))
                .filter(|_| due(self.activated_at, ACTIVATION_COOLDOWN, now))
            else {
                return false;
            };
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            tracing::info!(
                "pvp defense: fighting {name} ({id}), taking over the module slot to fight back"
            );
            self.activate(id, now, true);
        }
        self.count(world, hero, &hits, now);
        if let Some(ship) = self.attacker.and_then(|id| world.ships.get(&id)) {
            if self.foe.0 != ship.user_id {
                self.foe = (ship.user_id, Trend::default());
            }
            if let Some((hull, _)) = ship.hull {
                self.foe.1.note(hull, now);
            }
        }
        if s.decision_mode == DecisionMode::Neural
            && let Some(model) = neural::shared()
        {
            return self.neural_tick(&model, world, profile, hero, &hits, now, orders);
        }
        let run_only = self.run_only(world, hero, s, now);
        let hp = hero.hull_share();
        let low = hp <= fraction(s.flee_hp_percent);
        let finishing = s.style != DefenseStyle::Flee
            && !low
            && !run_only
            && self.finishing(world, hero, s, now);
        if finishing && let Some(flee) = self.flee.take() {
            tracing::info!(
                "pvp defense: finishing off instead of fleeing ({})",
                flee.why
            );
        }
        if self.flee.is_some() {
            return self.fleeing(world, profile, hero, now, orders);
        }
        if run_only {
            let why = "an attacker it may not shoot".into();
            return self.start_flee(world, profile, hero, why, now, orders);
        }
        if s.style != DefenseStyle::Fight && low {
            return self.start_flee(world, profile, hero, "hp low".into(), now, orders);
        }
        if self.stand_down_due(world, hero, now) {
            self.stand_down("no attacks", Some((s, now)));
            return self.hold.is_some();
        }
        let Some(id) = self.target(world, hero, s, now) else {
            if now < self.since + GRACE {
                return true;
            }
            self.stand_down("the attacker is gone", Some((s, now)));
            return self.hold.is_some();
        };
        self.attacker = Some(id);
        let (here, there) = (hero.motion.at(now), world.ships[&id].motion.at(now));
        if now >= self.since + SETTLE
            && distance(here, there) > MAX_ENGAGE_RANGE
            && !targeted(world, hero)
        {
            self.stand_down("beyond the maximum engage range", Some((s, now)));
            return self.hold.is_some();
        }
        let many = self.attackers(world, hero, ATTACKER_RANGE, now).count();
        let ratio = self.race_ratio(world, hero, now);
        if let Some(why) = flee_reason(hp, many, ratio, s).filter(|_| !finishing) {
            return self.start_flee(world, profile, hero, why, now, orders);
        }
        self.fight(world, profile, id, now, orders);
        true
    }

    /// A ship running Disruptor's Redirect, with Hold fire on a Disruptor redirect on.
    fn redirecting(world: &World, s: &PvpDefenseSettings, id: i32) -> bool {
        s.hold_fire_on_redirect && world.has_effect(id, ShipEffect::DisruptorRedirect)
    }

    /// The attackers we may shoot (Respond to attacks from) within 2000 that hit or target us,
    /// none redirecting.
    fn targets<'a>(
        &'a self,
        world: &'a World,
        hero: &'a Hero,
        s: &'a PvpDefenseSettings,
        now: Ms,
    ) -> impl Iterator<Item = &'a Ship> + 'a {
        (self.attackers(world, hero, TARGET_RANGE, now)).filter(move |ship| {
            self.may_shoot(ship, hero, s, now) && !Self::redirecting(world, s, ship.user_id)
        })
    }

    /// Scored targeting's candidates.
    fn cands(&self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> Vec<Cand> {
        let here = hero.motion.at(now);
        (self.targets(world, hero, s, now))
            .map(|ship| {
                let (hp, shield) = (
                    ship.hull.map_or(1, |(hp, _)| hp),
                    ship.shield.map_or(0, |(s, _)| s),
                );
                Cand {
                    id: ship.user_id,
                    hp: hp as f64,
                    shield: shield.into(),
                    hp_share: ship.hull_share(),
                    dist: distance(here, ship.motion.at(now)),
                    threat: (self.threat.get(&ship.user_id))
                        .map_or(0.0, |&t| tactics::threat(t, now)),
                    faster: ship.motion.speed() > f64::from(hero.speed),
                    tank: world.has_modifier(ship.user_id, effect::INVINCIBILITY)
                        || world.has_effect(ship.user_id, ShipEffect::CitadelFortify),
                }
            })
            .collect()
    }

    /// The attacker to shoot: the latest to hit us (else the one kept), or every second the
    /// weakest, the nearest or the best scored; a new one firing at us when it's gone.
    fn target(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        now: Ms,
    ) -> Option<i32> {
        let seen = |id: &i32| world.ships.contains_key(id);
        let kept = self.attacker.filter(seen);
        let pick = match s.target_choice {
            TargetChoice::FirstAttacker => (self.last_hit.map(|(id, _)| id))
                .filter(seen)
                .filter(|id| !self.ignored.contains_key(id))
                .or(kept),
            _ if kept.is_some() && now < self.retarget_at => kept,
            TargetChoice::Scored => {
                self.retarget_at = now + RETARGET;
                let cands = self.cands(world, hero, s, now);
                self.scorer.pick(&cands, kept, now).or(kept)
            }
            choice => {
                self.retarget_at = now + RETARGET;
                let here = hero.motion.at(now);
                let key = |s: &Ship| match choice {
                    TargetChoice::Nearest => distance(here, s.motion.at(now)),
                    _ => s.hull_share(),
                };
                (self.targets(world, hero, s, now))
                    .min_by(|a, b| key(a).total_cmp(&key(b)))
                    .map(|s| s.user_id)
                    .or(kept)
            }
        };
        let pick = pick
            .or_else(|| self.first_attacker(world, hero, s, now))
            .filter(|id| (world.ships.get(id)).is_some_and(|o| self.may_shoot(o, hero, s, now)));
        if let Some(id) = pick.filter(|&id| Some(id) != self.attacker) {
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            tracing::info!("pvp defense: shooting {name} ({id})");
        }
        pick
    }

    /// Time to stand down: counted once a second from 5 s on, back to 0 while anyone
    /// targets the hero or our damage lands on the attacker within range.
    fn stand_down_due(&mut self, world: &World, hero: &Hero, now: Ms) -> bool {
        if now < self.next_count || now < self.since + SETTLE {
            return false;
        }
        self.next_count = now + COUNT_GAP;
        let here = hero.motion.at(now);
        let landing = (self.attacker.and_then(|id| world.ships.get(&id))).is_some_and(|ship| {
            self.foe.0 == ship.user_id
                && self.foe.1.fell(now, LANDING)
                && world.attacking == Some(ship.user_id)
                && distance(here, ship.motion.at(now)) < MAX_ENGAGE_RANGE
        });
        if landing || targeted(world, hero) {
            self.counter = 0;
            return false;
        }
        self.counter += 1;
        self.counter >= STAND_DOWN
    }

    /// The rules' formation, from both ships' shield and HP.
    fn rules_formation(
        &self,
        hero: &Hero,
        s: &PvpDefenseSettings,
        foe: Option<&Ship>,
        now: Ms,
    ) -> Formation {
        let hp = hero.hull_share();
        let own = ratio(hero.shield.into(), hero.shield_max.into());
        let strong = hero.shield > STRONG;
        if hp <= fraction(s.flee_hp_percent) {
            return Formation::Heart;
        }
        if hp <= FLEE_MODE_HP {
            return if own < 0.2 || hero.shield < STRONG {
                Formation::Heart
            } else {
                Formation::Diamond
            };
        }
        let Some(foe) = foe else {
            return Formation::Pincer;
        };
        let foe_shield = foe
            .shield
            .map_or(0.0, |(s, max)| ratio(s.into(), max.into()));
        let foe_hp = foe.hull_share();
        if self.shield.fell(now, SHIELD_FALLING) && own > 0.3 {
            return if strong {
                Formation::Crab
            } else {
                Formation::Drill
            };
        }
        if foe_shield > 0.5 {
            Formation::Moth
        } else if foe_shield < 0.15 && foe_hp < 0.8 {
            Formation::Drill
        } else if own < 0.35 {
            if hp > foe_hp || !strong {
                Formation::Drill
            } else {
                Formation::Diamond
            }
        } else if own > 0.6 && strong && hp > 0.7 {
            Formation::Crab
        } else {
            Formation::Pincer
        }
    }

    /// The formation: the race's pick among those owned, kept unless one beats the current by
    /// 10%; the rules' until there's damage both ways, and at 14% HP when they say HEART or
    /// DIAMOND.
    fn formation(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        foe: &Ship,
        now: Ms,
    ) -> Formation {
        let rules = self.rules_formation(hero, s, Some(foe), now);
        self.race_formation(world, hero, foe, rules, now)
    }

    /// The race's pick over `rules` (the formation wanted otherwise).
    fn race_formation(
        &mut self,
        world: &World,
        hero: &Hero,
        foe: &Ship,
        rules: Formation,
        now: Ms,
    ) -> Formation {
        let urgent = hero.hull_share() <= FLEE_MODE_HP
            && matches!(rules, Formation::Heart | Formation::Diamond);
        let (Some(current), Some((enemy_hp, _))) = (flown(world).filter(|_| !urgent), foe.hull)
        else {
            return rules;
        };
        let window = (now.saturating_sub(self.since).clamp(3000, RACE_WINDOW)) as f64 / 1000.0;
        let dps = |side| {
            (self.race.iter())
                .filter(|&&(at, _, sd)| sd == side && at + RACE_WINDOW >= now)
                .map(|&(_, d, _)| d)
                .sum::<f64>()
                / window
        };
        let owned: Vec<Formation> = (Formation::ALL.into_iter())
            .filter(|f| world.menu.get(f.item()).is_some_and(|i| i.available))
            .collect();
        let (enemy_shield, enemy_shield_max) = foe.shield.unwrap_or((0, 0));
        let fight = formations::Fight {
            current,
            hp: hero.hitpoints as f64,
            hp_max: hero.hitpoints_max as f64,
            shield: f64::from(hero.shield),
            shield_max: f64::from(hero.shield_max),
            dps_in: dps(Side::In),
            laser_out: dps(Side::Laser),
            other_out: dps(Side::Other),
            enemy_hp: enemy_hp as f64,
            enemy_shield: f64::from(enemy_shield),
            enemy_shield_max: f64::from(enemy_shield_max),
            enemy_formation: (foe.formation)
                .and_then(|id| usize::try_from(id).ok())
                .and_then(|id| Formation::ALL.get(id).copied()),
        };
        match choose(&fight, &owned, SWITCH_GAIN) {
            None => rules,
            Some(c) if c.switch => {
                if self.told_formation.replace(c.best.formation) != Some(c.best.formation) {
                    tracing::info!(
                        "pvp defense: formation {:?} (kill/die {:.2}) over {current:?} ({:.2}){}",
                        c.best.formation,
                        c.best.score,
                        c.current.score,
                        if c.survive { ", surviving" } else { "" }
                    );
                }
                c.best.formation
            }
            Some(_) => {
                self.told_formation = None;
                current
            }
        }
    }

    /// The config: with Switch ship config, the other one once ours is below 17% shield and the
    /// other's fuller (kept for the fight), else the flee config at 14% HP or the fight config;
    /// never into a config with (almost) no shield but as Switch into a no-shield config allows.
    fn config(&mut self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> u8 {
        let current = world.config.filter(|c| (1..=2).contains(c));
        if let Some(c) = current {
            let i = usize::from(c - 1);
            self.config_shield[i] = hero.shield_share();
            if due(self.shield_switch_at, SHIELD_SWITCH_GAP, now)
                && tactics::switch_for_shield(
                    self.config_shield[i],
                    self.config_shield[1 - i],
                    tactics::SWITCH_CONFIG_SHIELD,
                )
            {
                let other = 3 - c;
                tracing::info!(
                    "pvp defense: shield at {:.0}%, switching to config {other}",
                    self.config_shield[i] * 100.0
                );
                (self.shield_config, self.shield_switch_at) = (Some(other), Some(now));
            }
        }
        let wanted = self
            .shield_config
            .unwrap_or(if hero.hull_share() <= FLEE_MODE_HP {
                s.flee_mode.config
            } else {
                s.fight_mode.config
            });
        match current {
            Some(c) if c != wanted => match self.guard(world, hero, s, wanted, c, false, now) {
                Some(why) => {
                    tracing::debug!("pvp defense: staying in config {c}: {why:?}");
                    c
                }
                None => wanted,
            },
            _ => wanted,
        }
    }

    /// What a config showed, for the flown ship.
    fn seen(&self, hero: &Hero, config: u8) -> ConfigSeen {
        (self.configs.get(&(hero.ship_type.clone(), config)))
            .copied()
            .unwrap_or_default()
    }

    /// A config's shield generators and lasers by the hangar (`None`: not known).
    fn fit(world: &World, config: u8) -> Option<(u32, u32, bool)> {
        let equipment = world.equipment.as_ref()?;
        let fit = equipment.configs.get(usize::from(config.checked_sub(1)?))?;
        let loot = |id: &i64| world.inventory.get(id).map(|i| i.loot.as_str());
        let row = |name: &str| fit.ship.get(name).map_or(&[][..], Vec::as_slice);
        let gens = row("generators");
        let shields = (gens.iter().filter_map(loot))
            .filter(|l| l.starts_with("equipment_generator_shield_"))
            .count();
        let unknown = gens.iter().any(|id| loot(id).is_none());
        let lasers = (row("lasers").iter().filter_map(loot))
            .filter(|l| l.starts_with("equipment_weapon_laser_"))
            .count();
        Some((shields as u32, lasers as u32, unknown))
    }

    /// Why a switch from `current` into `target` is refused, if it is (`flee`: into the flee
    /// config, fleeing). A config neither flown nor in the hangar's fit isn't refused [Orbiter:
    /// the hangar isn't always read].
    #[allow(clippy::too_many_arguments)]
    fn guard(
        &self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        target: u8,
        current: u8,
        flee: bool,
        now: Ms,
    ) -> Option<Refusal> {
        let (t, c) = (self.seen(hero, target), self.seen(hero, current));
        if t.max_shield.is_nan() && Self::fit(world, target).is_none() {
            return None;
        }
        let has_shield = Self::fit(world, target).and_then(|(shields, _, unknown)| {
            if shields > 0 {
                Some(true)
            } else {
                (!unknown).then_some(false)
            }
        });
        let target_shield = if has_shield == Some(false) {
            0.0
        } else {
            t.max_shield
        };
        let current_shield = if c.max_shield.is_nan() && hero.shield_max > 0 {
            f64::from(hero.shield_max)
        } else {
            c.max_shield
        };
        let why = tactics::config_guard(
            target_shield,
            has_shield,
            current_shield,
            (t.speed, c.speed),
            flee,
        )?;
        if why != Refusal::NoShield || flee || s.config_guard != ConfigGuard::AllowDamage {
            return Some(why);
        }
        // Allow damage: the no-shield config's burst.
        let foe = self.attacker.and_then(|id| world.ships.get(&id))?;
        let here = hero.motion.at(now);
        let in_range = distance(here, foe.motion.at(now)) <= LASER_RANGE;
        let lasers =
            (Self::fit(world, 1).zip(Self::fit(world, 2))).map(|((_, a, _), (_, b, _))| (a, b));
        let learned = (self.seen(hero, 1).volley, self.seen(hero, 2).volley);
        let (v1, v2) = tactics::guard_volleys(learned, lasers);
        let pick = |config: u8| if config == 1 { v1 } else { v2 };
        let volleys = (pick(target), pick(current));
        if let Some(why) = tactics::damage_switch_refusal(
            volleys,
            hero.hull_share(),
            in_range,
            hero.shield_share(),
            BURST_SHIELD_SPENT,
        ) {
            return Some(why);
        }
        let window = (now.saturating_sub(self.since).clamp(3000, RACE_WINDOW)) as f64 / 1000.0;
        let dps = |side| {
            (self.race.iter())
                .filter(|&&(at, _, sd)| sd == side && at + RACE_WINDOW >= now)
                .map(|&(_, d, _)| d)
                .sum::<f64>()
                / window
        };
        let enemy =
            (foe.hull.map_or(0, |(hp, _)| hp) + foe.shield.map_or(0, |(s, _)| i64::from(s))) as f64;
        let multiplier = loaded(world, "ammunition_laser_").map_or(0, |l| laser_multiplier(&l));
        let (kill, die) = tactics::damage_race(
            enemy,
            hero.hitpoints as f64,
            (dps(Side::In), dps(Side::Laser), dps(Side::Other)),
            volleys,
            if multiplier > 0 { multiplier } else { 4 },
        );
        let near = self.attackers(world, hero, ATTACKER_RANGE, now).count();
        tactics::race_refusal(kill, die, BURST_RACE_MARGIN, near)
    }

    /// Hold fire on a Disruptor redirect: the target running Redirect, the nearest other attacker
    /// instead, else no fire until it ends. `true` while holding.
    fn hold_fire(&mut self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        let Some(id) = self.attacker.filter(|&id| Self::redirecting(world, s, id)) else {
            self.held_on_redirect = false;
            return false;
        };
        let here = hero.motion.at(now);
        let other = (self.targets(world, hero, s, now))
            .filter(|ship| ship.user_id != id)
            .nearest(here, |ship| ship.motion.at(now))
            .map(|ship| ship.user_id);
        if let Some(other) = other {
            tracing::info!("pvp defense: {id} redirects, shooting {other} instead");
            (self.attacker, self.held_on_redirect) = (Some(other), false);
            return false;
        }
        if !self.held_on_redirect {
            tracing::info!("pvp defense: {id} redirects, holding fire until it ends");
            self.held_on_redirect = true;
        }
        true
    }

    /// The ammo row the killer fights with: the laser (by Use RSB, Use SAB and the list), DCR-250
    /// first then in turn with the damage rocket every 5 s, the launcher's and the cannon's best
    /// allowed; none allowed: the loaded one stays.
    fn ammo_row(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        ship: &Ship,
        now: Ms,
    ) -> NpcRow {
        let here = hero.motion.at(now);
        // Ammo: DCR-250 first, then DCR-250 and the damage rocket in turn every 5 s.
        let damage = damage_rocket(world, s);
        let dcr = s.use_dcr && allowed(&s.rockets, DCR);
        let rocket = match (dcr, damage) {
            (true, Some(damage)) => {
                let on_dcr = match self.rocket {
                    Some((dcr, at)) if now <= at + ROCKET_SWAP => dcr,
                    Some((dcr, _)) => !dcr,
                    None => true,
                };
                if self.rocket.is_none_or(|(was, _)| was != on_dcr) {
                    self.rocket = Some((on_dcr, now));
                }
                Some(if on_dcr { DCR } else { damage })
            }
            (true, None) => Some(DCR),
            (false, damage) => damage,
        };
        let near = |range| {
            (self.attackers(world, hero, range, now)).count()
                + (world.ships.values())
                    .filter(|o| {
                        !o.npc
                            && o.kind(hero.faction) == ShipKind::Enemy
                            && !self.hit_by.contains(&o.user_id)
                            && !o.fires_at(hero.user_id)
                            && distance(here, o.motion.at(now)) <= range
                    })
                    .count()
        };
        let slug = (!s.cannon_ammo.is_empty())
            .then(|| {
                let order = slugs(near(GROUP_RANGE) >= 2);
                let order: Vec<&str> = order.iter().map(String::as_str).collect();
                first_allowed(world, &s.cannon_ammo, &order).map(str::to_owned)
            })
            .flatten();
        let laser = laser(world, s, hero.shield_share(), Some(ship))
            .or_else(|| loaded(world, "ammunition_laser_"));
        NpcRow {
            kill: true,
            radius: RADIUS,
            laser: laser.clone(),
            rocket: rocket
                .map(str::to_owned)
                .or_else(|| loaded(world, "ammunition_rocket_")),
            launcher: first_allowed(world, &s.launcher_ammo, &LAUNCHERS)
                .map(str::to_owned)
                .or_else(|| loaded(world, "ammunition_rocketlauncher_")),
            particle: slug.or_else(|| loaded(world, "ammunition_slug_")),
            flags: vec![NpcFlag::NoSab],
            ..NpcRow::default()
        }
    }

    /// Fights `id`: config, ammo, items, P.E.T., movement, attack.
    fn fight(&mut self, world: &World, profile: &Profile, id: i32, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let s = &profile.behaviours.pvp_defense;
        let holding = self.hold_fire(world, hero, s, now);
        let id = self.attacker.unwrap_or(id);
        let ship = &world.ships[&id];
        let (here, there) = (hero.motion.at(now), ship.motion.at(now));
        let hp = hero.hull_share();
        let formation = self.formation(world, hero, s, ship, now);
        // The config, with Switch ship config only; the formation its own, not the mode's.
        if s.switch_config {
            orders.mode = Some(ShipMode {
                config: self.config(world, hero, s, now),
                formation: Some(formation),
            });
        }
        let fought = self.ammo_row(world, hero, s, ship, now);
        let laser = fought.laser.clone();
        let away = distance(here, there);
        let kiting = formation == Formation::Diamond;
        self.items(world, hero, s, id, hp, away, kiting, now, orders);
        self.techs(world, hero, s, id, false, now, orders);
        self.pet(s, hp, now);
        // Movement every 500 ms, the last point kept meanwhile.
        if due(self.moved_at, MOVE_GAP, now) {
            self.moved_at = Some(now);
            self.point = Some(if kiting {
                let rsb = world
                    .menu
                    .get(RSB)
                    .is_some_and(|i| i.count >= 1 && i.activatable);
                along(there, here, if rsb { KITE_RSB } else { KITE })
            } else {
                self.zig_zag(here, there, now, ZIG_ZAG)
            });
        }
        orders.move_to = self.point;
        let killer = self
            .killer
            .get_or_insert_with(|| NpcKiller::new(u64::from(id.unsigned_abs())));
        killer.host = Host {
            row: Some(row_for(npc_key(&ship.name), fought)),
            laser,
            rsb: Some(false),
            ..Host::default()
        };
        if holding {
            killer.aim(None);
            orders.stop_firing = true;
            return;
        }
        killer.aim(Some(id));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        killer.fight(world, profile, &areas, now, Fight::Still, orders);
    }

    /// The items: after 600 ms, the first of ISH, Orcus, Energy Leech, the Spectrum's ability,
    /// Fortify, EMP that should go; else SMB within its distance; then PLD-8 while attacking.
    #[allow(clippy::too_many_arguments)]
    fn items(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        id: i32,
        hp: f64,
        away: f64,
        kiting: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !due(self.item_at, ITEM_GAP, now) {
            return;
        }
        let attacking = world.attacking == Some(id);
        let hurt = self.hp.fell(now, HURT);
        let hit = hurt || self.shield.fell(now, HURT);
        let ish_on = world
            .menu
            .get(ISH)
            .is_some_and(|i| i.available && i.selected);
        let emp = s.use_emp
            && !ish_on
            && self.emp_at.is_none_or(|t| now > t + EMP_GAP)
            && away < EMP_RANGE
            && targeted(world, hero)
            && hurt;
        let ready = |item: &'static str| world.ready(item).then_some(item);
        let here = hero.motion.at(now);
        let fortify = s.use_ship_ability
            && hp <= ABILITY_HP
            && hit
            && !self.flee_likely(world, hero, s, now)
            && tactics::root_ok(
                s,
                self.nearest_hostile(world, hero, now),
                self.enemy_mine(world, here, false),
                kiting,
            );
        let first = [
            (s.use_ish && hp <= ISH_HP && away < ISH_RANGE && hurt).then(|| ready(ISH)),
            (s.use_orcus && hp <= ORCUS_HP && attacking).then(|| ready(ORCUS)),
            (hp <= LEECH_HP && attacking).then(|| tech(world, s, PvpTech::EnergyLeech)),
            (s.use_ship_ability && hp <= ABILITY_HP).then(|| ready(SPECTRUM)),
            fortify.then(|| ready(FORTIFY)),
            emp.then(|| ready(EMP)),
        ]
        .into_iter()
        .flatten()
        .flatten()
        .next();
        if let Some(item) = first {
            orders.use_items.push(item.to_owned());
            self.item_at = Some(now);
            if item == EMP {
                self.emp_at = Some(now);
            }
            return;
        }
        if s.use_smb && away <= SMB_RANGE && world.ready(SMB) {
            orders.use_items.push(SMB.to_owned());
            self.item_at = Some(now);
        }
        if attacking
            && allowed(&s.rockets, PLD8)
            && world.ready(PLD8)
            && due(self.pld_at, PLD_GAP, now)
        {
            orders.use_items.push(PLD8.to_owned());
            self.pld_at = Some(now);
        }
    }

    /// A flee by the attacker count is coming: Flee at this many attackers reached within 1500.
    fn flee_likely(&self, world: &World, hero: &Hero, s: &PvpDefenseSettings, now: Ms) -> bool {
        s.flee_at_attackers > 0
            && self.attackers(world, hero, ATTACKER_RANGE, now).count()
                >= s.flee_at_attackers as usize
    }

    /// The nearest enemy player or attacker.
    fn nearest_hostile(&self, world: &World, hero: &Hero, now: Ms) -> f64 {
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|o| {
                !o.npc
                    && (o.kind(hero.faction) == ShipKind::Enemy
                        || self.hit_by.contains(&o.user_id)
                        || o.fires_at(hero.user_id))
            })
            .map(|o| distance(here, o.motion.at(now)))
            .fold(f64::MAX, f64::min)
    }

    /// A tech or special ammo the lists allow, ready and not asked for in the last 500 ms.
    fn fire(
        &mut self,
        world: &World,
        s: &PvpDefenseSettings,
        item: &'static str,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let listed = if item.starts_with("ammunition_") {
            allowed(&s.rockets, item)
        } else {
            true
        };
        if !listed || !world.ready(item) || !due(self.asked.get(item).copied(), TECH_GAP, now) {
            return false;
        }
        self.asked.insert(item, now);
        orders.use_items.push(item.to_owned());
        true
    }

    /// The first ready item of a ticked tech.
    fn fire_tech(
        &mut self,
        world: &World,
        s: &PvpDefenseSettings,
        which: PvpTech,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        s.techs.contains(&which)
            && (tech_items(which).iter()).any(|item| self.fire(world, s, item, now, orders))
    }

    /// The techs and special rockets, each when it should go: Shield Backup with our shield at
    /// 15% under fire, Battle Repair Bot at half HP under fire, the Anti-mine Transmitter with an
    /// enemy damage mine within 400 (not under the Insta-shield), Speed Burst or Burning Trail
    /// fleeing a chaser within 700; then, attacking, Precision Targeter, and within 600 Chain
    /// Impulse, the blob, K-300M, SP-100X (SR-5 within 525 against a shielded target while ours
    /// is low), R-IC3 within 800 on a runner or a target at 35% HP.
    #[allow(clippy::too_many_arguments)]
    fn techs(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        id: i32,
        fleeing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(foe) = world.ships.get(&id) else {
            return;
        };
        let here = hero.motion.at(now);
        let away = distance(here, foe.motion.at(now));
        let hit = self.hp.fell(now, HURT) || self.shield.fell(now, HURT);
        let running = (self.target_dist).is_some_and(|was| away > was + 20.0) && away > RUNNER;
        self.target_dist = Some(away);
        if hero.shield_share() <= BACKUP_SHIELD && hit {
            self.fire_tech(world, s, PvpTech::BackupShields, now, orders);
        }
        if hero.hull_share() <= REPAIR_BOT_HP && hit {
            self.fire_tech(world, s, PvpTech::BattleRepairBot, now, orders);
        }
        if !world.hero_has(effect::INVINCIBILITY)
            && self.enemy_mine(world, here, true) <= ANTI_MINE_RANGE
        {
            self.fire_tech(world, s, PvpTech::AntiMineTransmitter, now, orders);
        }
        if fleeing && away <= CHASER_RANGE {
            self.fire_tech(world, s, PvpTech::SpeedBurst, now, orders);
            self.fire_tech(world, s, PvpTech::BurningTrail, now, orders);
        }
        if fleeing || world.attacking != Some(id) {
            return;
        }
        self.fire_tech(world, s, PvpTech::PrecisionTargeter, now, orders);
        if away <= LASER_RANGE {
            self.fire_tech(world, s, PvpTech::ChainImpulse, now, orders);
            self.fire_tech(world, s, PvpTech::ExplosiveChargingBlob, now, orders);
            self.fire(world, s, K300M, now, orders);
            self.fire(world, s, SP100X, now, orders);
            let foe_shield = foe
                .shield
                .map_or(0.0, |(sh, max)| ratio(sh.into(), max.max(sh).into()));
            if away <= SR5_RANGE
                && foe_shield > SR5_ENEMY_SHIELD
                && hero.shield_share() < SR5_OWN_SHIELD
            {
                self.fire(world, s, SR5, now, orders);
            }
        }
        if (running || foe.hull_share() <= RIC_ENEMY_HP) && away <= RIC_RANGE {
            self.fire(world, s, RIC3, now, orders);
        }
    }
    /// The P.E.T., every 5 s: HP-Link at 75% HP, else Guard.
    fn pet(&mut self, s: &PvpDefenseSettings, hp: f64, now: Ms) {
        if !due(self.pet_at, PET_GAP, now) {
            return;
        }
        let gear = if s.pet_hp_link && hp <= HP_LINK_HP {
            Some(gear::HP_LINK)
        } else {
            s.pet_guard_on_attack.then_some(gear::GUARD)
        };
        if gear.is_some() {
            (self.gear, self.pet_at) = (gear, Some(now));
        }
    }

    /// The zig-zag's point: `off` (560) off the attacker toward the hero, swung 300 to one side
    /// or the other (and up to 50 either way), the side flipping on the moves that fall in an
    /// even turn window.
    fn zig_zag(&mut self, here: (i32, i32), there: (i32, i32), now: Ms, off: f64) -> (i32, i32) {
        if (now / ZIG_ZAG_TURN).is_multiple_of(2) {
            self.zig_left = !self.zig_left;
        }
        let side = if self.zig_left {
            ZIG_ZAG_WIDTH
        } else {
            -ZIG_ZAG_WIDTH
        };
        let offset = side + self.rng.unit() * 100.0 - 50.0;
        let (dx, dy) = (f64::from(here.0 - there.0), f64::from(here.1 - there.1));
        let d = dx.hypot(dy);
        let (ux, uy) = if d < 1.0 {
            (1.0, 0.0)
        } else {
            (dx / d, dy / d)
        };
        (
            there.0 + (ux * off - uy * offset) as i32,
            there.1 + (uy * off + ux * offset) as i32,
        )
    }

    /// A flee begins: with Cloak on flee an EMP and a cloak first, then on as
    /// [`Self::fleeing`].
    fn start_flee(
        &mut self,
        world: &World,
        profile: &Profile,
        hero: &Hero,
        why: String,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.pvp_defense;
        tracing::info!("pvp defense: fleeing ({why}) by {:?}", s.escape_method);
        if s.cloak_on_flee
            && let Some(cloak) = CLOAKS.into_iter().find(|c| world.ready(c))
        {
            if world.ready(EMP) {
                orders.use_items.push(EMP.to_owned());
            }
            orders.use_items.push(cloak.to_owned());
        }
        (self.point, self.moved_at, self.mine_at) = (None, None, None);
        self.flee = Some(Flee {
            since: now,
            map: world.map_id,
            why,
            by: s.escape_method,
            to: None,
            jumped_at: None,
        });
        self.fleeing(world, profile, hero, now, orders)
    }

    /// Where to flee to (and whether it's a portal): through the portal toward home, else the one
    /// leading away from the chaser, never back where attackers were left nor where we came
    /// from while another will do; on our own X-1 and X-8 the base when it's near or nearer than
    /// the portal. `None`: straight away.
    fn escape(
        &self,
        world: &World,
        hero: &Hero,
        chaser: Option<(i32, i32)>,
        now: Ms,
    ) -> Option<((i32, i32), bool)> {
        let here = hero.motion.at(now);
        let map = world.map_id?;
        let atlas = Atlas::known();
        let home = company::home_map(hero.faction);
        let jumps = |from| home.and_then(|home| atlas.jumps_through(from, home, |_| true));
        let gates: Vec<Gate> = (safety::escape_portals(world).into_iter())
            .map(|at| {
                let to = atlas.leads_to(map, at.0, at.1);
                Gate {
                    at,
                    toward_home: (to.and_then(jumps))
                        .zip(jumps(map))
                        .is_some_and(|(there, here)| there < here),
                    hostile: to.is_some_and(|to| self.hostile_maps.contains(&to)),
                    came_from: to.is_some() && to == self.came_from,
                }
            })
            .collect();
        let portal = pick_gate(&gates, here, chaser).map(|g| g.at);
        let own = [1, 8].map(|slot| company::company_map(slot, hero.faction));
        let base = (safety::bases(world)).nearest(here, |&b| b).filter(|&b| {
            own.contains(&Some(map))
                && prefer_base(
                    distance(here, b),
                    portal.map_or(f64::INFINITY, |p| distance(here, p)),
                )
        });
        base.map(|b| (b, false)).or(portal.map(|p| (p, true)))
    }

    /// Fleeing: in the flee config and WHEEL, a mine every 4 s, the techs (Speed Burst and
    /// Burning Trail with the chaser near). Away: 1000 straight off the attacker every 500 ms,
    /// over once nobody targets the hero, it is 1500 away or after 15 s. Portal: to the portal,
    /// jumping within 500 and (Keep flying through the portal while jumping) flying on 1500 past
    /// it away from the chaser while the jump charges, else circling it; over on the other side
    /// (the map left hostile when an attacker was within 2000). The base: over once nobody
    /// targets the hero. Either given up after a minute.
    fn fleeing(
        &mut self,
        world: &World,
        profile: &Profile,
        hero: &Hero,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.pvp_defense;
        let Some(flee) = &self.flee else { return false };
        let (since, from, jumped_at, to, by) =
            (flee.since, flee.map, flee.jumped_at, flee.to, flee.by);
        if world.map_id != from {
            if let Some(from) = from {
                if self.hostile_near {
                    tracing::info!("pvp defense: attackers left on {from}, not going back");
                    self.hostile_maps.insert(from);
                }
                self.came_from = Some(from);
            }
            self.stand_down("fled through the portal", Some((s, now)));
            return self.hold.is_some();
        }
        let here = hero.motion.at(now);
        self.hostile_near = (world.ships.values()).any(|o| {
            self.hostile(o, hero, s, now) && distance(here, o.motion.at(now)) <= TARGET_RANGE
        });
        if self.mine_at.is_none_or(|at| now > at + MINE_GAP) {
            if let Some(mine) = flee_mine(world, s) {
                self.drop_mine(mine, here, now, orders);
            }
            self.mine_at = Some(now);
        }
        let chaser = (self.attacker.and_then(|id| world.ships.get(&id))).map(|s| s.motion.at(now));
        let away = chaser.map_or(9999.0, |there| distance(here, there));
        if let Some(id) = self.attacker {
            self.techs(world, hero, s, id, true, now, orders);
        }
        let config = match world.config {
            Some(c) if c != s.flee_mode.config => {
                let refused = self.guard(world, hero, s, s.flee_mode.config, c, true, now);
                if refused.is_some() {
                    c
                } else {
                    s.flee_mode.config
                }
            }
            _ => s.flee_mode.config,
        };
        orders.mode = Some(ShipMode {
            config,
            formation: Some(Formation::Wheel),
        });
        let to = to.unwrap_or_else(|| {
            let to = (by == EscapeMethod::Portal)
                .then(|| self.escape(world, hero, chaser, now))
                .flatten();
            if let Some(flee) = &mut self.flee {
                flee.to = Some(to);
            }
            to
        });
        let why = match to {
            Some((portal, true)) => {
                let near = distance(here, portal);
                let charging = !due(jumped_at, JUMP_CHARGE, now);
                orders.move_to = Some(if s.run_through_portal && charging {
                    // On past it, away from the chaser (else on the way we came).
                    along(portal, chaser.unwrap_or(here), -RUN_THROUGH)
                } else if near > PORTAL_CIRCLE {
                    portal
                } else {
                    let (dx, dy) = (f64::from(here.0 - portal.0), f64::from(here.1 - portal.1));
                    let angle = dy.atan2(dx) + 1.0;
                    (
                        portal.0 + (angle.cos() * PORTAL_CIRCLE) as i32,
                        portal.1 + (angle.sin() * PORTAL_CIRCLE) as i32,
                    )
                });
                if near <= JUMP_RANGE && due(jumped_at, JUMP_RETRY, now) {
                    orders.jump = true;
                    if let Some(flee) = &mut self.flee {
                        flee.jumped_at = Some(now);
                    }
                }
                (now > since + ESCAPE_TIMEOUT).then_some("timeout")
            }
            Some((base, false)) => {
                orders.move_to = Some(base);
                if !targeted(world, hero) {
                    Some("enemy disengaged")
                } else {
                    (now > since + ESCAPE_TIMEOUT).then_some("timeout")
                }
            }
            None => {
                if let Some(there) = chaser
                    && self.moved_at.is_none_or(|at| now > at + MOVE_GAP)
                {
                    self.point = Some(along(here, there, -FLEE_STEP));
                    self.moved_at = Some(now);
                }
                orders.move_to = self.point;
                if !targeted(world, hero) {
                    Some("enemy disengaged")
                } else if away > SAFE {
                    Some("safe distance")
                } else {
                    (now > since + FLEE_TIMEOUT).then_some("timeout")
                }
            }
        };
        let Some(why) = why else { return true };
        self.stand_down(
            &format!("flee over: {why}, {} away", away as i32),
            Some((s, now)),
        );
        self.hold.is_some()
    }

    /// Holding after a fight: still, not firing, the config left as is. A hostile hitting it, or
    /// targeting it within 1500 after the first second, resumes the fight; quiet for Hold after
    /// a fight for with nobody hostile within 3000 and HP (and shield) back at half, it hands
    /// back. `false` once handed back or resumed (the fight then goes on in this tick).
    fn holding(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        hits: &[HeroHit],
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hold) = &self.hold else {
            return false;
        };
        let (since, mut quiet_since) = (hold.since, hold.quiet_since);
        let here = hero.motion.at(now);
        let this = &*self;
        let hostile = |range: f64| {
            (world.ships.values()).filter(move |ship| {
                this.hostile(ship, hero, s, now) && distance(here, ship.motion.at(now)) <= range
            })
        };
        let near = hostile(HOLD_CLEAR).next().is_some();
        if near {
            quiet_since = now;
        }
        let back = self.hit_by_enemy(world, hero, s, hits, now).or_else(|| {
            (now >= since + HOLD_MIN)
                .then(|| {
                    hostile(HOLD_REENGAGE)
                        .find(|ship| ship.fires_at(hero.user_id))
                        .map(|ship| ship.user_id)
                })
                .flatten()
        });
        let quiet = now.saturating_sub(quiet_since) as f64 / 1000.0;
        let shield = (hero.shield_max > 0).then(|| hero.shield_share());
        match hold_step(back.is_some(), quiet, hero.hull_share(), shield, near, s) {
            HoldStep::Resume => {
                let id = back.unwrap_or_default();
                tracing::info!("pvp defense: {id} came back, resuming the fight");
                self.activate(id, now, false);
                false
            }
            HoldStep::Release => {
                tracing::info!("pvp defense: hold over, handing back");
                self.hold = None;
                false
            }
            HoldStep::Wait if now > since + secs(s.post_fight_hold_s) + HOLD_CAP => {
                tracing::info!("pvp defense: hold over after {} s", (now - since) / 1000);
                self.hold = None;
                false
            }
            HoldStep::Wait => {
                if let Some(hold) = &mut self.hold {
                    hold.quiet_since = quiet_since;
                    orders.stop = !hold.stopped;
                    hold.stopped = true;
                }
                orders.stop_firing = true;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::AttackerGroup;
    use crate::game::testing::world_with;
    use crate::game::world::MenuItem;
    use orbiter_protocol::AttackTypeModuleAttackType;

    fn on() -> Profile {
        let mut profile = Profile::default();
        profile.behaviours.pvp_defense.enabled = true;
        profile.behaviours.pvp_defense.post_fight_hold_s = 0;
        profile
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

    fn hit(world: &mut World, attacker: i32, victim: i32, damage: i32, at: Ms) {
        let laser = Some(AttackTypeModuleAttackType::LASER);
        world.note_hero_hit(attacker, victim, damage, laser, at);
    }

    #[test]
    fn fights_back_an_enemy_that_shoots_and_stands_down_once_quiet() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (3, 1400, "ship_goliath", 1)]);
        let profile = on();
        let mut d = PvpDefense::default();
        // Nobody shoots: nothing.
        assert!(!d.tick(&world, &profile, 0, &mut Orders::default()));
        // Our own company shooting: not ours to fight back.
        world.ships.get_mut(&3).unwrap().laser_target = Some(1);
        assert!(!d.tick(&world, &profile, 100, &mut Orders::default()));
        world.ships.get_mut(&3).unwrap().laser_target = None;
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 200, &mut orders));
        // The fight config, in the rules' formation while no formation is known to be flown.
        let mode = orders.mode.unwrap();
        assert_eq!(
            mode.config,
            profile.behaviours.pvp_defense.fight_mode.config
        );
        assert_eq!(mode.formation, Some(Formation::Pincer));
        assert!(orders.move_to.is_some());
        assert_eq!(d.pet_gear(), Some(gear::GUARD));
        assert!(d.pet_out());
        // Quiet: counted once a second from 5 s after the activation, 8 counts.
        world.ships.get_mut(&2).unwrap().laser_target = None;
        let mut now = 300;
        while d.tick(&world, &profile, now, &mut Orders::default()) {
            now += 100;
        }
        assert_eq!(now, 200 + 5000 + 7 * 1000);
        assert!(!d.active());
    }

    #[test]
    fn a_hit_alone_activates_it() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        let profile = on();
        let mut d = PvpDefense::default();
        hit(&mut world, 2, 1, 500, 0);
        assert!(d.tick(&world, &profile, 100, &mut Orders::default()));
        assert_eq!(d.attacker, Some(2));
    }

    #[test]
    fn our_company_hitting_us_is_fled_from_unless_ticked_and_then_shot_only_while_it_hits() {
        let mut world = world_with(&[(3, 1400, "ship_goliath", 1)]);
        let mut profile = on();
        let mut d = PvpDefense::default();
        world.ships.get_mut(&3).unwrap().laser_target = Some(1);
        hit(&mut world, 3, 1, 500, 0);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 100, &mut orders));
        assert_eq!(d.attacker, Some(3));
        assert!(d.flee.is_some(), "never shot, fled from");
        // Ticked: fought back while it keeps hitting.
        profile.behaviours.pvp_defense.respond_to =
            vec![AttackerGroup::EnemyCompany, AttackerGroup::SameCompany];
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 100, &mut Orders::default()));
        assert!(d.flee.is_none());
        // 8 s on with no hit: no longer one to shoot.
        assert!(d.tick(&world, &profile, 8100, &mut Orders::default()));
        assert!(d.flee.is_some());
    }

    #[test]
    fn an_enemy_is_not_taken_on_with_enemies_unticked_until_it_hits() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        let mut profile = on();
        profile.behaviours.pvp_defense.respond_to = vec![];
        let mut d = PvpDefense::default();
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        assert!(!d.tick(&world, &profile, 0, &mut Orders::default()));
        hit(&mut world, 2, 1, 500, 100);
        assert!(d.tick(&world, &profile, 200, &mut Orders::default()));
        assert!(d.flee.is_some());
    }

    #[test]
    fn keeps_fighting_while_its_damage_lands() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let profile = on();
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        world.ships.get_mut(&2).unwrap().laser_target = None;
        world.attacking = Some(2);
        let mut hull = 100_000;
        for now in (100..20_000).step_by(100) {
            hull -= 10;
            world.ships.get_mut(&2).unwrap().hull = Some((hull, 100_000));
            assert!(d.tick(&world, &profile, now, &mut Orders::default()));
        }
    }

    #[test]
    fn no_mode_without_switch_config() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        profile.behaviours.pvp_defense.switch_config = false;
        let mut orders = Orders::default();
        assert!(PvpDefense::default().tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.mode, None);
    }

    #[test]
    fn the_rules_pick_the_formation_from_both_ships() {
        let s = PvpDefenseSettings::default();
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        let d = PvpDefense::default();
        let set = |world: &mut World, hp: i64, shield: i32, max: i32| {
            let hero = world.hero.as_mut().unwrap();
            (hero.hitpoints, hero.hitpoints_max) = (hp, 100);
            (hero.shield, hero.shield_max) = (shield, max);
        };
        let pick = |world: &World, d: &PvpDefense| {
            d.rules_formation(world.hero.as_ref().unwrap(), &s, world.ships.get(&2), 0)
        };
        // At Flee below HP: HEART; at 14% HP, DIAMOND with a strong shield.
        set(&mut world, 10, 90_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Heart);
        set(&mut world, 14, 90_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Diamond);
        set(&mut world, 14, 10_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Heart);
        // Healthy: MOTH against a strong enemy shield, CRAB with ours strong, else PINCER.
        set(&mut world, 90, 90_000, 100_000);
        world.ships.get_mut(&2).unwrap().shield = Some((80, 100));
        assert_eq!(pick(&world, &d), Formation::Moth);
        world.ships.get_mut(&2).unwrap().shield = Some((30, 100));
        assert_eq!(pick(&world, &d), Formation::Crab);
        set(&mut world, 90, 40_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Pincer);
        // Enemy shield down and hurt: DRILL.
        world.ships.get_mut(&2).unwrap().shield = Some((10, 100));
        world.ships.get_mut(&2).unwrap().hull = Some((50, 100));
        assert_eq!(pick(&world, &d), Formation::Drill);
    }

    #[test]
    fn races_the_owned_formations_once_damage_flows_both_ways() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.ships.get_mut(&2).unwrap().hull = Some((50_000, 200_000));
        give(&mut world, Formation::Standard.item(), 1);
        give(&mut world, Formation::Drill.item(), 1);
        world.formation = Some(Formation::Standard.item().to_owned());
        // No shield to lose: DRILL's shield cut is free, its damage not.
        let hero = world.hero.as_mut().unwrap();
        (hero.hitpoints, hero.hitpoints_max) = (200_000, 200_000);
        (hero.shield, hero.shield_max) = (0, 0);
        let mut profile = on();
        profile.behaviours.pvp_defense.style = DefenseStyle::Fight;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        for at in (100..1000).step_by(100) {
            hit(&mut world, 2, 1, 1000, at);
            hit(&mut world, 1, 2, 1000, at);
        }
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 1000, &mut orders));
        assert_eq!(orders.mode.unwrap().formation, Some(Formation::Drill));
    }

    #[test]
    fn items_one_every_600_ms_and_the_emp_only_close_and_hurt() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.attacking = Some(2);
        for item in [ISH, EMP, LEECH, ORCUS, PLD8] {
            give(&mut world, item, 100);
        }
        let mut profile = on();
        profile.behaviours.pvp_defense.use_smb = false;
        profile.behaviours.pvp_defense.style = DefenseStyle::Fight;
        let mut d = PvpDefense::default();
        let used = |world: &World, d: &mut PvpDefense, now| {
            let mut orders = Orders::default();
            d.tick(world, &profile, now, &mut orders);
            orders.use_items
        };
        // Healthy: PLD-8 only, while attacking.
        assert_eq!(used(&world, &mut d, 0), [PLD8]);
        // At 35%, losing HP, 500 away: ISH (800) first, then Orcus, Leech; then the EMP.
        world.hero.as_mut().unwrap().hitpoints = 350;
        assert_eq!(used(&world, &mut d, 100), [ISH]);
        world.menu.remove(ISH);
        assert!(used(&world, &mut d, 600).is_empty());
        assert_eq!(used(&world, &mut d, 800)[0], ORCUS);
        world.menu.remove(ORCUS);
        assert_eq!(used(&world, &mut d, 1400)[0], LEECH);
        world.menu.remove(LEECH);
        // The HP no longer falling: no EMP.
        assert_eq!(used(&world, &mut d, 4000), [PLD8]);
        world.hero.as_mut().unwrap().hitpoints = 340;
        assert_eq!(used(&world, &mut d, 4100)[0], EMP);
        world.hero.as_mut().unwrap().hitpoints = 330;
        assert_eq!(used(&world, &mut d, 5000), [PLD8]);
    }

    #[test]
    fn mixed_flees_straight_away_at_low_hp_and_fight_never_flees() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        give(&mut world, SLM, 10);
        give(&mut world, DDM, 10);
        let mut profile = on();
        profile.behaviours.pvp_defense.escape_method = EscapeMethod::Away;
        world.hero.as_mut().unwrap().hitpoints = 100;
        let mut fight = profile.clone();
        fight.behaviours.pvp_defense.style = DefenseStyle::Fight;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &fight, 0, &mut Orders::default()));
        assert!(d.flee.is_none());
        let mut d = PvpDefense::default();
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.move_to, Some((0, 1000)));
        assert_eq!(orders.use_items, [SLM]);
        let mode = orders.mode.unwrap();
        assert_eq!(mode.config, profile.behaviours.pvp_defense.flee_mode.config);
        assert_eq!(mode.formation, Some(Formation::Wheel));
        assert!(!d.pet_out());
        // Still targeted, still close: on for 15 s, then back.
        assert!(d.tick(&world, &profile, 15_000, &mut Orders::default()));
        assert!(!d.tick(&world, &profile, 15_100, &mut Orders::default()));
        assert!(!d.active());
        // Back in after the cooldown; nobody targeting it any more: back at once.
        assert!(d.tick(&world, &profile, 18_100, &mut Orders::default()));
        world.ships.get_mut(&2).unwrap().laser_target = None;
        assert!(!d.tick(&world, &profile, 18_200, &mut Orders::default()));
    }

    /// The hero low on 1-3, a gate home at (2000, 11 500) and a nearer one away from it, an enemy
    /// 500 off firing.
    fn portal_world() -> World {
        use crate::game::testing::{gate, hero, spawn, with_hero};
        use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};
        let mut world = with_hero(ShipInitializationCommand {
            x: 16_000,
            y: 11_000,
            hitPoints: 50,
            hitMax: 1000,
            ..hero(3)
        });
        gate(&mut world, 10, (2000, 11_500), 1);
        gate(&mut world, 11, (18_500, 11_500), 1);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 2,
                userName: "p2".into(),
                typeId: "ship_goliath".into(),
                x: 16_500,
                y: 11_000,
                factionId: 2,
                ..Default::default()
            },
        );
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world
    }

    #[test]
    fn flees_through_the_portal_toward_home() {
        let mut world = portal_world();
        let profile = on();
        let mut d = PvpDefense::default();
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.move_to, Some((2000, 11_500)));
        assert!(!orders.jump);
        // Within 500 of the portal: through it.
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(2450, 11_500);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 500, &mut orders));
        assert!(orders.jump);
        // Out on 1-2: the flee is over.
        world.map_id = Some(2);
        assert!(!d.tick(&world, &profile, 4000, &mut Orders::default()));
        assert!(!d.active());
    }

    #[test]
    fn flies_on_past_the_portal_while_the_jump_charges() {
        let run = |through: bool| {
            let mut world = portal_world();
            let mut profile = on();
            profile.behaviours.pvp_defense.run_through_portal = through;
            let mut d = PvpDefense::default();
            assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
            world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(2050, 11_500);
            let mut orders = Orders::default();
            assert!(d.tick(&world, &profile, 500, &mut orders));
            assert!(orders.jump);
            let mut orders = Orders::default();
            assert!(d.tick(&world, &profile, 1000, &mut orders));
            orders.move_to.unwrap()
        };
        // On: 1500 past it, away from the chaser (east of it).
        let (x, _) = run(true);
        assert!((400..=600).contains(&x), "{x}");
        // Off: circling it.
        let at = run(false);
        assert!(distance(at, (2000, 11_500)) <= 151.0, "{at:?}");
    }

    #[test]
    fn holds_fire_on_a_redirect_or_shoots_another_attacker() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (4, 1800, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.ships.get_mut(&4).unwrap().laser_target = Some(1);
        world.ships.get_mut(&4).unwrap().hull = Some((90, 100));
        world.ships.get_mut(&2).unwrap().hull = Some((40, 100));
        let mut profile = on();
        profile.behaviours.pvp_defense.style = DefenseStyle::Fight;
        let mut d = PvpDefense::default();
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        assert_eq!(d.attacker, Some(2));
        assert!(!orders.stop_firing);
        // 2 redirects: 4 instead.
        world.effects.insert(2, [81].into());
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 100, &mut orders));
        assert_eq!(d.attacker, Some(4));
        assert!(!orders.stop_firing);
        // 4 gone: no fire until it ends.
        world.ships.remove(&4);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 1200, &mut orders));
        assert_eq!(d.attacker, Some(2));
        assert!(orders.stop_firing);
        world.effects.remove(&2);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 1300, &mut orders));
        assert!(!orders.stop_firing);
        // Off: fired at all the same.
        profile.behaviours.pvp_defense.hold_fire_on_redirect = false;
        world.effects.insert(2, [81].into());
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 2500, &mut orders));
        assert!(!orders.stop_firing);
    }

    #[test]
    fn the_ammo_row_follows_the_lists() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        give(&mut world, RSB, 100);
        give(&mut world, IDB, 1500);
        give(&mut world, RB, 5000);
        give(&mut world, UCB, 10_000);
        give(&mut world, "ammunition_laser_sab-50", 10_000);
        let mut s = PvpDefenseSettings::default();
        let foe = world.ships.get(&2).cloned().map(|mut f| {
            f.shield = Some((50, 100));
            f
        });
        let pick = |world: &World, s: &PvpDefenseSettings, own| laser(world, s, own, foe.as_ref());
        // Too few RSB: IDB-125 while 1000 are left, then RB-214, then x4.
        assert_eq!(pick(&world, &s, 1.0).as_deref(), Some(IDB));
        world.menu.get_mut(IDB).unwrap().count = 900;
        assert_eq!(pick(&world, &s, 1.0).as_deref(), Some(RB));
        world.menu.get_mut(RB).unwrap().count = 1000;
        assert_eq!(pick(&world, &s, 1.0).as_deref(), Some(UCB));
        // RSB once 200 are left.
        world.menu.get_mut(RSB).unwrap().count = 500;
        assert_eq!(pick(&world, &s, 1.0).as_deref(), Some(RSB));
        // Use SAB: our shield below half, theirs at a tenth or more.
        s.use_rsb = false;
        s.use_sab = true;
        assert_eq!(
            pick(&world, &s, 0.3).as_deref(),
            Some("ammunition_laser_sab-50")
        );
        assert_eq!(pick(&world, &s, 0.6).as_deref(), Some(UCB));
        // Not allowed: the best allowed one we have; none ticked, the loaded one stays.
        s.laser_ammo.retain(|a| a != UCB);
        assert_eq!(pick(&world, &s, 0.6).as_deref(), Some(IDB));
        s.laser_ammo.clear();
        assert_eq!(pick(&world, &s, 0.6), None);
        // DCR-250 and the damage rocket in turn every 5 s.
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        give(&mut world, DCR, 100);
        give(&mut world, DAMAGE_ROCKETS[0], 100);
        let mut profile = on();
        profile.behaviours.pvp_defense.style = DefenseStyle::Fight;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert_eq!(d.rocket, Some((true, 0)));
        assert!(d.tick(&world, &profile, 5000, &mut Orders::default()));
        assert_eq!(d.rocket, Some((true, 0)));
        assert!(d.tick(&world, &profile, 5100, &mut Orders::default()));
        assert_eq!(d.rocket, Some((false, 5100)));
        assert!(d.tick(&world, &profile, 10_200, &mut Orders::default()));
        assert_eq!(d.rocket, Some((true, 10_200)));
    }

    #[test]
    fn fortifies_only_with_nobody_close() {
        let fortified = |x: i32, use_fortify: bool| {
            let mut world = world_with(&[(2, x, "ship_goliath", 2)]);
            world.ships.get_mut(&2).unwrap().laser_target = Some(1);
            give(&mut world, FORTIFY, 1);
            let mut profile = on();
            profile.behaviours.pvp_defense.style = DefenseStyle::Fight;
            profile.behaviours.pvp_defense.use_fortify = use_fortify;
            let mut d = PvpDefense::default();
            assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
            world.hero.as_mut().unwrap().hitpoints = 500;
            let mut orders = Orders::default();
            assert!(d.tick(&world, &profile, 1000, &mut orders));
            orders.use_items.iter().any(|i| i == FORTIFY)
        };
        // 800 off: rooted; 600 off, or Use Fortify off: not.
        assert!(fortified(1800, true));
        assert!(!fortified(1600, true));
        assert!(!fortified(1800, false));
    }

    #[test]
    fn no_mine_without_use_mines() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        give(&mut world, SLM, 10);
        let mut s = PvpDefenseSettings::default();
        assert_eq!(flee_mine(&world, &s), Some(SLM));
        s.flee_mine = FleeMine::Damage;
        assert_eq!(flee_mine(&world, &s), Some(SLM));
        give(&mut world, DDM, 10);
        assert_eq!(flee_mine(&world, &s), Some(DDM));
        s.flee_mine = FleeMine::None;
        assert_eq!(flee_mine(&world, &s), None);
        s.flee_mine = FleeMine::Slow;
        s.use_mines = false;
        assert_eq!(flee_mine(&world, &s), None);
    }

    #[test]
    fn flee_style_runs_at_once_and_mixed_at_two_attackers() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (4, 1600, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert!(d.flee.is_none());
        world.ships.get_mut(&4).unwrap().laser_target = Some(1);
        assert!(d.tick(&world, &profile, 100, &mut Orders::default()));
        assert!(d.flee.is_some());
        profile.behaviours.pvp_defense.style = DefenseStyle::Flee;
        world.ships.get_mut(&4).unwrap().laser_target = None;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert!(d.flee.is_some());
    }

    #[test]
    fn finishes_off_a_nearly_dead_attacker_instead_of_losing_the_race() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.ships.get_mut(&2).unwrap().hull = Some((100_000, 100_000));
        let mut profile = on();
        profile.behaviours.pvp_defense.escape_method = EscapeMethod::Away;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        // Hit hard, hitting back little: the race is lost after 5 s.
        for at in (100..6000).step_by(100) {
            hit(&mut world, 2, 1, 1500, at);
        }
        world.hero.as_mut().unwrap().hitpoints = 600;
        assert!(d.tick(&world, &profile, 6000, &mut Orders::default()));
        assert!(d.flee.is_some());
        // The attacker nearly dead: back to the fight.
        world.ships.get_mut(&2).unwrap().hull = Some((20_000, 100_000));
        assert!(d.tick(&world, &profile, 6100, &mut Orders::default()));
        assert!(d.flee.is_none() && d.active());
    }

    #[test]
    fn targets_the_weakest_attacker() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (4, 1600, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.ships.get_mut(&2).unwrap().hull = Some((90, 100));
        world.ships.get_mut(&4).unwrap().hull = Some((40, 100));
        let mut profile = on();
        profile.behaviours.pvp_defense.flee_at_attackers = 0;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        assert_eq!(d.attacker, Some(2));
        hit(&mut world, 4, 1, 100, 500);
        assert!(d.tick(&world, &profile, 1100, &mut Orders::default()));
        assert_eq!(d.attacker, Some(4));
    }

    #[test]
    fn holds_after_the_fight_then_hands_back() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        profile.behaviours.pvp_defense.post_fight_hold_s = 20;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        // The attacker leaves: held, still and not firing.
        world.ships.remove(&2);
        assert!(d.tick(&world, &profile, 4000, &mut Orders::default()));
        assert!(d.hold.is_some() && !d.active());
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 5000, &mut orders));
        assert!(orders.stop && orders.stop_firing && orders.move_to.is_none());
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 5100, &mut orders));
        assert!(!orders.stop && orders.stop_firing);
        assert!(d.tick(&world, &profile, 23_900, &mut Orders::default()));
        assert!(!d.tick(&world, &profile, 24_000, &mut Orders::default()));
        assert!(d.hold.is_none());
    }

    #[test]
    fn a_hit_while_holding_resumes_the_fight() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        profile.behaviours.pvp_defense.post_fight_hold_s = 20;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        world.ships.get_mut(&2).unwrap().laser_target = None;
        let mut now = 100;
        while d.hold.is_none() {
            assert!(d.tick(&world, &profile, now, &mut Orders::default()));
            now += 100;
        }
        hit(&mut world, 2, 1, 100, now);
        assert!(d.tick(&world, &profile, now, &mut Orders::default()));
        assert!(d.active() && d.hold.is_none());
    }

    #[test]
    fn ignores_a_repeat_killer() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let profile = on();
        let mut d = PvpDefense::default();
        for at in [0, 10_000, 20_000] {
            assert!(d.tick(&world, &profile, at, &mut Orders::default()));
            world.death = Some(crate::game::world::Death {
                at: at + 10,
                killer: "p2".into(),
                cause: "PLAYER".into(),
                options: Vec::new(),
            });
            d.note_death(&world, &profile, at + 10);
            world.death = None;
        }
        assert!(!d.tick(&world, &profile, 25_000, &mut Orders::default()));
        assert!(d.tick(&world, &profile, 200_000, &mut Orders::default()));
    }

    #[test]
    fn zig_zags_560_off_side_to_side() {
        let mut d = PvpDefense {
            rng: Rng::new(1),
            ..PvpDefense::default()
        };
        // Even window: the side flips each move; odd: it stays.
        let a = d.zig_zag((1000, 1000), (1600, 1000), 0, ZIG_ZAG);
        let b = d.zig_zag((1000, 1000), (1600, 1000), 500, ZIG_ZAG);
        let c = d.zig_zag((1000, 1000), (1600, 1000), 1300, ZIG_ZAG);
        assert_eq!((a.0, b.0), (1040, 1040));
        assert!((a.1 - b.1).abs() >= 500);
        assert!((b.1 - c.1).abs() <= 100);
    }
}
