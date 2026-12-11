//! The Galaxy Trek Dailies module on the gate engine (see [`super::gate`]): the Galaxy Trek event's
//! daily missions worked for their FTL keys. The missions come from the event's window
//! (`SpaceSearchMissionListCommand`), asked for while none came, again on a new connection and once
//! the UTC day rolls over; their progress follows the quest condition updates.
//!
//! One mission at a time takes the ship: on a gate's map, that gate's; else the Vortex of Greed
//! while its session's on or about to open; Deep Space Echoes damage, the ship handed to the Deep
//! Space Echoes module (its settings, "DSE: …"), as it is on that gate's maps, which leaves the
//! hall once the mission's over; an α/β/γ or δ/ζ/κ gate that's on the map (or built, then placed);
//! then flying and fighting on the working map (NPC damage, laser ammo, rockets, staying online,
//! cargo boxes on the home map, any NPC fought and the cargo collected, distance); then mines,
//! roaming the company's X-2. A mission that hasn't moved for 5 minutes is given up for
//! the day ("Stalled 5m"). Inside a gate (or the Vortex of Greed) the engine fights; once every
//! mission is done, out ("All done - escaping gate").
//!
//! The chores ([`TrekChores`]) run beside it, and under other modules with "Run chores in the
//! background": mines dropped, the assembly recipe built and collected, permit retrievers sent,
//! the GGEU gate dispatched (a GGEU crafted when none's left), the mission gates spun.
//!
//! With nothing left the gate's out: done for the day ("All done"), or for now ("No achievable
//! task", "Waiting on ASSEMBLY, PERMITS") with its "no attempts" action, lifted as soon as a
//! task appears.
//!
//! The Vortex of Greed is map 483, entered from the company's X-1 by a portal the atlas knows leads
//! there, else one of design 55; it isn't parked at while waiting.

use std::collections::{BTreeMap, BTreeSet};

use super::KillCollect;
use super::dse::{self, DeepSpaceEchoes};
use super::galaxy_gate;
use super::gate::{
    Day as GateDay, Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn,
    any_on, design_portal, on_or_out,
};
use crate::api::{
    AbgGate, BoxSettings, DzkGate, GalaxyTrekDailiesSettings, GateSpinSettings, GgeuGate,
    ModuleKind, NoAttempts, NpcRow, Profile, TrekQuest, fraction,
};
use crate::game::behaviours::assembly::AssemblyOrder;
use crate::game::behaviours::dispatch::DispatchOrder;
use crate::game::behaviours::gate_dispatch::{self, GateOrder};
use crate::game::bot::{Module, Orders};
use crate::game::company::home_map;
use crate::game::geometry::distance;
use crate::game::items::GGEU;
use crate::game::modules::gate_spinner::{self, GgOrder};
use crate::game::requests;
use crate::game::rng::Rng;
use crate::game::said::Said;
use crate::game::world::{Ms, Portal, Recipe, Ship, TrekMission, World, due, gg_gate, map_name};
use orbiter_protocol::{ConditionType as C, DispatchGateModuleStatusType};

/// The Galaxy Trek Dailies module.
pub type GalaxyTrekDailies = GateRun<Trek>;

impl GalaxyTrekDailies {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Trek::new(seed), seed)
    }
}

const KEY: &str = "galaxy_trek_dailies";
const TITLE: &str = "Galaxy Trek Dailies";
/// The event's item on the feature bar, shown while it runs; the Vortex of Greed's.
const FEATURE: &str = "space_search";
const VOG_FEATURE: &str = "strikeAndExit";
/// The Vortex of Greed's map, and the design of its portal on the home maps.
const VOG_MAP: u32 = 483;
const VOG_PORTAL: i32 = 55;
static VOG: Gate = Gate {
    key: "vortex_of_greed",
    maps: &[VOG_MAP],
    entry: Entry::Picked,
};
/// The gate pools of the two gate missions.
const ABG: [&str; 3] = ["alpha", "beta", "gamma"];
const DZK: [&str; 3] = ["delta", "zeta", "kappa"];
/// The missions worked flying about, in order.
const PASSIVE: [TrekQuest; 6] = [
    TrekQuest::NpcDamage,
    TrekQuest::LaserAmmo,
    TrekQuest::Rockets,
    TrekQuest::Endurance,
    TrekQuest::CargoBoxes,
    TrekQuest::TravelDistance,
];
/// Missions only the chores work, and those whose gate is spun.
const BACKGROUND: [TrekQuest; 4] = [
    TrekQuest::Assembly,
    TrekQuest::PermitPlus,
    TrekQuest::Permits,
    TrekQuest::Ggeu,
];
const SPINNING: [TrekQuest; 3] = [TrekQuest::AbgGates, TrekQuest::DzkGates, TrekQuest::Ggeu];
/// At most so many missions are read from a list.
const MAX_MISSIONS: usize = 10;
/// The cargo dropped by destroyed ships, collected for the cargo boxes mission.
const CARGO: &str = "FROM_SHIP";
const GGEU_RECIPE: &str = "recipe_blueprint-ggeu";

/// The list asked for at most this often; still missing, said this often.
const QUERY_GAP: Ms = 10_000;
const QUERY_WARN: Ms = 300_000;
/// A mission that hasn't moved this long is given up.
const STALL: Ms = 300_000;
/// Not ticked outside this long: away (travelling, fleeing, in a gate).
const AWAY: Ms = 5000;
/// Between two mines, two assembly actions, two dispatch actions, two placings (two spins: the
/// spin settings' wait).
const MINE_GAP: Ms = 30_000;
const ASSEMBLY_GAP: Ms = 15_000;
const DISPATCH_GAP: Ms = 5000;
const PLACE_GAP: Ms = 5000;
/// The gate builder's info asked again when older than this.
const INFO_STALE: Ms = 20_000;
/// A spin unanswered this long counts as lost.
const SPIN_WAIT: Ms = 5000;
/// The Vortex of Greed's info asked again when older than this, at most this often; worked once
/// it opens within this many seconds.
const VOG_STALE: Ms = 1_800_000;
const VOG_ASK_GAP: Ms = 10_000;
const VOG_SOON_S: i32 = 90;
/// On its entry map this long without its portal, the Vortex of Greed is given up for the day
/// (under the engine's 30 s, which would put the whole module out).
const VOG_PORTAL_WAIT: Ms = 25_000;
/// A mine isn't dropped this near a portal (a guess).
const NEAR_PORTAL: f64 = 1000.0;
/// Roaming for the mines: somewhere new this often.
const ROAM_GAP: Ms = 8000;

/// A mission's kind by its first condition, else by its quest id's last two digits (1 log in … 16
/// δ/ζ/κ gates).
pub fn kind(m: &TrekMission) -> Option<TrekQuest> {
    use TrekQuest::*;
    let fallback = || {
        let n = usize::try_from(m.quest % 100).ok()?;
        TrekQuest::ALL.get(n.checked_sub(1)?).copied()
    };
    let Some(c) = &m.condition else {
        return fallback();
    };
    let first = c.matches.first().map(String::as_str);
    let upper = |s: &str| s.to_uppercase();
    let gates = |text: String| {
        if ["DELTA", "ZETA", "KAPPA"].iter().any(|g| text.contains(g)) {
            Some(DzkGates)
        } else if ["ALPHA", "BETA", "GAMMA"].iter().any(|g| text.contains(g)) {
            Some(AbgGates)
        } else {
            None
        }
    };
    let found = match c.kind {
        C::LOGIN => Some(Login),
        C::ENDURANCE => Some(Endurance),
        C::DISTANCE => Some(TravelDistance),
        C::CARGO => Some(CargoBoxes),
        C::COLLECT_BUILT_RECIPE => Some(Assembly),
        C::SPEND_AMMUNITION => Some(Rockets),
        C::AMMUNITION => match first {
            Some("3") => Some(Mines),
            Some("1") => Some(LaserAmmo),
            Some("2") => Some(Rockets),
            _ => None,
        },
        // Damage on NPCs: in Deep Space Echoes (473–482) or the Vortex of Greed (483–492) by the
        // maps its sub-conditions match.
        C::DAMAGE_NPCS => {
            let maps: Vec<u32> = (m.sub_matches.iter())
                .filter_map(|s| s.parse().ok())
                .collect();
            Some(if maps.iter().any(|m| (473..=482).contains(m)) {
                DseDamage
            } else if maps.iter().any(|m| (483..=492).contains(m)) {
                VogDamage
            } else {
                NpcDamage
            })
        }
        C::SPEND_ITEM => first.and_then(|item| {
            if item.contains("permit-plus") {
                Some(PermitPlus)
            } else if item.contains("permit") {
                Some(Permits)
            } else if item.contains("ggeu") || item.contains("galaxy-gate-energy") {
                Some(Ggeu)
            } else {
                None
            }
        }),
        C::FINISH_GALAXY_GATES if c.matches.len() >= 2 => gates(upper(&c.matches.join(","))),
        C::FINISH_GALAXY_GATE => first.and_then(|g| gates(upper(g))),
        _ => None,
    };
    found.or_else(fallback)
}

