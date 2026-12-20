//! The gate engine, which every gate module runs on: outside, the ship waits on the gate's entry
//! map and gets in (through its portal, through an event portal and the window the server opens, or
//! by the gate's own means); inside, wave by wave, every NPC is fought (the NPC killer, round each
//! at its radius, 600 if the table has none), repairing away from them when the hull is low; with
//! none left, boxes are swept and it waits for the next wave; a portal up means the next wave (or,
//! done, the way out), boxes collected and the hull repaired first. Asked to leave (the
//! [`GateExit`]), it takes the next exit portal and enters no gate meanwhile.
//!
//! What differs from gate to gate is a [`GateKind`]: its gates ([`Gate`]: key, maps, entry), and
//! hooks with defaults. A gate with an availability key (`GateKind::KEY`) is also kept in the
//! account's gate availability ([`crate::game::gates`]): out (no attempts, no portal for 30 s),
//! it's marked and its "no attempts" action applied, unless a running Auto Rotation plan owns
//! it, which then picks what is next.

use super::gate_combat::{self, GateMover, GateTuning, MoveNpc, MoveTarget, MoveTick, Threat};
use super::gate_diag::Diagnostics;
use super::npc_killer::{self, Fight, FightTuning, GateCombat, Host};
use super::{Collect, KillCollect, NpcKiller};
use crate::api::{GateSource, NoAttempts, NoAttemptsAction, NpcFlag, Profile, ShipMode, TrekQuest};
use crate::game::atlas::Atlas;
use crate::game::behaviours::rotation::Setup;
use crate::game::bot::{FleetAsk, Module, Orders};
use crate::game::company::{company_map, home_map};
use crate::game::gates;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::pathfinder::{self, Area};
use crate::game::rng::Rng;
use crate::game::said::Shown;
use crate::game::world::effect::INVINCIBILITY;
use crate::game::world::{Ms, OUT_OF_RANGE, Portal, World, due, map_name, map_named, secs};
use std::collections::{BTreeMap, BTreeSet};

/// What other features ask of the gate run: to leave it at its next exit portal, by who asks; it
/// goes on as before once none does.
#[derive(Default, Debug)]
pub struct GateExit {
    owners: BTreeSet<&'static str>,
}

impl GateExit {
    pub fn request(&mut self, owner: &'static str) {
        self.owners.insert(owner);
    }

    pub fn release(&mut self, owner: &'static str) {
        self.owners.remove(owner);
    }

    pub fn wants_exit(&self) -> bool {
        !self.owners.is_empty()
    }

    /// Who asks, in order.
    pub fn owners(&self) -> Vec<&'static str> {
        self.owners.iter().copied().collect()
    }
}

/// A gate: its key (settings, logs), its maps in order, and how it's entered.
#[derive(Debug, PartialEq)]
pub struct Gate {
    pub key: &'static str,
    pub maps: &'static [u32],
    pub entry: Entry,
}

/// How a gate is entered, from its entry map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    /// Through a portal of this design (α–Kuiper, Vortex of Terror, Gauntlet of Plutus…).
    Portal(i32),
    /// Through the event portal of this design, which opens the gate's window; the kind's
    /// [`GateKind::enter`] then asks to enter (Voyager's Ascent, Trinity Trials, Fiesta).
    Window(i32),
    /// By the kind's [`GateKind::enter`] alone: an item, a window (Eternal Blacklight, DSE).
    Own,
    /// Through the portal the kind picks ([`GateKind::entry_portal`]): its design isn't known
    /// (Vortex of Terror).
    Picked,
}

/// What a gate kind goes for outside.
#[derive(Debug, PartialEq)]
pub enum Outside {
    /// Nothing from the engine: the kind's own step taken if any (farming an event's points,
    /// its own "no attempts" action, asking the server).
    Took,
    /// Into this gate.
    Go(&'static Gate),
    /// Waiting, saying why.
    Wait(String),
    /// Fighting the NPCs where it is, saying why (Hades in another gate).
    Fight(String),
    /// The gate's out, saying why: none left today (out until the daily reset), or for now
    /// (looked at again after the recheck).
    Out { why: String, today: bool },
}

/// How the engine runs a gate now, from the kind's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tuning {
    /// Boxes swept with the map clear, and before a wave's portal is taken.
    pub collect_boxes: bool,
    pub collect_before_jump: bool,
    /// The end-of-gate config, the share of their hull (%) the last wave's NPCs are down to for
    /// it, and how long (s) the map's to be clear for it (0: not then); none: never.
    pub end_gate: Option<(ShipMode, u32, u32)>,
    /// No progress this long: a reconnect at 3/5 of it, then a death in the radiation; none:
    /// never.
    pub stuck_reset: Option<Ms>,
}

/// A gate module's day, which Auto Rotation's daily latch reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Daily {
    /// Its name, as the log says it.
    pub name: &'static str,
    /// Its gate's key.
    pub key: &'static str,
    /// Nothing left to do today.
    pub complete: bool,
    /// In a run: no switch meanwhile.
    pub mid_run: bool,
    /// Done is done until the daily reset; otherwise looked at again later.
    pub resets_daily: bool,
}

/// How a gate kind fights ([`GateKind::fight_setup`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FightSetup {
    /// How the NPC is picked.
    pub combat: GateCombat,
    /// The Galaxy Gate's combat tuning: its own pick, circling, herd back-off, corner cleanup and
    /// repair flee; none: the NPC killer's.
    pub gate: Option<GateTuning>,
    /// Its say over each NPC: radius and RSB; by default the NPC table's.
    pub tuning: FightTuning,
    /// The fight logged ("Log combat diagnostics", see [`Diagnostics`]).
    pub diagnostics: bool,
}

impl FightSetup {
    /// DarkBot's nearest, `corner` its corner rule.
    pub fn darkbot(corner: bool) -> Self {
        Self {
            combat: GateCombat::DarkBot { corner },
            ..Self::default()
        }
    }
}

/// The account's "Repair below" and "Repair until".
pub fn account_repair(profile: &Profile) -> (u32, u32) {
    (
        profile.safety.repair_hp_below_percent,
        profile.safety.repair_hp_until_percent,
    )
}

/// A gate kind's day, which the engine makes its [`Daily`] of: the key its gate's, in a run
/// while inside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub name: &'static str,
    pub complete: bool,
    pub resets_daily: bool,
    /// Entering (the window answered) counts as in a run too.
    pub entering: bool,
}

/// What a gate module is: its gates and how they differ from the engine's defaults. See the
/// [module docs](self).
pub trait GateKind: Send {
    /// For the log, like `galaxy gate`.
    const NAME: &'static str;
    /// Its gate's availability key, as Auto Rotation's rule kind for it has it; none: not kept, no
    /// "no attempts" action (α–Kuiper).
    const KEY: Option<&'static str> = None;
    /// The log line that says a run of its gate is over (`log_msg_gg_completed_…`), said on one of
    /// its maps, and how long the gate's out then (0: not out, the run just over, see
    /// [`GateKind::completed`]).
    const COMPLETION: Option<(&'static str, i64)> = None;
    /// Who's not heeded asking for the gate to be left (Hades, the Stuck Detector).
    const UNHEEDED_EXITS: &'static [&'static str] = &[];
    /// The server's "gate on cooldown" said within a minute of jumping its entry portal puts the
    /// gate out for that long.
    const SERVER_COOLDOWN: bool = false;
    /// With no gate key, the Auto Rotation rule (its id) that owns it while on, its "no attempts"
    /// action left to the rotation then (`owns(RuleKind.id())`: Kristallon Apotheosis); its day's
    /// key too.
    const RULE: Option<&'static str> = None;
    /// Destroyed inside, it comes back on the spot, never at the base after dying in a row (the
    /// Galaxy Gate, Eternal Blacklight and Mimesis Mutiny).
    const REVIVE_IN_GATE: bool = false;
    /// The server's refusal of the entry while a run of the gate is going on, by its log key: heard
    /// on the entry map, a 30 s pause there (Quarantine Zone).
    const REFUSAL: Option<&'static str> = None;
    /// Its gate going out is only marked, never followed by its "no attempts" action; the kind sees
    /// the time out itself (Vortex of Greed).
    const MARK_ONLY: bool = false;
    /// Inside, with no NPCs nor portal, nothing's done this long after landing on a map or the
    /// portals going (no idling, no sweeping, the wave awaited where it is).
    const SPAWN_GRACE: Ms = 0;
    /// Inside, while the kind lets the engine fight: the boxes within this reach first, unless the
    /// target's below a quarter of its hull (Vortex of Greed's coin boxes).
    const COLLECT_FIRST: Option<f64> = None;
    /// Inside, every box counts, beyond the box table.
    const ANY_BOX: bool = false;

