//! The Eternal Blacklight (Hagel) module: the Eternal Blacklight with another fight, a module of
//! its own with its own settings; built on the gate engine (see [`super::gate`]), with the Eternal
//! Blacklight's outside (see [`super::ebg`]): to the company's BL map, an Eternal Blacklight CPU
//! for the portal ("spawning the EBG portal"), in ("jumping into the EBG"); out of CPUs it stays
//! ("out of EBG CPUs, nothing to travel for"). "Cloak outside the gate" cloaks outside, "Buy a
//! CL04K-XS when none is stocked" buying one. The boosters the gate offers are picked damage first,
//! then hit points, speed, rockets, hit chance, cooldowns, shield.
//!
//! Inside, the waves come in ten bands of 51, each with its settings ("Using wave settings 1-51").
//! The target: with the hull in the band's repair range ("Use a custom repair range", else the
//! account's), or in berserker mode, the nearest NPC; else, any moving, the Seeker Rocket, then the
//! wounded it follows aggressively, else (all still: the corner sweep) the Seeker Rocket, then left
//! to right; then the table's priority, the one locked, the nearest. NPCs whose name says Abide or
//! Steadfast are never fought, nor ("Only kill NPCs ticked in the table") any the NPC table doesn't
//! kill. Its radius, the first that holds: berserker (580 while Orcus is on, else 2000 for 12 s),
//! the standoff while the collect config isn't on yet, an Uber Kristallon on the move at its safe
//! radius (15 s, not near an edge), the finisher, the repair standoff (2000; the engine's repair
//! flee is off: this fight never flees), the dodge after Orcus, 570 with an ability on, else the
//! table's (560), tighter on a fleeing wounded NPC it follows. A Strokelight Barrage (or an NPC
//! flagged so) below "Prepare collect mode below NPC HP" brings the collect config, the kill held
//! off at "Standoff radius while waiting" below 15 % until it's on ("Give up holding the kill
//! after"). Smart items, 1.5 s apart: Orcus Assimilate on the band table's Orcus rows, ISH and EMP
//! below their hull shares on their rows, never two at once. Energy Leech on the "HP leech waves".
//! From "Suicide at wave" on: the suicide config, no target, to the NPC with the most hull, the
//! P.E.T. passive. The P.E.T. (with "Manage the pet from this module"): HP-Link on the band's
//! HP-Link rows, Combo Repair low and unhurt or standing off, the repair gear when it's low.
//!
//! No item timers are read: Orcus is on while its effect is on the hero, its length learned from
//! the last use ("Config while Orcus runs out" from the second use on); ISH is on 5 s after it's
//! used; an HP-Link is on while its effect is. The names (the Strokelight, the Seeker Rocket, the
//! careful NPC, those never fought, the formation changer) are those its option texts say.

use super::ebg::{self, CPU, CPU_GAP, Cloak, EBG, SEEKER, STROKELIGHT, UBER};
use super::gate::{FightSetup, Floor, Gate, GateKind, GateRun, Outside, up_left, wave_no};
use super::npc_key;
use super::npc_killer::FightTuning;
use crate::api::{
    EbgBoosterPriority, EbgHagelSettings, EbgHagelWave, HagelNpc, HagelSafetyCheck, HpRange,
    NpcFlag, NpcRow, Profile, ShipMode,
};
use crate::game::behaviours::pet::gear;
use crate::game::bot::Orders;
use crate::game::company::bl_map;
use crate::game::geometry::{Nearest, bearing, distance};
use crate::game::items::{EMP, ISH, LEECH, ORCUS};
use crate::game::said::{Said, Shown};
use crate::game::world::effect;
use crate::game::world::{Ms, Portal, Ship, World, due, secs, since_for};

/// The Eternal Blacklight (Hagel) module.
pub type EternalBlacklightHagel = GateRun<Hagel>;

impl EternalBlacklightHagel {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Hagel::default(), seed)
    }
}

/// Waves per band, and the bands.
const BAND: i32 = 51;
const BANDS: usize = 10;
/// The table's radius without one, and the repair (and other) standoffs.
const RADIUS: f64 = 560.0;
const STANDOFF: f64 = 2000.0;
/// Berserker: the radius while Orcus is on (and this long left), the standoff's longest.
const BERSERKER_RADIUS: f64 = 580.0;
const BERSERKER_ORCUS_LEFT: Ms = 500;
const BERSERKER_STANDOFF: Ms = 12_000;
/// A careful target: kept off while it moves, at most this long, unless this near an edge.
const CAREFUL_STANDOFF: Ms = 15_000;
const CAREFUL_EDGE: f64 = 1300.0;
/// The collect config: the kill held below this, and kept on this long after.
const FORMATION_TRIGGER: f64 = 0.15;
const COLLECT_AFTER: Ms = 2000;
/// An ability on: this radius.
const ENGAGE_RADIUS: f64 = 570.0;
/// Smart items this far apart; ISH on this long after its use; EMP blocks for this long, its
/// last ms too; Orcus near enough to its end for the dodge, for the cooldown config.
const ITEM_GAP: Ms = 1500;
const ISH_ON: Ms = 5000;
const EMP_BLOCKS: Ms = 3000;
const ORCUS_ENGAGE_LEFT: Ms = 3000;
const ORCUS_DODGE_LEFT: Ms = 1500;
const ORCUS_SWITCH_LEFT: Ms = 2000;
/// Unhurt this long, Combo Repair may run.
const UNHURT: Ms = 6000;
/// Never fought (as "Only kill NPCs ticked in the table" says them).
const NEVER_KILL: [&str; 2] = ["abide", "steadfast"];
/// The seeker first, by this key.
const FIRST: f64 = -50_000.0;
/// The NPCs are there but none is to be fought: said at most this often.
const REJECT_WARN: Ms = 30_000;

/// The band of `wave`.
fn band(wave: i32) -> usize {
    (((wave - 1) / BAND).max(0) as usize).min(BANDS - 1)
}

/// The waves of a list (`[;:,\s]+`-separated).
fn waves(list: &str) -> impl Iterator<Item = i32> + '_ {
    (list.split(|c: char| c == ';' || c == ':' || c == ',' || c.is_whitespace()))
        .filter_map(|w| w.trim().parse().ok())
}

/// The smaller angle between two directions, radians.
fn angle_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(std::f64::consts::TAU);
    d.min(std::f64::consts::TAU - d)
}

/// In a share range: below its min on, at its max off.
fn hysteresis(on: bool, hp: f64, range: HpRange) -> bool {
    if hp <= range.min {
        true
    } else if hp >= range.max {
        false
    } else {
        on
    }
}