/// Its name as the status and the log say it.
pub fn name(q: TrekQuest) -> &'static str {
    use TrekQuest::*;
    match q {
        Login => "LOGIN",
        TravelDistance => "TRAVEL_DISTANCE",
        Endurance => "ENDURANCE",
        NpcDamage => "NPC_DAMAGE",
        Rockets => "ROCKETS",
        CargoBoxes => "CARGO_BOXES",
        LaserAmmo => "LASER_AMMO",
        Mines => "MINES",
        Assembly => "ASSEMBLY",
        PermitPlus => "PERMIT_PLUS",
        Permits => "PERMITS",
        Ggeu => "GGEU",
        DseDamage => "DSE_DAMAGE",
        VogDamage => "VOG_DAMAGE",
        AbgGates => "ABG_GATES",
        DzkGates => "DZK_GATES",
    }
}

/// A mission as it stands: its quest and condition, kind, progress, goal, done, its FTL keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Mission {
    pub quest: i32,
    pub kind: TrekQuest,
    pub progress: i64,
    pub target: i64,
    pub complete: bool,
    pub keys: i32,
}

/// The missions of the list, as far along as the quest updates since say: progress only up, done
/// once the condition or the quest is.
pub fn missions(world: &World) -> Vec<Mission> {
    let Some((list, _)) = &world.trek else {
        return Vec::new();
    };
    (list.iter().take(MAX_MISSIONS))
        .filter_map(|m| {
            let kind = kind(m)?;
            let c = m.condition.as_ref();
            let state = c.and_then(|c| world.condition_states.get(&c.id));
            let progress = c.map_or(0, |c| c.progress);
            let progress = state.map_or(progress, |s| s.0.max(progress));
            let complete =
                m.done || world.completed_quests.contains(&m.quest) || state.is_some_and(|s| s.2);
            Some(Mission {
                quest: m.quest,
                kind,
                progress,
                target: c.map_or(0, |c| c.goal),
                complete,
                keys: m.keys,
            })
        })
        .collect()
}

/// The event runs: its item shows.
pub fn active(world: &World) -> bool {
    world.features.get(FEATURE) == Some(&true)
}

/// The company's X-1, and the map next to it.
fn home(world: &World) -> Option<u32> {
    home_map(world.hero.as_ref()?.faction)
}

fn second(home: u32) -> u32 {
    home + 1
}

/// The settings' gate first, else none.
fn chosen(s: &GalaxyTrekDailiesSettings, q: TrekQuest) -> Option<&'static str> {
    match q {
        TrekQuest::AbgGates => match s.abg_gate {
            AbgGate::Any => None,
            AbgGate::Alpha => Some("alpha"),
            AbgGate::Beta => Some("beta"),
            AbgGate::Gamma => Some("gamma"),
        },
        _ => match s.dzk_gate {
            DzkGate::Any => None,
            DzkGate::Delta => Some("delta"),
            DzkGate::Zeta => Some("zeta"),
            DzkGate::Kappa => Some("kappa"),
        },
    }
}

fn ggeu_gate(s: &GalaxyTrekDailiesSettings) -> &'static str {
    match s.ggeu_gate {
        GgeuGate::Alpha => "alpha",
        GgeuGate::Beta => "beta",
        GgeuGate::Gamma => "gamma",
        GgeuGate::Delta => "delta",
        GgeuGate::Epsilon => "epsilon",
        GgeuGate::Zeta => "zeta",
        GgeuGate::Kappa => "kappa",
        GgeuGate::Lambda => "lambda",
    }
}

fn pool(q: TrekQuest) -> [&'static str; 3] {
    if q == TrekQuest::AbgGates { ABG } else { DZK }
}

/// How a gate stands in the builder: on the map (lives left), built and waiting to be placed,
/// built, and its share built.
fn on_map(world: &World, gate: &str) -> bool {
    world.gg.gates.get(gate).is_some_and(|g| g.lives > 0)
}

fn placeable(world: &World, gate: &str) -> bool {
    (world.gg.gates.get(gate)).is_some_and(|g| g.lives <= 0 && g.built(gate))
}

fn built(world: &World, gate: &str) -> bool {
    (world.gg.gates.get(gate)).is_some_and(|g| g.built(gate))
}

fn share(world: &World, gate: &str) -> f64 {
    world.gg.gates.get(gate).map_or(0.0, |g| {
        (g.parts as f64 / g.total(gate).max(1) as f64).min(1.0)
    })
}

/// A gate mission's pool in the order it's run: the settings' gate first, then the most built.
fn ordered(world: &World, s: &GalaxyTrekDailiesSettings, q: TrekQuest) -> Vec<&'static str> {
    let mut list = pool(q).to_vec();
    list.sort_by(|a, b| share(world, b).total_cmp(&share(world, a)));
    if let Some(first) = chosen(s, q) {
        list.retain(|&g| g != first);
        list.insert(0, first);
    }
    list
}

/// The gate a gate mission runs now: the first of its pool that's on the map or can be placed.
fn runnable(world: &World, s: &GalaxyTrekDailiesSettings, q: TrekQuest) -> Option<&'static str> {
    (ordered(world, s, q).into_iter()).find(|g| on_map(world, g) || placeable(world, g))
}

/// The gate a gate mission spins: the settings' gate, else α or κ.
fn spin_target(s: &GalaxyTrekDailiesSettings, q: TrekQuest) -> &'static str {
    match q {
        TrekQuest::Ggeu => ggeu_gate(s),
        TrekQuest::AbgGates => chosen(s, q).unwrap_or("alpha"),
        _ => chosen(s, q).unwrap_or("kappa"),
    }
}

/// The missions and what's set of them, with the ones given up today.
struct Day<'a> {
    missions: &'a [Mission],
    s: &'a GalaxyTrekDailiesSettings,
    given_up: &'a BTreeSet<TrekQuest>,
}

impl Day<'_> {
    fn of(&self, q: TrekQuest) -> Option<&Mission> {
        self.missions.iter().find(|m| m.kind == q)
    }

    /// Set to be attempted.
    fn enabled(&self, q: TrekQuest) -> bool {
        self.s.quest(q).enabled
    }

    /// Still to do: enabled, on the list, not done, not given up.
    fn open(&self, q: TrekQuest) -> bool {
        self.enabled(q) && self.of(q).is_some_and(|m| !m.complete) && !self.given_up.contains(&q)
    }

    /// Every enabled mission done or given up.
    fn all_done(&self) -> bool {
        !self.missions.is_empty()
            && (self.missions.iter())
                .filter(|m| self.enabled(m.kind))
                .all(|m| m.complete || self.given_up.contains(&m.kind))
    }

    fn done(&self) -> usize {
        self.missions.iter().filter(|m| m.complete).count()
    }

    fn counted(&self) -> usize {
        self.missions
            .iter()
            .filter(|m| self.enabled(m.kind))
            .count()
    }

    /// The chores' missions still open: "ASSEMBLY, PERMITS".
    fn waiting_on(&self) -> Option<String> {
        let open: Vec<&str> = (BACKGROUND.into_iter())
            .filter(|&q| self.open(q))
            .map(name)
            .collect();
        (!open.is_empty()).then(|| open.join(", "))
    }

    /// A gate mission's gate is being spun: spinning on, the mission open, its gate known to the
    /// builder.
    fn spinning(&self, world: &World) -> bool {
        self.s.spin.enabled
            && (SPINNING.into_iter())
                .any(|q| self.open(q) && world.gg.gates.contains_key(spin_target(self.s, q)))
    }

    /// "NPC_DAMAGE (12/50) [3/9 done]", with a gate's wave or parts.
    fn line(&self, q: TrekQuest, extra: &str) -> String {
        format!(
            "{}{}{extra} [{}/{} done]",
            name(q),
            counts(self, q),
            self.done(),
            self.counted()
        )
    }
}

/// The Galaxy Trek Dailies' kind.
pub struct Trek {
    /// The list read last (by when it came), its missions with progress, those given up.
    list_at: Option<Ms>,
    missions: Vec<Mission>,
    given_up: BTreeSet<TrekQuest>,
    done_logged: BTreeSet<i32>,
    /// The mission worked, its progress last seen and since when.
    task: Option<TrekQuest>,
    moved: (i64, Ms),
    ticked: Ms,
    farm: KillCollect,
    roam_at: Option<Ms>,
    rng: Rng,
    vog_asked: Option<Ms>,
    was_in_vog: bool,
    vog_missing: Option<Ms>,
    place_at: Option<Ms>,
    info_at: Option<Ms>,
    /// Every mission done (or given up) as of the last tick, for the day's latch.
    complete: bool,
    /// Why nothing's done outside now: the event's off, no list.
    hold: Option<String>,
    status: Option<String>,
    /// The Deep Space Echoes module, handed the ship for its mission and on its maps.
    dse: Box<DeepSpaceEchoes>,
}