    /// The gate whose map the ship is on.
    fn inside(&self, world: &World) -> Option<&'static Gate>;
    /// What to go for, outside, given the account's view of the gate (its availability, whether
    /// Auto Rotation owns it), or its own step taken ([`Outside::Took`]).
    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside;
    /// Where outside the ship waits to get in, which travel takes it to first; none: where it is.
    /// Only asked outside its gates.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32>;
    /// How the engine runs `gate` now; by default, no boxes and no end-of-gate config.
    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning::default()
    }

    /// First each tick, with a map: the gate's info asked for and the like; true: it took the tick.
    fn pre_tick(&mut self, _world: &World, _profile: &Profile, _now: Ms, _o: &mut Orders) -> bool {
        false
    }
    /// The kind's part in getting into `gate`, each tick outside before its portal is taken (an
    /// enter request once the window's open, an item); true: it took the tick.
    fn enter(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _gate: &'static Gate,
        _floor: &Floor,
        _now: Ms,
        _orders: &mut Orders,
    ) -> bool {
        false
    }
    /// Outside, on the entry map: the gate's portal; by default the one of its entry's design.
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        gate: &Gate,
        _f: &Floor,
    ) -> Option<&'w Portal> {
        design_portal(world, gate)
    }
    /// Inside: the run's over, out by the exit portal.
    fn exit(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> bool {
        false
    }
    /// The wave the gate says it's on: a new one is progress.
    fn wave(&self, _world: &World, _gate: &Gate) -> Option<i16> {
        None
    }
    /// Its NPCs' names end with this symbol and their spawn (`α12`); its last spawn, if known.
    fn spawns(&self, _gate: &Gate) -> Option<(char, Option<u32>)> {
        None
    }
    /// Inside, neither fighting, nor in the spawn grace, nor repairing before a jump, with no
    /// progress this long: a reconnect (3 min for every gate unless the kind says otherwise); none:
    /// never.
    fn stall_refresh(&self) -> Option<Ms> {
        Some(STALL_REFRESH)
    }
    /// Where to roam with nothing to do; by default the middle of the map.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        world.middle()
    }
    /// Its "no attempts" action.
    fn no_attempts(&self, _profile: &Profile) -> NoAttempts {
        NoAttempts::default()
    }
    /// Its day, if it has one, given the account's view of the gate (VoT and Trinity are done for
    /// the day while it's known out).
    fn day(&self, _world: &World, _floor: &Floor) -> Option<Day> {
        None
    }
    /// What it's at, when the engine has nothing to say this tick.
    fn status(&self) -> Option<String> {
        None
    }
    /// Its status logged as it changes ("Log status").
    fn log_status(&self, _profile: &Profile) -> bool {
        false
    }
    /// A new connection: what belonged to the last one goes.
    fn joined(&mut self) {}
    /// Why the schedule and Auto Rotation may not switch away from it now, beyond a run.
    fn holds(&self) -> Option<String> {
        None
    }
    /// The Galaxy Trek missions given up today, for its chores (the Galaxy Trek kind's).
    fn trek_given_up(&self) -> Option<&BTreeSet<TrekQuest>> {
        None
    }
    /// Inside, after [`GateKind::before_inside`], how it fights; by default the gate's own picker,
    /// the NPC killer's moves and table, not logged.
    fn fight_setup(&self, _profile: &Profile) -> FightSetup {
        FightSetup::default()
    }
    /// Inside with a portal up, not asked out: the way on, knowing where the map's portals lead as
    /// far as the atlas does (`leads`, by portal id: the wire doesn't say) and whether the wave's
    /// NPCs are up; by default any portal but a way out, else the exit with the map clear. See
    /// [`along_chain`], [`on_or_out`].
    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        on_or_out(any_on(world), npcs, || self.exit_portal(world, gate, leads))
    }
    /// Inside, a portal's taken with NPCs on the map.
    fn jump_with_npcs(&self) -> bool {
        true
    }
    /// Inside, the boxes (by hash) the hero leaves alone now.
    fn skip_boxes(&self, _world: &World, _profile: &Profile, _now: Ms) -> Vec<String> {
        Vec::new()
    }
    /// The log said a run's over ([`GateKind::COMPLETION`]).
    fn completed(&mut self) {}
    /// `map` is one of its gates' (for [`GateKind::COMPLETION`]: the line counts only there).
    fn gate_map(&self, _map: u32) -> bool {
        false
    }
    /// The P.E.T. gear it wants on now, over the page's.
    fn pet_gear(&self) -> Option<i16> {
        None
    }
    /// The P.E.T. put away now, over the page's.
    fn pet_away(&self, _world: &World) -> bool {
        false
    }
    /// The P.E.T. out (true) or in (false) now, whatever the page says.
    fn pet_enabled(&self, _world: &World) -> Option<bool> {
        None
    }
    /// Inside, the way out; by default see [`exit_portal`].
    fn exit_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        exit_portal(world, gate, leads)
    }
    /// On the entry map, its portal not (yet) there: what's said meanwhile.
    fn waiting_portal(&self, _world: &World) -> String {
        "Waiting for the entrance portal".into()
    }
    /// Inside, the NPC to fight instead of the engine's pick.
    fn target(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _gate: &Gate,
        _now: Ms,
    ) -> Option<i32> {
        None
    }
    /// Inside, where to stay while fighting `target`, or repairing (none), over the repair flee.
    fn hold(&self, _world: &World, _target: Option<i32>, _now: Ms) -> Option<(i32, i32)> {
        None
    }
    /// Inside, the NPCs (by id) not fought now, nor counted as the wave's.
    fn skip_npcs(&self, _world: &World, _profile: &Profile, _now: Ms) -> Vec<i32> {
        Vec::new()
    }
    /// Outside, the safety may take the ship now; by default always.
    fn safety(&self, _world: &World) -> bool {
        true
    }
    /// Destroyed inside now, back by the Vortex of Greed's own way (its `STRIKE_AND_EXIT` revive
    /// override), in the gate.
    fn strike_and_exit(&self) -> bool {
        false
    }
    /// A group gate: which, and the stage it's on (0: not in yet), for the fleet's group board.
    fn board(&self, _world: &World) -> Option<(crate::api::BoardGate, i32)> {
        None
    }
    /// Inside, the hull's share (%) repaired below and until (none: not now); by default the
    /// account's "Repair below" and "Repair until".
    fn repair_range(&self, _world: &World, profile: &Profile) -> Option<(u32, u32)> {
        Some(account_repair(profile))
    }
    /// Outside, the gate going out (`Outside::Out`) is out until then (wall clock, the server's
    /// cooldown as its source) rather than for the recheck; none: for the recheck.
    fn out_until(&self, _world: &World, _profile: &Profile, _f: &Floor, _now: Ms) -> Option<i64> {
        None
    }
    /// Farming the working map while the gate's out (the waiting farm): what it's at (none: what
    /// the "no attempts" action said), and whether boxes are collected meanwhile.
    fn farm_tick(&mut self, _world: &World, _profile: &Profile, _now: Ms) -> Option<String> {
        None
    }
    fn farm_collects(&self, _profile: &Profile) -> bool {
        true
    }
    /// The waiting farm's over before the gate opens: it's open again.
    fn farm_done(&self, _world: &World, _profile: &Profile, _now: Ms) -> bool {
        false
    }
    /// Known out, it's open again before its time, whatever its "no attempts" action (Galaxy
    /// Trek's pause lifting as soon as a task appears).
    fn open_again(&self, _world: &World, _profile: &Profile, _now: Ms) -> bool {
        false
    }
    /// Inside, ahead of the engine's step; true: it took the tick (its own orders given, the
    /// engine's left out).
    fn before_inside(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _gate: &Gate,
        _now: Ms,
        _orders: &mut Orders,
    ) -> bool {
        false
    }
    /// Inside, after the engine's step (`repairing` or not): the kind's own orders on top (a config
    /// pinned, an item used).
    fn after_inside(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _gate: &Gate,
        _repairing: bool,
        _now: Ms,
        _orders: &mut Orders,
    ) {
    }
}

/// Inside with a portal up: what's done about it ([`GateKind::way_on`]).
#[derive(Debug, PartialEq)]
pub enum WayOn<'w> {
    /// Through this portal (once the hull allows with NPCs up).
    Jump(&'w Portal),
    /// No way on: waiting for one with the map clear, nothing done.
    Wait,
    /// Not now: on as with no portal up, fighting, sweeping and roaming about the idle point
    /// (Quarantine Zone's waves).
    Roam,
}

impl<'w> WayOn<'w> {
    /// Through `portal` if any, else waiting.
    pub fn by(portal: Option<&'w Portal>) -> Self {
        portal.map_or(WayOn::Wait, WayOn::Jump)
    }
}

/// On through `next`, else out through `exit` once the map's clear.
pub fn on_or_out<'w>(
    next: Option<&'w Portal>,
    npcs: bool,
    exit: impl FnOnce() -> Option<&'w Portal>,
) -> WayOn<'w> {
    WayOn::by(next.or_else(|| if npcs { None } else { exit() }))
}

/// Any portal but a way out.
pub fn any_on(world: &World) -> Option<&Portal> {
    (world.portals.values()).find(|p| !EXIT_DESIGNS.contains(&p.design))
}

/// The portal of `gate`'s entry design, if it has one.
pub fn design_portal<'w>(world: &'w World, gate: &Gate) -> Option<&'w Portal> {
    let (Entry::Portal(design) | Entry::Window(design)) = gate.entry else {
        return None;
    };
    world.portals.values().find(|p| p.design == design)
}

/// The way out of `gate`: a portal the atlas knows leads off the gate's maps, else a regular gate's
/// or the tutorial's.
pub fn exit_portal<'w>(
    world: &'w World,
    gate: &Gate,
    leads: &BTreeMap<i32, u32>,
) -> Option<&'w Portal> {
    let off = |to: u32| Some(to) != world.map_id && !gate.maps.contains(&to);
    (world.portals.iter())
        .find(|(id, _)| leads.get(id).is_some_and(|&to| off(to)))
        .map(|(_, p)| p)
        .or_else(|| (world.portals.values()).find(|p| EXIT_DESIGNS.contains(&p.design)))
}

/// The portal on along `gate`'s maps, for a gate with several portals on a map: one the atlas knows
/// leads to a later map of the gate, else one it knows nothing of that `unknown` lets through (by
/// its id); never a way out, nor one known to lead off the gate.
pub fn along_chain<'w>(
    world: &'w World,
    gate: &Gate,
    leads: &BTreeMap<i32, u32>,
    unknown: impl Fn(i32) -> bool,
) -> Option<&'w Portal> {
    let at = |map: u32| gate.maps.iter().position(|&m| m == map);
    let here = world.map_id.and_then(at);
    let later = |to: u32| at(to).is_some_and(|i| here.is_none_or(|h| i > h));
    let open = || (world.portals.iter()).filter(|(_, p)| !EXIT_DESIGNS.contains(&p.design));
    open()
        .find(|(id, _)| leads.get(id).is_some_and(|&to| later(to)))
        .or_else(|| open().find(|&(&id, _)| !leads.contains_key(&id) && unknown(id)))
        .map(|(_, p)| p)
}

/// Why a gate isn't entered.
fn not_entering(gate: &str, owner: &str) -> String {
    let why = if owner == "loadout" {
        "a loadout is due".to_owned()
    } else {
        format!("{owner} asked for the gate to be left")
    };
    format!("Not entering {gate}: {why}")
}

/// The spawn an NPC of the gate is from, by its name.
fn spawn(name: &str, symbol: char) -> Option<u32> {
    let last = name.trim().rsplit(' ').next()?;
    let digits = last.strip_prefix(symbol)?;
    digits.parse().ok().filter(|&n| n <= 10_000)
}

/// Since when the end-of-gate config is on, and why.
#[derive(Default)]
struct EndGate {
    highest: u32,
    distrusted: bool,
    latched: Option<&'static str>,
    clear_since: Option<Ms>,
    portal_up: bool,
    portal_gone_at: Option<Ms>,
    /// The map clear long enough, no portal held and the last spawn not readable.
    waiting: bool,
}

/// After a portal goes, this long before the end-of-gate config may come on.
const PORTAL_HOLD: Ms = 15_000;

/// The gate's progress: a kill, a new NPC, damage on the target, a wave or a map; with none for
/// long, a reconnect and then a death in the radiation.
#[derive(Default)]
struct Watch {
    since: Option<Ms>,
    last: &'static str,
    seen: BTreeSet<i32>,
    hulls: BTreeMap<i32, i64>,
    destroyed: Option<u32>,
    wave: Option<i16>,
    map: Option<u32>,
    dead: bool,
    reconnected: bool,
    resetting: bool,
}

/// What the module reads of the account besides the world, ahead of each tick: whether Auto
/// Rotation owns its gate, the wall clock (Unix ms), the next daily reset, when the gate opens
/// (0: open) and the profiles there are; where the map's portals lead, by portal id, as far as
/// the atlas knows (read in travel).
#[derive(Clone, Debug, Default)]
pub struct Floor {
    pub owned: bool,
    pub wall: i64,
    pub next_reset: i64,
    pub available_at: i64,
    /// Why it's out, while it is.
    pub source: Option<GateSource>,
    pub profiles: Vec<String>,
    pub leads: BTreeMap<i32, u32>,
}

impl Floor {
    /// The gate's known out.
    pub fn known_out(&self) -> bool {
        self.available_at > self.wall
    }
}

/// Past the map's edge, this far into the radiation.
pub const PAST_EDGE: i32 = 500;
/// A portal's design taking the ship out: a regular gate or the tutorial's.
pub const EXIT_DESIGNS: [i32; 2] = [1, 55];
/// At a portal this near, it jumps; at most this often.
pub const PORTAL_REACH: f64 = 200.0;
const JUMP_GAP: Ms = 2500;
/// Repairing, this far from the nearest NPC.
const REPAIR_AWAY: f64 = 2500.0;
/// Idle: somewhere this near the idle point, a new place this often.
const IDLE_REACH: i32 = 300;
const IDLE_GAP: Ms = 5000;
/// On the entry map this long without the gate's portal: it's out; a look this long after the last
/// one starts again (the module didn't run in between).
const PORTAL_ABSENT: Ms = 30_000;
const PORTAL_LOOK_GAP: Ms = 1000;

/// The server's "gate on cooldown" counts this long after jumping the entry portal.
const ENTRY_ATTEMPT: Ms = 60_000;

/// The entry refused (a run going on): this long before trying again.
const REFUSED_WAIT: Ms = 30_000;