/// The sort key, lower first: the Seeker Rocket; on the move, a wounded NPC it follows aggressively
/// (−10⁶ × its distance); still, left to right.
fn sort_key(name: &str, moving: bool, hp: f64, following: bool, d: f64, x: f64) -> f64 {
    if name.contains(SEEKER) {
        FIRST
    } else if !moving {
        x
    } else if hp <= 0.3 && following {
        -10_000.0 * d * 100.0
    } else {
        0.0
    }
}

/// Orcus Assimilate: on, how long left if its length is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Orcus {
    on: bool,
    left: Option<Ms>,
    /// Off and not ready again.
    cooldown: bool,
}

impl Orcus {
    /// The berserker radius: close while it's on, else standing off.
    fn berserker_radius(self) -> f64 {
        if self.on && self.left.is_none_or(|l| l >= BERSERKER_ORCUS_LEFT) {
            BERSERKER_RADIUS
        } else {
            STANDOFF
        }
    }

    /// Keep off the target: about to end, or over and cooling down.
    fn dodge(self) -> bool {
        if self.on {
            self.left.is_some_and(|l| l < ORCUS_DODGE_LEFT)
        } else {
            self.cooldown
        }
    }
}

/// The Eternal Blacklight (Hagel) kind.
#[derive(Default)]
pub struct Hagel {
    /// What it's at outside, the band inside, what was logged.
    outside: Shown,
    band: Option<usize>,
    wave: i32,
    cpu_at: Option<Ms>,
    cloak: Cloak,
    booster_sent: Option<(Ms, Ms)>,
    /// The repair flags: the band's, the custom range's, the Uber's.
    repair: bool,
    custom_repair: bool,
    uber_repair: bool,
    /// The target and its radius this tick, and why.
    target: Option<i32>,
    radius: Option<f64>,
    reason: &'static str,
    berserker: bool,
    careful_standoff: Option<(i32, Ms)>,
    berserker_standoff: Option<(i32, Ms)>,
    /// The collect config: wanted until then; the kill held for it on this target since then,
    /// given up on it.
    collect_until: Option<Ms>,
    mode_wait: Option<(i32, Ms)>,
    gave_up: Option<i32>,
    holding: bool,
    /// The smart items: the last used, ISH's and EMP's uses.
    item_at: Option<Ms>,
    ish_at: Option<Ms>,
    emp_at: Option<Ms>,
    /// Orcus seen on since then; its length, the last time.
    orcus_since: Option<Ms>,
    orcus_length: Option<Ms>,
    suiciding: bool,
    pet_gear: Option<i16>,
    /// The hero's hull last tick and when it last fell.
    hull: Option<i64>,
    hurt_at: Option<Ms>,
    reject_at: Option<Ms>,
    smart_said: [Said; 4],
}

/// A smart item whose decisions "Log ability decisions" says, by its place in `smart_said`.
#[derive(Clone, Copy)]
enum Smart {
    Orcus,
    Ish,
    Emp,
    HpLink,
}

impl Smart {
    fn name(self) -> &'static str {
        match self {
            Smart::Orcus => "Orcus",
            Smart::Ish => "ISH",
            Smart::Emp => "EMP",
            Smart::HpLink => "HP-Link",
        }
    }
}

impl Hagel {
    fn show(&mut self, what: &str) {
        self.outside.show(Self::NAME, what);
    }

    /// "Log ability decisions": why an item did or didn't fire, as it changes.
    fn smart(&mut self, s: &EbgHagelSettings, item: Smart, what: &str) {
        let who = format!("{}: {}", Self::NAME, item.name());
        self.smart_said[item as usize].say_if(s.general.log_smart_items, &who, what);
    }

    fn settings(profile: &Profile) -> &EbgHagelSettings {
        &profile.eternal_blacklight_hagel
    }