impl Trek {
    fn new(seed: u64) -> Self {
        Self {
            list_at: None,
            missions: Vec::new(),
            given_up: BTreeSet::new(),
            done_logged: BTreeSet::new(),
            task: None,
            moved: (0, 0),
            ticked: 0,
            farm: KillCollect::new(seed.rotate_left(17)),
            roam_at: None,
            rng: Rng::new(seed),
            vog_asked: None,
            was_in_vog: false,
            vog_missing: None,
            place_at: None,
            info_at: None,
            complete: false,
            hold: None,
            status: None,
            dse: Box::new(DeepSpaceEchoes::new(seed.rotate_left(23))),
        }
    }

    /// On a Deep Space Echoes map: its hall or a level (`B(mapId)`).
    fn on_dse(&self, world: &World) -> bool {
        world.map_id == Some(dse::HALL) || self.dse.kind().inside(world).is_some()
    }

    /// The Deep Space Echoes module ticked in its place, its status said.
    fn hand_dse(&mut self, world: &World, profile: &Profile, now: Ms, o: &mut Orders) {
        self.dse.tick(world, profile, now, o);
        let what = self.dse.status(profile).unwrap_or_default();
        self.status = Some(format!("DSE: {what}"));
    }

    fn day<'a>(&'a self, profile: &'a Profile) -> Day<'a> {
        Day {
            missions: &self.missions,
            s: &profile.galaxy_trek_dailies,
            given_up: &self.given_up,
        }
    }

    /// The Vortex of Greed is worth going for: its session's on or opens within 90 s, as said since
    /// its info was last asked for (again when 30 minutes old, or after a visit; at most every 10
    /// s).
    fn vog_selectable(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        let stale = world.vog.is_none_or(|v| now > v.at + VOG_STALE);
        if stale || self.was_in_vog {
            self.was_in_vog = false;
            if due(self.vog_asked, VOG_ASK_GAP, now) {
                self.vog_asked = Some(now);
                // Its window's button first, while its item shows.
                if world.features.get(VOG_FEATURE) == Some(&true) {
                    orders.use_buttons.push(VOG_FEATURE.into());
                }
                orders.request(requests::vog_info());
            }
        }
        vog_open(world, self.vog_asked)
    }

    /// The mission to work now.
    fn pick(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        o: &mut Orders,
    ) -> Option<TrekQuest> {
        let map = world.map_id?;
        let on = |p: [&str; 3]| {
            (p.iter())
                .any(|g| galaxy_gate::by_key(g).is_some_and(|(gate, _)| gate.maps.contains(&map)))
        };
        if on(ABG) {
            return Some(TrekQuest::AbgGates);
        }
        if on(DZK) {
            return Some(TrekQuest::DzkGates);
        }
        if map == VOG_MAP {
            return Some(TrekQuest::VogDamage);
        }
        if self.day(profile).open(TrekQuest::VogDamage) && self.vog_selectable(world, now, o) {
            return Some(TrekQuest::VogDamage);
        }
        self.pick_rest(world, profile)
    }

    /// After the Vortex of Greed: Deep Space Echoes, the gates, flying about, the mines.
    fn pick_rest(&self, world: &World, profile: &Profile) -> Option<TrekQuest> {
        let day = self.day(profile);
        let s = &profile.galaxy_trek_dailies;
        if day.open(TrekQuest::DseDamage) {
            return Some(TrekQuest::DseDamage);
        }
        [TrekQuest::AbgGates, TrekQuest::DzkGates]
            .into_iter()
            .find(|&q| day.open(q) && runnable(world, s, q).is_some())
            .or_else(|| PASSIVE.into_iter().find(|&q| day.open(q)))
            .or_else(|| day.open(TrekQuest::Mines).then_some(TrekQuest::Mines))
    }

    /// A task can be worked: the gate's open again (the pause lifts).
    fn task_appears(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        let vog = self.day(profile).open(TrekQuest::VogDamage)
            && vog_open(world, self.vog_asked)
            && world.vog.is_some_and(|v| now <= v.at + VOG_STALE);
        !self.missions.is_empty() && (vog || self.pick_rest(world, profile).is_some())
    }

    /// The mission worked changed or moved; one that hasn't for 5 minutes of work is given up. Time
    /// away (travelling, fleeing, in a gate) doesn't count: the clock starts again.
    fn track(&mut self, task: Option<TrekQuest>, now: Ms) {
        if now > self.ticked + AWAY {
            self.moved.1 = now;
        }
        self.ticked = now;
        let progress = |q: Option<TrekQuest>| {
            (self.missions.iter())
                .find(|m| Some(m.kind) == q)
                .map_or(0, |m| m.progress)
        };
        if task != self.task {
            self.task = task;
            self.moved = (progress(task), now);
            return;
        }
        let Some(q) = task else { return };
        let now_at = progress(task);
        if now_at != self.moved.0 {
            self.moved = (now_at, now);
        } else if now >= self.moved.1 + STALL {
            tracing::info!("galaxy trek: {} - Stalled 5m, skipped for today", name(q));
            self.given_up.insert(q);
            self.task = None;
        }
    }

    /// Working a mission flying about: on its map, fighting and collecting, roaming for the mines.
    fn work(&mut self, world: &World, profile: &Profile, q: TrekQuest, now: Ms, o: &mut Orders) {
        if q == TrekQuest::Mines {
            let moving = world.hero.as_ref().is_some_and(|h| h.motion.moving(now));
            if !moving && due(self.roam_at, ROAM_GAP, now) {
                self.roam_at = Some(now);
                let (w, h) = world.size();
                o.move_to = Some((self.rng.below(w.max(1)), self.rng.below(h.max(1))));
            }
            return;
        }
        if q == TrekQuest::CargoBoxes {
            if world
                .hero
                .as_ref()
                .is_some_and(|h| h.cargo_max > 0 && h.cargo >= h.cargo_max)
            {
                self.status = Some("Cargo full - cargo boxes cannot be collected".into());
            }
            self.farm
                .host(Some(Box::new(cargo_npcs)), Some(Box::new(cargo_boxes)));
        } else {
            self.farm.host(None, None);
        }
        self.farm.tick(world, profile, now, o);
    }

    /// A gate mission's gate outside: the builder asked when its info's old, the gate placed when
    /// built; true: that's this tick's work.
    fn ready_gate(&mut self, world: &World, gate: &'static str, now: Ms, o: &mut Orders) -> bool {
        if world.gg.info_at.is_none_or(|at| now > at + INFO_STALE) {
            ask_gg_info(&mut self.info_at, now, o);
            if world.gg.gates.is_empty() {
                return true;
            }
        }
        if placeable(world, gate) {
            self.status = Some(format!("Placing {gate}..."));
            if due(self.place_at, PLACE_GAP, now) && o.gg.is_none() {
                self.place_at = Some(now);
                o.gg = Some(GgOrder::Place(gg_gate(gate).0));
                tracing::info!("galaxy trek: Placing {gate} on the map");
            }
            return true;
        }
        if !on_map(world, gate) {
            let parts = world.gg.gates.get(gate).map_or(0, |g| g.parts);
            self.status = Some(format!("{gate} not built yet ({parts} parts)"));
            return true;
        }
        false
    }
}

/// The Vortex of Greed's info since it was asked for says it's on, or opens within 90 s.
fn vog_open(world: &World, asked: Option<Ms>) -> bool {
    world.vog.is_some_and(|v| {
        asked.is_none_or(|a| v.at >= a) && (v.in_session || v.next_open_s <= VOG_SOON_S)
    })
}

/// The NPC killer's rows for the cargo boxes mission: every NPC fought, for the cargo it drops.
fn cargo_npcs(_: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    NpcRow {
        kill: ship.npc,
        ..table.cloned().unwrap_or_default()
    }
}

/// The collector's rows for the cargo boxes mission: the cargo of destroyed ships collected too.
fn cargo_boxes(_: &Profile, kind: &str, table: Option<&BoxSettings>) -> Option<BoxSettings> {
    if kind != CARGO {
        return table.copied();
    }
    Some(BoxSettings {
        collect: true,
        ..table.copied().unwrap_or_default()
    })
}