/// Roaming with nothing to pick: a new place once this near the last.
const ROAM_REACHED: f64 = 20.0;
/// The engine's stall refresh.
pub const STALL_REFRESH: Ms = 180_000;

/// Held at a point: off it by more than this, back to it.
const HOLD_REACH: f64 = 60.0;
/// A status changed only in its counts (`(…)` at its end) is logged again after this long.
const LOG_GAP: Ms = 30_000;

/// After an enter request, the instance is waited for this long; a map landed on meanwhile is
/// the gate's (see [`GateMaps`]).
pub const ENTER_WAIT: Ms = 15_000;
/// A gate's window is answered this long after it came, and only within this long; after a jump
/// through its portal, the window's waited for this long before jumping again.
pub const WINDOW_HOLD: Ms = 1500;
const WINDOW_FRESH: Ms = 30_000;
const JUMP_WAIT: Ms = 10_000;

/// The way into a window gate (Voyager's Ascent, Trinity Trials, Fiesta): its portal jumped, the
/// window the server opens then answered once, held 1.5 s first.
#[derive(Debug, Default)]
pub struct WindowEntry {
    /// The window last answered (by its time).
    pub answered: Option<Ms>,
    /// Since when the window's been open.
    pub ready_at: Option<Ms>,
    /// When the portal was last jumped.
    pub jumped_at: Option<Ms>,
}

impl WindowEntry {
    /// The window that came `at` isn't answered, and came within 30 s.
    pub fn fresh(&self, at: Ms, now: Ms) -> bool {
        self.answered.is_none_or(|a| at > a) && now <= at + WINDOW_FRESH
    }

    /// The window's open: held since the first tick it was, whether for 1.5 s.
    pub fn held(&mut self, now: Ms) -> bool {
        let since = *self.ready_at.get_or_insert(now);
        now >= since + WINDOW_HOLD
    }

    /// The window that came `at` answered.
    pub fn answer(&mut self, at: Ms) {
        (self.answered, self.ready_at) = (Some(at), None);
    }

    /// The portal just jumped: the window waited for.
    pub fn waiting(&self, now: Ms) -> bool {
        !due(self.jumped_at, JUMP_WAIT, now)
    }

    /// Ready for the next entry.
    pub fn reset(&mut self) {
        (self.ready_at, self.jumped_at) = (None, None);
    }

    /// On the way to the window's `portal`: "Waiting for gate window..." while the portal just
    /// jumped is answered; else stamped jumped at it (the engine jumps it this tick).
    pub fn approach(
        &mut self,
        world: &World,
        portal: Option<&Portal>,
        now: Ms,
    ) -> Option<&'static str> {
        if self.waiting(now) {
            return Some("Waiting for gate window...");
        }
        if portal.is_some_and(|p| at_portal(world, p, now)) {
            self.jumped_at = Some(now);
        }
        None
    }
}

/// The hero at `portal`, not moving: the engine jumps it this tick.
pub fn at_portal(world: &World, portal: &Portal, now: Ms) -> bool {
    (world.hero.as_ref()).is_some_and(|hero| {
        !hero.motion.moving(now)
            && distance(hero.motion.at(now), (portal.x, portal.y)) <= PORTAL_REACH
    })
}

/// A map of the galaxy's own (1-1 to 4-5, 5-x, the BL maps, ???): never a gate's.
fn ordinary(map: u32) -> bool {
    map == 42 || map_named(&map_name(map)).is_some()
}

/// The maps of a gate whose ids aren't known (Voyager's Ascent, Trinity Trials), learned by the
/// module (it lives on through reconnects): the map landed on within 15 s of an enter request, and
/// any reached from one of them through a portal on (a later wave's), never an ordinary map, nor
/// one reached after a death (a revive, a flee home).
#[derive(Default)]
pub struct GateMaps {
    maps: BTreeSet<u32>,
    /// The map last tick, whether the ship died there, and whether it was at a portal on there.
    last: Option<u32>,
    died: bool,
    at_portal: bool,
}

impl GateMaps {
    pub fn contains(&self, map: u32) -> bool {
        self.maps.contains(&map)
    }

    /// Ahead of each tick, the module's enter request (when, and from which map) as it stands.
    pub fn note(
        &mut self,
        name: &str,
        world: &World,
        entering: Option<(Ms, Option<u32>)>,
        now: Ms,
    ) {
        let Some(map) = world.map_id else { return };
        if self.last != Some(map) {
            let entered =
                entering.is_some_and(|(at, from)| from != Some(map) && now < at + ENTER_WAIT);
            if (entered || self.at_portal)
                && !self.died
                && world.death.is_none()
                && !ordinary(map)
                && self.maps.insert(map)
            {
                tracing::info!("{name}: learned the gate's map: {map}");
            }
            (self.last, self.died) = (Some(map), false);
        }
        self.died |= world.death.is_some();
        let here = world.hero_at(now);
        self.at_portal = self.maps.contains(&map)
            && here.is_some_and(|here| {
                (world.portals.values()).any(|p| {
                    !EXIT_DESIGNS.contains(&p.design)
                        && distance(here, (p.x, p.y)) <= PORTAL_REACH * 1.5
                })
            });
    }
}

/// Inside a window gate: `line`, then its NPCs or the next wave awaited.
pub fn wave_line(line: &str, world: &World) -> String {
    let npcs = world.ships.values().filter(|n| n.npc).count();
    if npcs > 0 {
        format!("{line}: {npcs} NPCs")
    } else {
        format!("{line}: waiting for next wave")
    }
}

/// Wave `n` as the engine counts it ([`GateKind::wave`]); none before the first.
pub fn wave_no<T: Copy + Default + PartialOrd + TryInto<i16>>(n: T) -> Option<i16> {
    (n > T::default()).then(|| n.try_into().unwrap_or(i16::MAX))
}

/// The level's name.
pub fn level_name(level: i32) -> String {
    match level {
        1 => "Easy".into(),
        2 => "Normal".into(),
        3 => "Hard".into(),
        4 => "Expert".into(),
        5 => "Nightmare".into(),
        n => format!("Level {n}"),
    }
}

/// The company's X-1, or its X-8 where the ship is (where the event portals are).
pub fn base_map(world: &World) -> Option<u32> {
    let f = world.hero.as_ref()?.faction;
    let (home, outpost) = (home_map(f)?, company_map(8, f)?);
    Some(if world.map_id == Some(outpost) {
        outpost
    } else {
        home
    })
}

/// Flying to a portal and through it: at it, not moving, a jump at most every 2.5 s once the server
/// allows.
#[derive(Debug, Default)]
pub struct PortalJump {
    jumped_at: Option<Ms>,
}

impl PortalJump {
    /// To the portal at `at` and through it.
    pub fn jump(&mut self, world: &World, at: (i32, i32), now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        if hero.motion.moving(now) || distance(hero.motion.at(now), at) > PORTAL_REACH {
            if distance(hero.motion.to, at) > PORTAL_REACH {
                orders.move_to = Some(at);
            }
            return;
        }
        if now >= world.jump_blocked_until && due(self.jumped_at, JUMP_GAP, now) {
            orders.jump = true;
            self.jumped_at = Some(now);
        }
    }
}

/// A random point within `reach` of `at` on each axis.
pub fn around(rng: &mut Rng, at: (i32, i32), reach: i32) -> (i32, i32) {
    (
        at.0 + rng.below(2 * reach) - reach,
        at.1 + rng.below(2 * reach) - reach,
    )
}

/// Past the map's edge nearest `at`, [`PAST_EDGE`] into the radiation.
pub fn past_nearest_edge(world: &World, (x, y): (i32, i32)) -> (i32, i32) {
    let (w, h) = world.size();
    [
        (x, (-PAST_EDGE, y)),
        (w - x, (w + PAST_EDGE, y)),
        (y, (x, -PAST_EDGE)),
        (h - y, (x, h + PAST_EDGE)),
    ]
    .into_iter()
    .min_by_key(|(d, _)| *d)
    .map_or((x, y), |(_, to)| to)
}

/// The hero's place among its group's ids, sorted, of `count` (a guess): the spot a member waits at
/// "By group position".
pub fn group_slot(world: &World, count: usize) -> usize {
    let me = world.hero_id().unwrap_or(0);
    let members = world.group.iter().flat_map(|g| g.members.keys().copied());
    slot_for(me, members, count)
}

fn slot_for(me: i32, members: impl IntoIterator<Item = i32>, count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let mut ids: Vec<i32> = members.into_iter().filter(|&id| id != me).collect();
    ids.push(me);
    ids.sort_unstable();
    ids.iter().position(|&id| id == me).unwrap_or(0) % count
}

/// A little up and left of the middle.
pub fn up_left(world: &World) -> (i32, i32) {
    let (w, h) = world.size();
    (w * 2 / 5, h * 2 / 5)
}

/// To `at` and staying there (a kind's hold).
fn stay(world: &World, at: (i32, i32), orders: &mut Orders) {
    if (world.hero.as_ref()).is_some_and(|h| distance(h.motion.to, at) > HOLD_REACH) {
        orders.move_to = Some(at);
    }
}

/// Since when the gate's portal is missing on the entry map, which map, and when last looked.
#[derive(Clone, Copy)]
struct PortalWatch {
    map: Option<u32>,
    since: Ms,
    last: Ms,
}

/// A kind's status is logged when it changes; changed only in its counts, the `(…)` at its end, at
/// most every 30 s.
fn log_due(last: Option<&(String, Ms)>, status: &str, now: Ms) -> bool {
    let key = |s: &str| s.split(" (").next().unwrap_or(s).to_owned();
    last.is_none_or(|(last, at)| {
        last != status && (key(last) != key(status) || now >= at + LOG_GAP)
    })
}

/// A gate module: the engine running a [`GateKind`].
pub struct GateRun<K> {
    kind: K,
    killer: NpcKiller,
    /// The Galaxy Gate's mover (with [`FightSetup::gate`]).
    mover: GateMover,
    diag: Diagnostics,
    collect: Collect,
    inside: Option<&'static Gate>,
    portal_jump: PortalJump,
    repairing: bool,
    /// The fight logged (the kind's [`FightSetup::diagnostics`]).
    diagnostics: bool,
    idle_at: Option<Ms>,
    rng: Rng,
    end: EndGate,
    watch: Watch,
    /// Who asks for the gate to be left (see [`GateExit`]), and what was last said.
    exit_asked: Vec<&'static str>,
    /// The NPCs the kind leaves alone, not counted as the wave's.
    skip: Vec<i32>,
    /// The owners of the ask to leave already said.
    announced: BTreeSet<&'static str>,
    /// Outside past the pre-tick last tick: the P.E.T. put away.
    pet_away: bool,
    floor: Floor,
    /// Since when the gate's portal is missing on the entry map.
    portal_missing: Option<PortalWatch>,
    /// The "no attempts" action: applied while the gate's out; paused until then (wall clock), or
    /// farming the working map; what it said.
    acted: bool,
    paused_until: Option<i64>,
    farming: bool,
    farm: Option<KillCollect>,
    out_status: Option<String>,
    status: Shown,
    /// The kind's status last logged, and when.
    logged: Option<(String, Ms)>,
    /// When the entry portal was last jumped, and from where; the completion and cooldown lines
    /// last seen, by when they came; when the module started (a line from before is another
    /// module's).
    entry_attempt: Option<(Ms, Option<u32>)>,
    started: Option<Ms>,
    seen_completion: Option<Ms>,
    seen_cooldown: Option<Ms>,
    /// The spawn grace: the map and whether portals were up last tick, and until when; since when
    /// the run's been calm (for the stall refresh).
    grace: Option<(Option<u32>, bool)>,
    grace_until: Ms,
    calm_since: Option<Ms>,
    /// The entry refused: the refusal last seen (by when it came), waiting until then.
    seen_refusal: Option<Ms>,
    refused_until: Option<Ms>,
}