    /// The current band's settings.
    fn wave_settings<'p>(world: &World, profile: &'p Profile) -> Option<&'p EbgHagelWave> {
        Self::settings(profile).waves.get(band(world.ebg.wave))
    }

    /// The NPC's row in the band's table.
    fn npc_row(band: &EbgHagelWave, n: &Ship) -> HagelNpc {
        band.npcs
            .get(&npc_key(&n.name))
            .copied()
            .unwrap_or_default()
    }

    fn table<'p>(profile: &'p Profile, n: &Ship) -> Option<&'p NpcRow> {
        profile.npc_killer.npcs.get(&npc_key(&n.name))
    }

    fn flagged(profile: &Profile, n: &Ship, flag: NpcFlag) -> bool {
        Self::table(profile, n).is_some_and(|r| r.flags.contains(&flag))
    }

    /// To be fought: never Abide nor Steadfast; ticked in the table with "Only kill NPCs ticked in
    /// the table".
    fn killable(profile: &Profile, n: &Ship) -> bool {
        let name = n.name.to_lowercase();
        n.npc
            && !NEVER_KILL.iter().any(|k| name.contains(k))
            && (!Self::settings(profile).general.only_kill_table_npcs
                || Self::table(profile, n).is_some_and(|r| r.kill))
    }

    /// An Uber Kristallon or an NPC flagged careful.
    fn careful(profile: &Profile, n: &Ship) -> bool {
        n.name.contains(UBER) || Self::flagged(profile, n, NpcFlag::CarefulTarget)
    }

    /// The Strokelight or an NPC flagged a formation changer.
    fn formation_changer(profile: &Profile, n: &Ship) -> bool {
        n.name.contains(STROKELIGHT) || Self::flagged(profile, n, NpcFlag::FormationChanger)
    }

    /// Followed aggressively: not a careful target kept off; "Follow NPCs aggressively" before its
    /// stop wave; not flagged otherwise.
    fn following(world: &World, profile: &Profile, band: &EbgHagelWave, n: &Ship) -> bool {
        let g = &Self::settings(profile).general;
        !(band.careful_with_uber_kristallon && Self::careful(profile, n))
            && g.aggressive_following
            && world.ebg.wave < g.wave_stop_aggressive_follow as i32
            && !Self::flagged(profile, n, NpcFlag::IgnoreAggressiveFollow)
    }

    fn orcus(&self, world: &World, now: Ms) -> Orcus {
        let on = world.hero_has(effect::ASSIMILATE);
        let left = (self.orcus_since.zip(self.orcus_length))
            .map(|(since, length)| (since + length).saturating_sub(now));
        let ready = world.usable(ORCUS);
        Orcus {
            on,
            left: left.filter(|_| on),
            cooldown: !on && world.menu.contains_key(ORCUS) && !ready,
        }
    }

    fn linked(world: &World) -> bool {
        let me = world.hero_id().unwrap_or(0);
        [me, world.pet.id].iter().any(|id| {
            world
                .effects
                .get(id)
                .is_some_and(|on| on.contains(&effect::HP_LINK))
        })
    }

    fn ish_on(&self, now: Ms) -> bool {
        !due(self.ish_at, ISH_ON, now)
    }

    /// The collect config is on.
    fn mode_on(world: &World, mode: ShipMode) -> bool {
        world.config == Some(mode.config)
            && (mode.formation).is_none_or(|f| world.formation.as_deref() == Some(f.item()))
    }

    /// The repair flags: the band's range, else the account's; Uber Kristallons'.
    fn repair_flags(&mut self, world: &World, profile: &Profile, band: &EbgHagelWave) {
        let hp = world.hero_hull();
        if band.use_custom_repair_range {
            self.repair = false;
            self.custom_repair = hysteresis(self.custom_repair, hp, band.repair_hp_range);
        } else {
            self.custom_repair = false;
            let s = &profile.safety;
            let range = HpRange {
                min: f64::from(s.repair_hp_below_percent) / 100.0,
                max: f64::from(s.repair_hp_until_percent) / 100.0,
            };
            self.repair = hysteresis(self.repair, hp, range);
        }
        self.uber_repair = band.use_uber_kristallon_repair
            && hysteresis(self.uber_repair, hp, band.uber_kristallon_hp_range);
    }

    /// The NPC to fight.
    fn pick(&self, world: &World, profile: &Profile, band: &EbgHagelWave, now: Ms) -> Option<i32> {
        let here = world.hero_at(now)?;
        let npcs: Vec<&Ship> = (world.ships.values())
            .filter(|n| Self::killable(profile, n))
            .collect();
        let d = |n: &Ship| distance(here, n.motion.at(now));
        if self.repair || self.custom_repair || self.berserker {
            return (npcs.iter())
                .nearest(here, |n| n.motion.at(now))
                .map(|n| n.user_id);
        }
        let moving = npcs.iter().any(|n| n.motion.moving(now));
        let key = |n: &Ship| {
            let following = Self::following(world, profile, band, n);
            let x = f64::from(n.motion.at(now).0);
            let k = sort_key(&n.name, moving, n.hull_share(), following, d(n), x);
            let priority = Self::table(profile, n).map_or(0, |r| r.priority);
            let locked = if world.selected == Some(n.user_id) {
                FIRST
            } else {
                0.0
            };
            (k, priority, locked, d(n), n.hull_share())
        };
        (npcs.iter())
            .min_by(|a, b| {
                let (a, b) = (key(a), key(b));
                (a.0.total_cmp(&b.0))
                    .then(a.1.cmp(&b.1))
                    .then(a.2.total_cmp(&b.2))
                    .then(a.3.total_cmp(&b.3))
                    .then(a.4.total_cmp(&b.4))
            })
            .map(|n| n.user_id)
    }

    /// The collect config for a formation changer as it dies: wanted, and the kill held while it
    /// isn't on.
    fn collect(&mut self, world: &World, profile: &Profile, t: &Ship, now: Ms) {
        let g = &Self::settings(profile).general;
        let hp = t.hull_share();
        let due = Self::formation_changer(profile, t)
            && hp <= g.mode_prep_hp_share.max(FORMATION_TRIGGER);
        if due {
            self.collect_until = Some(now + COLLECT_AFTER);
        }
        self.holding = false;
        if Self::mode_on(world, g.collect_mode) {
            self.mode_wait = None;
            return;
        }
        if !(due && hp <= FORMATION_TRIGGER && g.mode_ready_standoff)
            || self.gave_up == Some(t.user_id)
        {
            return;
        }
        let since = since_for(&mut self.mode_wait, t.user_id, now);
        let limit = secs(g.mode_ready_timeout_s);
        if limit > 0 && now >= since + limit {
            self.gave_up = Some(t.user_id);
            tracing::info!(
                "{}: Collect mode not confirmed after {}s for {} - finishing it in the current loadout instead. Check that the collect mode's formation is owned and on the slotbar",
                Self::NAME,
                g.mode_ready_timeout_s,
                t.name
            );
            return;
        }
        self.holding = true;
    }

    /// The target's radius, and why.
    fn radius(
        &mut self,
        world: &World,
        profile: &Profile,
        band: &EbgHagelWave,
        t: &Ship,
        now: Ms,
    ) -> (f64, &'static str) {
        let s = Self::settings(profile);
        let orcus = self.orcus(world, now);
        let hero_hp = world.hero_hull();
        let hp = t.hull_share();
        let moving = t.motion.moving(now);
        let berserker = band.use_berserker_mode
            && world.ebg.wave >= band.berserker_mode_wave as i32
            && Self::flagged(profile, t, NpcFlag::BerserkerMode);
        if berserker {
            self.berserker = true;
            let r = orcus.berserker_radius();
            if r < STANDOFF {
                self.berserker_standoff = None;
                return (r, "berserker");
            }
            if within(
                &mut self.berserker_standoff,
                t.user_id,
                BERSERKER_STANDOFF,
                now,
            ) {
                return (STANDOFF, "berserkerStandoff");
            }
        }
        self.berserker_standoff = None;
        self.berserker = false;
        if self.holding {
            return (f64::from(s.general.mode_ready_radius), "modeWait");
        }
        let (w, h) = world.size();
        let at = t.motion.at(now);
        let edge = f64::from(at.0.min(w - at.0).min(at.1).min(h - at.1)) < CAREFUL_EDGE;
        if band.careful_with_uber_kristallon && Self::careful(profile, t) && moving && !edge {
            if within(&mut self.careful_standoff, t.user_id, CAREFUL_STANDOFF, now) {
                return (
                    f64::from(band.uber_kristallon_safe_radius),
                    "carefulStandoff",
                );
            }
        } else {
            self.careful_standoff = None;
        }
        if band.finish_wounded
            && hp <= band.finish_target_below_hp_share
            && hero_hp >= band.finish_min_hero_hp_share
        {
            return (f64::from(band.finish_radius), "finisher");
        }
        let link_holds = s.pet.stay_in_fight_during_link && Self::linked(world);
        if !link_holds {
            if self.uber_repair && Self::careful(profile, t) {
                return (STANDOFF, "uberRepair");
            }
            if self.custom_repair {
                return (STANDOFF, "customRepair");
            }
            if self.repair {
                return (STANDOFF, "repair");
            }
        }
        if s.general.dodge_after_ability
            && Self::flagged(profile, t, NpcFlag::DodgeAfterAbility)
            && orcus.dodge()
        {
            return (STANDOFF, "orcusDodge");
        }
        let engaged = (orcus.on && orcus.left.is_none_or(|l| l > ORCUS_ENGAGE_LEFT))
            || !due(self.ish_at, EMP_BLOCKS + 1, now)
            || !due(self.emp_at, EMP_BLOCKS + 1, now);
        if engaged {
            return (ENGAGE_RADIUS, "abilityEngage");
        }
        let mut r = Self::table(profile, t)
            .filter(|r| r.radius > 0)
            .map_or(RADIUS, |r| f64::from(r.radius));
        let following = Self::following(world, profile, band, t);
        let here = world.hero.as_ref().map_or(at, |h| h.motion.at(now));
        let heading = bearing(t.motion.from, t.motion.to);
        let turn = angle_diff(heading, bearing(here, at));
        if hp < 0.25 && following && moving && turn < 1.0 {
            r *= 0.75;
        }
        if world.attacking.is_none() && moving && turn > 1.6 {
            r = r.min(RADIUS);
        }
        if !moving || hp < 0.25 {
            r = r.min(600.0);
        }
        (r, "normal")
    }

    /// The suicide: its config, no target, to the NPC with the most hull, P.E.T. passive.
    fn suicide(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        orders.mode = Some(Self::settings(profile).general.suicide_mode);
        orders.hold_fire();
        let fullest = (world.ships.values())
            .filter(|n| n.npc)
            .max_by_key(|n| n.hull.map_or(0, |(hp, _)| hp));
        if let Some(n) = fullest {
            orders.move_to = Some(n.motion.at(now));
        }
        self.pet_gear = Some(gear::PASSIVE);
    }

    /// Energy Leech on the "HP leech waves".
    fn leech(world: &World, profile: &Profile, orders: &mut Orders) {
        let list = &Self::settings(profile).general.hp_leech_waves;
        let ready = (world.menu.get(LEECH)).is_some_and(|i| i.usable() && i.count > 0);
        if ready && waves(list).any(|w| w == world.ebg.wave) {
            orders.use_items.push(LEECH.into());
        }
    }

    /// The smart items, one at most, 1.5 s apart: Orcus, ISH, EMP.
    fn smart_items(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = Self::settings(profile);
        let (Some(hero), Some(band)) = (&world.hero, Self::wave_settings(world, profile)) else {
            return;
        };
        let Some(t) = (world.attacking.or(self.target))
            .and_then(|id| world.ships.get(&id))
            .filter(|n| n.npc)
        else {
            return;
        };
        if !due(self.item_at, ITEM_GAP, now) {
            return;
        }
        let row = Self::npc_row(band, t);
        let d = distance(hero.motion.at(now), t.motion.at(now));
        let reach = Self::table(profile, t)
            .filter(|r| r.radius > 0)
            .map_or(RADIUS, |r| f64::from(r.radius));
        let hp = hero.hull_share();
        let link = Self::linked(world);
        let orcus = self.orcus(world, now);
        let emp_lately = !due(self.emp_at, EMP_BLOCKS + 1, now);
        let ready = |id: &str| world.usable(id);
        // Orcus Assimilate.
        let why = if !world.menu.contains_key(ORCUS) {
            Err("no Orcus Assimilate equipped")
        } else if !row.berserker {
            Err("target's row is unticked for berserker/orcus")
        } else if d > reach + 200.0 && !self.berserker {
            Err("target beyond npc radius + 200 and not in berserker mode")
        } else if self.ish_on(now) || emp_lately || link {
            Err("blocked by mutual exclusion (ish active / emp <3s ago / pet link up)")
        } else if !ready(ORCUS) {
            Err("all gates passed but useItem refused (on cooldown)")
        } else {
            Ok(())
        };
        self.smart(s, Smart::Orcus, why.err().unwrap_or("FIRED"));
        if why.is_ok() {
            orders.use_items.push(ORCUS.into());
            self.item_at = Some(now);
            return;
        }
        // ISH-01.
        let why = if !world.menu.contains_key(ISH) {
            Err("no ISH-01 equipped")
        } else if !band.use_special_ish {
            Err("wave block has USE_SPECIAL_ISH off")
        } else if !row.ish {
            Err("target's row is unticked for ISH")
        } else if orcus.on || emp_lately || link {
            Err("blocked by mutual exclusion (orcus active / emp <3s ago / pet link up)")
        } else if hp >= band.ish_hp_share {
            Err("hero HP still above HP_PERCENT_ISH")
        } else if d > reach + 100.0 {
            Err("target beyond npc radius + 100")
        } else if !ready(ISH) {
            Err("all gates passed but useItem refused (cooldown / not ready)")
        } else {
            Ok(())
        };
        self.smart(s, Smart::Ish, why.err().unwrap_or("FIRED"));
        if why.is_ok() {
            orders.use_items.push(ISH.into());
            (self.item_at, self.ish_at) = (Some(now), Some(now));
            return;
        }
        // EMP-01.
        let why = if !world.menu.contains_key(EMP) {
            Err("no EMP-01 equipped")
        } else if !band.use_special_emp {
            Err("wave block has USE_SPECIAL_EMP off")
        } else if !row.emp {
            Err("target's row is unticked for EMP")
        } else if self.ish_on(now) || orcus.on || link {
            Err("blocked by mutual exclusion (ish / orcus / pet link up)")
        } else if hp >= band.emp_hp_share {
            Err("hero HP still above HP_PERCENT_EMP")
        } else if d > reach + 100.0 {
            Err("target beyond npc radius + 100")
        } else if !ready(EMP) {
            Err("all gates passed but useItem refused (cooldown / not ready)")
        } else {
            Ok(())
        };
        self.smart(s, Smart::Emp, why.err().unwrap_or("FIRED"));
        if why.is_ok() {
            orders.use_items.push(EMP.into());
            (self.item_at, self.emp_at) = (Some(now), Some(now));
        }
    }

    /// The P.E.T.'s gear: held on HP-Link; Combo Repair; HP-Link; the repair gear.
    fn pet(&mut self, world: &World, profile: &Profile, now: Ms) {
        let s = Self::settings(profile);
        let p = &s.pet;
        let (pet, Some(hero)) = (&world.pet, &world.hero) else {
            return;
        };
        if !p.enabled || !pet.active {
            return;
        }
        if Self::linked(world) {
            self.pet_gear = Some(gear::HP_LINK);
            self.smart(s, Smart::HpLink, "holding the gear, link still running");
            return;
        }
        let hp = hero.hull_share();
        let owned = |gear: i16| pet.gears.get(&gear).is_some_and(|&usable| usable);
        let cooling = |id: i16| pet.cooldowns.get(&id).is_some_and(|&until| now < until);
        let standing_off = self.uber_repair || self.custom_repair || self.repair;
        let unhurt = world.attacking.is_none() && due(self.hurt_at, UNHURT, now);
        if p.use_combo_repair
            && hp <= p.combo_hero_hp_share
            && (standing_off || unhurt)
            && owned(gear::COMBO_REPAIR)
            && !cooling(gear::COMBO_REPAIR_COOLDOWN)
        {
            self.pet_gear = Some(gear::COMBO_REPAIR);
            return;
        }
        let pet_hp = pet.hp.map_or(1.0, |(hp, max)| {
            if max > 0 {
                f64::from(hp) / f64::from(max)
            } else {
                1.0
            }
        });
        let target = (world.attacking.or(self.target)).and_then(|id| world.ships.get(&id));
        let band = Self::wave_settings(world, profile);
        let why = match target {
            None => Err("no target (neither local nor attack)"),
            Some(_) if !owned(gear::HP_LINK) => Err("pet has no HP-Link gear"),
            Some(_) if cooling(gear::HP_LINK_COOLDOWN) => Err("HP-Link gear is on cooldown"),
            Some(_) if pet_hp < p.hp_link_min_pet_hp_share => {
                Err("pet HP below HP_LINK_MIN_PET_HP")
            }
            Some(_) if hp > p.hp_link_hero_hp_share => {
                Err("hero HP still above the pet's HP_LINK_HERO_HP")
            }
            Some(t)
                if p.hp_link_max_distance > 0
                    && distance(hero.motion.at(now), t.motion.at(now))
                        > f64::from(p.hp_link_max_distance) =>
            {
                Err("target beyond HP_LINK_MAX_DISTANCE - still flying to it")
            }
            Some(_) if self.safety_check(world, profile, now) => {
                Err("suppressed by a PET SAFETY_CHECKS effect (orcus / ish / etc)")
            }
            Some(_) if !band.is_some_and(|b| b.use_special_hp_link) => {
                Err("wave block has USE_SPECIAL_HP_LINK off")
            }
            Some(t)
                if !p.hp_link_every_target
                    && !band.is_some_and(|b| Self::npc_row(b, t).hp_link) =>
            {
                Err("target's row is unticked for HP-Link")
            }
            Some(_) => Ok(()),
        };
        self.smart(s, Smart::HpLink, why.err().unwrap_or("ENGAGED"));
        if why.is_ok() {
            self.pet_gear = Some(gear::HP_LINK);
            self.item_at = Some(now);
        } else if p.use_repair_gear
            && pet_hp < p.repair_below_pet_hp_share
            && world.attacking.is_none()
        {
            self.pet_gear = Some(gear::REPAIR);
        }
    }

    /// One of "Skip HP-Link while these are active" is.
    fn safety_check(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        let checks = &Self::settings(profile).pet.safety_checks;
        let radiation = world.hero.as_ref().is_some_and(|h| h.in_radiation);
        checks.iter().any(|c| match c {
            HagelSafetyCheck::Orcus => self.orcus(world, now).on,
            HagelSafetyCheck::InstaShield => self.ish_on(now),
            HagelSafetyCheck::EnergyLeech => world.hero_has(effect::ENERGY_LEECH),
            HagelSafetyCheck::PrismaticEndurance => world.hero_has(effect::PRISMATIC_ENDURANCE),
            HagelSafetyCheck::Radiation => radiation,
        })
    }

    /// The ship mode now: the collect config while wanted; else the Orcus config as it runs out.
    fn mode(&self, world: &World, profile: &Profile, now: Ms) -> Option<ShipMode> {
        let s = Self::settings(profile);
        if self.collect_until.is_some_and(|until| now < until) {
            return Some(s.general.collect_mode);
        }
        let orcus = self.orcus(world, now);
        let running_out = orcus.on && orcus.left.is_some_and(|l| l <= ORCUS_SWITCH_LEFT);
        (s.ability.enabled && running_out).then_some(ShipMode {
            config: s.ability.cooldown_config,
            formation: None,
        })
    }

    /// Orcus' length learned as its effect goes; the hero's hull's falls.
    fn watch(&mut self, world: &World, now: Ms) {
        let on = world.hero_has(effect::ASSIMILATE);
        match (on, self.orcus_since) {
            (true, None) => self.orcus_since = Some(now),
            (false, Some(since)) => {
                self.orcus_length = Some(now.saturating_sub(since));
                self.orcus_since = None;
            }
            _ => {}
        }
        let hull = world.hero.as_ref().map(|h| h.hitpoints);
        if let (Some(now_hp), Some(was)) = (hull, self.hull)
            && now_hp < was
        {
            self.hurt_at = Some(now);
        }
        self.hull = hull;
    }
}

