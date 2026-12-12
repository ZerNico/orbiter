//! PvP Defense: an enemy player opening fire on the hero (or hitting it) takes the module slot
//! ("Taking over the module slot to fight back"), at most once every 3 s. When attacked
//! decides: Flee runs at once, Fight fights and never runs, Mixed fights and runs at Flee below
//! HP, at Flee at this many attackers (players that hit or target us within 1500) unless clearly
//! winning the damage race, or once losing it (from 5 s on: the time to die over the time to
//! kill below 0.45). Finish off instead of fleeing keeps a Mixed fight on against one nearly dead
//! attacker while we're healthy.
//!
//! Fighting: the target by Target to shoot (re-picked every second), the fight config (the flee
//! config at 14% HP) in a formation raced each tick among those owned (the time to kill against
//! the time to die, from the last 30 s of damage), the rules' pick until there is damage both
//! ways; RSB, RB-214, x4 or LCB-10, DCR-250 and PLT-3030 in turn; its items under their HP or
//! distance, one every 600 ms; the P.E.T. on Guard or HP-Link; zig-zagging 560 off the attacker,
//! or holding off it in DIAMOND.
//!
//! Fleeing (WHEEL, the flee config; an EMP and a cloak first, a mine behind it): through a portal
//! toward home (the base on our own X-1 and X-8), or straight away for up to 15 s. Over, or
//! after the fight, it holds still for Hold after a fight for with no hostile player within 3000
//! and HP (and shield) back at half, then hands back; a hostile hitting it resumes the fight.
//! An attacker that kills the hero 3 times is ignored for 2 minutes (Use anti-push).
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
    DecisionMode, DefenseStyle, EscapeMethod, FleeMine, Formation, NpcFlag, NpcRow, Profile,
    PvpDefenseSettings, PvpTech, ShipKind, ShipMode, TargetChoice, fraction,
};
use crate::game::atlas::Atlas;
use crate::game::behaviours::pet::gear;
use crate::game::behaviours::safety;
use crate::game::bot::Orders;
use crate::game::company;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::items::{EMP, ISH, LCB, LEECH, ORCUS, PLD8, RSB, X4};
use crate::game::modules::npc_killer::{Fight, Host, row_for};
use crate::game::modules::{NpcKiller, npc_key};
use crate::game::pathfinder::obstacles;
use crate::game::rng::Rng;
use crate::game::world::{Hero, HeroHit, Ms, Ship, World, due, secs};
use formations::{SWITCH_GAIN, choose};
use tactics::{Gate, HoldStep, finish_off, flee_reason, hold_step, pick_gate, prefer_base};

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
/// Shield Backup below this shield share.
const BACKUP_SHIELD: f64 = 0.2;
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
/// Precision Targeter, Chain Impulse and the blob within the lasers' range.
const LASER_RANGE: f64 = 600.0;
/// Speed Burst and Burning Trail with a chaser this near.
const CHASER_RANGE: f64 = 1000.0;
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
/// Jumping within this of the portal, asking again this often.
const JUMP_RANGE: f64 = 200.0;
const JUMP_RETRY: Ms = 3000;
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
const RB: &str = "ammunition_laser_rb-214";
/// RB-214 only while more than this is left.
const RB_MIN: i64 = 1000;
const DCR: &str = "ammunition_specialammo_dcr-250";
const PLT: &str = "ammunition_rocket_plt-3030";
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
    rng: Rng,
    /// The neural defender's memory (Who decides in a fight: Neural).
    neural: neural_play::Neural,
}

/// An enemy player firing at the hero, the nearest, that isn't ignored.
fn attacker(world: &World, hero: &Hero, ignored: &BTreeMap<i32, Ms>, now: Ms) -> Option<i32> {
    let here = hero.motion.at(now);
    (world.ships.values())
        .filter(|s| enemy(s, hero, ignored, now) && s.fires_at(hero.user_id))
        .nearest(here, |s| s.motion.at(now))
        .map(|s| s.user_id)
}