impl<K: GateKind> GateRun<K> {
    pub fn with(kind: K, seed: u64) -> Self {
        let mut killer = NpcKiller::new(seed);
        killer.gate = true;
        Self {
            kind,
            killer,
            mover: GateMover::new(seed.rotate_left(13)),
            diag: Diagnostics::default(),
            collect: Collect::new(seed.rotate_left(7)),
            inside: None,
            portal_jump: PortalJump::default(),
            repairing: false,
            diagnostics: false,
            idle_at: None,
            rng: Rng::new(seed),
            end: EndGate::default(),
            watch: Watch::default(),
            exit_asked: Vec::new(),
            skip: Vec::new(),
            announced: BTreeSet::new(),
            pet_away: false,
            floor: Floor::default(),
            portal_missing: None,
            acted: false,
            paused_until: None,
            farming: false,
            farm: None,
            out_status: None,
            status: Shown::default(),
            logged: None,
            entry_attempt: None,
            started: None,
            seen_completion: None,
            seen_cooldown: None,
            seen_refusal: None,
            refused_until: None,
            grace: None,
            grace_until: 0,
            calm_since: None,
        }
    }

    pub fn kind(&self) -> &K {
        &self.kind
    }

    pub fn kind_mut(&mut self) -> &mut K {
        &mut self.kind
    }

    /// Logged once.
    fn say(&mut self, what: &str) {
        self.status.say(K::NAME, what);
    }

    /// Logged once, and the module's status.
    fn show(&mut self, what: String) {
        self.status.show(K::NAME, what);
    }

    /// The kind's status, logged with its "Log status" (see [`log_due`]).
    fn log_status(&mut self, status: &str, now: Ms) {
        if log_due(self.logged.as_ref(), status, now) {
            tracing::info!("{}: {status}", K::NAME);
            self.logged = Some((status.to_owned(), now));
        }
    }

    /// The NPCs of the wave: any not left alone by the kind.
    fn wave_npcs(&self, world: &World) -> bool {
        (world.ships.values()).any(|n| n.npc && !self.skip.contains(&n.user_id))
    }

    /// The hull's share (%) and the kind's repair range; not repairing (the run's over): as if
    /// full, never below.
    fn hull(&self, world: &World, profile: &Profile) -> (f64, u32, u32) {
        let Some((below, until)) = self.kind.repair_range(world, profile) else {
            return (100.0, 0, 0);
        };
        let hp = world
            .hero
            .as_ref()
            .map_or(100.0, |h| h.hull_share() * 100.0);
        (hp, below, until)
    }

    /// Repairing from below the kind's range until its top.
    fn update_repairing(&mut self, world: &World, profile: &Profile) {
        let (hp, below, until) = self.hull(world, profile);
        if hp < f64::from(below) {
            self.repairing = true;
        } else if hp >= f64::from(until) {
            self.repairing = false;
        }
    }

    /// The fight's target: the kind's, else the killer's pick.
    fn pick(&mut self, world: &World, profile: &Profile, areas: &[Area], now: Ms) -> Option<i32> {
        let chosen = (self.inside).and_then(|gate| self.kind.target(world, profile, gate, now));
        match chosen {
            Some(id) => {
                self.killer.aim(Some(id));
                Some(id)
            }
            None => self.killer.acquire(world, profile, areas, now, false),
        }
    }

    /// Roams about the idle point.
    fn idle(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        if !due(self.idle_at, IDLE_GAP, now) {
            return;
        }
        self.idle_at = Some(now);
        // Waiting for the end-of-gate config on a clear map: round the middle.
        let (x, y) = if self.end.waiting {
            world.middle()
        } else {
            self.kind.idle_point(world)
        };
        orders.move_to = Some(around(&mut self.rng, (x, y), IDLE_REACH));
    }

    fn outside(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        // Asked to leave: no gate entered, the ship stopped where it is, each new owner said.
        if !self.exit_asked.is_empty() && !self.farming {
            for owner in self.exit_asked.clone() {
                if self.announced.insert(owner) {
                    tracing::info!("{}: {}", K::NAME, not_entering(K::NAME, owner));
                }
            }
            let owners = self.exit_asked.join(", ");
            self.status.now = Some(format!("Not entering {} - waiting for {owners}", K::NAME));
            orders.stop = (world.hero.as_ref()).is_some_and(|h| h.motion.moving(now));
            return;
        }
        if let Some(until) = self.refused_until {
            if now < until {
                self.status.now = Some(format!("paused {}s", (until - now) / 1000));
                return;
            }
            self.refused_until = None;
        }
        if let Some(key) = K::KEY
            && self.held(world, profile, key, now, orders)
        {
            return;
        }
        match (self.kind).outside(world, profile, now, &self.floor, orders) {
            Outside::Took => {}
            Outside::Wait(why) => self.show(why),
            Outside::Fight(why) => {
                self.show(why);
                let areas = pathfinder::obstacles(world, profile);
                self.fight(world, profile, &areas, now, orders);
            }
            Outside::Out { why, today } => self.out(world, profile, (why, today), now, orders),
            Outside::Go(gate) => self.go(world, profile, gate, now, orders),
        }
    }

    /// While the gate's out: paused, farming the working map, or waiting for it to open (its
    /// "no attempts" action applied again if none is in effect, after a restart or another
    /// profile); whether that's what's done.
    fn held(
        &mut self,
        world: &World,
        profile: &Profile,
        key: &str,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if K::MARK_ONLY {
            return false;
        }
        if !self.floor.known_out() {
            // Open (again): no pause, no farming.
            (self.acted, self.paused_until, self.farming) = (false, None, false);
            self.out_status = None;
            return false;
        }
        let said = |s: &Option<String>| s.clone().unwrap_or_else(|| format!("{key}: unavailable"));
        if self.floor.owned {
            // Auto Rotation picks what is next, whatever was going on.
            (self.paused_until, self.farming) = (None, false);
            self.show(format!(
                "{key}: unavailable; Auto Rotation picks what is next"
            ));
            return true;
        }
        let wall = self.floor.wall;
        if self.kind.open_again(world, profile, now) {
            // Open again before its time, whatever the action.
            (self.acted, self.paused_until, self.farming, self.out_status) =
                (false, None, false, None);
            self.floor.available_at = 0;
            if let Some(key) = K::KEY {
                orders.ask.push(FleetAsk::Gate(gates::clear(key)));
            }
            return false;
        }
        if let Some(until) = self.paused_until {
            if wall < until {
                self.show(said(&self.out_status));
                return true;
            }
            // Over while still out: the action again.
            (self.paused_until, self.acted) = (None, false);
        }
        let farm =
            self.kind.no_attempts(profile).fallback.action == NoAttemptsAction::FarmWorkingMap;
        if self.farming && farm && self.kind.farm_done(world, profile, now) {
            // Over before the gate opens: open again.
            (self.acted, self.farming, self.out_status) = (false, false, None);
            self.floor.available_at = 0;
            if let Some(key) = K::KEY {
                orders.ask.push(FleetAsk::Gate(gates::clear(key)));
            }
            return false;
        }
        if self.farming {
            if farm {
                let status = self.kind.farm_tick(world, profile, now);
                let boxes = if self.kind.farm_collects(profile) {
                    Vec::new()
                } else {
                    (world.entities.values())
                        .filter(|e| e.kind == "box")
                        .map(|e| e.hash.clone())
                        .collect()
                };
                let seed = self.rng.state();
                let killer = self.farm.get_or_insert_with(|| KillCollect::new(seed));
                killer.skip_boxes(boxes);
                killer.tick(world, profile, now, orders);
                self.show(status.unwrap_or_else(|| said(&self.out_status)));
                return true;
            }
            // Another action chosen meanwhile.
            (self.farming, self.acted) = (false, false);
        }
        if !self.acted {
            self.act(profile, format!("{key}: unavailable"), orders);
            return true;
        }
        self.show(said(&self.out_status));
        true
    }

    /// The gate's out: marked, and its "no attempts" action applied.
    fn out(
        &mut self,
        world: &World,
        profile: &Profile,
        (why, today): (String, bool),
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(key) = K::KEY else {
            return self.show(why);
        };
        let config = self.kind.no_attempts(profile);
        let until = self.kind.out_until(world, profile, &self.floor, now);
        let f = &mut self.floor;
        let mark = match until {
            // Out until now: due, not marked, no action; on to the entry.
            Some(until) if until <= f.wall => return self.show(why),
            Some(until) => gates::unavailable_until(key, until, GateSource::ServerCooldown, f.wall),
            None => gates::record_unavailable(key, &config, today, f.next_reset, f.wall),
        };
        f.available_at = mark.out.map_or(0, |o| o.until);
        f.source = mark.out.map(|o| o.source);
        orders.ask.push(FleetAsk::Gate(mark));
        if K::MARK_ONLY {
            return self.show(why);
        }
        self.act(profile, why, orders);
    }

    /// The gate's "no attempts" action, for `why`.
    fn act(&mut self, profile: &Profile, why: String, orders: &mut Orders) {
        let Some(key) = K::KEY else {
            return self.show(why);
        };
        let config = self.kind.no_attempts(profile);
        let f = &self.floor;
        let (fallback, status) = gates::fallback(
            &config,
            &why,
            profile.module,
            f.owned,
            f.available_at,
            &f.profiles,
            f.wall,
        );
        gates::ask(&fallback, &status, key, profile.module, &mut orders.ask);
        match fallback {
            gates::Fallback::Paused(until) => self.paused_until = Some(until),
            gates::Fallback::Farming => self.farming = true,
            _ => {}
        }
        self.acted = true;
        self.out_status = Some(status.clone());
        self.show(status);
    }

    /// What the log says of the gate: a run over on one of its maps, or the server's cooldown just
    /// after jumping its entry portal; each marks it out.
    fn log(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some(key) = K::KEY else { return };
        let wall = self.floor.wall;
        let started = *self.started.get_or_insert(now);
        let mut out = None;
        if let Some((line, map, at)) = &world.gg.completed_log
            && self.seen_completion != Some(*at)
            && *at >= started
        {
            self.seen_completion = Some(*at);
            if let Some((wanted, cooldown)) = K::COMPLETION
                && line == wanted
                && map.is_some_and(|m| self.kind.gate_map(m))
            {
                self.kind.completed();
                if cooldown > 0 {
                    tracing::info!("gates: {key} completed - cooldown recorded");
                    out = Some((wall + cooldown, GateSource::Completed));
                }
            }
        }
        if let Some((at, hours, minutes)) = world.gate_cooldown
            && self.seen_cooldown != Some(at)
        {
            self.seen_cooldown = Some(at);
            if K::SERVER_COOLDOWN
                && (self.entry_attempt).is_some_and(|(a, _)| at >= a && at <= a + ENTRY_ATTEMPT)
            {
                tracing::info!("gates: {key} on cooldown for {hours}h {minutes}m");
                let left = (i64::from(hours) * 60 + i64::from(minutes)) * 60_000;
                out = Some((wall + left, GateSource::ServerCooldown));
                self.entry_attempt = None;
            }
        }
        if let Some((until, source)) = out {
            self.floor.available_at = until;
            let mark = gates::unavailable_until(key, until, source, wall);
            orders.ask.push(FleetAsk::Gate(mark));
        }
        // Off the map it was jumped from (inside, or through another portal): no entry in flight.
        if (self.entry_attempt).is_some_and(|(_, from)| from != world.map_id) {
            self.entry_attempt = None;
        }
    }