/// Inside the standoff's window for `id`: a new target starts it.
fn within(standoff: &mut Option<(i32, Ms)>, id: i32, max: Ms, now: Ms) -> bool {
    now.saturating_sub(since_for(standoff, id, now)) < max
}

impl GateKind for Hagel {
    const NAME: &'static str = "eternal blacklight (hagel)";
    const REVIVE_IN_GATE: bool = true;

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world.map_id.filter(|m| EBG.maps.contains(m)).map(|_| &EBG)
    }

    fn idle_point(&self, world: &World) -> (i32, i32) {
        up_left(world)
    }

    /// The boosters, with points to spend: a fixed order.
    fn pre_tick(&mut self, world: &World, _profile: &Profile, now: Ms, o: &mut Orders) -> bool {
        self.pet_gear = None;
        self.watch(world, now);
        let e = &world.ebg;
        if self.inside(world).is_none() || e.points <= 0 || e.options.is_empty() {
            return false;
        }
        let priority = EbgBoosterPriority::default();
        ebg::booster(&mut self.booster_sent, world, &priority, now, o);
        false
    }

    /// The cloak; out of CPUs, nothing to travel for; then to the ring.
    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        let g = &Self::settings(profile).general;
        (self.band, self.target, self.radius, self.suiciding) = (None, None, None, false);
        if g.auto_cloaking {
            self.cloak.tick(world, g.buy_cloak, Self::NAME, now, orders);
        }
        let items = world.menu.get(CPU).map(|i| i.count);
        let gate = world.ebg.cpus.unwrap_or(0);
        if gate <= 0 && items.is_some_and(|n| n <= 0) && ebg::portal(world, &floor.leads).is_none()
        {
            self.show("out of EBG CPUs, nothing to travel for");
            return Outside::Took;
        }
        let Some(ring) = bl_map(world.faction()) else {
            self.show("the hero's company is not known yet");
            return Outside::Wait("the hero's company is not known yet".into());
        };
        if world.map_id != Some(ring) {
            self.show("travelling to the Blacklight ring");
        }
        Outside::Go(&EBG)
    }

    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        bl_map(world.faction())
    }

    /// On the BL ring: its portal up, in; else a CPU, 8 s apart.
    fn enter(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &'static Gate,
        floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if ebg::portal(world, &floor.leads).is_some() {
            self.show("jumping into the EBG");
            return false;
        }
        let Some(cpu) = world.menu.get(CPU) else {
            self.show("waiting for the item menu to list the EBG CPU");
            return true;
        };
        self.show("spawning the EBG portal");
        if cpu.available && cpu.count > 0 && due(self.cpu_at, CPU_GAP, now) {
            self.cpu_at = Some(now);
            orders.use_items.push(CPU.into());
        }
        true
    }

    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        ebg::portal(world, &floor.leads)
    }

    fn wave(&self, world: &World, _gate: &Gate) -> Option<i16> {
        wave_no(world.ebg.wave)
    }

    const SPAWN_GRACE: Ms = ebg::SPAWN_GRACE;

    /// Never the engine's repair flee: the repair standoff is a radius.
    fn repair_range(&self, _world: &World, _profile: &Profile) -> Option<(u32, u32)> {
        None
    }

    fn skip_npcs(&self, world: &World, profile: &Profile, _now: Ms) -> Vec<i32> {
        (world.ships.values())
            .filter(|n| n.npc && !Self::killable(profile, n))
            .map(|n| n.user_id)
            .collect()
    }

    /// The target circled at the radius picked for it.
    fn fight_setup(&self, _profile: &Profile) -> FightSetup {
        FightSetup {
            tuning: FightTuning {
                radius: self.radius,
                ..FightTuning::default()
            },
            ..FightSetup::default()
        }
    }

    fn target(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _gate: &Gate,
        _now: Ms,
    ) -> Option<i32> {
        self.target
    }

    fn pet_gear(&self) -> Option<i16> {
        self.pet_gear
    }

    /// Outside: away.
    fn pet_away(&self, world: &World) -> bool {
        self.inside(world).is_none()
    }

    /// The band, the repair flags, the suicide (the engine left out then), the target and its
    /// radius, the collect config's wait, Energy Leech.
    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        self.outside.now = None;
        let s = Self::settings(profile);
        self.wave = world.ebg.wave;
        let i = band(world.ebg.wave);
        if self.band != Some(i) {
            self.band = Some(i);
            let from = i as i32 * BAND + 1;
            tracing::info!(
                "{}: Using wave settings {from}-{}",
                Self::NAME,
                from + BAND - 1
            );
        }
        let Some(band) = s.waves.get(i) else {
            return false;
        };
        self.repair_flags(world, profile, band);
        self.suiciding = world.ebg.wave > 0 && world.ebg.wave >= s.general.suicide_wave as i32;
        if self.suiciding {
            (self.target, self.radius) = (None, None);
            self.suicide(world, profile, now, orders);
            return true;
        }
        Self::leech(world, profile, orders);
        self.target = self.pick(world, profile, band, now);
        let npcs = world.ships.values().any(|n| n.npc);
        if self.target.is_none() && npcs && due(self.reject_at, REJECT_WARN, now) {
            self.reject_at = Some(now);
            tracing::warn!(
                "{}: No killable target though NPCs are present (tick them in the NPC table, or turn ONLY_KILL_TABLE_NPCS off)",
                Self::NAME
            );
        }
        let Some(t) = self.target.and_then(|id| world.ships.get(&id)) else {
            (self.radius, self.holding) = (None, false);
            return false;
        };
        self.collect(world, profile, t, now);
        let (r, why) = self.radius(world, profile, band, t, now);
        if s.general.log_orbit_diagnostics && why != self.reason {
            tracing::info!("{}: radius {r:.0} ({why}) on {}", Self::NAME, t.name);
        }
        (self.radius, self.reason) = (Some(r), why);
        false
    }

    /// The config, the kill held, the smart items, the P.E.T.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        _repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        if let Some(mode) = self.mode(world, profile, now) {
            orders.mode = Some(mode);
        }
        if self.holding {
            orders.hold_fire();
        }
        self.smart_items(world, profile, now, orders);
        self.pet(world, profile, now);
    }

    /// `EBG: <what>` outside; `Current EBG Wave: <n>, using wave settings <a>-<b>` inside.
    fn status(&self) -> Option<String> {
        if let Some(i) = self.band {
            let from = i as i32 * BAND + 1;
            let what = if self.suiciding {
                ", suiciding".to_owned()
            } else if self.target.is_some() {
                format!(", {}", self.reason)
            } else {
                String::new()
            };
            return Some(format!(
                "Current EBG Wave: {}, using wave settings {from}-{}{what}",
                self.wave,
                from + BAND - 1
            ));
        }
        Some(match &self.outside.now {
            Some(what) => format!("EBG: {what}"),
            None => "EBG: outside the gate".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::requests;
    use crate::game::testing::{gate_tick, hero, spawn, with_hero};
    use crate::game::world::MenuItem;
    use orbiter_protocol::{
        EternalBlacklightWaveInfoCommand, Message, ShipCreateCommand, ShipInitializationCommand,
    };

    /// The hero (id 1, company 1) on `map` at (5000, 5000).
    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            x: 5000,
            y: 5000,
            ..hero(map)
        })
    }

    fn item(world: &mut World, id: &str, count: i64) {
        let item = MenuItem {
            available: true,
            activatable: true,
            count,
            ..Default::default()
        };
        world.menu.insert(id.into(), item);
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32, hp: i64) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: format!("-=[ {name} ]=-"),
                npc: true,
                x,
                y: 5000,
                ..Default::default()
            },
        );
        world.ships.get_mut(&id).unwrap().hull = Some((hp, 100));
    }

    fn wave(world: &mut World, wave: i32) {
        let waves = EternalBlacklightWaveInfoCommand {
            currentWave: wave,
            furthestWave: wave,
        };
        world.apply(&Message::EternalBlacklightWaveInfoCommand(waves), 0);
    }

    fn hp(world: &mut World, share: f64) {
        world.hero.as_mut().unwrap().hitpoints = (100_000.0 * share) as i64;
    }

    /// The profile, with these NPCs killed by the table.
    fn profile(kill: &[&str]) -> Profile {
        let mut p = Profile {
            module: ModuleKind::EternalBlacklightHagel,
            ..Profile::default()
        };
        for name in kill {
            let row = NpcRow {
                kill: true,
                ..NpcRow::default()
            };
            p.npc_killer
                .npcs
                .insert(npc_key(&format!("-=[ {name} ]=-")), row);
        }
        p
    }

    fn flag(p: &mut Profile, name: &str, flag: NpcFlag) {
        let key = npc_key(&format!("-=[ {name} ]=-"));
        p.npc_killer.npcs.entry(key).or_default().flags.push(flag);
    }

    /// The first band's row for `name`.
    fn row<'p>(p: &'p mut Profile, name: &str) -> &'p mut HagelNpc {
        let key = npc_key(&format!("-=[ {name} ]=-"));
        p.eternal_blacklight_hagel.waves[0]
            .npcs
            .entry(key)
            .or_default()
    }

    fn tick(m: &mut EternalBlacklightHagel, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(m, world, profile, &Setup::default(), now)
    }

    fn status(m: &EternalBlacklightHagel) -> String {
        m.status(&profile(&[])).unwrap_or_default()
    }

    #[test]
    fn bands_of_51_waves_and_the_leech_list() {
        assert_eq!(
            [band(0), band(1), band(51), band(52), band(103)],
            [0, 0, 0, 1, 2]
        );
        assert_eq!(band(5000), 9);
        assert_eq!(waves("3, 5;7:9 x").collect::<Vec<_>>(), [3, 5, 7, 9]);
        assert!((angle_diff(0.1, std::f64::consts::TAU - 0.1) - 0.2).abs() < 1e-9);
    }

    #[test]
    fn outside_to_the_ring_a_cpu_for_the_portal_and_none_left_it_stays() {
        let p = profile(&[]);
        let mut m = EternalBlacklightHagel::new(1);
        let away = world(2);
        tick(&mut m, &away, &p, 0);
        assert_eq!(m.travel(&away, &p, &Default::default(), 0), Some(306));
        assert_eq!(status(&m), "EBG: travelling to the Blacklight ring");
        // On the ring: the CPU not listed yet, then used, 8 s apart.
        let mut ring = world(306);
        tick(&mut m, &ring, &p, 1000);
        assert_eq!(
            status(&m),
            "EBG: waiting for the item menu to list the EBG CPU"
        );
        item(&mut ring, CPU, 2);
        assert_eq!(tick(&mut m, &ring, &p, 2000).use_items, [CPU]);
        assert_eq!(status(&m), "EBG: spawning the EBG portal");
        assert!(tick(&mut m, &ring, &p, 5000).use_items.is_empty());
        assert_eq!(tick(&mut m, &ring, &p, 10_000).use_items, [CPU]);
        // None left, none in the gate's count: nothing to travel for.
        item(&mut ring, CPU, 0);
        tick(&mut m, &ring, &p, 20_000);
        assert_eq!(status(&m), "EBG: out of EBG CPUs, nothing to travel for");
        assert!(m.pet_away(&ring));
    }

    #[test]
    fn still_npcs_are_swept_left_to_right_the_seeker_first_abide_and_unticked_never() {
        let mut p = profile(&["Kristallon", "Abide", SEEKER]);
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 3);
        npc(&mut w, 10, "Kristallon", 4000, 100);
        npc(&mut w, 11, "Kristallon", 2000, 100);
        npc(&mut w, 12, "Abide", 1000, 100);
        npc(&mut w, 13, "Lordakium", 500, 100);
        tick(&mut m, &w, &p, 0);
        assert_eq!(m.kind().target, Some(11));
        assert_eq!(m.kind().skip_npcs(&w, &p, 0), [12, 13]);
        assert_eq!(
            status(&m),
            "Current EBG Wave: 3, using wave settings 1-51, normal"
        );
        npc(&mut w, 14, SEEKER, 9000, 100);
        tick(&mut m, &w, &p, 1000);
        assert_eq!(m.kind().target, Some(14));
        // "Only kill NPCs ticked in the table" off: the unticked too, never Abide.
        p.eternal_blacklight_hagel.general.only_kill_table_npcs = false;
        w.ships.remove(&14);
        tick(&mut m, &w, &p, 2000);
        assert_eq!(m.kind().target, Some(13));
    }

    #[test]
    fn repairing_it_stands_off_at_2000_from_the_nearest_never_fleeing() {
        let p = profile(&["Kristallon"]);
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        npc(&mut w, 10, "Kristallon", 4000, 100);
        npc(&mut w, 11, "Kristallon", 2000, 100);
        tick(&mut m, &w, &p, 0);
        assert_eq!(m.kind().fight_setup(&p).tuning.radius, Some(RADIUS));
        // Below the account's 40 %: the nearest, at 2000, until 95 %.
        hp(&mut w, 0.3);
        let orders = tick(&mut m, &w, &p, 1000);
        assert_eq!(m.kind().target, Some(10));
        assert_eq!(m.kind().fight_setup(&p).tuning.radius, Some(STANDOFF));
        assert!(!orders.stop_firing);
        hp(&mut w, 0.9);
        tick(&mut m, &w, &p, 2000);
        assert_eq!(m.kind().reason, "repair");
        hp(&mut w, 0.95);
        tick(&mut m, &w, &p, 3000);
        assert_eq!(m.kind().reason, "normal");
        // The band's own range instead.
        let mut p = p;
        let band = &mut p.eternal_blacklight_hagel.waves[0];
        band.use_custom_repair_range = true;
        band.repair_hp_range = HpRange { min: 0.6, max: 0.7 };
        hp(&mut w, 0.5);
        tick(&mut m, &w, &p, 4000);
        assert_eq!(m.kind().reason, "customRepair");
    }

    #[test]
    fn a_wounded_target_is_finished_close_unless_the_hero_is_low() {
        let p = profile(&["Kristallon"]);
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        npc(&mut w, 10, "Kristallon", 4000, 15);
        tick(&mut m, &w, &p, 0);
        assert_eq!(m.kind().fight_setup(&p).tuning.radius, Some(300.0));
        assert_eq!(m.kind().reason, "finisher");
        hp(&mut w, 0.3);
        tick(&mut m, &w, &p, 1000);
        assert_eq!(m.kind().reason, "repair");
    }

    #[test]
    fn a_dying_strokelight_brings_the_collect_config_and_the_kill_waits_for_it() {
        let mut p = profile(&[STROKELIGHT]);
        p.eternal_blacklight_hagel.general.mode_ready_timeout_s = 5;
        let collect = p.eternal_blacklight_hagel.general.collect_mode;
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        npc(&mut w, 10, STROKELIGHT, 4000, 50);
        assert_ne!(tick(&mut m, &w, &p, 0).mode, Some(collect));
        w.ships.get_mut(&10).unwrap().hull = Some((24, 100));
        let orders = tick(&mut m, &w, &p, 1000);
        assert_eq!(orders.mode, Some(collect));
        assert!(!orders.stop_firing);
        // At 15 % with the config not on: held off, not firing; given up after 5 s.
        w.ships.get_mut(&10).unwrap().hull = Some((10, 100));
        let orders = tick(&mut m, &w, &p, 2000);
        assert!(orders.stop_firing && orders.fire.is_none());
        assert_eq!(m.kind().fight_setup(&p).tuning.radius, Some(2000.0));
        tick(&mut m, &w, &p, 7000);
        assert_eq!(m.kind().reason, "finisher");
        // The config on: no hold; 2 s after it's gone, the config is let go.
        let mut m = EternalBlacklightHagel::new(1);
        w.config = Some(collect.config);
        w.formation = collect.formation.map(|f| f.item().to_owned());
        assert!(!tick(&mut m, &w, &p, 10_000).stop_firing);
        w.ships.remove(&10);
        assert_eq!(tick(&mut m, &w, &p, 11_000).mode, Some(collect));
        assert_ne!(tick(&mut m, &w, &p, 12_100).mode, Some(collect));
    }

    #[test]
    fn ish_and_emp_on_their_rows_below_their_hull_never_together() {
        let mut p = profile(&["Kristallon"]);
        row(&mut p, "Kristallon").ish = true;
        row(&mut p, "Kristallon").emp = true;
        p.eternal_blacklight_hagel.waves[0].use_special_emp = true;
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        item(&mut w, ISH, 1);
        item(&mut w, EMP, 1);
        npc(&mut w, 10, "Kristallon", 5400, 100);
        assert!(tick(&mut m, &w, &p, 0).use_items.is_empty());
        hp(&mut w, 0.7);
        assert_eq!(tick(&mut m, &w, &p, 1000).use_items, [ISH]);
        // ISH on (and spent): no EMP.
        w.menu.get_mut(ISH).unwrap().activatable = false;
        assert!(tick(&mut m, &w, &p, 3000).use_items.is_empty());
        assert_eq!(
            m.kind().smart_said[Smart::Emp as usize].get(),
            Some("blocked by mutual exclusion (ish / orcus / pet link up)")
        );
        // 5 s on: EMP then.
        assert_eq!(tick(&mut m, &w, &p, 7000).use_items, [EMP]);
    }

    #[test]
    fn orcus_on_its_rows_and_the_berserker_orbit() {
        let mut p = profile(&["Kristallon"]);
        row(&mut p, "Kristallon").berserker = true;
        flag(&mut p, "Kristallon", NpcFlag::BerserkerMode);
        p.eternal_blacklight_hagel.waves[0].use_berserker_mode = true;
        p.eternal_blacklight_hagel.waves[0].berserker_mode_wave = 5;
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        item(&mut w, ORCUS, 1);
        npc(&mut w, 10, "Kristallon", 5400, 100);
        assert_eq!(tick(&mut m, &w, &p, 0).use_items, [ORCUS]);
        // From the berserker wave: Orcus on, close; off, standing off for 12 s.
        wave(&mut w, 5);
        w.effects.insert(1, [effect::ASSIMILATE].into());
        tick(&mut m, &w, &p, 2000);
        assert_eq!(
            m.kind().fight_setup(&p).tuning.radius,
            Some(BERSERKER_RADIUS)
        );
        w.effects.clear();
        w.menu.get_mut(ORCUS).unwrap().activatable = false;
        tick(&mut m, &w, &p, 12_000);
        assert_eq!(m.kind().reason, "berserkerStandoff");
        tick(&mut m, &w, &p, 25_000);
        assert_eq!(m.kind().reason, "normal");
        // Its length learned (10 s): the cooldown config 2 s before its end.
        w.effects.insert(1, [effect::ASSIMILATE].into());
        tick(&mut m, &w, &p, 30_000);
        let orders = tick(&mut m, &w, &p, 38_500);
        assert_eq!(orders.mode.map(|m| m.config), Some(2));
    }

    #[test]
    fn from_the_suicide_wave_to_the_fullest_npc_unfiring_the_pet_passive() {
        let p = profile(&["Kristallon"]);
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 103);
        npc(&mut w, 10, "Kristallon", 4000, 30);
        npc(&mut w, 11, "Kristallon", 8000, 90);
        let orders = tick(&mut m, &w, &p, 0);
        assert_eq!(
            orders.mode,
            Some(p.eternal_blacklight_hagel.general.suicide_mode)
        );
        assert!(orders.stop_firing && orders.fire.is_none());
        assert_eq!(orders.move_to, Some((8000, 5000)));
        assert_eq!(m.pet_gear(), Some(gear::PASSIVE));
        assert!(status(&m).ends_with(", suiciding"));
    }

    #[test]
    fn the_pet_links_on_its_rows_below_the_hero_hull_else_repairs_itself() {
        let mut p = profile(&["Kristallon"]);
        row(&mut p, "Kristallon").hp_link = true;
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        wave(&mut w, 1);
        w.pet.active = true;
        w.pet.id = 50;
        w.pet.gears = [(gear::HP_LINK, true), (gear::REPAIR, true)].into();
        w.pet.hp = Some((100, 100));
        npc(&mut w, 10, "Kristallon", 5400, 100);
        tick(&mut m, &w, &p, 0);
        assert_eq!(m.pet_gear(), None);
        hp(&mut w, 0.6);
        tick(&mut m, &w, &p, 1000);
        assert_eq!(m.pet_gear(), Some(gear::HP_LINK));
        // Linked: held; on cooldown with the pet hurt: the repair gear.
        w.effects.insert(50, [effect::HP_LINK].into());
        tick(&mut m, &w, &p, 2000);
        assert_eq!(m.pet_gear(), Some(gear::HP_LINK));
        w.effects.clear();
        w.pet.cooldowns.insert(gear::HP_LINK_COOLDOWN, 60_000);
        w.pet.hp = Some((50, 100));
        tick(&mut m, &w, &p, 3000);
        assert_eq!(m.pet_gear(), Some(gear::REPAIR));
    }

    #[test]
    fn boosters_damage_first() {
        use orbiter_protocol::EternalBlacklightBoosterCommandBoosterType::*;
        let p = profile(&[]);
        let mut m = EternalBlacklightHagel::new(1);
        let mut w = world(460);
        w.ebg.points = 1;
        w.ebg.options = vec![(SHIELD, 5), (HITPOINTS, 5), (DMG_LASER, 3)];
        assert_eq!(tick(&mut m, &w, &p, 0).requests, [requests::ebg_option(3)]);
        assert!(tick(&mut m, &w, &p, 1000).requests.is_empty());
    }
}