impl GateKind for Trek {
    const NAME: &'static str = "galaxy trek";
    const KEY: Option<&'static str> = Some(KEY);

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        let map = world.map_id?;
        if map == VOG_MAP {
            return Some(&VOG);
        }
        (ABG.iter().chain(&DZK))
            .filter_map(|g| galaxy_gate::by_key(g))
            .find(|(gate, _)| gate.maps.contains(&map))
            .map(|(gate, _)| gate)
            .or_else(|| self.dse.kind().inside(world))
    }

    /// The missions as they stand; outside nothing's done while the event's off or the list hasn't
    /// come (a gate run goes on).
    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, o: &mut Orders) -> bool {
        self.status = None;
        self.hold = None;
        if !active(world) {
            self.hold = Some("Event inactive".into());
            return false;
        }
        // A new list: today's missions, none given up yet.
        let at = world.trek.as_ref().map(|(_, at)| *at);
        self.missions = missions(world);
        if at != self.list_at {
            self.list_at = at;
            self.given_up.clear();
            self.dse.kind_mut().clear_halt();
            self.done_logged.clear();
            let s = &profile.galaxy_trek_dailies;
            tracing::info!("galaxy trek: Missions ({}):", self.missions.len());
            for m in &self.missions {
                let state = if m.complete {
                    "Complete"
                } else {
                    "In Progress"
                };
                let off = if s.quest(m.kind).enabled {
                    ""
                } else {
                    " [DISABLED]"
                };
                tracing::info!(
                    "galaxy trek:   {} {}/{} {state}{off}",
                    name(m.kind),
                    m.progress,
                    m.target
                );
                if m.complete {
                    self.done_logged.insert(m.quest);
                }
            }
        }
        for m in &self.missions {
            if m.complete && self.done_logged.insert(m.quest) {
                tracing::info!(
                    "galaxy trek: {} complete (+{} FTL keys)",
                    name(m.kind),
                    m.keys
                );
            }
        }
        self.complete = self.day(profile).all_done();
        if self.missions.is_empty() {
            let waiting = world.trek.is_none();
            let what = if waiting {
                "Waiting for missions..."
            } else {
                "No missions"
            };
            self.hold = Some(what.into());
        }
        // On a Deep Space Echoes map, the module has the ship; its mission over, it leaves.
        if self.on_dse(world) {
            if self.day(profile).open(TrekQuest::DseDamage) {
                if world.map_id == Some(dse::HALL) {
                    self.track(Some(TrekQuest::DseDamage), now);
                }
            } else {
                self.dse.kind_mut().finish("Galaxy Trek: DSE_DAMAGE over");
            }
            self.hand_dse(world, profile, now, o);
            return true;
        }
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        _floor: &Floor,
        o: &mut Orders,
    ) -> Outside {
        if let Some(hold) = &self.hold {
            self.status = Some(hold.clone());
            return Outside::Took;
        }
        let day = self.day(profile);
        if day.all_done() {
            let why = format!("All done ({}/{})", day.done(), day.counted());
            return Outside::Out { why, today: true };
        }
        let task = self.pick(world, profile, now, o);
        self.track(task, now);
        let Some(q) = self.task else {
            let day = self.day(profile);
            let why = day.waiting_on().map_or_else(
                || "No achievable task".to_owned(),
                |w| format!("Waiting on {w}"),
            );
            return if day.spinning(world) {
                Outside::Wait(why)
            } else {
                Outside::Out { why, today: false }
            };
        };
        self.status = Some(self.day(profile).line(q, ""));
        match q {
            TrekQuest::AbgGates | TrekQuest::DzkGates => {
                let s = &profile.galaxy_trek_dailies;
                let Some(gate) = runnable(world, s, q) else {
                    return Outside::Took;
                };
                if self.ready_gate(world, gate, now, o) {
                    return Outside::Took;
                }
                galaxy_gate::by_key(gate).map_or(Outside::Took, |(g, _)| Outside::Go(g))
            }
            TrekQuest::VogDamage => {
                // On its entry map with no portal of its design for a while: given up, so the
                // others go on (rather than the gate put out for them all).
                let here = world.map_id;
                let portal = world.portals.values().any(|p| p.design == VOG_PORTAL);
                if here.is_some() && here == self.entry_map(world, profile) && !portal {
                    let since = *self.vog_missing.get_or_insert(now);
                    if now >= since + VOG_PORTAL_WAIT {
                        tracing::info!(
                            "galaxy trek: VOG_DAMAGE - no Vortex of Greed portal, skipped for today"
                        );
                        self.given_up.insert(TrekQuest::VogDamage);
                        self.vog_missing = None;
                        self.task = None;
                        return Outside::Took;
                    }
                } else {
                    self.vog_missing = None;
                }
                Outside::Go(&VOG)
            }
            TrekQuest::DseDamage => {
                self.hand_dse(world, profile, now, o);
                Outside::Took
            }
            _ => {
                self.work(world, profile, q, now, o);
                Outside::Took
            }
        }
    }

    fn open_again(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        active(world) && !self.day(profile).all_done() && self.task_appears(world, profile, now)
    }

    /// Where the mission worked is: the company's X-1 for the gates, the Vortex of Greed and the
    /// cargo boxes, its X-2 for the mines, the working map otherwise; nowhere in a gate.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        if self.on_dse(world) {
            return None;
        }
        let home = home(world)?;
        match self.task? {
            TrekQuest::DseDamage => self.dse.kind().entry_map(world, profile),
            TrekQuest::AbgGates
            | TrekQuest::DzkGates
            | TrekQuest::VogDamage
            | TrekQuest::CargoBoxes => Some(home),
            TrekQuest::Mines => Some(second(home)),
            _ => profile.working_map,
        }
    }

    fn tuning(&self, _world: &World, profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: self.day(profile).open(TrekQuest::CargoBoxes),
            ..Tuning::default()
        }
    }

    /// The Vortex of Greed's portal: one the atlas knows leads there, else one of its design.
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        let leads = &floor.leads;
        if gate.entry != Entry::Picked {
            return design_portal(world, gate);
        }
        (world.portals.iter())
            .find(|(id, _)| leads.get(id) == Some(&VOG_MAP))
            .or_else(|| {
                (world.portals.iter())
                    .find(|(id, p)| p.design == VOG_PORTAL && !leads.contains_key(id))
            })
            .map(|(_, p)| p)
    }

    fn waiting_portal(&self, world: &World) -> String {
        let on = world.map_id.map(map_name).unwrap_or_default();
        match self.task {
            Some(TrekQuest::VogDamage) => {
                format!("On {on} - waiting for the Vortex of Greed portal")
            }
            _ => "Waiting for the entrance portal".into(),
        }
    }

    /// No wave portals in the Vortex of Greed; a galaxy gate's next one as the engine finds it.
    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        let next = if gate.key == VOG.key {
            None
        } else {
            any_on(world)
        };
        on_or_out(next, npcs, || self.exit_portal(world, gate, leads))
    }

    /// Every mission done: out.
    fn exit(&self, _world: &World, profile: &Profile, _gate: &Gate) -> bool {
        self.day(profile).all_done()
    }

    fn wave(&self, world: &World, gate: &Gate) -> Option<i16> {
        let (_, mode) = galaxy_gate::by_key(gate.key)?;
        world.gg.gates.get(mode).map(|g| g.wave)
    }

    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        gate: &Gate,
        _repairing: bool,
        _now: Ms,
        _o: &mut Orders,
    ) {
        self.was_in_vog |= gate.key == VOG.key;
        let day = self.day(profile);
        self.status = Some(if day.all_done() {
            "All done - escaping gate".into()
        } else {
            let q = if gate.key == VOG.key {
                TrekQuest::VogDamage
            } else if DZK.contains(&gate.key) {
                TrekQuest::DzkGates
            } else {
                TrekQuest::AbgGates
            };
            let wave = (galaxy_gate::by_key(gate.key))
                .and_then(|(_, mode)| world.gg.gates.get(mode))
                .map_or(String::new(), |g| format!(" wave {}", g.wave));
            day.line(q, &wave)
        });
    }

    fn no_attempts(&self, profile: &Profile) -> NoAttempts {
        profile.galaxy_trek_dailies.no_attempts.clone()
    }

    fn trek_given_up(&self) -> Option<&BTreeSet<TrekQuest>> {
        Some(&self.given_up)
    }

    /// For Deep Space Echoes, its module's say (none in the hall).
    fn safety(&self, world: &World) -> bool {
        if self.on_dse(world) || self.task == Some(TrekQuest::DseDamage) {
            return self.dse.safety(world);
        }
        true
    }

    fn joined(&mut self) {
        self.dse.joined();
    }

    fn day(&self, _world: &World, _floor: &Floor) -> Option<GateDay> {
        Some(GateDay {
            name: TITLE,
            complete: self.complete,
            resets_daily: true,
            ..GateDay::default()
        })
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.galaxy_trek_dailies.corner_rule)
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

/// What the module does beside the ship, while it runs or with "Run chores in the background" under
/// any module: the mission list asked for, mines dropped, the assembly recipe built and collected,
/// retrievers sent, the GGEU gate dispatched, the mission gates spun.
#[derive(Default)]
pub struct TrekChores {
    /// The list asked for last; the list read last (by when it came) and its UTC day.
    asked: Option<Ms>,
    list: Option<(Ms, chrono::NaiveDate)>,
    rolled: Option<chrono::NaiveDate>,
    warn_at: Ms,
    mine_at: Option<Ms>,
    assembly_at: Option<Ms>,
    dispatch_at: Option<Ms>,
    spin_at: Option<Ms>,
    info_at: Option<Ms>,
    /// A spin asked for: when, and the spin answers counted then.
    spin_sent: Option<(Ms, u32)>,
    opened: bool,
    unmatched: Option<String>,
    refusal: Said,
}