    /// The server refused the entry, a run going on: heard on the entry map, a 30 s wait there.
    fn refused(&mut self, world: &World, profile: &Profile, now: Ms) {
        let Some((key, at)) = world.gate_refused else {
            return;
        };
        if self.seen_refusal == Some(at) || at < *self.started.get_or_insert(now) {
            return;
        }
        self.seen_refusal = Some(at);
        let here = world.map_id;
        if K::REFUSAL == Some(key)
            && self.kind.inside(world).is_none()
            && self
                .kind
                .entry_map(world, profile)
                .is_some_and(|m| Some(m) == here)
        {
            self.say("gate in progress, waiting 30s");
            self.refused_until = Some(now + REFUSED_WAIT);
        }
    }

    /// Into `gate`: its kind's part, then its portal.
    fn go(
        &mut self,
        world: &World,
        profile: &Profile,
        gate: &'static Gate,
        now: Ms,
        orders: &mut Orders,
    ) {
        // The portal's looked for anew unless looked for on this map just before.
        let here = world.map_id;
        let watch = (self.portal_missing.take())
            .filter(|w| w.map == here && now <= w.last + PORTAL_LOOK_GAP);
        // Only from the entry map (not on the way, nor short of it with no way known).
        let entry = self.kind.entry_map(world, profile);
        if entry.is_some_and(|m| Some(m) != here) {
            // On the way: what the kind says of it, if anything.
            if K::KEY.is_some() && self.kind.status().is_none() {
                self.show("Waiting for the entrance portal".into());
            }
            return;
        }
        if (self.kind).enter(world, profile, gate, &self.floor, now, orders) {
            return;
        }
        if gate.entry == Entry::Own {
            return;
        }
        // On the entry map: the gate's portal, once it's loaded.
        if let Some(p) = self.kind.entry_portal(world, gate, &self.floor) {
            let at = (p.x, p.y);
            orders.mode = Some(profile.configs.run);
            self.portal_jump.jump(world, at, now, orders);
            if K::SERVER_COOLDOWN && orders.jump {
                self.entry_attempt = Some((now, here));
            }
            return;
        }
        if K::KEY.is_none() {
            return;
        }
        let since = watch.map_or(now, |w| w.since);
        if now >= since + PORTAL_ABSENT {
            let why = ("Entrance unavailable".into(), false);
            self.out(world, profile, why, now, orders);
        } else {
            self.portal_missing = Some(PortalWatch {
                map: here,
                since,
                last: now,
            });
            let what = self.kind.waiting_portal(world);
            self.show(what);
        }
    }

    fn inside(
        &mut self,
        world: &World,
        profile: &Profile,
        gate: &'static Gate,
        now: Ms,
        orders: &mut Orders,
    ) {
        let tuning = self.kind.tuning(world, profile, gate);
        self.collect.skip = self.kind.skip_boxes(world, profile, now);
        self.collect.any_box = K::ANY_BOX;
        self.skip = self.kind.skip_npcs(world, profile, now);
        // Under an insta-shield: not picked, still the wave's.
        let shielded = (world.ships.values())
            .filter(|n| n.npc && world.has_modifier(n.user_id, INVINCIBILITY))
            .map(|n| n.user_id);
        self.killer.skip = self.skip.iter().copied().chain(shielded).collect();
        let asked = !self.exit_asked.is_empty();
        for owner in self.exit_asked.clone() {
            if self.announced.insert(owner) {
                tracing::info!(
                    "{}: Leaving the gate at the next exit portal: {owner} asked",
                    K::NAME
                );
            }
        }
        // Only the run's own exit counts for the end-of-gate config, not another's ask.
        let own_exit = self.kind.exit(world, profile, gate);
        let exit = asked || own_exit;
        if (self.kind).before_inside(world, profile, gate, now, orders) {
            return;
        }
        let setup = self.kind.fight_setup(profile);
        (self.killer.combat, self.killer.gg) = (setup.combat, setup.gate);
        self.killer.host = Host {
            tuning: setup.tuning,
            ..Host::default()
        };
        self.diagnostics = setup.diagnostics;
        let areas = pathfinder::obstacles(world, profile);
        if self.collect_first(world, profile, &areas, now, orders) {
            return;
        }
        if self.stuck(world, gate, &tuning, now, orders) {
            return;
        }
        let end = self.end_gate(world, gate, &tuning, own_exit, now);
        // The spawn grace, again on a new map or as the portals go.
        let portals = !world.portals.is_empty();
        let grace = K::SPAWN_GRACE;
        if grace > 0 && (self.grace).is_none_or(|(map, up)| map != world.map_id || (up && !portals))
        {
            self.grace_until = now + grace;
        }
        self.grace = Some((world.map_id, portals));
        let repairing = self.wave(world, profile, &areas, &tuning, exit, now, orders);
        self.stall(world, repairing, now, orders);
        // The payout's config, over the repair's too.
        if let Some((config, ..)) = tuning.end_gate
            && end
        {
            orders.mode = Some(config);
        }
        (self.kind).after_inside(world, profile, gate, repairing, now, orders);
    }

    /// The kind's boxes within its reach first, the target not nearly down
    /// ([`GateKind::collect_first`]); whether that's what's done.
    fn collect_first(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        o: &mut Orders,
    ) -> bool {
        let (Some(reach), Some(hero)) = (K::COLLECT_FIRST, &world.hero) else {
            return false;
        };
        let target = (self.killer.current()).and_then(|id| world.ships.get(&id));
        if target
            .and_then(|t| t.hull)
            .is_some_and(|(hp, max)| max > 0 && hp * 4 < max)
        {
            return false;
        }
        let here = hero.motion.at(now);
        let far = (world.entities.values())
            .filter(|e| e.kind == "box" && distance(here, (e.x, e.y)) > reach)
            .map(|e| e.hash.clone());
        let skip = self.collect.skip.clone();
        self.collect.skip.extend(far);
        if self.collect.find(world, profile, areas, now).is_some() {
            self.collect.step(world, profile, areas, false, now, o);
            return true;
        }
        self.collect.skip = skip;
        false
    }

    /// The wave's step; whether it's repairing.
    #[allow(clippy::too_many_arguments)]
    fn wave(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        tuning: &Tuning,
        exit: bool,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if world.hero.is_none() {
            return false;
        }
        let has_npcs = self.wave_npcs(world);
        let portal_up = !world.portals.is_empty() && (!has_npcs || self.kind.jump_with_npcs());
        let (hp, below, _) = self.hull(world, profile);
        let below = f64::from(below);
        let box_pending = || {
            // Before the jump only if boxes are collected at all.
            let wanted = tuning.collect_boxes && (!portal_up || tuning.collect_before_jump);
            wanted && !has_npcs && self.collect.find(world, profile, areas, now).is_some()
        };
        if portal_up {
            if box_pending() {
                self.collect.step(world, profile, areas, true, now, orders);
                return false;
            }
            if hp < below && !has_npcs {
                // Repairing before the jump: its config, the ship left to drift.
                orders.mode = Some(profile.safety.repair_config);
                return true;
            }
            let (leads, gate) = (&self.floor.leads, self.inside);
            let way = match gate {
                Some(g) if exit => WayOn::by(self.kind.exit_portal(world, g, leads)),
                Some(g) => self.kind.way_on(world, g, leads, has_npcs, now),
                None => WayOn::Wait,
            };
            match way {
                // With NPCs up, not below the repair line.
                WayOn::Jump(p) if !(has_npcs && hp < below) => {
                    orders.mode = Some(profile.configs.run);
                    self.portal_jump.jump(world, (p.x, p.y), now, orders);
                    return false;
                }
                WayOn::Wait if !has_npcs => {
                    self.repairing = false;
                    return false;
                }
                _ => {}
            }
        }
        if has_npcs {
            self.fight(world, profile, areas, now, orders);
            if self.diagnostics {
                let how = match () {
                    () if self.repairing => "repair",
                    () if self.mover.retreating() => "herd retreat",
                    () if orders.move_to.is_some() => "orbit",
                    () => "hold",
                };
                let target = self.killer.current();
                for line in (self.diag).tick(world, target, self.repairing, how, now) {
                    tracing::info!("{}: {line}", K::NAME);
                }
            }
            return self.repairing;
        }
        self.repairing = false;
        if now < self.grace_until {
            // The wave awaited where it is.
            return false;
        }
        if tuning.collect_boxes && self.collect.find(world, profile, areas, now).is_some() {
            self.collect.step(world, profile, areas, true, now, orders);
            return false;
        }
        // Idle: the last config kept (the end-of-gate one over it once due).
        self.idle(world, now, orders);
        false
    }

    /// No progress for the kind's stall refresh while calm (no NPCs to fight, not in the spawn
    /// grace, not repairing): a reconnect.
    fn stall(&mut self, world: &World, repairing: bool, now: Ms, orders: &mut Orders) {
        let fighting = self.wave_npcs(world);
        let Some(limit) = self.kind.stall_refresh() else {
            return;
        };
        if fighting || repairing || now < self.grace_until {
            self.calm_since = None;
            return;
        }
        let since = (*self.calm_since.get_or_insert(now)).max(self.watch.since.unwrap_or(now));
        let stalled = now.saturating_sub(since);
        if stalled >= limit {
            tracing::info!(
                "{}: no progress for {}s (last: {}), reconnecting",
                K::NAME,
                stalled / 1000,
                self.watch.last
            );
            orders.recover = Some(crate::api::Recovery::Reconnect);
            self.calm_since = Some(now);
        }
    }

    /// Whether the end-of-gate config is due now: the last wave nearly down, the map clear a while,
    /// or leaving; logged as it latches and lets go.
    fn end_gate(
        &mut self,
        world: &World,
        gate: &Gate,
        tuning: &Tuning,
        exit: bool,
        now: Ms,
    ) -> bool {
        let Some((_, lead_hp, clear_s)) = tuning.end_gate else {
            return false;
        };
        let spawns = self.kind.spawns(gate);
        let last = spawns.and_then(|(_, last)| last);
        let npcs: Vec<_> = world.ships.values().filter(|n| n.npc).collect();
        if let Some((symbol, _)) = spawns {
            for n in &npcs {
                if let Some(at) = spawn(&n.name, symbol) {
                    if last.is_some_and(|l| at > l) && !self.end.distrusted {
                        tracing::info!(
                            "{}: saw spawn {at} past the last one, not reading spawns any more",
                            K::NAME
                        );
                        self.end.distrusted = true;
                    }
                    self.end.highest = self.end.highest.max(at);
                }
            }
        }
        let portal_up = !world.portals.is_empty();
        // A portal that was up and is gone: held a while after.
        if portal_up {
            (self.end.portal_up, self.end.portal_gone_at) = (true, None);
        } else if self.end.portal_up {
            (self.end.portal_up, self.end.portal_gone_at) = (false, Some(now));
        }
        let held = portal_up || !due(self.end.portal_gone_at, PORTAL_HOLD, now);
        let final_wave = !self.end.distrusted && last.is_some_and(|l| self.end.highest >= l);
        let lead = f64::from(lead_hp) / 100.0;
        let nearly_down = npcs.iter().all(|n| {
            n.hull
                .is_some_and(|(hp, max)| max > 0 && hp as f64 <= lead * max as f64)
        });
        if npcs.is_empty() {
            self.end.clear_since.get_or_insert(now);
        } else {
            self.end.clear_since = None;
        }
        let clear_for = self.end.clear_since.map_or(0, |at| now.saturating_sub(at));
        let clear = secs(clear_s);
        // The spawns read, to a known last one.
        let readable = !self.end.distrusted && last.is_some() && self.end.highest > 0;
        self.end.waiting =
            !held && npcs.is_empty() && !final_wave && clear > 0 && clear_for >= clear && !readable;
        let cause = if portal_up && exit {
            Some("leaving the gate")
        } else if !held && final_wave && (npcs.is_empty() || (lead > 0.0 && nearly_down)) {
            Some("the last wave is nearly down")
        } else if !held && clear > 0 && npcs.is_empty() && clear_for >= clear && !final_wave {
            Some("no NPCs on the map")
        } else {
            None
        };
        match (self.end.latched, cause) {
            (None, Some(why)) => tracing::info!("{}: {why}: end-of-gate config on", K::NAME),
            (Some("no NPCs on the map"), None) if !npcs.is_empty() => {
                tracing::info!("{}: NPCs on the map again: end-of-gate config off", K::NAME);
            }
            _ => {}
        }
        // Once on, it stays for the last wave and the exit; the clear map's only while clear.
        self.end.latched = match (self.end.latched, cause) {
            (_, Some(why)) => Some(why),
            // The clear map's let go only when NPCs come back (not for a portal's hold).
            (Some("no NPCs on the map"), None) if !npcs.is_empty() => None,
            (latched, None) => latched,
        };
        self.end.latched.is_some()
    }