/// An enemy player not ignored.
fn enemy(s: &Ship, hero: &Hero, ignored: &BTreeMap<i32, Ms>, now: Ms) -> bool {
    !s.npc
        && s.kind(hero.faction) == ShipKind::Enemy
        && ignored.get(&s.user_id).is_none_or(|&until| now >= until)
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

/// The laser: RSB-75 while enough is left and it's ready, else RB-214 while plenty is left,
/// else x4, else LCB-10.
fn laser(world: &World, s: &PvpDefenseSettings) -> &'static str {
    let item = |id| world.menu.get(id);
    if s.use_rsb && item(RSB).is_some_and(|i| i.count >= RSB_MIN && i.activatable) {
        RSB
    } else if item(RB).is_some_and(|i| i.count > RB_MIN) {
        RB
    } else if item(X4).is_some_and(|i| i.count > 0) {
        X4
    } else {
        LCB
    }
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

    /// Fighting `id` from now: a random zig-zag side, the race afresh.
    fn activate(&mut self, id: i32, now: Ms) {
        if self.rng.unseeded() {
            self.rng = Rng::new(now.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
        (self.attacker, self.since, self.activated_at) = (Some(id), now, Some(now));
        (self.counter, self.next_count) = (0, now);
        (self.flee, self.rocket, self.point, self.moved_at) = (None, None, None, None);
        (self.taken, self.dealt, self.retarget_at) = (0.0, 0.0, now + RETARGET);
        self.hit_by.clear();
        self.race.clear();
        self.hold = None;
        self.zig_left = self.rng.unit() < 0.5;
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

    /// The newest hit on the hero by an enemy player, lately.
    fn hit_by_enemy(&self, world: &World, hero: &Hero, hits: &[HeroHit], now: Ms) -> Option<i32> {
        (hits.iter().rev())
            .filter(|h| h.victim == hero.user_id && now.saturating_sub(h.at) <= HURT)
            .find(|h| {
                (world.ships.get(&h.attacker)).is_some_and(|s| enemy(s, hero, &self.ignored, now))
            })
            .map(|h| h.attacker)
    }

    /// The fight's hits counted: players hitting us, damage taken (any hit counts in the race's
    /// window) and dealt to players.
    fn count(&mut self, world: &World, hero: &Hero, hits: &[HeroHit], now: Ms) {
        let player = |id| world.ships.get(&id).is_some_and(|s| !s.npc);
        for h in hits.iter().filter(|h| h.at >= self.since) {
            let damage = f64::from(h.damage);
            if h.victim == hero.user_id {
                if player(h.attacker) && !self.ignored.contains_key(&h.attacker) {
                    self.hit_by.insert(h.attacker);
                    self.last_hit = Some((h.attacker, h.at));
                    self.taken += damage;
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
        if self.hold.is_some() && self.holding(world, hero, s, &hits, now, orders) {
            return true;
        }
        if self.attacker.is_none() {
            let Some(id) = (attacker(world, hero, &self.ignored, now))
                .or_else(|| self.hit_by_enemy(world, hero, &hits, now))
                .filter(|_| due(self.activated_at, ACTIVATION_COOLDOWN, now))
            else {
                return false;
            };
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            tracing::info!(
                "pvp defense: fighting {name} ({id}), taking over the module slot to fight back"
            );
            self.activate(id, now);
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
        let hp = hero.hull_share();
        let low = hp <= fraction(s.flee_hp_percent);
        let finishing =
            s.style != DefenseStyle::Flee && !low && self.finishing(world, hero, s, now);
        if finishing && let Some(flee) = self.flee.take() {
            tracing::info!(
                "pvp defense: finishing off instead of fleeing ({})",
                flee.why
            );
        }
        if self.flee.is_some() {
            return self.fleeing(world, profile, hero, now, orders);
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

    /// The attacker to shoot: the latest to hit us (else the one kept), or every second the
    /// weakest or the nearest attacker; a new one firing at us when it's gone.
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
            choice => {
                self.retarget_at = now + RETARGET;
                let here = hero.motion.at(now);
                let key = |s: &Ship| match choice {
                    TargetChoice::Nearest => distance(here, s.motion.at(now)),
                    _ => s.hull_share(),
                };
                (self.attackers(world, hero, MAX_ENGAGE_RANGE, now))
                    .filter(|s| s.kind(hero.faction) == ShipKind::Enemy)
                    .min_by(|a, b| key(a).total_cmp(&key(b)))
                    .map(|s| s.user_id)
                    .or(kept)
            }
        };
        let pick = pick.or_else(|| attacker(world, hero, &self.ignored, now));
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
        &self,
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
        &self,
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
                tracing::info!(
                    "pvp defense: formation {:?} (kill/die {:.2}) over {current:?} ({:.2}){}",
                    c.best.formation,
                    c.best.score,
                    c.current.score,
                    if c.survive { ", surviving" } else { "" }
                );
                c.best.formation
            }
            Some(_) => current,
        }
    }

    /// Fights `id`: config, ammo, items, P.E.T., movement, attack.
    fn fight(&mut self, world: &World, profile: &Profile, id: i32, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let s = &profile.behaviours.pvp_defense;
        let ship = &world.ships[&id];
        let (here, there) = (hero.motion.at(now), ship.motion.at(now));
        let hp = hero.hull_share();
        let formation = self.formation(world, hero, s, ship, now);
        // The config, with Switch ship config only; the formation its own, not the mode's.
        if s.switch_config {
            let mode = if hp <= FLEE_MODE_HP {
                s.flee_mode
            } else {
                s.fight_mode
            };
            orders.mode = Some(ShipMode {
                config: mode.config,
                formation: Some(formation),
            });
        }
        let rocket = s.use_dcr.then(|| self.rocket_now(now));
        let fought = NpcRow {
            kill: true,
            radius: RADIUS,
            laser: Some(laser(world, s).to_owned()),
            rocket,
            flags: vec![NpcFlag::NoSab],
            ..NpcRow::default()
        };
        let away = distance(here, there);
        self.items(world, hero, s, id, hp, away, now, orders);
        self.pet(s, hp, now);
        // Movement every 500 ms, the last point kept meanwhile.
        if due(self.moved_at, MOVE_GAP, now) {
            self.moved_at = Some(now);
            self.point = Some(if formation == Formation::Diamond {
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
            rsb: Some(false),
            ..Host::default()
        };
        killer.aim(Some(id));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        killer.fight(world, profile, &areas, now, Fight::Still, orders);
    }

    /// The rocket: DCR-250 first, then DCR-250 and PLT-3030 in turn every 5 s.
    fn rocket_now(&mut self, now: Ms) -> String {
        let dcr = match self.rocket {
            Some((dcr, at)) if now <= at + ROCKET_SWAP => dcr,
            Some((dcr, _)) => !dcr,
            None => true,
        };
        if self.rocket.is_none_or(|(was, _)| was != dcr) {
            self.rocket = Some((dcr, now));
        }
        (if dcr { DCR } else { PLT }).to_owned()
    }

    /// The items: after 600 ms, the first of ISH, Orcus, Battle Repair Bot, Shield Backup,
    /// Energy Leech, the Spectrum's ability, EMP that should go; else SMB within its distance,
    /// else Precision Targeter, Chain Impulse or the blob in the lasers' range; then PLD-8 while
    /// attacking.
    #[allow(clippy::too_many_arguments)]
    fn items(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        id: i32,
        hp: f64,
        away: f64,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !due(self.item_at, ITEM_GAP, now) {
            return;
        }
        let attacking = world.attacking == Some(id);
        let hurt = self.hp.fell(now, HURT);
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
        let shield_spent = hero.shield_share() < BACKUP_SHIELD && self.shield.fell(now, HURT);
        let first = [
            (s.use_ish && hp <= ISH_HP && away < ISH_RANGE && hurt).then(|| ready(ISH)),
            (s.use_orcus && hp <= ORCUS_HP && attacking).then(|| ready(ORCUS)),
            (hp <= REPAIR_BOT_HP && hurt).then(|| tech(world, s, PvpTech::BattleRepairBot)),
            shield_spent.then(|| tech(world, s, PvpTech::BackupShields)),
            (hp <= LEECH_HP && attacking).then(|| tech(world, s, PvpTech::EnergyLeech)),
            (s.use_ship_ability && hp <= ABILITY_HP).then(|| ready(SPECTRUM)),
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
        let offence = [
            PvpTech::PrecisionTargeter,
            PvpTech::ChainImpulse,
            PvpTech::ExplosiveChargingBlob,
        ];
        let next = if s.use_smb && away <= SMB_RANGE && world.ready(SMB) {
            Some(SMB)
        } else if attacking && away <= LASER_RANGE {
            (offence.into_iter()).find_map(|t| tech(world, s, t))
        } else {
            None
        };
        if let Some(item) = next {
            orders.use_items.push(item.to_owned());
            self.item_at = Some(now);
        }
        if attacking && world.ready(PLD8) && due(self.pld_at, PLD_GAP, now) {
            orders.use_items.push(PLD8.to_owned());
            self.pld_at = Some(now);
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
    /// leading away from the chaser; on our own X-1 and X-8 the base when it's near or nearer
    /// than the portal. `None`: straight away.
    fn escape(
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
            .map(|at| Gate {
                at,
                toward_home: (atlas.leads_to(map, at.0, at.1))
                    .and_then(jumps)
                    .zip(jumps(map))
                    .is_some_and(|(there, here)| there < here),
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

    /// Fleeing: in the flee config and WHEEL, a mine every 4 s, Speed Burst and Burning Trail
    /// with the chaser near. Away: 1000 straight off the attacker every 500 ms, over once nobody
    /// targets the hero, it is 1500 away or after 15 s. Portal: to the portal and through it
    /// (over on the other side), or to the base (over once nobody targets the hero), given up
    /// after a minute.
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
            self.stand_down("fled through the portal", Some((s, now)));
            return self.hold.is_some();
        }
        if self.mine_at.is_none_or(|at| now > at + MINE_GAP) {
            if let Some(mine) = flee_mine(world, s) {
                orders.use_items.push(mine.to_owned());
            }
            self.mine_at = Some(now);
        }
        let here = hero.motion.at(now);
        let chaser = (self.attacker.and_then(|id| world.ships.get(&id))).map(|s| s.motion.at(now));
        let away = chaser.map_or(9999.0, |there| distance(here, there));
        if away <= CHASER_RANGE && due(self.item_at, ITEM_GAP, now) {
            let speed = [PvpTech::SpeedBurst, PvpTech::BurningTrail];
            if let Some(item) = speed.into_iter().find_map(|t| tech(world, s, t)) {
                orders.use_items.push(item.to_owned());
                self.item_at = Some(now);
            }
        }
        orders.mode = Some(ShipMode {
            config: s.flee_mode.config,
            formation: Some(Formation::Wheel),
        });
        let to = to.unwrap_or_else(|| {
            let to = (by == EscapeMethod::Portal)
                .then(|| Self::escape(world, hero, chaser, now))
                .flatten();
            if let Some(flee) = &mut self.flee {
                flee.to = Some(to);
            }
            to
        });
        let why = match to {
            Some((portal, true)) => {
                orders.move_to = Some(portal);
                if distance(here, portal) <= JUMP_RANGE && due(jumped_at, JUMP_RETRY, now) {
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
        let (here, ignored) = (hero.motion.at(now), &self.ignored);
        let hostile = |range: f64| {
            (world.ships.values()).filter(move |ship| {
                enemy(ship, hero, ignored, now) && distance(here, ship.motion.at(now)) <= range
            })
        };
        let near = hostile(HOLD_CLEAR).next().is_some();
        if near {
            quiet_since = now;
        }
        let back = self.hit_by_enemy(world, hero, hits, now).or_else(|| {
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
                self.activate(id, now);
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

    #[test]
    fn flees_through_the_portal_toward_home() {
        use crate::game::testing::{gate, hero, spawn, with_hero};
        use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};
        // MMO on 1-3: the gate to 1-2 leads home, the nearer one to 1-4 doesn't.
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
        let profile = on();
        let mut d = PvpDefense::default();
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.move_to, Some((2000, 11_500)));
        assert!(!orders.jump);
        // At the portal: through it.
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(2050, 11_500);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 500, &mut orders));
        assert!(orders.jump);
        // Out on 1-2: the flee is over.
        world.map_id = Some(2);
        assert!(!d.tick(&world, &profile, 4000, &mut Orders::default()));
        assert!(!d.active());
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