impl TrekChores {
    /// `wall`: the wall clock (Unix ms), for the UTC day.
    /// `given_up`: the missions the module running gave up today (none under another module).
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        given_up: Option<&BTreeSet<TrekQuest>>,
        wall: i64,
        now: Ms,
        o: &mut Orders,
    ) {
        let s = &profile.galaxy_trek_dailies;
        let running = profile.module == ModuleKind::GalaxyTrekDailies;
        if !(running || s.background_dailies) || !active(world) || world.map_id.is_none() {
            return;
        }
        self.query(world, wall, now, o);
        let missions = missions(world);
        if missions.is_empty() {
            return;
        }
        let none = BTreeSet::new();
        let day = Day {
            missions: &missions,
            s,
            given_up: given_up.unwrap_or(&none),
        };
        self.mines(world, &day, now, o);
        self.assembly(world, &day, now, o);
        self.dispatch(world, &day, now, o);
        self.spin(world, &day, now, o);
    }

    /// The list asked for (the event's window opened first) every 10 s while none came, and once
    /// the UTC day is past the list's.
    fn query(&mut self, world: &World, wall: i64, now: Ms, o: &mut Orders) {
        let Some(today) = chrono::DateTime::from_timestamp_millis(wall).map(|t| t.date_naive())
        else {
            return;
        };
        let at = world.trek.as_ref().map(|(_, at)| *at);
        if at != self.list.map(|(at, _)| at) {
            self.list = at.map(|at| (at, today));
        }
        let stale = self.list.is_none_or(|(_, day)| day < today);
        if !stale {
            return;
        }
        if let Some((_, day)) = self.list {
            if self.rolled != Some(today) {
                self.rolled = Some(today);
                self.warn_at = now + QUERY_WARN;
                tracing::info!(
                    "galaxy trek: Day rolled over ({day} -> {today}) - re-querying missions"
                );
            } else if now >= self.warn_at {
                self.warn_at = now + QUERY_WARN;
                tracing::warn!(
                    "galaxy trek: Still waiting for mission list for {today}; retrying every 10 seconds"
                );
            }
        }
        if due(self.asked, QUERY_GAP, now) {
            self.asked = Some(now);
            for m in requests::trek_missions() {
                o.request(m);
            }
        }
    }

    /// A mine dropped every 30 s while the mines mission is open, out of peace areas and away from
    /// portals.
    fn mines(&mut self, world: &World, day: &Day, now: Ms, o: &mut Orders) {
        if !day.open(TrekQuest::Mines) || !due(self.mine_at, MINE_GAP, now) {
            return;
        }
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let near_portal =
            (world.portals.values()).any(|p| distance(here, (p.x, p.y)) < NEAR_PORTAL);
        if hero.in_peace_area || near_portal {
            return;
        }
        let item = day.s.mine_type.item();
        let ready = world.usable(item);
        if !ready {
            return;
        }
        o.use_items.push(item.into());
        self.mine_at = Some(now);
        let map = world.map_id.map(map_name).unwrap_or_default();
        let counts = counts(day, TrekQuest::Mines);
        tracing::info!(
            "galaxy trek: Mine dropped: {:?} on map {map}{counts}",
            day.s.mine_type
        );
    }

    /// The assembly recipe set collected when done and built when it can be, every 15 s while the
    /// assembly mission is open.
    fn assembly(&mut self, world: &World, day: &Day, now: Ms, o: &mut Orders) {
        let want = &day.s.assembly_recipe;
        if !day.open(TrekQuest::Assembly)
            || want.is_empty()
            || !due(self.assembly_at, ASSEMBLY_GAP, now)
        {
            return;
        }
        self.assembly_at = Some(now);
        if world.recipes.is_empty() {
            self.open_assembly(o);
            return;
        }
        let Some((id, state)) = (world.recipes.iter()).find(|(id, _)| same_recipe(id, want)) else {
            if self.unmatched.as_ref() != Some(want) {
                self.unmatched = Some(want.clone());
                tracing::info!(
                    "galaxy trek: Assembly recipe '{want}' is not in the server's {} recipes - the Assembly daily will not progress",
                    world.recipes.len()
                );
            }
            return;
        };
        let counts = counts(day, TrekQuest::Assembly);
        let what = match state {
            Recipe::Ready => "collected",
            Recipe::Available => "build started",
            Recipe::Building | Recipe::Unavailable => return,
        };
        self.craft(id, state, o);
        tracing::info!("galaxy trek: Assembly {what} {id}{counts}");
    }

    /// The recipe's step: collected once ready, one built once available; whether either.
    fn craft(&mut self, recipe: &str, state: &Recipe, o: &mut Orders) -> bool {
        let order = match state {
            Recipe::Ready => AssemblyOrder::Collect(recipe.into()),
            Recipe::Available => AssemblyOrder::Build {
                recipe: recipe.into(),
                amount: 1,
            },
            Recipe::Building | Recipe::Unavailable => return false,
        };
        self.open_assembly(o);
        o.assembly.push(order);
        true
    }

    fn open_assembly(&mut self, o: &mut Orders) {
        if !self.opened {
            self.opened = true;
            o.assembly.push(AssemblyOrder::Open);
        }
    }

    /// The dispatch, every 5 s while a permit or GGEU mission is open: its list asked for, a
    /// finished retriever (or gate run) collected, a permit retriever sent into a free slot, the
    /// GGEU gate seen to.
    fn dispatch(&mut self, world: &World, day: &Day, now: Ms, o: &mut Orders) {
        use TrekQuest::{Ggeu, PermitPlus, Permits};
        if ![Permits, PermitPlus, Ggeu].into_iter().any(|q| day.open(q))
            || !due(self.dispatch_at, DISPATCH_GAP, now)
        {
            return;
        }
        let Some(list_at) = world.dispatch.list_at else {
            o.dispatch.push(DispatchOrder::List);
            if day.open(Ggeu) {
                o.gate_dispatch.push(GateOrder::List);
            }
            self.dispatch_at = Some(now);
            return;
        };
        let elapsed = i64::try_from(now.saturating_sub(list_at) / 1000).unwrap_or(i64::MAX);
        let (free, total) = world.dispatch.slots.unwrap_or((0, 0));
        if let Some(r) = (world.dispatch.running.iter()).find(|r| r.left_s - elapsed <= 0) {
            o.dispatch.push(DispatchOrder::Collect(r.slot));
            o.dispatch.push(DispatchOrder::List);
            self.dispatch_at = Some(now);
            tracing::info!(
                "galaxy trek: Dispatch collected a finished retriever - {free}/{total} slots free before it lands"
            );
            return;
        }
        if day.open(Ggeu)
            && let Some(&(id, ..)) = (world.dispatch.gates.iter())
                .find(|(_, s, _)| *s == DispatchGateModuleStatusType::READY_TO_COLLECT)
        {
            o.gate_dispatch.push(GateOrder::Collect(id));
            o.gate_dispatch.push(GateOrder::List);
            self.dispatch_at = Some(now);
            let counts = counts(day, Ggeu);
            tracing::info!("galaxy trek: Dispatch collected a finished gate run{counts}");
            return;
        }
        let permits = [
            (
                Permits,
                day.s.permit_retriever.id(),
                format!("{:?}", day.s.permit_retriever),
            ),
            (
                PermitPlus,
                day.s.permit_plus_retriever.id(),
                format!("{:?}", day.s.permit_plus_retriever),
            ),
        ];
        for (q, id, retriever) in permits {
            if day.open(q) && free > 0 {
                o.dispatch.push(DispatchOrder::Hire(id));
                o.dispatch.push(DispatchOrder::List);
                self.dispatch_at = Some(now);
                let counts = counts(day, q);
                tracing::info!(
                    "galaxy trek: Dispatch sent {retriever} for {}{counts} - {free}/{total} slots were free",
                    name(q)
                );
                return;
            }
        }
        if day.open(Ggeu) && self.ggeu(world, day, now, o) {
            self.dispatch_at = Some(now);
        }
    }

    /// The GGEU mission: the gate set asked about, placed once built, dispatched while on the map;
    /// with no GGEU, one crafted ("Build GGEU in assembly"); else the gate spun when it's the
    /// spinning mission. True: something was asked for.
    fn ggeu(&mut self, world: &World, day: &Day, now: Ms, o: &mut Orders) -> bool {
        let Some(m) = day.of(TrekQuest::Ggeu) else {
            return false;
        };
        if m.target - m.progress < 1 {
            return false;
        }
        let gate = ggeu_gate(day.s);
        if !world.gg.gates.contains_key(gate) {
            return self.ask_info(now, o);
        }
        if placeable(world, gate) {
            if o.gg.is_none() {
                o.gg = Some(GgOrder::Place(gg_gate(gate).0));
                tracing::info!("galaxy trek: Placing {gate} on the map");
            }
            return true;
        }
        if on_map(world, gate) {
            let Some(&(id, ..)) =
                (gate_dispatch::GATES.iter()).find(|(_, _, n)| n.eq_ignore_ascii_case(gate))
            else {
                return false;
            };
            o.gate_dispatch.push(GateOrder::Send(id));
            o.gate_dispatch.push(GateOrder::List);
            let counts = counts(day, TrekQuest::Ggeu);
            tracing::info!("galaxy trek: Dispatch sent gate {gate} for the GGEU daily{counts}");
            return true;
        }
        if world.amount(GGEU) <= 0 {
            if !day.s.build_ggeu_assembly {
                return false;
            }
            return match world.recipes.get(GGEU_RECIPE) {
                Some(Recipe::Building) => true,
                Some(state) => self.craft(GGEU_RECIPE, state, o),
                None => false,
            };
        }
        if !day.s.spin.enabled
            || spin_owner(world, day) != Some(TrekQuest::Ggeu)
            || self.spin_pending(world, now)
        {
            return false;
        }
        self.spin_gate(world, day.s, gate, &[gate], " for the GGEU daily", now, o)
    }

    /// The mission gates spun, one spin a second: the α/β/γ or δ/ζ/κ mission that comes first by
    /// priority and has no gate to run, its gate built part by part (its Spinning settings).
    fn spin(&mut self, world: &World, day: &Day, now: Ms, o: &mut Orders) {
        let wait = Ms::from(day.s.spin.wait_ms);
        if !day.s.spin.enabled || !due(self.spin_at, wait, now) {
            return;
        }
        self.spin_at = Some(now);
        let Some(q) = spin_owner(world, day) else {
            return;
        };
        if q == TrekQuest::Ggeu {
            return;
        }
        if world.gg.info_at.is_none_or(|at| now > at + INFO_STALE) {
            self.ask_info(now, o);
            return;
        }
        let target = spin_target(day.s, q);
        if !world.gg.gates.contains_key(target)
            || built(world, target)
            || on_map(world, target)
            || self.spin_pending(world, now)
        {
            return;
        }
        let list = ordered(world, day.s, q);
        // A 2/2 sibling throws the shared rolls away, unless spinning past it.
        if let Some(done) = (list.iter())
            .filter(|_| !day.s.spin.spin_past_full_sibling)
            .find(|g| built(world, g) && on_map(world, g))
        {
            self.refuse(target, "", &format!("{done} is complete and on the map"));
            return;
        }
        self.spin_gate(world, day.s, target, &list, "", now, o);
    }

    /// Spins `gate` in a batch by how far the most built of `pool` is (x100, x10, x5 under the
    /// spin settings' shares, else 1), unless it costs too much.
    #[allow(clippy::too_many_arguments)]
    fn spin_gate(
        &mut self,
        world: &World,
        s: &GalaxyTrekDailiesSettings,
        gate: &'static str,
        pool: &[&'static str],
        what: &str,
        now: Ms,
        o: &mut Orders,
    ) -> bool {
        if o.gg.is_some() {
            return false;
        }
        let spin = &s.spin;
        let most = pool.iter().map(|g| share(world, g)).fold(0.0, f64::max);
        let mut n = if most < fraction(spin.x100_until_percent) {
            100
        } else if most < fraction(spin.x10_until_percent) {
            10
        } else if most < fraction(spin.x5_until_percent) {
            5
        } else {
            1
        };
        if spin.energy_only {
            n = n.min(world.gg.free);
        }
        let n = gate_spinner::amount(world, n.max(1));
        if let Some(why) = too_dear(world, spin, n) {
            self.refuse(gate, what, &why);
            return false;
        }
        self.refusal.forget();
        let multiplier =
            spin.use_multiplier && world.gg.gates.get(gate).is_some_and(|g| g.multiplier >= 1);
        o.gg = Some(GgOrder::Spin {
            gate: gg_gate(gate).0,
            amount: n,
            multiplier,
        });
        self.spin_sent = Some((now, world.gg.spins));
        true
    }

    /// "Not spinning X: why", said once.
    fn refuse(&mut self, gate: &str, what: &str, why: &str) {
        let line = format!("Not spinning {gate}{what}: {why}");
        self.refusal.say("galaxy trek", &line);
    }

    /// A spin's answer is awaited.
    fn spin_pending(&self, world: &World, now: Ms) -> bool {
        self.spin_sent
            .is_some_and(|(at, spins)| world.gg.spins == spins && now < at + SPIN_WAIT)
    }

    fn ask_info(&mut self, now: Ms, o: &mut Orders) -> bool {
        ask_gg_info(&mut self.info_at, now, o)
    }
}