    /// Watches the gate's progress; whether it's being reset in the radiation (the ship flown
    /// there, nothing else done).
    fn stuck(
        &mut self,
        world: &World,
        gate: &Gate,
        tuning: &Tuning,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let wave = self.kind.wave(world, gate);
        let target = self.killer.current();
        let w = &mut self.watch;
        let mut progress = None;
        // Counters a reconnect starts again: only their rise counts.
        if w.destroyed.is_some_and(|d| world.destroyed > d) {
            progress = Some("a kill");
        }
        w.destroyed = Some(world.destroyed);
        // A map of the gate's (its next part), or a death (the wave reset): progress too.
        if w.map.is_some() && w.map != world.map_id {
            progress = Some("a new map");
        }
        w.map = world.map_id;
        let dead = world.death.is_some();
        if dead && !w.dead {
            progress = Some("a death");
        }
        w.dead = dead;
        if wave.is_some() {
            if w.wave.is_some() && wave != w.wave {
                progress = Some("a new wave");
            }
            w.wave = wave;
        }
        for n in world.ships.values().filter(|n| n.npc) {
            if w.seen.insert(n.user_id) && w.since.is_some() {
                progress = Some("a new NPC");
            }
            if let Some((hp, _)) = n.hull {
                let shield = n.shield.map_or(0, |(s, _)| i64::from(s));
                // Damage counts on the target only.
                if w.hulls
                    .insert(n.user_id, hp + shield)
                    .is_some_and(|was| hp + shield < was)
                    && Some(n.user_id) == target
                {
                    progress = Some("damage on the target");
                }
            }
        }
        if let Some(why) = progress.or(w.since.is_none().then_some("the gate")) {
            if w.resetting {
                tracing::info!("{}: {why}: stuck reset off", K::NAME);
            }
            (w.since, w.last, w.reconnected, w.resetting) = (Some(now), why, false, false);
            return false;
        }
        let stalled = now.saturating_sub(w.since.unwrap_or(now));
        let Some(limit) = tuning.stuck_reset else {
            w.resetting = false;
            return false;
        };
        if !w.reconnected && stalled >= limit * 3 / 5 {
            w.reconnected = true;
            tracing::info!(
                "{}: no progress for {}s (last: {}), reconnecting; radiation reset at {}s if that does not help",
                K::NAME,
                stalled / 1000,
                w.last,
                limit / 1000
            );
            orders.recover = Some(crate::api::Recovery::Reconnect);
            return false;
        }
        if stalled < limit {
            return false;
        }
        let Some(hero) = &world.hero else {
            return false;
        };
        let to = past_nearest_edge(world, hero.motion.at(now));
        if !w.resetting {
            w.resetting = true;
            tracing::info!(
                "{}: stuck, no progress for {}s, a reconnect did not help (last: {}); flying into the radiation at {to:?} to die and reset the wave",
                K::NAME,
                stalled / 1000,
                w.last
            );
        }
        orders.stop_firing = true;
        orders.out_of_map = Some(to);
        true
    }

    /// The fight: the nearest NPCs at their radius, or away from them to repair.
    fn fight(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        orders: &mut Orders,
    ) {
        if let Some(tuning) = self.killer.gg {
            self.gg_fight(world, profile, areas, &tuning, now, orders);
            return;
        }
        let Some(hero) = &world.hero else { return };
        self.update_repairing(world, profile);
        let safety = &profile.safety;
        if self.repairing {
            // The kind's hold wins over the repair flee.
            let hold = self.kind.hold(world, None, now);
            let here = hero.motion.at(now);
            let nearest = (world.ships.values())
                .filter(|n| n.npc)
                .map(|n| n.motion.at(now))
                .nearest(here, |&p| p);
            orders.stop_firing = true;
            orders.mode = Some(safety.repair_config);
            if let Some(at) = hold {
                stay(world, at, orders);
            } else if let Some(nearest) = nearest
                && distance(here, nearest) < REPAIR_AWAY
            {
                let (w, h) = world.size();
                let to = along(nearest, here, REPAIR_AWAY);
                let to = (to.0.clamp(0, w), to.1.clamp(0, h));
                if distance(hero.motion.to, to) > PORTAL_REACH {
                    orders.move_to = Some(to);
                }
            }
            return;
        }
        let target = self.pick(world, profile, areas, now);
        let hold = self.kind.hold(world, target, now);
        match (target, hold) {
            (Some(_), Some(at)) => {
                let how = Fight::StillAttackMode;
                self.killer.fight(world, profile, areas, now, how, orders);
                stay(world, at, orders);
            }
            (Some(_), None) => {
                (self.killer).fight(world, profile, areas, now, Fight::Orbit, orders);
            }
            (None, Some(at)) => stay(world, at, orders),
            (None, None) => {
                orders.mode = Some(profile.configs.roam);
                self.idle(world, now, orders);
            }
        }
    }
}

impl<K: GateKind> GateRun<K> {
    /// The Galaxy Gate's fight: its pick, round the target or away from a herd, the corner
    /// cleanup's stand, and the repair flee.
    fn gg_fight(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        tuning: &GateTuning,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let was = self.repairing;
        self.update_repairing(world, profile);
        let f = |(x, y): (i32, i32)| (f64::from(x), f64::from(y));
        let here = f(hero.motion.at(now));
        let (w, h) = world.size();
        let size = (f64::from(w), f64::from(h));
        let npcs = || world.ships.values().filter(|n| n.npc);
        // Chased by NPCs faster than the ship: fleeing to repair only stops the shooting, so the
        // fight goes on (the heal and ISH still fire on their own).
        let chasers: Vec<((f64, f64), f64, f64)> = npcs()
            .map(|n| (n, npc_killer::table_row(profile, n)))
            .filter(|(_, row)| !row.flags.contains(&NpcFlag::Passive))
            .map(|(n, row)| {
                (
                    f(n.motion.at(now)),
                    npc_killer::reach(&row),
                    n.motion.speed(),
                )
            })
            .collect();
        let chased = gate_combat::outpaced(here, f64::from(hero.speed.max(0)), &chasers);
        if self.repairing && !chased {
            orders.stop_firing = true;
            orders.mode = Some(profile.safety.repair_config);
            let threats: Vec<Threat> = npcs()
                .map(|n| (n, npc_killer::table_row(profile, n)))
                .filter(|(_, row)| !row.flags.contains(&NpcFlag::Passive))
                .map(|(n, row)| Threat {
                    at: f(n.motion.at(now)),
                    reach: npc_killer::reach(&row),
                    threat: 1.0,
                })
                .collect();
            let nearest = npcs().map(|n| f(n.motion.at(now))).nearest_f(here, |&p| p);
            let target = (self.killer.current())
                .and_then(|id| world.ships.get(&id))
                .map(|n| f(n.motion.at(now)));
            let to = (self.mover).repair(
                !was,
                here,
                (nearest, target),
                &threats,
                size,
                tuning.straight_flee,
                now,
            );
            if let Some(to) = to {
                let to = (to.0.round() as i32, to.1.round() as i32);
                if distance(hero.motion.to, to) > 1.0 {
                    orders.move_to = Some(to);
                }
            }
            return;
        }
        let target = self.pick(world, profile, areas, now);
        let Some(npc) = target.and_then(|id| world.ships.get(&id)) else {
            // Nothing to pick: the roam config, anywhere on the map once there.
            self.mover.reset();
            orders.mode = Some(profile.configs.roam);
            let dest = hero.motion.to;
            let off = dest.0 < 0 || dest.1 < 0 || dest.0 > w || dest.1 > h;
            if off || distance(hero.motion.at(now), dest) < ROAM_REACHED {
                orders.move_to = Some((self.rng.below(w), self.rng.below(h)));
            }
            return;
        };
        let row = npc_killer::table_row(profile, npc);
        let speed = |n: &crate::game::world::Ship| n.motion.speed();
        let at = f(npc.motion.at(now));
        let moving = npc.motion.moving(now);
        let goal = MoveTarget {
            id: npc.user_id,
            at,
            ahead: f(npc.motion.at(now + 250)),
            hull: npc.hull_share(),
            speed: speed(npc),
            moving,
            heading: moving.then(|| {
                let to = f(npc.motion.to);
                (to.1 - at.1).atan2(to.0 - at.0)
            }),
            aggressive_follow: row.flags.contains(&NpcFlag::AggressiveFollow),
            no_circle: row.flags.contains(&NpcFlag::NoCircle),
            radius: npc_killer::table_radius(&row),
        };
        let others: Vec<MoveNpc> = npcs()
            .map(|n| {
                let row = npc_killer::table_row(profile, n);
                let v = speed(n);
                MoveNpc {
                    id: n.user_id,
                    at: f(n.motion.at(now)),
                    radius: npc_killer::table_radius(&row),
                    reach: npc_killer::reach(&row),
                    speed: if v > 0.0 { v } else { 200.0 },
                    passive: row.flags.contains(&NpcFlag::Passive),
                }
            })
            .collect();
        let can_move = |p: (f64, f64)| {
            let p = (p.0.round() as i32, p.1.round() as i32);
            pathfinder::closest_distance(areas, p, (w, h)) < 1.0
        };
        let cornered = self.killer.cornered(world, now);
        let refused = world.out_of_range_until.checked_sub(OUT_OF_RANGE);
        let tighten = f64::from(profile.npc_killer.aggressive_follow_tighten_percent.min(50));
        let tick = MoveTick {
            hero: here,
            hero_speed: f64::from(hero.speed.max(0)),
            size,
            dest: hero.motion.moving(now).then(|| f(hero.motion.to)),
            attacking: world.attacking == Some(npc.user_id) && now >= world.out_of_range_until,
            refused_at: refused.filter(|&at| at > 0),
            follow_factor: 1.0 - tighten / 100.0,
            max_iterations: profile.npc_killer.max_orbit_iterations.clamp(1, 20) as i32,
            now,
            corner_attack: self.killer.corner_attack(),
            cornered: &cornered,
            can_move: &can_move,
        };
        let how = match self.mover.step(&tick, &goal, &others, tuning) {
            Some(p) => Fight::To((p.0.round() as i32, p.1.round() as i32)),
            None => Fight::StillAttackMode,
        };
        self.killer.fight(world, profile, areas, now, how, orders);
    }
}

impl<K: GateKind> Module for GateRun<K> {
    fn gate_exit(&mut self, asked: &GateExit) {
        self.exit_asked = asked.owners();
        self.exit_asked.retain(|o| !K::UNHEEDED_EXITS.contains(o));
        if self.exit_asked.is_empty() {
            self.announced.clear();
            self.status.forget();
        }
    }