/// The galaxy gates' info asked for, unless asked within [`INFO_STALE`] or another gate order
/// goes this tick; whether it was.
fn ask_gg_info(info_at: &mut Option<Ms>, now: Ms, o: &mut Orders) -> bool {
    if due(*info_at, INFO_STALE, now) && o.gg.is_none() {
        *info_at = Some(now);
        o.gg = Some(GgOrder::Info);
        return true;
    }
    false
}

/// " (3/30)" for a mission, as the logs have it.
fn counts(day: &Day, q: TrekQuest) -> String {
    day.of(q)
        .map_or(String::new(), |m| format!(" ({}/{})", m.progress, m.target))
}

/// The recipe set is this one: the same id, or the same past its `recipe_`/`recipe_blueprint-`
/// prefix (a guess).
fn same_recipe(id: &str, want: &str) -> bool {
    let bare = |s: &str| {
        let s = s.strip_prefix("recipe_").unwrap_or(s);
        s.strip_prefix("blueprint-").unwrap_or(s).to_owned()
    };
    id == want || bare(id) == bare(want)
}

/// The mission whose gate is spun: of the gate and GGEU missions open with no gate ready (GGEU: its
/// gate unknown, or neither built, placeable nor on the map; the others: none of their pool on the
/// map or placeable), the first by priority.
fn spin_owner(world: &World, day: &Day) -> Option<TrekQuest> {
    let needs = |q: TrekQuest| match q {
        TrekQuest::Ggeu => {
            let gate = ggeu_gate(day.s);
            !world.gg.gates.contains_key(gate)
                || !(built(world, gate) || placeable(world, gate) || on_map(world, gate))
        }
        _ => runnable(world, day.s, q).is_none(),
    };
    (SPINNING.into_iter())
        .filter(|&q| day.open(q) && needs(q))
        .min_by_key(|&q| day.s.quest(q).priority)
}