    fn gate_floor(&mut self, setup: &Setup) {
        let key = K::KEY;
        self.floor = Floor {
            owned: key.or(K::RULE).is_some_and(|k| setup.owns(k)),
            wall: setup.wall,
            next_reset: setup.next_reset,
            available_at: key.map_or(0, |k| setup.gates.available_at(k, setup.wall)),
            source: key
                .and_then(|k| setup.gates.out(k, setup.wall))
                .map(|o| o.source),
            profiles: setup.profiles.clone(),
            leads: std::mem::take(&mut self.floor.leads),
        };
    }

    fn joined(&mut self) {
        // The counters start again; what was seen of the gate stays.
        self.watch.destroyed = None;
        self.watch.hulls.clear();
        self.kind.joined();
    }

    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        // Ahead of each tick: where the map's portals lead.
        self.floor.leads = (world.map_id.into_iter())
            .flat_map(|map| {
                (world.portals.iter())
                    .filter_map(move |(&id, p)| atlas.leads_to(map, p.x, p.y).map(|to| (id, to)))
            })
            .collect();
        if self.kind.inside(world).is_some() {
            None
        } else if self.farming
            && self.floor.known_out()
            && !self.kind.farm_done(world, profile, now)
        {
            // Farming only while the gate's out; open again, back to its entry.
            profile.working_map
        } else if !self.exit_asked.is_empty() {
            // Asked to leave: not to the gate either.
            None
        } else {
            self.kind.entry_map(world, profile)
        }
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        self.status.now.clone()
    }

    fn daily(&self, world: &World) -> Option<Daily> {
        let day = self.kind.day(world, &self.floor)?;
        Some(Daily {
            name: day.name,
            key: K::KEY.or(K::RULE).unwrap_or_default(),
            complete: day.complete,
            mid_run: self.in_gate(world) || day.entering,
            resets_daily: day.resets_daily,
        })
    }

    fn trek_given_up(&self) -> Option<&BTreeSet<TrekQuest>> {
        self.kind.trek_given_up()
    }

    fn holds_switch(&self, world: &World, _profile: &Profile, _now: Ms) -> Option<String> {
        let daily = self.daily(world).filter(|d| d.mid_run);
        (daily.map(|d| format!("{} is mid-run", d.name))).or_else(|| self.kind.holds())
    }

    fn pet_gear(&self) -> Option<i16> {
        self.kind.pet_gear()
    }

    fn pet_away(&self, world: &World) -> bool {
        self.kind.pet_away(world) || (self.pet_away && !self.in_gate(world))
    }

    fn pet_enabled(&self, world: &World) -> Option<bool> {
        self.kind.pet_enabled(world)
    }

    fn in_gate(&self, world: &World) -> bool {
        self.kind.inside(world).is_some()
    }

    fn gate_wave(&self, world: &World) -> Option<i16> {
        self.kind.wave(world, self.kind.inside(world)?)
    }

    fn revive_in_gate(&self, world: &World) -> bool {
        (K::REVIVE_IN_GATE || self.kind.strike_and_exit()) && self.in_gate(world)
    }

    fn strike_and_exit(&self, world: &World) -> bool {
        self.kind.strike_and_exit() && self.in_gate(world)
    }

    fn board(&self, world: &World) -> Option<(crate::api::BoardGate, i32)> {
        self.kind.board(world)
    }

    fn safety(&self, world: &World) -> bool {
        self.kind.safety(world)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        self.status.now = None;
        // No map yet (joining): nothing to decide.
        if world.map_id.is_none() {
            return;
        }
        self.log(world, now, orders);
        self.refused(world, profile, now);
        self.pet_away = false;
        if self.kind.pre_tick(world, profile, now, orders) {
            // What it says it's at, still.
            self.status.now = self.kind.status();
            return;
        }
        let inside = self.kind.inside(world);
        let was = self.inside;
        // Another gate, or none: the end of the last one is forgotten.
        if inside.map(|g| g.key) != was.map(|g| g.key) {
            self.announced.clear();
            self.end = EndGate::default();
            self.watch = Watch::default();
            (self.grace, self.calm_since) = (None, None);
        }
        if inside.is_none() {
            self.diag.reset();
        }
        self.inside = inside;
        match inside {
            Some(gate) => self.inside(world, profile, gate, now, orders),
            None => {
                self.pet_away = true;
                self.outside(world, profile, now, orders);
            }
        }
        if self.status.now.is_none() {
            self.status.now = self.kind.status();
            if let Some(status) = self.status.now.clone()
                && self.kind.log_status(profile)
            {
                self.log_status(&status, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{FallbackSettings, ModuleKind, RotationPlan};
    use crate::game::testing::{marks, with_hero};
    use crate::game::world::Portal;
    use orbiter_protocol::{Message, ShipInitializationCommand};

    /// A gate entered through a window: portal 306 on map 1, map 900 inside.
    static TEST: Gate = Gate {
        key: "test",
        maps: &[900],
        entry: Entry::Window(306),
    };

    /// A test kind: going for its gate, or out; asking to enter once the window's "open".
    #[derive(Default)]
    struct TestKind {
        out: Option<(String, bool)>,
        window_open: bool,
        asked_to_enter: u32,
        no_attempts: NoAttempts,
        over: bool,
        stall: Option<Ms>,
    }

    impl GateKind for TestKind {
        const NAME: &'static str = "test gate";
        const KEY: Option<&'static str> = Some("test_gate");
        const REFUSAL: Option<&'static str> = Some("msg_quarantine_zone_wrong_gate_stage");

        fn inside(&self, world: &World) -> Option<&'static Gate> {
            world
                .map_id
                .filter(|m| TEST.maps.contains(m))
                .map(|_| &TEST)
        }
        fn outside(
            &mut self,
            _world: &World,
            _profile: &Profile,
            _now: Ms,
            _f: &Floor,
            _orders: &mut Orders,
        ) -> Outside {
            match &self.out {
                Some((why, today)) => Outside::Out {
                    why: why.clone(),
                    today: *today,
                },
                None => Outside::Go(&TEST),
            }
        }
        fn entry_map(&self, _world: &World, _profile: &Profile) -> Option<u32> {
            Some(1)
        }
        fn enter(
            &mut self,
            _world: &World,
            _profile: &Profile,
            _gate: &'static Gate,
            _floor: &Floor,
            _now: Ms,
            _orders: &mut Orders,
        ) -> bool {
            if self.window_open {
                self.asked_to_enter += 1;
            }
            self.window_open
        }
        fn exit(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> bool {
            self.over
        }
        fn stall_refresh(&self) -> Option<Ms> {
            self.stall
        }
        fn no_attempts(&self, _profile: &Profile) -> NoAttempts {
            self.no_attempts.clone()
        }
        /// As VoT's: done for the day while the gate's known out.
        fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
            Some(Day {
                name: "Test",
                complete: floor.known_out(),
                resets_daily: true,
                ..Day::default()
            })
        }
    }

    /// The test kind with a 10 s spawn grace.
    struct Graced(TestKind);

    impl GateKind for Graced {
        const NAME: &'static str = "graced gate";
        const SPAWN_GRACE: Ms = 10_000;

        fn inside(&self, world: &World) -> Option<&'static Gate> {
            self.0.inside(world)
        }
        fn outside(
            &mut self,
            w: &World,
            p: &Profile,
            now: Ms,
            f: &Floor,
            o: &mut Orders,
        ) -> Outside {
            self.0.outside(w, p, now, f, o)
        }
        fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
            self.0.entry_map(world, profile)
        }
        fn stall_refresh(&self) -> Option<Ms> {
            self.0.stall_refresh()
        }
    }

    const H: i64 = 3600 * 1000;

    #[test]
    fn the_group_slot_is_the_heros_place_among_the_sorted_member_ids() {
        assert_eq!(slot_for(5, [9, 3], 8), 1);
        assert_eq!(slot_for(5, [], 8), 0);
        assert_eq!(slot_for(5, [1, 2, 3, 4, 6, 7, 8, 9, 0], 8), 5);
        assert_eq!(slot_for(5, [1], 1), 0);
    }

    #[test]
    fn a_status_is_logged_as_it_changes_its_counts_at_most_every_30_s() {
        let last = ("Room 1: COMBAT (3 NPCs, 0 boxes)".to_owned(), 0);
        assert!(log_due(None, &last.0, 0));
        assert!(!log_due(Some(&last), &last.0, 60_000));
        assert!(!log_due(
            Some(&last),
            "Room 1: COMBAT (2 NPCs, 0 boxes)",
            29_000
        ));
        assert!(log_due(
            Some(&last),
            "Room 1: COMBAT (2 NPCs, 0 boxes)",
            30_000
        ));
        assert!(log_due(Some(&last), "Room 1: IDLE (0 NPCs, 0 boxes)", 1000));
        assert!(log_due(Some(&("Entering".into(), 0)), "Fighting", 1000));
    }

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 1,
            ..Default::default()
        })
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            next_reset: 24 * H,
            profiles: vec!["farm".into()],
            ..Setup::default()
        }
    }

    /// One tick on `setup`; the orders.
    fn tick<K: GateKind>(gate: &mut GateRun<K>, world: &World, setup: &Setup, now: Ms) -> Orders {
        let mut orders = Orders::default();
        gate.gate_floor(setup);
        gate.tick(world, &Profile::default(), now, &mut orders);
        orders
    }

    #[test]
    fn a_window_gate_jumps_its_portal_then_its_kind_asks_to_enter() {
        let mut world = world(1);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 306,
            },
        );
        let mut gate = GateRun::with(TestKind::default(), 1);
        let atlas = Atlas::default();
        let profile = Profile::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), Some(1));
        assert!(tick(&mut gate, &world, &setup(), 1000).jump);
        // The window's open: the kind's turn, no jump.
        gate.kind.window_open = true;
        assert!(!tick(&mut gate, &world, &setup(), 5000).jump);
        assert_eq!(gate.kind.asked_to_enter, 1);
        // Inside: no travel; the run over, out by the exit portal, not the next wave's.
        let mut world = super::tests::world(900);
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), None);
        gate.kind.over = true;
        for (id, x, design) in [(8, 5000, 6), (9, 1050, 1)] {
            world.portals.insert(id, Portal { x, y: 1000, design });
        }
        let orders = tick(&mut gate, &world, &setup(), 10_000);
        assert!(orders.jump);
        assert_eq!(orders.move_to, None);
    }

    /// The server's legacy line `text`, at `now`.
    fn legacy(world: &mut World, text: &str, now: Ms) {
        let message = orbiter_protocol::LegacyModule {
            message: text.into(),
        };
        world.apply(&Message::LegacyModule(message), now);
    }

    #[test]
    fn the_entry_refused_on_the_entry_map_it_waits_30_s() {
        let mut gate = GateRun::with(TestKind::default(), 1);
        let refusal = "0|A|STM|msg_quarantine_zone_wrong_gate_stage";
        // Elsewhere (on the way): not for it.
        let mut away = world(2);
        legacy(&mut away, refusal, 500);
        tick(&mut gate, &away, &setup(), 500);
        assert_eq!(gate.refused_until, None);
        // On the entry map: 30 s, nothing tried meanwhile.
        let mut world = world(1);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 306,
            },
        );
        legacy(&mut world, refusal, 1000);
        let orders = tick(&mut gate, &world, &setup(), 1000);
        assert!(!orders.jump && orders.move_to.is_none());
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("paused 30s")
        );
        assert!(!tick(&mut gate, &world, &setup(), 30_000).jump);
        // Over: the portal again, the same refusal not heard twice.
        assert!(tick(&mut gate, &world, &setup(), 31_000).jump);
    }

    #[test]
    fn landed_with_nothing_there_it_waits_the_spawn_grace_then_reconnects_when_stalled() {
        let kind = Graced(TestKind {
            stall: Some(60_000),
            ..TestKind::default()
        });
        let mut gate = GateRun::with(kind, 1);
        let inside = world(900);
        // The grace: not even idling.
        for at in (0..10_000).step_by(1000) {
            let orders = tick(&mut gate, &inside, &setup(), at);
            assert_eq!(orders.move_to, None);
            assert_eq!(orders.recover, None);
        }
        // Then idling; calm with no progress for 60 s: a reconnect, once.
        assert!(tick(&mut gate, &inside, &setup(), 10_000).move_to.is_some());
        assert_eq!(tick(&mut gate, &inside, &setup(), 69_000).recover, None);
        let reconnect = Some(crate::api::Recovery::Reconnect);
        assert_eq!(
            tick(&mut gate, &inside, &setup(), 70_000).recover,
            reconnect
        );
        assert_eq!(tick(&mut gate, &inside, &setup(), 71_000).recover, None);
    }

    #[test]
    fn no_portal_for_30_s_the_gate_is_out_and_paused() {
        let mut gate = GateRun::with(TestKind::default(), 1);
        let world = world(1);
        let mut setup = setup();
        let orders = tick(&mut gate, &world, &setup, 0);
        assert_eq!(orders.ask, vec![]);
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("Waiting for the entrance portal")
        );
        for at in (500..30_000).step_by(500) {
            assert_eq!(tick(&mut gate, &world, &setup, at).ask, vec![]);
        }
        let orders = tick(&mut gate, &world, &setup, 30_000);
        // Out for the recheck (an hour), paused an hour.
        let mark = marks(&orders)[0].clone();
        assert_eq!(mark.out.map(|o| o.until), Some(11 * H));
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("Entrance unavailable; paused")
        );
        // The fleet keeps the mark; still paused, nothing more asked.
        setup.gates.apply(&mark, setup.wall);
        assert_eq!(tick(&mut gate, &world, &setup, 40_000).ask, vec![]);
        // The hour over, open again: the portal looked for again.
        setup.wall = 11 * H;
        tick(&mut gate, &world, &setup, 50_000);
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("Waiting for the entrance portal")
        );
    }

    /// The gate out until `until` in `setup`'s availability.
    fn mark_out(setup: &mut Setup, until: i64) {
        let mark = gates::unavailable_until("test_gate", until, GateSource::NoAttempts, 0);
        setup.gates.apply(&mark, 0);
    }

    #[test]
    fn the_portal_is_missed_only_on_the_entry_map_and_while_looked_for() {
        let mut gate = GateRun::with(TestKind::default(), 1);
        let setup = setup();
        // On another map (on the way, or no way known to the entry map): never out.
        for at in (0..=40_000).step_by(500) {
            assert_eq!(tick(&mut gate, &world(2), &setup, at).ask, vec![]);
        }
        // On the entry map, but the module not run for a while (travel, a repair): afresh.
        let world = world(1);
        for at in (50_000..=70_000).step_by(500) {
            assert_eq!(tick(&mut gate, &world, &setup, at).ask, vec![]);
        }
        for at in (75_000..=100_000).step_by(500) {
            assert_eq!(tick(&mut gate, &world, &setup, at).ask, vec![]);
        }
        assert_eq!(marks(&tick(&mut gate, &world, &setup, 105_000)).len(), 0);
        let mut out = false;
        for at in (105_500..=136_000).step_by(500) {
            out |= !marks(&tick(&mut gate, &world, &setup, at)).is_empty();
        }
        assert!(out);
    }

    #[test]
    fn known_out_after_a_restart_the_action_is_applied_again_unmarked() {
        let mut setup = setup();
        mark_out(&mut setup, 12 * H);
        // Paused: until the gate opens, at least the pause.
        let mut gate = GateRun::with(TestKind::default(), 1);
        let orders = tick(&mut gate, &world(1), &setup, 0);
        assert_eq!(marks(&orders).len(), 0);
        assert_eq!(gate.paused_until, Some(12 * H));
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("test_gate: unavailable; paused")
        );
        assert_eq!(tick(&mut gate, &world(1), &setup, 1000).ask, vec![]);
        // Switch module: asked once, the gate's own module given up.
        let kind = TestKind {
            no_attempts: NoAttempts {
                fallback: FallbackSettings {
                    action: NoAttemptsAction::SwitchModule,
                    module: Some(ModuleKind::KillCollect),
                    ..FallbackSettings::default()
                },
                ..NoAttempts::default()
            },
            ..TestKind::default()
        };
        let mut gate = GateRun::with(kind, 1);
        let orders = tick(&mut gate, &world(1), &setup, 0);
        assert_eq!(
            orders.ask,
            vec![FleetAsk::Module(gates::Instead {
                module: ModuleKind::KillCollect,
                gave_up: Profile::default().module,
                gate: "test_gate",
            })]
        );
        assert_eq!(tick(&mut gate, &world(1), &setup, 1000).ask, vec![]);
        // The fallback the gate's own module: none, stopped.
        let profile = Profile {
            module: ModuleKind::KillCollect,
            ..Profile::default()
        };
        let mut orders = Orders::default();
        gate.acted = false;
        gate.gate_floor(&setup);
        gate.tick(&world(1), &profile, 2000, &mut orders);
        assert_eq!(
            orders.ask,
            vec![FleetAsk::Pause(
                "test_gate: unavailable; no fallback module, stopped".into()
            )]
        );
    }

    #[test]
    fn a_pause_ends_when_the_gate_opens_or_auto_rotation_owns_it() {
        let mut setup = setup();
        let kind = TestKind {
            no_attempts: NoAttempts {
                pause_s: 6 * 3600,
                ..NoAttempts::default()
            },
            ..TestKind::default()
        };
        mark_out(&mut setup, 11 * H);
        let mut gate = GateRun::with(kind, 1);
        tick(&mut gate, &world(1), &setup, 0);
        assert_eq!(gate.paused_until, Some(16 * H));
        // Open again before the pause is over: the gate again.
        setup.wall = 11 * H;
        tick(&mut gate, &world(1), &setup, 1000);
        assert_eq!(gate.paused_until, None);
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("Waiting for the entrance portal")
        );
        // Out and paused, then owned by a plan: Auto Rotation picks.
        mark_out(&mut setup, 20 * H);
        tick(&mut gate, &world(1), &setup, 2000);
        assert!(gate.paused_until.is_some());
        let mut plan = RotationPlan::default();
        let mut rule = crate::api::RotationRule::new(crate::api::RuleKind::TestGate);
        rule.enabled = true;
        plan.rules.push(rule);
        setup.plan = Some(plan);
        tick(&mut gate, &world(1), &setup, 3000);
        assert_eq!(gate.paused_until, None);
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("test_gate: unavailable; Auto Rotation picks what is next")
        );
    }

    #[test]
    fn its_day_reads_the_gates_availability() {
        let mut setup = setup();
        let mut gate = GateRun::with(TestKind::default(), 1);
        tick(&mut gate, &world(1), &setup, 0);
        assert!(!gate.daily(&world(1)).unwrap().complete);
        mark_out(&mut setup, 24 * H);
        tick(&mut gate, &world(1), &setup, 1000);
        assert!(gate.daily(&world(1)).unwrap().complete);
    }

    #[test]
    fn owned_by_auto_rotation_the_action_is_skipped() {
        let mut plan = RotationPlan::default();
        let mut rule = crate::api::RotationRule::new(crate::api::RuleKind::TestGate);
        rule.enabled = true;
        plan.rules.push(rule);
        let setup = Setup {
            plan: Some(plan),
            ..setup()
        };
        assert!(setup.owns("test_gate"));
        let kind = TestKind {
            out: Some(("No attempts left".into(), true)),
            no_attempts: NoAttempts {
                fallback: FallbackSettings {
                    action: NoAttemptsAction::StopBot,
                    ..FallbackSettings::default()
                },
                ..NoAttempts::default()
            },
            ..TestKind::default()
        };
        let mut gate = GateRun::with(kind, 1);
        let orders = tick(&mut gate, &world(1), &setup, 0);
        // Done for today, until the reset; nothing stopped.
        let marks = marks(&orders);
        assert_eq!(
            marks[0].out.map(|o| (o.until, o.source)),
            Some((24 * H, GateSource::DailyDone))
        );
        assert_eq!(orders.ask.len(), 1);
        assert_eq!(
            gate.status(&Profile::default()).as_deref(),
            Some("No attempts left; Auto Rotation picks what is next")
        );
        // Not owned: stopped.
        let mut gate = GateRun::with(gate.kind, 1);
        let orders = tick(&mut gate, &world(1), &super::tests::setup(), 0);
        assert!(
            orders
                .ask
                .contains(&FleetAsk::Pause("No attempts left; stopped".into()))
        );
    }

    #[test]
    fn farming_the_working_map_while_the_gate_is_out() {
        let kind = TestKind {
            out: Some(("Event not running".into(), false)),
            no_attempts: NoAttempts {
                fallback: FallbackSettings {
                    action: NoAttemptsAction::FarmWorkingMap,
                    ..FallbackSettings::default()
                },
                ..NoAttempts::default()
            },
            ..TestKind::default()
        };
        let mut gate = GateRun::with(kind, 1);
        let profile = Profile {
            working_map: Some(3),
            ..Profile::default()
        };
        let mut setup = setup();
        let orders = tick(&mut gate, &world(1), &setup, 0);
        setup.gates.apply(marks(&orders)[0], setup.wall);
        let atlas = Atlas::default();
        assert_eq!(gate.travel(&world(3), &profile, &atlas, 0), Some(3));
        tick(&mut gate, &world(3), &setup, 1000);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Event not running; farming the working map until it opens")
        );
        // Open again: back to the gate.
        setup.wall = 12 * H;
        gate.kind.out = None;
        tick(&mut gate, &world(3), &setup, 2000);
        assert!(!gate.farming);
        assert_eq!(gate.travel(&world(3), &profile, &atlas, 0), Some(1));
    }

    #[test]
    fn off_the_entry_map_the_kind_isnt_asked_to_enter() {
        let mut gate = GateRun::with(
            TestKind {
                window_open: true,
                ..TestKind::default()
            },
            1,
        );
        tick(&mut gate, &world(2), &setup(), 0);
        assert_eq!(gate.kind.asked_to_enter, 0);
        tick(&mut gate, &world(1), &setup(), 1000);
        assert_eq!(gate.kind.asked_to_enter, 1);
    }

    #[test]
    fn the_way_out_is_a_portal_known_to_lead_off_the_gate_else_a_regular_one() {
        let mut gate = GateRun::with(
            TestKind {
                over: true,
                ..TestKind::default()
            },
            1,
        );
        // A portal of another design, the atlas knowing it leads to 1-1.
        let mut world = world(900);
        world.portals.insert(
            8,
            Portal {
                x: 1050,
                y: 1000,
                design: 6,
            },
        );
        let profile = Profile::default();
        tick(&mut gate, &world, &setup(), 0);
        let mut orders = Orders::default();
        gate.travel(&world, &profile, &Atlas::default(), 0);
        gate.tick(&world, &profile, 3000, &mut orders);
        assert!(!orders.jump);
        let atlas = Atlas {
            gates: vec![crate::game::atlas::Gate {
                map: 900,
                x: 1050,
                y: 1000,
                to: 1,
            }],
        };
        gate.travel(&world, &profile, &atlas, 0);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 6000, &mut orders);
        assert!(orders.jump);
    }
}