/// Why `n` spins can't be paid now: not all free energy with "Free energy only", the price over
/// the cap, or uridium under the reserve.
fn too_dear(world: &World, s: &GateSpinSettings, n: i64) -> Option<String> {
    let cost = (n - world.gg.free).max(0) * world.gg.spin_cost;
    if cost <= 0 {
        return None;
    }
    if s.energy_only {
        return Some(format!(
            "x{n} is not covered by free energy (costs {cost} uridium)"
        ));
    }
    if world.gg.spin_cost > i64::from(s.max_spin_cost) {
        return Some(format!(
            "spin cost {} > cap {}",
            world.gg.spin_cost, s.max_spin_cost
        ));
    }
    let uridium = world.uridium();
    (uridium - cost < i64::from(s.min_uri)).then(|| {
        format!(
            "x{n} costs {cost}, which would drop below the {} uridium reserve",
            s.min_uri
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::FleetAsk;
    use crate::game::testing::with_hero;
    use crate::game::world::{GgGate, MenuItem, QuestCondition};
    use orbiter_protocol::{Message, QuestConditionUpdateCommand, ShipInitializationCommand};

    const H: i64 = 3600 * 1000;

    fn condition(id: i32, kind: C, matches: &[&str], goal: i64, progress: i64) -> QuestCondition {
        QuestCondition {
            id,
            kind,
            matches: matches.iter().map(|m| (*m).to_owned()).collect(),
            goal,
            progress,
            active: true,
            completed: false,
            children: Vec::new(),
        }
    }

    fn mission(quest: i32, c: Option<QuestCondition>, sub: &[&str]) -> TrekMission {
        TrekMission {
            quest,
            done: false,
            condition: c,
            sub_matches: sub.iter().map(|m| (*m).to_owned()).collect(),
            keys: 5,
        }
    }

    fn world(map: i32, list: Vec<TrekMission>) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 1,
            ..Default::default()
        });
        world.features.insert(FEATURE.into(), true);
        world.trek = Some((list, 0));
        world
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::GalaxyTrekDailies,
            working_map: Some(3),
            ..Profile::default()
        }
    }

    fn tick(trek: &mut GalaxyTrekDailies, world: &World, profile: &Profile, now: Ms) -> Orders {
        let mut orders = Orders::default();
        trek.gate_floor(&Setup {
            wall: 10 * H,
            next_reset: 24 * H,
            ..Setup::default()
        });
        trek.tick(world, profile, now, &mut orders);
        orders
    }

    fn marked(orders: &Orders) -> Vec<bool> {
        (orders.ask.iter())
            .filter_map(|a| match a {
                FleetAsk::Gate(m) => Some(m.out.is_some()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn missions_are_told_apart_by_their_condition_or_quest_id() {
        let of = |kind, matches: &[&str], sub: &[&str]| {
            super::kind(&mission(17, Some(condition(1, kind, matches, 10, 0)), sub))
        };
        assert_eq!(of(C::LOGIN, &[], &[]), Some(TrekQuest::Login));
        assert_eq!(of(C::AMMUNITION, &["3"], &[]), Some(TrekQuest::Mines));
        assert_eq!(of(C::AMMUNITION, &["1"], &[]), Some(TrekQuest::LaserAmmo));
        assert_eq!(of(C::SPEND_AMMUNITION, &[], &[]), Some(TrekQuest::Rockets));
        assert_eq!(
            of(C::DAMAGE_NPCS, &[], &["475"]),
            Some(TrekQuest::DseDamage)
        );
        assert_eq!(
            of(C::DAMAGE_NPCS, &[], &["483"]),
            Some(TrekQuest::VogDamage)
        );
        assert_eq!(of(C::DAMAGE_NPCS, &[], &["3"]), Some(TrekQuest::NpcDamage));
        let item = |i| of(C::SPEND_ITEM, &[i], &[]);
        assert_eq!(
            item("resource_collectable_permit-plus"),
            Some(TrekQuest::PermitPlus)
        );
        assert_eq!(
            item("resource_collectable_permit"),
            Some(TrekQuest::Permits)
        );
        assert_eq!(item("resource_collectable_ggeu"), Some(TrekQuest::Ggeu));
        let gates = of(C::FINISH_GALAXY_GATES, &["alpha", "beta"], &[]);
        assert_eq!(gates, Some(TrekQuest::AbgGates));
        assert_eq!(
            of(C::FINISH_GALAXY_GATE, &["zeta"], &[]),
            Some(TrekQuest::DzkGates)
        );
        // Not told by its condition: by the quest id's last two digits.
        let by_id = |quest| super::kind(&mission(quest, None, &[]));
        assert_eq!(by_id(4004), Some(TrekQuest::NpcDamage));
        assert_eq!(by_id(4016), Some(TrekQuest::DzkGates));
        assert_eq!(by_id(4017), None);
        assert_eq!(of(C::COLLECT, &[], &[]), None);
    }

    #[test]
    fn progress_follows_the_condition_updates_and_completions() {
        let list = vec![
            mission(1, Some(condition(11, C::DAMAGE_NPCS, &[], 100, 10)), &[]),
            mission(2, Some(condition(12, C::LOGIN, &[], 1, 0)), &[]),
        ];
        let mut world = world(3, list);
        world.apply(
            &Message::QuestConditionUpdateCommand(QuestConditionUpdateCommand {
                questConditionId: 11,
                state: Some(Box::new(orbiter_protocol::QuestConditionStateModule {
                    currentValue: 40,
                    active: true,
                    completed: false,
                })),
            }),
            0,
        );
        world.completed_quests.insert(2);
        let m = missions(&world);
        assert_eq!((m[0].progress, m[0].complete), (40, false));
        assert!(m[1].complete);
    }

    #[test]
    fn works_the_open_missions_and_is_done_for_the_day_once_all_are() {
        let profile = profile();
        let list = vec![
            mission(1, Some(condition(11, C::DAMAGE_NPCS, &[], 100, 10)), &[]),
            mission(2, Some(condition(12, C::LOGIN, &[], 1, 1)), &[]),
        ];
        let mut world = world(3, list);
        world.trek.as_mut().unwrap().0[1].done = true;
        let mut trek = GalaxyTrekDailies::new(1);
        tick(&mut trek, &world, &profile, 1000);
        // NPC damage: on the working map, fighting there.
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(trek.travel(&world, &profile, &atlas, 1000), Some(3));
        assert_eq!(
            trek.status(&profile).as_deref(),
            Some("NPC_DAMAGE (10/100) [1/2 done]")
        );
        assert!(!trek.daily(&world).unwrap().complete);
        // Done: out for the day, its action applied.
        world.trek.as_mut().unwrap().0[0].done = true;
        world.trek.as_mut().unwrap().1 = 2000;
        let orders = tick(&mut trek, &world, &profile, 2000);
        assert_eq!(marked(&orders), [true]);
        assert!(trek.daily(&world).unwrap().complete);
    }

    #[test]
    fn a_mission_stuck_for_five_minutes_is_given_up_for_the_day() {
        let profile = profile();
        let list = vec![
            mission(1, Some(condition(11, C::DAMAGE_NPCS, &[], 100, 10)), &[]),
            mission(2, Some(condition(12, C::AMMUNITION, &["3"], 30, 0)), &[]),
        ];
        let world = world(3, list);
        let mut trek = GalaxyTrekDailies::new(1);
        let mut now = 1000;
        while now < 1000 + STALL {
            tick(&mut trek, &world, &profile, now);
            now += 1000;
        }
        assert_eq!(trek.kind().task, Some(TrekQuest::NpcDamage));
        tick(&mut trek, &world, &profile, now);
        tick(&mut trek, &world, &profile, now + 1000);
        assert!(trek.kind().given_up.contains(&TrekQuest::NpcDamage));
        assert_eq!(trek.kind().task, Some(TrekQuest::Mines));
        // Time away doesn't count.
        tick(&mut trek, &world, &profile, now + STALL + 60_000);
        assert_eq!(trek.kind().task, Some(TrekQuest::Mines));
    }

    #[test]
    fn mines_are_on_the_companys_x2_and_cargo_boxes_fight_any_npc() {
        let profile = profile();
        let list = vec![mission(
            2,
            Some(condition(12, C::AMMUNITION, &["3"], 30, 0)),
            &[],
        )];
        let mut world = world(3, list);
        let mut trek = GalaxyTrekDailies::new(1);
        tick(&mut trek, &world, &profile, 1000);
        assert_eq!(trek.kind().task, Some(TrekQuest::Mines));
        assert_eq!(trek.kind().entry_map(&world, &profile), Some(2));
        for (id, npc) in [(7, true), (8, false)] {
            let ship = orbiter_protocol::ShipCreateCommand {
                userId: id,
                npc,
                ..Default::default()
            };
            crate::game::testing::spawn(&mut world, ship);
        }
        let npc = |npc| {
            if npc {
                &world.ships[&7]
            } else {
                &world.ships[&8]
            }
        };
        let skipped = NpcRow {
            kill: false,
            priority: 7,
            ..NpcRow::default()
        };
        let row = cargo_npcs(&profile, npc(true), Some(&skipped));
        assert_eq!((row.kill, row.priority), (true, 7));
        assert!(!cargo_npcs(&profile, npc(false), None).kill);
    }

    #[test]
    fn with_only_chores_left_it_waits_on_them_out_for_now() {
        let profile = profile();
        let list = vec![mission(
            1,
            Some(condition(11, C::COLLECT_BUILT_RECIPE, &[], 10, 0)),
            &[],
        )];
        let world = world(3, list);
        let mut trek = GalaxyTrekDailies::new(1);
        let orders = tick(&mut trek, &world, &profile, 1000);
        assert_eq!(marked(&orders), [true]);
        assert!(
            trek.status(&profile)
                .unwrap()
                .starts_with("Waiting on ASSEMBLY")
        );
        assert!(!trek.daily(&world).unwrap().complete);
    }

    #[test]
    fn a_gate_mission_runs_a_gate_on_the_map_through_its_home_portal() {
        let mut profile = profile();
        (profile.galaxy_trek_dailies.quests).insert(
            TrekQuest::AbgGates,
            crate::api::TrekQuestSetting {
                enabled: true,
                priority: 3,
            },
        );
        let list = vec![mission(
            1,
            Some(condition(
                11,
                C::FINISH_GALAXY_GATES,
                &["alpha", "beta"],
                1,
                0,
            )),
            &[],
        )];
        let mut world = world(1, list);
        world.gg.info_at = Some(1000);
        let beta = GgGate {
            id: 2,
            parts: 48,
            total: 48,
            lives: 2,
            ..GgGate::default()
        };
        world.gg.gates.insert("beta".into(), beta);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 3,
            },
        );
        let mut trek = GalaxyTrekDailies::new(1);
        let orders = tick(&mut trek, &world, &profile, 1000);
        assert!(orders.jump);
        // Inside β: the engine's, and out once every mission's done.
        let mut world = super::tests::world(52, world.trek.clone().unwrap().0);
        world.gg.gates.insert("beta".into(), GgGate::default());
        assert!(trek.in_gate(&world));
    }

    #[test]
    fn the_vortex_of_greed_is_entered_while_its_session_is_on() {
        let profile = profile();
        let list = vec![
            mission(
                1,
                Some(condition(11, C::DAMAGE_NPCS, &[], 100, 0)),
                &["483"],
            ),
            mission(2, Some(condition(12, C::DAMAGE_NPCS, &[], 100, 0)), &[]),
        ];
        let mut world = world(1, list);
        let mut trek = GalaxyTrekDailies::new(1);
        // No info yet: asked for; meanwhile the NPC damage.
        let orders = tick(&mut trek, &world, &profile, 1000);
        assert!(orders.requests.contains(&requests::vog_info()));
        assert_eq!(trek.kind().task, Some(TrekQuest::NpcDamage));
        // In session: to the X-1 and through its portal.
        world.vog = Some(crate::game::world::VogInfo {
            in_session: true,
            next_open_s: 0,
            at: 2000,
            coins: 0,
            coin_limit: 0,
        });
        tick(&mut trek, &world, &profile, 2000);
        assert_eq!(trek.kind().task, Some(TrekQuest::VogDamage));
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(trek.travel(&world, &profile, &atlas, 2000), Some(1));
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: VOG_PORTAL,
            },
        );
        assert!(tick(&mut trek, &world, &profile, 3000).jump);
        // No portal there for 25 s: given up, the others go on.
        world.portals.clear();
        let mut now = 4000;
        while now <= 4000 + VOG_PORTAL_WAIT {
            tick(&mut trek, &world, &profile, now);
            now += 1000;
        }
        assert!(trek.kind().given_up.contains(&TrekQuest::VogDamage));
        tick(&mut trek, &world, &profile, now);
        assert_eq!(trek.kind().task, Some(TrekQuest::NpcDamage));
    }

    #[test]
    fn chores_ask_for_the_list_drop_mines_and_send_retrievers() {
        let profile = profile();
        let mut world = world(3, Vec::new());
        world.trek = None;
        let mut chores = TrekChores::default();
        let mut orders = Orders::default();
        chores.tick(&world, &profile, None, 10 * H, 1000, &mut orders);
        assert!(orders.requests.ends_with(&requests::trek_missions()));
        // A list: a day's worth. The next day it's asked for again.
        world.trek = Some((
            vec![
                mission(1, Some(condition(11, C::AMMUNITION, &["3"], 30, 0)), &[]),
                mission(
                    2,
                    Some(condition(12, C::SPEND_ITEM, &["permit"], 3, 0)),
                    &[],
                ),
            ],
            2000,
        ));
        let item = MenuItem {
            available: true,
            activatable: true,
            ..MenuItem::default()
        };
        world.menu.insert("ammunition_mine_acm-01".into(), item);
        world.hero.as_mut().unwrap().motion.from = (5000, 5000);
        world.hero.as_mut().unwrap().motion.to = (5000, 5000);
        world.dispatch.list_at = Some(2000);
        world.dispatch.slots = Some((2, 4));
        let mut orders = Orders::default();
        chores.tick(&world, &profile, None, 10 * H, 3000, &mut orders);
        assert!(!orders.requests.ends_with(&requests::trek_missions()));
        assert_eq!(orders.use_items, ["ammunition_mine_acm-01"]);
        assert_eq!(orders.dispatch[0], DispatchOrder::Hire(15));
        let mut orders = Orders::default();
        chores.tick(&world, &profile, None, 34 * H, 60_000, &mut orders);
        assert!(orders.requests.ends_with(&requests::trek_missions()));
    }

    #[test]
    fn chores_spin_the_gate_missions_gate_by_priority() {
        let mut profile = profile();
        (profile.galaxy_trek_dailies.quests).insert(
            TrekQuest::DzkGates,
            crate::api::TrekQuestSetting {
                enabled: true,
                priority: 3,
            },
        );
        let list = vec![mission(
            1,
            Some(condition(11, C::FINISH_GALAXY_GATE, &["kappa"], 1, 0)),
            &[],
        )];
        let mut world = world(3, list);
        world.gg.info_at = Some(1000);
        world.gg.free = 0;
        world.gg.spin_cost = 100;
        world.hero.as_mut().unwrap().uridium = 2_000_000;
        world.gg.gates.insert("kappa".into(), GgGate::default());
        let mut chores = TrekChores::default();
        let mut orders = Orders::default();
        chores.tick(&world, &profile, None, 10 * H, 2000, &mut orders);
        assert_eq!(
            orders.gg,
            Some(GgOrder::Spin {
                gate: 7,
                amount: 100,
                multiplier: false
            })
        );
        // Under the reserve: not spun.
        world.hero.as_mut().unwrap().uridium = 1_005_000;
        let mut chores = TrekChores::default();
        let mut orders = Orders::default();
        chores.tick(&world, &profile, None, 10 * H, 2000, &mut orders);
        assert_eq!(orders.gg, None);
        // Enough uridium, but a price over the cap, or spinning off: not spun either.
        world.hero.as_mut().unwrap().uridium = 2_000_000;
        world.gg.spin_cost = 150;
        let mut orders = Orders::default();
        TrekChores::default().tick(&world, &profile, None, 10 * H, 2000, &mut orders);
        assert_eq!(orders.gg, None);
        world.gg.spin_cost = 100;
        let mut profile = profile.clone();
        profile.galaxy_trek_dailies.spin.enabled = false;
        let mut orders = Orders::default();
        TrekChores::default().tick(&world, &profile, None, 10 * H, 2000, &mut orders);
        assert_eq!(orders.gg, None);
    }

    #[test]
    fn deep_space_echoes_damage_is_handed_to_its_module() {
        let mut profile = profile();
        (profile.galaxy_trek_dailies.quests).insert(
            TrekQuest::DseDamage,
            crate::api::TrekQuestSetting {
                enabled: true,
                priority: 1,
            },
        );
        let damage = |done| TrekMission {
            done,
            ..mission(
                1,
                Some(condition(11, C::DAMAGE_NPCS, &[], 1_000_000, 0)),
                &["474"],
            )
        };
        let atlas = Default::default();
        let mut trek = GalaxyTrekDailies::new(1);
        // Elsewhere: to X-1, for the Deep Space Echoes portal.
        let away = world(3, vec![damage(false)]);
        tick(&mut trek, &away, &profile, 0);
        assert_eq!(trek.kind().task, Some(TrekQuest::DseDamage));
        assert_eq!(trek.travel(&away, &profile, &atlas, 0), Some(1));
        // On X-1: through it, by the module.
        let mut x1 = world(1, vec![damage(false)]);
        let portal = Portal {
            x: 1100,
            y: 1000,
            design: 300,
        };
        x1.portals.insert(4, portal);
        let orders = tick(&mut trek, &x1, &profile, 1000);
        assert!(orders.jump);
        assert_eq!(
            trek.status(&profile).as_deref(),
            Some("DSE: Entering Deep Space Echoes gate")
        );
        // In a level: its gate, the module's fight.
        let level = world(475, vec![damage(false)]);
        tick(&mut trek, &level, &profile, 2000);
        assert!(trek.in_gate(&level));
        assert_eq!(trek.travel(&level, &profile, &atlas, 2000), None);
        assert!(trek.status(&profile).unwrap().starts_with("DSE: L0"));
        // The mission done, back in the hall: out to X-1.
        let hall = world(dse::HALL as i32, vec![damage(true)]);
        let orders = tick(&mut trek, &hall, &profile, 3000);
        assert!(
            orders
                .expedition
                .contains(&crate::game::bot::ExpeditionOrder::Back)
        );
        assert_eq!(trek.travel(&hall, &profile, &atlas, 3000), None);
    }

    #[test]
    fn chores_leave_the_missions_given_up_and_start_again_on_a_new_connection() {
        let mut profile = profile();
        (profile.galaxy_trek_dailies.quests).insert(
            TrekQuest::DzkGates,
            crate::api::TrekQuestSetting {
                enabled: true,
                priority: 3,
            },
        );
        let list = vec![mission(
            1,
            Some(condition(11, C::FINISH_GALAXY_GATE, &["kappa"], 1, 0)),
            &[],
        )];
        let mut world = world(3, list);
        (world.gg.info_at, world.gg.free, world.gg.spin_cost) = (Some(1000), 0, 100);
        world.hero.as_mut().unwrap().uridium = 2_000_000;
        world.gg.gates.insert("kappa".into(), GgGate::default());
        // Given up by the module: not spun.
        let given_up = BTreeSet::from([TrekQuest::DzkGates]);
        let mut chores = TrekChores::default();
        let mut orders = Orders::default();
        chores.tick(&world, &profile, Some(&given_up), 10 * H, 2000, &mut orders);
        assert_eq!(orders.gg, None);
        let mut chores = TrekChores::default();
        let mut orders = Orders::default();
        chores.tick(
            &world,
            &profile,
            Some(&BTreeSet::new()),
            10 * H,
            2000,
            &mut orders,
        );
        assert!(orders.gg.is_some());
        // A new connection: the assembly's opened again.
        let mut crew = crate::game::bot::Crew::new(1);
        crew.trek.opened = true;
        crew.joined();
        assert!(!crew.trek.opened);
    }
}
