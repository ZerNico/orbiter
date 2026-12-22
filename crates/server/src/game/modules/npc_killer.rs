//! Killing NPCs: the best NPC the table says to kill (lowest priority, then weakest, then nearest),
//! locked and fired at, circled at its radius while choosing the side with fewer dangers; the ammo,
//! config and formation for it. Without a target it roams. Pure, like every module.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::LazyLock;

use super::Patrol;
use super::gate_combat::{self, GateTuning, edge_distance, flee_corner_distance};
use super::pvp;
use crate::api::{Formation, NpcFlag, NpcRow, Profile, ShipMode};
use crate::game::behaviours::avoid_npcs;
use crate::game::behaviours::safety::drag_spot;
use crate::game::bot::{Fire, Module, Orders, Select};
use crate::game::condition;
use crate::game::geometry::{dist, distance};
use crate::game::items::{LCB, LEECH, SAB};
use crate::game::pathfinder::{self, Area};
use crate::game::rng::Rng;
use crate::game::world::effect::{ENERGY_LEECH, INVINCIBILITY};
use crate::game::world::{Ms, OWNERSHIP, Ship, World, due};

/// A row's radius when it has none (560).
const DEFAULT_RADIUS: f64 = 560.0;
/// In a galaxy gate, round an NPC the table doesn't know this far.
pub const GATE_RADIUS: f64 = 600.0;
/// In a gate, another NPC must be this much nearer to be picked over the current one.
const GATE_BIAS: f64 = 40.0;
/// DarkBot's corner rule (its distances [`gate_combat::CORNER_DROP`] and the rest): an NPC down to
/// a quarter of its hull near the top-left or bottom-right corner is cornered; all left cornered,
/// the last are circled this near.
const CORNER_ATTACK_RADIUS: f64 = 595.0;
const LOW_HULL: f64 = 0.25;
/// The gate's own picker: a corner's entered this near and left this far, either held this long
/// (ms) to count; a cornered NPC goes after the others this near the hero; runners this near go
/// first, and those on the hero.
const CORNER_ENTER: f64 = 600.0;
const CORNER_EXIT: f64 = 800.0;
const CORNER_DEBOUNCE: Ms = 600;
const CORNER_ALTERNATIVE: f64 = 2000.0;
const FLEEING_RANGE: f64 = 1500.0;
const ATTACKER_RANGE: f64 = 1500.0;
const ATTACKER_BIAS: i32 = 10;
/// Another NPC than the current one is this much farther; the current one at most this share of
/// its hull and this near is this much nearer (finished); one given up is left this long (ms)
/// while there's another near.
const LOCK_BIAS: f64 = 100.0;
const FINISH_HP: f64 = 0.35;
const FINISH_RANGE: f64 = 1000.0;
const FINISH_BIAS: f64 = 2000.0;
const ABANDON_SUPPRESS: Ms = 4000;
/// Where an NPC is seen, this far (ms) ahead.
const AHEAD: Ms = 300;
/// The choice is made again this often…
const RESELECT: Ms = 500;
/// …but a first one only this long after the last.
const PICK_GAP: Ms = 1000;
/// Lock and fire at most this often, and from this near.
const ATTACK_GAP: Ms = 500;
const LOCK_RANGE: f64 = 800.0;
const FIRE_RANGE: f64 = 750.0;
/// The lasers hit this far: an NPC standing still is fought within it (its row's radius when
/// nearer) unless the row has it 1000 or more away…
const LASER_RANGE: f64 = 600.0;
const FAR_RADIUS: f64 = 1000.0;
/// …and, by a wall or a crowd, a spot round it is looked for no farther than this.
const STANDING_SEARCH_RANGE: f64 = 580.0;
/// One on the move is circled at most this far, inside the range, so it doesn't leave it at the
/// edge and the attack stop and start.
const MOVING_RANGE: f64 = 560.0;
/// An NPC that went for us counts as provoked this long (Passive).
const PROVOKED: Ms = 30_000;
/// The current target gets a bonus when locked or this near.
const BONUS_RANGE: f64 = 600.0;
/// Not hurting it for this long, the attack is stuck: fired again, and given up after this.
const STUCK: Ms = 3000;
const STUCK_GIVE_UP: Ms = 10_000;
/// How long a given up NPC is left alone.
const SHORT_BLACKLIST: Ms = 5000;
/// Not looked for a target this long: the ship was away (safety had it).
const AWAY_GAP: Ms = 2000;
const LONG_BLACKLIST: Ms = 20_000;
/// Reachable: the hero can get this near it.
const REACHABLE: f64 = 500.0;
/// Being shot, it's given up as unreachable this far inside an obstacle with over 90% hull
///, or past [`REACHABLE`] standing and regenerating.
const UNREACHABLE: f64 = 650.0;
/// A passive "Invoke" NPC is left this long.
const INVOKE_BLACKLIST: Ms = 600_000;
/// An item asked for is asked for again at most this often.
const ITEM_GAP: Ms = 2000;
/// Enough ammo to choose it.
const ENOUGH: i64 = 100;
/// The common laser ammo, dearest first: out of one, the cheaper ones are the fallbacks.
const FALLBACK_LASERS: [&str; 3] = [
    "ammunition_laser_mcb-50",
    "ammunition_laser_mcb-25",
    "ammunition_laser_lcb-10",
];
const RCB: &str = "ammunition_laser_rcb-140";
/// Nearly dead: no RSB on it.
const RSB_NEARLY_DEAD: f64 = 0.1;
/// Dragging ([`DragPhase`]): caught up with past this, towed again within this, pulled again
/// this much past the arrive distance.
const TOW_LEASH: f64 = 900.0;
const TOW_RESUME: f64 = 600.0;
const LEAVE_MARGIN: f64 = 1000.0;

/// The kinds of ammo Ammo Rules sets, by their ids' start.
const LASER_KIND: &str = "ammunition_laser_";
const ROCKET_KIND: &str = "ammunition_rocket_";
const LAUNCHER_KIND: &str = "ammunition_rocketlauncher_";
const PARTICLE_KIND: &str = "ammunition_slug_";

/// An ammo id's kind (`ammunition_rocketlauncher_` before `ammunition_rocket_`).
fn item_kind(id: &str) -> &'static str {
    [LAUNCHER_KIND, ROCKET_KIND, LASER_KIND, PARTICLE_KIND]
        .into_iter()
        .find(|kind| id.starts_with(kind))
        .unwrap_or("")
}

/// The table row for an NPC name: numbered variants share one (up to three trailing digits, the
/// rest without, become ` *`).
pub fn npc_key(name: &str) -> String {
    let name = name.trim();
    let digits = name.chars().rev().take_while(char::is_ascii_digit).count();
    let rest = &name[..name.len() - digits];
    if (1..=3).contains(&digits) && !rest.chars().any(|c| c.is_ascii_digit()) {
        format!("{} *", rest.trim_end())
    } else {
        name.to_owned()
    }
}

/// The bundled NPC table: the radius each NPC
/// is fought at by default, by its name as the game shows it.
static RADII: LazyLock<HashMap<String, u32>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/npc_radii.json")).expect("the bundled NPC radii")
});

/// The bundled radius of the NPC a row is for, its key being [`npc_key`]'s (`Name *` for the
/// numbered variants). A variant marked after its name (a gate wave's `⦓`, an `S`) takes its
/// base NPC's.
pub fn bundled_radius(key: &str) -> Option<u32> {
    let name = key.strip_suffix(" *").unwrap_or(key);
    RADII.get(name).copied().or_else(|| {
        let end = ["]=-", "}::..", ")"]
            .iter()
            .filter_map(|close| name.find(close).map(|at| at + close.len()))
            .min()?;
        (end < name.len()).then(|| RADII.get(&name[..end]).copied())?
    })
}

/// The radius a row should be seeded with: the bundled one, while the row still has the generic
/// default (a new row, or one made before the table came).
pub fn unseeded_radius(key: &str, radius: u32) -> Option<u32> {
    let bundled = bundled_radius(key)?;
    (radius == NpcRow::default().radius && radius != bundled).then_some(bundled)
}

/// How a gate's fight picks its NPC: the gate's own picker, or DarkBot's nearest, with `corner` its
/// corner rule: cornered NPCs and fleeing ones left for last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GateCombat {
    #[default]
    Gate,
    DarkBot {
        corner: bool,
    },
}

/// Dragging an NPC to a spot: it's fought until it fires at the hero (pull), then towed to the
/// spot, the ship catching up when it's left over 900 behind and towing again within 600, and
/// fought at the spot once there (within "Drag spot: arrive distance"), pulled again should it get
/// 1000 farther from the spot than that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragPhase {
    Pull,
    Tow,
    CatchUp,
    AtSpot,
}

#[derive(Debug)]
struct Drag {
    npc: i32,
    phase: DragPhase,
    /// The spot and its kind (`base`, `portal`); none on the map: fought where it is.
    spot: Option<((i32, i32), &'static str)>,
}

impl Drag {
    /// Whether to tow now (`decide`): `on_hero` it fires at the hero; `spot` asked once per NPC.
    fn decide(
        &mut self,
        npc: i32,
        hero: (i32, i32),
        at: (i32, i32),
        on_hero: bool,
        arrive: f64,
        spot: impl FnOnce() -> Option<((i32, i32), &'static str)>,
    ) -> bool {
        if npc != self.npc {
            self.npc = npc;
            self.spot = spot();
            self.phase = if self.spot.is_some() {
                DragPhase::Pull
            } else {
                DragPhase::AtSpot
            };
        }
        let Some((to, _)) = self.spot else {
            return false;
        };
        let away = distance(hero, at);
        self.phase = match self.phase {
            DragPhase::Pull if on_hero => DragPhase::Tow,
            DragPhase::Tow if distance(to, hero) <= arrive => DragPhase::AtSpot,
            DragPhase::Tow | DragPhase::CatchUp if !on_hero => DragPhase::Pull,
            DragPhase::Tow if away > TOW_LEASH => DragPhase::CatchUp,
            DragPhase::CatchUp if away <= TOW_RESUME => DragPhase::Tow,
            DragPhase::AtSpot if distance(to, at) > arrive + LEAVE_MARGIN => DragPhase::Pull,
            phase => phase,
        };
        self.phase == DragPhase::Tow
    }
}

/// A gate's NPC as its pickers see it.
struct GateNpc {
    id: i32,
    at: (f64, f64),
    ahead: (f64, f64),
    hull: f64,
    priority: i32,
    current: bool,
    /// It would be picked.
    eligible: bool,
    /// It fires at the hero, lately ([`Ship::firing_at`]).
    on_hero: bool,
    /// It runs for a corner.
    runs: bool,
    /// Its weapon's reach: 0.9 × its radius.
    reach: f64,
}

/// Being in a corner, as the gate's own picker counts it: changed once the change held a while.
#[derive(Default)]
struct Cornered {
    active: bool,
    pending: Option<(bool, Ms)>,
}

impl Cornered {
    fn update(&mut self, away: f64, now: Ms) {
        let wanted = if !self.active && away <= CORNER_ENTER {
            true
        } else if self.active && away >= CORNER_EXIT {
            false
        } else {
            self.pending = None;
            return;
        };
        match self.pending {
            Some((p, since)) if p == wanted => {
                if now >= since + CORNER_DEBOUNCE {
                    (self.active, self.pending) = (wanted, None);
                }
            }
            _ => self.pending = Some((wanted, now)),
        }
    }
}

/// A gate kind's own say over the fight (Deep Space Echoes'): each NPC's radius (its table radius,
/// the gate's 600 without one) scaled by this share (%), never past 600; RSB on any NPC whose hull
/// is at least this, unless nearly dead (below a tenth of it), none then whatever the table says;
/// with DarkBot's corner rule, the cornered NPCs cleaned up last circled this near (Eternal
/// Blacklight's).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FightTuning {
    pub radius_percent: Option<u32>,
    pub rsb_min_hull: Option<i64>,
    /// The target's radius outright, over the rest (the Eternal Blacklight (Hagel)'s).
    pub radius: Option<f64>,
    pub corner_radius: Option<u32>,
}

pub struct NpcKiller {
    patrol: Patrol,
    target: Option<i32>,
    /// When the last target was picked.
    picked_at: Option<Ms>,
    /// A target was dropped or an NPC showed up since the last look: look again at once.
    dirty: bool,
    selected_at: Option<Ms>,
    locked_at: Option<Ms>,
    fired_at: Option<Ms>,
    /// NPCs left alone until then.
    blacklist: HashMap<i32, Ms>,
    /// NPCs that went for us, when.
    provoked: HashMap<i32, Ms>,
    /// Since when the attack hurts nothing.
    stuck_since: Option<Ms>,
    /// The target was within the ignore distance since picked: only then does going beyond it
    /// drop it (it ran), not while flown back to (a lock the game kept through a repair).
    was_near: bool,
    /// When it last looked for a target: a gap (safety had the ship) and the target is flown
    /// back to afresh.
    acquired_at: Option<Ms>,
    /// Since when it's fired at the target in range without the attack ever starting.
    unanswered_since: Option<Ms>,
    /// The attack on the target ran at some point (a fleeing NPC drops it, and it isn't a
    /// refused one then).
    ran: bool,
    /// The attack stuck: fire again though the server says it's under way.
    refire: bool,
    backwards: bool,
    flipped_at: Option<Ms>,
    asked: HashMap<String, Ms>,
    rng: Rng,
    /// In a galaxy gate: every NPC is fought, whoever else fights it, picked as `combat` says.
    pub gate: bool,
    pub combat: GateCombat,
    /// The gate's own picker: who's in a corner, who was given up when.
    corners: HashMap<i32, Cornered>,
    abandoned: HashMap<i32, Ms>,
    /// DarkBot's corner rule: who's cornered, who's left fleeing; all left cornered, fighting
    /// one of them.
    cornered: HashSet<i32>,
    left_fleeing: HashSet<i32>,
    corner_attack: bool,
    /// NPCs another module says not to fight now.
    pub skip: Vec<i32>,
    drag: Drag,
    /// The map "no drag spot" was last logged for.
    no_spot_logged: Option<u32>,
    /// The Galaxy Gate's combat tuning: its corner rule, out-rangers and NEAREST order.
    pub gg: Option<GateTuning>,
    pub host: Host,
}

/// An owner's NPC row for a ship, from the profile and the table's row (`None`: not in it).
pub type RowFn = Box<dyn Fn(&Profile, &Ship, Option<&NpcRow>) -> NpcRow + Send>;

/// `row` for the NPCs of table row `key`, the table's for the rest.
pub fn row_for(key: String, row: NpcRow) -> RowFn {
    Box::new(move |_, ship, table| {
        if npc_key(&ship.name) == key {
            row.clone()
        } else {
            table.cloned().unwrap_or_default()
        }
    })
}

/// The owner's say over the fight, read in place of a profile cloned to change it: its own rows
/// (seeded or forced), the default laser, RSB on or off, a gate kind's tuning. Assigned whole, so
/// nothing an earlier owner or plan said stays.
#[derive(Default)]
pub struct Host {
    pub row: Option<RowFn>,
    pub laser: Option<String>,
    pub rsb: Option<bool>,
    pub tuning: FightTuning,
}

impl NpcKiller {
    pub fn new(seed: u64) -> Self {
        Self {
            patrol: Patrol::new(seed),
            target: None,
            picked_at: None,
            dirty: false,
            selected_at: None,
            locked_at: None,
            fired_at: None,
            blacklist: HashMap::new(),
            provoked: HashMap::new(),
            stuck_since: None,
            was_near: false,
            acquired_at: None,
            unanswered_since: None,
            ran: false,
            refire: false,
            backwards: false,
            flipped_at: None,
            asked: HashMap::new(),
            rng: Rng::new(seed),
            gate: false,
            combat: GateCombat::default(),
            corners: HashMap::new(),
            abandoned: HashMap::new(),
            cornered: HashSet::new(),
            left_fleeing: HashSet::new(),
            corner_attack: false,
            skip: Vec::new(),
            drag: Drag {
                npc: 0,
                phase: DragPhase::Pull,
                spot: None,
            },
            no_spot_logged: None,
            gg: None,
            host: Host::default(),
        }
    }
}

impl Module for NpcKiller {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let areas = pathfinder::obstacles(world, profile);
        if self.acquire(world, profile, &areas, now, false).is_some() {
            self.fight(world, profile, &areas, now, Fight::Orbit, orders);
        } else {
            orders.mode = Some(profile.configs.roam);
            self.patrol.tick(world, profile, now, orders);
        }
    }
}

/// How [`NpcKiller::fight`] moves: round the target, or not at all (Kill & Collect's box), in
/// the attack config or as it is (waiting at a box).
#[derive(Clone, Copy, PartialEq)]
pub enum Fight {
    Orbit,
    Still,
    StillAttackMode,
    /// To there (the gate's own mover), in the attack config.
    To((i32, i32)),
}

impl NpcKiller {
    /// The target this tick, chosen again now and then; with `hold`, no new one is picked (Kill &
    /// Collect's Prioritize boxes). `areas`: the obstacles now ([`pathfinder::obstacles`]), as for
    /// every fn here taking them.
    pub fn acquire(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        hold: bool,
    ) -> Option<i32> {
        let hero = world.hero.as_ref()?;
        self.blacklist.retain(|_, until| now < *until);
        // Back after a while away (a repair, a flight): the target is flown back to, not dropped
        // for being beyond the ignore distance it was near before.
        if self.acquired_at.is_some_and(|at| now > at + AWAY_GAP) {
            self.was_near = false;
        }
        self.acquired_at = Some(now);
        let here = hero.motion.at(now);
        let help = &profile.behaviours.fleet_help;
        // Fleet Help: one of our accounts near the hero that an NPC fires at.
        let mate = |id: i32| {
            help.enabled
                && world.hub.ours(id)
                && (world.ships.get(&id))
                    .is_some_and(|s| distance(here, s.motion.at(now)) <= f64::from(help.radius))
        };
        for ship in world.ships.values() {
            if ship.npc && (ship.fires_at(hero.user_id) || ship.laser_target.is_some_and(mate)) {
                self.provoked.insert(ship.user_id, now);
            }
        }
        // Gone: killed, or out of sight.
        if self
            .target
            .is_some_and(|id| !world.ships.contains_key(&id) || self.skip.contains(&id))
        {
            self.drop_target(None, now);
        }
        self.drop_if_needed(world, profile, areas, now);
        // A new NPC in sight.
        if (world.ships.values())
            .any(|s| s.npc && self.selected_at.is_some_and(|at| s.seen_at > at))
        {
            self.dirty = true;
        }
        if hold && self.target.is_none() {
            return None;
        }
        let due = match self.target {
            Some(_) => due(self.selected_at, RESELECT, now),
            None => self.dirty || due(self.picked_at, PICK_GAP, now),
        };
        if due {
            self.selected_at = Some(now);
            self.dirty = false;
            let best = self.best(world, profile, areas, now);
            // Nothing better: the current one kept, till a reason to drop it.
            if best != self.target && (best.is_some() || self.gate) {
                self.set_target(best);
                if best.is_some() {
                    self.picked_at = Some(now);
                }
            }
        }
        self.target
    }

    /// A new target, or none: nothing locked or fired at it yet, the attack not stuck.
    fn set_target(&mut self, id: Option<i32>) {
        self.target = id;
        self.stuck_since = None;
        self.was_near = false;
        self.unanswered_since = None;
        self.ran = false;
        self.refire = false;
        self.locked_at = None;
        self.fired_at = None;
    }

    /// The row it fights `ship` by: the owner's, else the table's.
    pub fn row(&self, profile: &Profile, ship: &Ship) -> NpcRow {
        match &self.host.row {
            Some(row) => row(
                profile,
                ship,
                profile.npc_killer.npcs.get(&npc_key(&ship.name)),
            ),
            None => table_row(profile, ship),
        }
    }

    /// The NPC it's after, if any.
    pub fn current(&self) -> Option<i32> {
        self.target
    }

    /// Whether it would pick `ship` now, whatever `skip` says.
    pub fn eligible(
        &self,
        world: &World,
        profile: &Profile,
        ship: &Ship,
        areas: &[Area],
        now: Ms,
    ) -> bool {
        let row = self.row(profile, ship);
        self.candidate(world, profile, &row, ship, areas, world.size(), now)
    }

    /// Left alone for now.
    pub fn blacklisted(&self, id: i32, now: Ms) -> bool {
        self.blacklist.get(&id).is_some_and(|&until| now < until)
    }

    /// Fights `id` (another module chose it), or nothing.
    pub fn aim(&mut self, id: Option<i32>) {
        if self.target != id {
            self.set_target(id);
        }
    }

    /// The target, if any: its row and radius.
    pub fn target<'w>(
        &self,
        world: &'w World,
        profile: &Profile,
    ) -> Option<(&'w Ship, NpcRow, f64)> {
        let npc = self.target.and_then(|id| world.ships.get(&id))?;
        let row = self.row(profile, npc);
        let table = table_radius(&row);
        let radius = if let Some(radius) = self.host.tuning.radius {
            radius
        } else if self.corner_attack {
            (self.gg.map(|t| t.corner_radius))
                .or(self.host.tuning.corner_radius.map(f64::from))
                .unwrap_or(CORNER_ATTACK_RADIUS)
        } else if let Some(share) = self.host.tuning.radius_percent {
            (table * f64::from(share) / 100.0).min(GATE_RADIUS)
        } else if row.radius > 0 {
            f64::from(row.radius)
        } else if self.gate {
            GATE_RADIUS
        } else {
            DEFAULT_RADIUS
        };
        Some((npc, row, radius))
    }

    /// Fights the target: ammo, lock and fire, and moving as `how` says.
    pub fn fight(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        now: Ms,
        how: Fight,
        orders: &mut Orders,
    ) {
        let (Some(hero), Some((npc, row, radius))) = (&world.hero, self.target(world, profile))
        else {
            return;
        };
        let here = hero.motion.at(now);
        let there = npc.motion.at(now);
        let away = distance(here, there);
        // Ammo, then lock and fire.
        self.ammo(world, profile, &row, npc, now, orders);
        if world.selected != Some(npc.user_id)
            && away <= LOCK_RANGE
            && due(self.locked_at, ATTACK_GAP, now)
        {
            orders.select = Some(self.select(here, npc, there));
            self.locked_at = Some(now);
        }
        if (world.attacking != Some(npc.user_id) || self.refire)
            && away <= FIRE_RANGE
            && due(self.fired_at, ATTACK_GAP, now)
        {
            orders.fire = Some(Fire {
                target: npc.user_id,
                x: there.0,
                y: there.1,
            });
            self.fired_at = Some(now);
            self.refire = false;
        }
        match how {
            Fight::Orbit if self.drag_move(world, profile, &row, npc, now, orders) => {
                orders.mode = Some(self.mode(world, profile, &row, npc, radius, now));
            }
            Fight::Orbit => {
                if row.flags.contains(&NpcFlag::NoCircle) && radius <= 750.0 {
                    self.hold(world, profile, areas, npc, radius, now, orders);
                } else {
                    self.orbit(world, profile, areas, npc, radius, now, orders);
                }
                orders.mode = Some(self.mode(world, profile, &row, npc, radius, now));
            }
            Fight::StillAttackMode => {
                orders.mode = Some(self.attack_mode(world, profile, &row, npc, radius, now));
            }
            Fight::To(at) => {
                if distance(hero.motion.to, at) > 1.0 {
                    orders.move_to = Some(at);
                }
                orders.mode = Some(self.mode(world, profile, &row, npc, radius, now));
            }
            Fight::Still => {}
        }
    }

    /// An NPC flagged Drag to spot, towed: the ship flies for the spot, still firing; whether it
    /// is.
    fn drag_move(
        &mut self,
        world: &World,
        profile: &Profile,
        row: &NpcRow,
        npc: &Ship,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(hero) = &world.hero else {
            return false;
        };
        if !row.flags.contains(&NpcFlag::DragToSpot) {
            return false;
        }
        let s = &profile.npc_killer;
        let here = hero.motion.at(now);
        let on_hero = npc.fires_at(hero.user_id);
        let logged = &mut self.no_spot_logged;
        let spot = || {
            let spot = drag_spot(world, profile, s.drag_spot, here);
            if spot.is_none() && *logged != world.map_id {
                *logged = world.map_id;
                tracing::info!(
                    "npc killer: DRAG_TO_SPOT: no {:?} spot on map {} (own base / usable portal) - fighting in place",
                    s.drag_spot,
                    world.map_id.unwrap_or(0)
                );
            }
            spot
        };
        let at = npc.motion.at(now);
        let arrive = f64::from(s.drag_arrive_distance);
        if !(self.drag).decide(npc.user_id, here, at, on_hero, arrive, spot) {
            return false;
        }
        let Some((to, _)) = self.drag.spot else {
            return false;
        };
        if distance(hero.motion.to, to) > 20.0 {
            orders.move_to = Some(to);
        }
        true
    }

    /// The candidates and their order.
    fn best(&mut self, world: &World, profile: &Profile, areas: &[Area], now: Ms) -> Option<i32> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let size = world.size();
        if self.gate {
            let npcs = self.gate_npcs(world, profile, areas, size, now);
            if let Some(t) = self.gg {
                let keep = self.keep_close(world, profile, now);
                let current = self.target;
                let locked = current.is_some() && world.selected == current;
                let attacking = locked && world.attacking == current;
                return self.gg_pick(&npcs, f(here), size, &t, keep, locked, attacking);
            }
            return match self.combat {
                GateCombat::Gate => self.gate_pick(&npcs, f(here), size, now),
                GateCombat::DarkBot { corner } => self.darkbot_pick(&npcs, f(here), size, corner),
            };
        }
        let mut best: Option<((i32, f64, f64), i32)> = None;
        for ship in (world.ships.values()).filter(|s| s.npc && !self.skip.contains(&s.user_id)) {
            let row = self.row(profile, ship);
            let current = Some(ship.user_id) == self.target;
            let shooting = current && world.attacking == Some(ship.user_id);
            if !shooting && !self.candidate(world, profile, &row, ship, areas, size, now) {
                continue;
            }
            let away = distance(here, ship.motion.at(now));
            let hp = ship.hull_share();
            let locked =
                world.attacking == Some(ship.user_id) || world.selected == Some(ship.user_id);
            let bonus = if current && (locked || away < BONUS_RANGE) {
                20 - (hp * 10.0) as i32
            } else {
                0
            };
            let key = (row.priority - bonus, hp, away);
            let better = best.as_ref().is_none_or(|(k, _)| {
                (key.0, key.1, key.2)
                    .partial_cmp(&(k.0, k.1, k.2))
                    .is_some_and(|o| o.is_lt())
            });
            if better {
                best = Some((key, ship.user_id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// A gate's NPCs: all but those skipped, whether they'd be picked (the one shot at is).
    fn gate_npcs(
        &self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        size: (i32, i32),
        now: Ms,
    ) -> Vec<GateNpc> {
        let hero = world.hero_id();
        (world.ships.values())
            .filter(|s| s.npc && !self.skip.contains(&s.user_id))
            .map(|ship| {
                let row = self.row(profile, ship);
                let current = Some(ship.user_id) == self.target;
                let shooting = current && world.attacking == Some(ship.user_id);
                let at = f(ship.motion.at(now));
                let to = f(ship.motion.to);
                let corner = |p| flee_corner_distance(p, f(size));
                let runs = ship.motion.moving(now)
                    && corner(to) < corner(at)
                    && corner(to) <= gate_combat::CORNER_DROP;
                GateNpc {
                    id: ship.user_id,
                    at,
                    ahead: f(ship.motion.at(now + AHEAD)),
                    hull: ship.hull_share(),
                    priority: row.priority,
                    current,
                    eligible: shooting
                        || self.candidate(world, profile, &row, ship, areas, size, now),
                    on_hero: hero.is_some_and(|h| ship.firing_at(h, now)),
                    runs,
                    reach: reach(&row),
                }
            })
            .collect()
    }

    /// The gate's own pick: by priority, a runner or an attacker near first and a cornered NPC
    /// after another near; then the nearest where it's heading, the current one kept unless
    /// another's 100 nearer, and finished when low and near. One given up is left a while for
    /// another near.
    fn gate_pick(
        &mut self,
        npcs: &[GateNpc],
        here: (f64, f64),
        size: (i32, i32),
        now: Ms,
    ) -> Option<i32> {
        self.corner_attack = false;
        let seen: HashSet<i32> = npcs.iter().map(|n| n.id).collect();
        self.corners.retain(|id, _| seen.contains(id));
        self.abandoned.retain(|id, _| seen.contains(id));
        for n in npcs {
            let away = flee_corner_distance(n.at, f(size));
            self.corners.entry(n.id).or_default().update(away, now);
        }
        let cornered = |n: &GateNpc| self.corners.get(&n.id).is_some_and(|c| c.active);
        let away = |n: &GateNpc| dist(here, n.at);
        // Given up a moment ago, with another near.
        let held_back = |n: &GateNpc| {
            !n.current
                && !due(self.abandoned.get(&n.id).copied(), ABANDON_SUPPRESS, now)
                && (npcs.iter())
                    .any(|o| o.id != n.id && o.eligible && away(o) <= CORNER_ALTERNATIVE)
        };
        let free = npcs.iter().any(|n| n.eligible && !held_back(n));
        let pickable = |n: &GateNpc| n.eligible && !(free && held_back(n));
        let rank = |n: &GateNpc| {
            let mut rank = n.priority;
            if n.runs && away(n) <= FLEEING_RANGE {
                rank -= 10;
            }
            if n.on_hero && away(n) <= ATTACKER_RANGE {
                rank -= ATTACKER_BIAS;
            }
            let finishing = n.current && n.hull <= FINISH_HP;
            let other = || {
                npcs.iter().any(|o| {
                    o.id != n.id
                        && pickable(o)
                        && (!cornered(o) || o.on_hero)
                        && away(o) <= CORNER_ALTERNATIVE
                })
            };
            if n.priority >= 0 && cornered(n) && !finishing && other() {
                rank += 10;
            }
            rank
        };
        let score = |n: &GateNpc| {
            let ahead = dist(here, n.ahead);
            if !n.current {
                ahead + LOCK_BIAS
            } else if n.hull > 0.0 && n.hull <= FINISH_HP && away(n) <= FINISH_RANGE {
                ahead - FINISH_BIAS
            } else {
                ahead
            }
        };
        let pick = (npcs.iter().filter(|n| pickable(n)))
            .map(|n| ((rank(n), score(n)), n.id))
            .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, id)| id);
        if let Some(current) = npcs.iter().find(|n| n.current && n.eligible)
            && pick != Some(current.id)
        {
            self.abandoned.insert(current.id, now);
        }
        pick
    }

    /// DarkBot's pick: the nearest by priority, the current one kept unless another's 40 nearer;
    /// with the corner rule, cornered and fleeing NPCs after the others.
    fn darkbot_pick(
        &mut self,
        npcs: &[GateNpc],
        here: (f64, f64),
        size: (i32, i32),
        corner: bool,
    ) -> Option<i32> {
        let nearest = |npcs: &mut dyn Iterator<Item = &GateNpc>| {
            npcs.filter(|n| n.eligible)
                .map(|n| {
                    let bias = if n.current { 0.0 } else { GATE_BIAS };
                    ((n.priority, dist(here, n.at) + bias), n.id)
                })
                .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
                .map(|(_, id)| id)
        };
        if !corner {
            self.cornered.clear();
            self.left_fleeing.clear();
            self.corner_attack = false;
            return nearest(&mut npcs.iter());
        }
        self.corner_rule(npcs, here, f(size), |_| true);
        let left = |n: &GateNpc| self.cornered.contains(&n.id) || self.left_fleeing.contains(&n.id);
        if npcs.iter().any(|n| n.eligible && !left(n)) {
            self.corner_attack = false;
            return nearest(&mut npcs.iter().filter(|n| !left(n)));
        }
        // All left: the cornered ones after all.
        let pick = nearest(&mut npcs.iter());
        self.corner_attack = pick.is_some_and(|id| self.cornered.contains(&id));
        pick
    }

    /// Who's cornered: low, near a corner, not on the hero unless running; and who's left fleeing:
    /// low runners `may_leave` lets go (the Galaxy Gate's: not out-rangers), while another NPC
    /// fights near.
    fn corner_rule(
        &mut self,
        npcs: &[GateNpc],
        here: (f64, f64),
        size: (f64, f64),
        may_leave: impl Fn(&GateNpc) -> bool,
    ) {
        let seen: HashSet<i32> = npcs.iter().map(|n| n.id).collect();
        for n in npcs {
            let away = flee_corner_distance(n.at, size);
            if self.cornered.contains(&n.id) {
                if away > gate_combat::CORNER_RELEASE {
                    self.cornered.remove(&n.id);
                }
            } else if away <= gate_combat::CORNER_DROP
                && n.hull <= LOW_HULL
                && (!n.on_hero || n.runs)
            {
                self.cornered.insert(n.id);
            }
        }
        self.cornered.retain(|id| seen.contains(id));
        let cornered = &self.cornered;
        self.left_fleeing
            .retain(|id| seen.contains(id) && !cornered.contains(id));
        for n in npcs.iter().filter(|n| n.hull > LOW_HULL) {
            self.left_fleeing.remove(&n.id);
        }
        let runner = |n: &GateNpc| n.hull <= LOW_HULL && n.runs;
        let fighters: Vec<&GateNpc> = (npcs.iter())
            .filter(|n| {
                n.eligible
                    && !self.cornered.contains(&n.id)
                    && !self.left_fleeing.contains(&n.id)
                    && !runner(n)
            })
            .collect();
        if fighters.is_empty() {
            self.left_fleeing.clear();
            return;
        }
        if !(fighters.iter()).any(|n| dist(here, n.at) <= gate_combat::LEAVE_FLEEING_RANGE) {
            return;
        }
        for n in npcs {
            if !self.cornered.contains(&n.id) && runner(n) && may_leave(n) {
                self.left_fleeing.insert(n.id);
            }
        }
    }

    /// The locked target this near is kept whoever's nearer, while no NPC of another kind has the
    /// ship in range; one already wounded this near is kept anyway, so the fire stays on one NPC
    /// till it flees or dies instead of spreading over a swarm.
    fn keep_close(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        let (Some(hero), Some(id)) = (&world.hero, self.target) else {
            return false;
        };
        let Some(npc) = world.ships.get(&id).filter(|_| world.selected == Some(id)) else {
            return false;
        };
        let here = hero.motion.at(now);
        let away = distance(here, npc.motion.at(now));
        if npc.hull_share() <= gate_combat::COMMITTED_HULL && away <= gate_combat::COMMITTED_RANGE {
            return true;
        }
        away <= gate_combat::KEEP_CLOSE
            && !world.ships.values().any(|s| {
                let row = self.row(profile, s);
                s.npc
                    && s.user_id != id
                    && s.name != npc.name
                    && !row.flags.contains(&NpcFlag::Passive)
                    && distance(here, s.motion.at(now)) <= reach(&row)
            })
    }

    /// The Galaxy Gate's pick: NEAREST by priority, those past 3000 after, the current one kept
    /// unless another's 40 nearer (100,000 when close); with the corner rule, cornered and fleeing
    /// NPCs left for last, a fleeing out-ranger finished first, and the cleanup by `gg_closest`.
    #[allow(clippy::too_many_arguments)]
    fn gg_pick(
        &mut self,
        npcs: &[GateNpc],
        here: (f64, f64),
        size: (i32, i32),
        t: &GateTuning,
        keep: bool,
        locked: bool,
        attacking: bool,
    ) -> Option<i32> {
        let bias = if keep {
            gate_combat::KEEP_CLOSE_BIAS
        } else {
            gate_combat::TARGET_BIAS
        };
        if !t.corner {
            self.cornered.clear();
            self.left_fleeing.clear();
            self.corner_attack = false;
            return gg_nearest(npcs.iter(), here, attacking, bias, false);
        }
        let s = f(size);
        self.corner_rule(npcs, here, s, |n| n.reach <= gate_combat::OUTRANGER_REACH);
        let outranger = |n: &GateNpc| n.reach > gate_combat::OUTRANGER_REACH;
        let chase = (npcs.iter())
            .find(|n| {
                n.current
                    && outranger(n)
                    && n.hull <= LOW_HULL
                    && n.runs
                    && flee_corner_distance(n.at, s) > 300.0
                    && dist(here, n.at) <= gate_combat::OUTRANGER_CHASE
            })
            .map(|n| n.id);
        let left = |n: &GateNpc| {
            (self.cornered.contains(&n.id) || self.left_fleeing.contains(&n.id))
                && Some(n.id) != chase
        };
        let free = npcs
            .iter()
            .any(|n| !left(n) && (n.eligible || (n.current && attacking)));
        if !free {
            let pick = gg_closest(npcs, here, locked, attacking);
            self.corner_attack = pick.is_some_and(|id| self.cornered.contains(&id));
            return pick;
        }
        // The current one is dropped once cornered (not chased) or left fleeing.
        let keep_current = npcs.iter().any(|n| n.current && !left(n));
        let free: Vec<&GateNpc> = npcs.iter().filter(|n| !left(n)).collect();
        self.corner_attack = false;
        gg_nearest(
            free.into_iter(),
            here,
            keep_current && attacking,
            bias,
            chase.is_some(),
        )
    }

    /// Cleaning up the corners: the cornered NPC fought.
    pub fn corner_attack(&self) -> bool {
        self.corner_attack
    }

    /// The cornered NPCs' places.
    pub fn cornered(&self, world: &World, now: Ms) -> Vec<(f64, f64)> {
        (self.cornered.iter())
            .filter_map(|id| world.ships.get(id))
            .map(|s| f(s.motion.at(now)))
            .collect()
    }

    /// Whether `ship` may be picked.
    #[allow(clippy::too_many_arguments)]
    fn candidate(
        &self,
        world: &World,
        profile: &Profile,
        row: &NpcRow,
        ship: &Ship,
        areas: &[Area],
        size: (i32, i32),
        now: Ms,
    ) -> bool {
        let flags = &row.flags;
        let at = ship.motion.at(now);
        let provoked = || !due(self.provoked.get(&ship.user_id).copied(), PROVOKED, now);
        if self.gate {
            return !self.blacklist.contains_key(&ship.user_id)
                && !ship.name.contains("Rabbit")
                && pathfinder::closest_distance(areas, at, size) < REACHABLE
                && (!flags.contains(&NpcFlag::Passive) || row.kill || provoked());
        }
        let in_zone = |zones: &std::collections::BTreeMap<u32, crate::api::ZoneGrid>| {
            world
                .map_id
                .and_then(|m| zones.get(&m))
                .is_some_and(|z| z.contains(at, size))
        };
        let preferred_ok = !profile.roaming.only_kill_preferred
            || world
                .map_id
                .and_then(|m| profile.preferred.get(&m))
                .is_none_or(|z| z.is_empty())
            || in_zone(&profile.preferred);
        let attacked_by_other = attacked_by_other(world, profile, ship, now);
        let ish = world.has_modifier(ship.user_id, INVINCIBILITY);
        !self.blacklist.contains_key(&ship.user_id)
            && !ish
            && !ship.name.contains("Rabbit")
            && row.kill
            && !avoid_npcs::avoids(profile, &ship.name)
            && !avoid_npcs::near_avoided(world, profile, at)
            && (!flags.contains(&NpcFlag::LeechOnly) || leech(world, now))
            && (flags.contains(&NpcFlag::IgnoreOwnership) || free(world, profile, ship, now))
            && preferred_ok
            && !in_zone(&profile.avoided)
            && pathfinder::closest_distance(areas, at, size) < REACHABLE
            && (flags.contains(&NpcFlag::IgnoreAttacked) || !attacked_by_other)
            && (!flags.contains(&NpcFlag::AttackSecond) || attacked_by_other)
            && (!flags.contains(&NpcFlag::Passive) || invoke(ship) || provoked())
    }

    /// The reasons to give the current target up.
    fn drop_if_needed(&mut self, world: &World, profile: &Profile, areas: &[Area], now: Ms) {
        let (Some(id), Some(hero)) = (self.target, &world.hero) else {
            return;
        };
        let Some(ship) = world.ships.get(&id) else {
            return;
        };
        let row = self.row(profile, ship);
        let away = distance(hero.motion.at(now), ship.motion.at(now));
        let limit = f64::from(profile.npc_killer.ignore_npc_distance);
        let locked = world.attacking == Some(id);
        self.was_near |= away <= limit;
        if !self.gate && limit > 0.0 && self.was_near && world.selected == Some(id) && away > limit
        {
            return self.leave(
                ship,
                "beyond the ignore distance",
                Some(SHORT_BLACKLIST),
                now,
            );
        }
        if !self.gate
            && !row.flags.contains(&NpcFlag::IgnoreOwnership)
            && !free(world, profile, ship, now)
        {
            return self.leave(ship, "another player's", Some(SHORT_BLACKLIST), now);
        }
        if !self.gate
            && !row.flags.contains(&NpcFlag::IgnoreAttacked)
            && !row.flags.contains(&NpcFlag::AttackSecond)
            && attacked_by_other(world, profile, ship, now)
        {
            return self.leave(ship, "another player shoots it", Some(LONG_BLACKLIST), now);
        }
        if !self.gate {
            let passive = row.flags.contains(&NpcFlag::Passive);
            if passive && invoke(ship) {
                return self.drop_target(Some(INVOKE_BLACKLIST), now);
            }
            // Not yet shot: a passive one that didn't go for us, Leech only with no leech on.
            let provoked = !due(self.provoked.get(&id).copied(), PROVOKED, now);
            if !locked
                && ((passive && !provoked)
                    || (row.flags.contains(&NpcFlag::LeechOnly) && !leech(world, now)))
            {
                return self.drop_target(None, now);
            }
        }
        // Shooting but hurting nothing: fire again, give up after a while.
        let out_of_range = now < world.out_of_range_until;
        // Hurt once, a new confirm of the attack doesn't count.
        let bugged = locked
            && !out_of_range
            && due(ship.hurt_at, STUCK, now)
            && (ship.hurt_at.is_some() || world.fired_at.is_some_and(|at| now >= at + STUCK));
        if bugged {
            let since = *self.stuck_since.get_or_insert(now);
            if now >= since + STUCK_GIVE_UP {
                return self.leave(ship, "hurting it stopped", Some(LONG_BLACKLIST), now);
            }
            // RE-LOCK: fire again.
            if !self.refire {
                self.refire = true;
                self.fired_at = None;
            }
        } else if locked || ship.hull_share() < 1.0 || out_of_range {
            self.stuck_since = None;
        }
        // Fired at in range, the attack never starting (the hero in a peace area, no laser
        // fitted): given up after a while, as a stuck one. Not in a gate, its NPCs all to kill.
        self.ran |= locked;
        if locked || self.gate || self.ran {
            self.unanswered_since = None;
        } else if self.fired_at.is_some() && away <= FIRE_RANGE {
            let since = *self.unanswered_since.get_or_insert(now);
            if now >= since + STUCK_GIVE_UP {
                let selected_out = (world.menu.iter())
                    .find(|(id, i)| id.starts_with("ammunition_laser_") && i.selected)
                    .is_some_and(|(_, i)| i.count == 0);
                let why = if world.no_lasers_at.is_some_and(|at| at >= since) {
                    "the server says no laser is on board: check the lasers in the active config"
                } else if selected_out {
                    "out of the laser ammo selected, and no cheaper one to fall back on"
                } else {
                    "in a peace area, or no laser fitted?"
                };
                tracing::info!(
                    "npc killer: the attack on {} never started ({why}), leaving it alone",
                    ship.name.trim()
                );
                return self.drop_target(Some(LONG_BLACKLIST), now);
            }
        }
        // Inside an obstacle, out of reach, even while shot.
        if !self.gate {
            let inside = pathfinder::closest_distance(areas, ship.motion.at(now), world.size());
            let regenerating = pvp::regenerating(ship, now);
            if (inside > UNREACHABLE && ship.hull_share() > 0.9)
                || (inside > REACHABLE && !ship.motion.moving(now) && regenerating)
            {
                self.leave(ship, "out of reach", Some(SHORT_BLACKLIST), now);
            }
        }
    }

    /// The target let go for `why`, said when it was wounded (the one a fleeing NPC's chase ends
    /// on).
    fn leave(&mut self, ship: &Ship, why: &str, blacklist: Option<Ms>, now: Ms) {
        if ship.hull_share() < 1.0 {
            tracing::info!("npc killer: left the wounded {} ({why})", ship.name.trim());
        }
        self.drop_target(blacklist, now);
    }

    /// The target let go: the next one looked for at once, the drag begun again.
    fn drop_target(&mut self, blacklist: Option<Ms>, now: Ms) {
        if let (Some(id), Some(time)) = (self.target, blacklist) {
            self.blacklist.insert(id, now + time);
        }
        self.set_target(None);
        self.dirty = true;
        self.drag.npc = 0;
    }

    /// The lock as the client clicks `npc`, a little off.
    fn select(&mut self, here: (i32, i32), npc: &Ship, at: (i32, i32)) -> Select {
        let mut jitter = || (self.rng.unit() * 31.0) as i32 - 15;
        let off = (jitter(), jitter());
        Select::click(here, npc.user_id, at, off)
    }

    /// The ammo for it (lasers, rockets and launcher by its row or the defaults).
    fn ammo(
        &mut self,
        world: &World,
        profile: &Profile,
        row: &NpcRow,
        npc: &Ship,
        now: Ms,
        orders: &mut Orders,
    ) {
        let settings = &profile.npc_killer;
        let count = |id: &str| world.menu.get(id).map_or(0, |i| i.count);
        let flags = &row.flags;
        let ready = |id: &str, min: i64| {
            world
                .menu
                .get(id)
                .is_some_and(|i| i.usable() && i.count >= min.max(1))
        };
        let rsb = match self.host.tuning.rsb_min_hull {
            Some(_) if npc.hull_share() < RSB_NEARLY_DEAD => false,
            Some(min) => {
                npc.hull.is_some_and(|(_, max)| max >= min) || flags.contains(&NpcFlag::UseRsb)
            }
            None => flags.contains(&NpcFlag::UseRsb),
        };
        let rsb_on = self.host.rsb.unwrap_or(settings.rsb.enabled);
        let default_laser = (self.host.laser.as_ref()).unwrap_or(&settings.default_laser);
        let laser = if rsb_on && rsb && ready(&settings.rsb.ammo, i64::from(settings.rsb.min_count))
        {
            settings.rsb.ammo.clone()
        } else if rsb_on
            && flags.contains(&NpcFlag::UseRcb)
            && ready(RCB, i64::from(settings.rsb.min_count))
        {
            RCB.to_owned()
        } else if !flags.contains(&NpcFlag::NoSab)
            && count(SAB) >= ENOUGH
            && self.sab(world, profile, npc, now)
        {
            SAB.to_owned()
        } else if let Some(laser) = (row.laser.clone())
            .filter(|l| count(l) >= ENOUGH && !(l == SAB && flags.contains(&NpcFlag::NoSab)))
        {
            laser
        } else if default_laser == SAB && flags.contains(&NpcFlag::NoSab) {
            LCB.to_owned()
        } else {
            default_laser.clone()
        };
        // Out of it: a cheaper common one there's enough of, never a dearer one (those cost
        // uridium). None: it stays, and the attack waits for more.
        let laser = if count(&laser) >= ENOUGH || ready(&laser, 1) {
            laser
        } else {
            // The list goes dearest first; one not in it (UCB-100, say) is dearer than all.
            let cheaper = (FALLBACK_LASERS.iter())
                .position(|l| *l == laser)
                .map_or(0, |at| at + 1);
            FALLBACK_LASERS[cheaper..]
                .iter()
                .find(|l| count(l) >= ENOUGH)
                .map_or(laser, |l| (*l).to_owned())
        };
        let rocket = row
            .rocket
            .clone()
            .unwrap_or_else(|| settings.default_rocket.clone());
        let launcher = row
            .launcher
            .clone()
            .unwrap_or_else(|| settings.default_launcher.clone());
        let particle = row.particle.clone().or_else(|| settings.particle.clone());
        // Ammo Rules over all that, kind by kind.
        let rules = &profile.behaviours.ammo_rules;
        let rule = |kind: &str| -> Option<String> {
            if !rules.enabled {
                return None;
            }
            let near = (world.hero.as_ref()).is_some_and(|h| {
                rules.max_target_distance == 0
                    || distance(h.motion.at(now), npc.motion.at(now))
                        <= f64::from(rules.max_target_distance)
            });
            let min = if kind == LASER_KIND {
                i64::from(rules.min_laser_ammo)
            } else {
                1
            };
            (rules.rules.iter())
                .filter(|r| r.enabled && near)
                .filter(|r| condition::holds(&r.condition, world, Some(npc), now))
                .find_map(|r| {
                    (r.items.iter())
                        .filter(|id| item_kind(id) == kind)
                        .find(|id| {
                            world
                                .menu
                                .get(*id)
                                .is_some_and(|i| i.available && i.count >= min)
                        })
                })
                .cloned()
        };
        let laser = rule(LASER_KIND).unwrap_or(laser);
        let rocket = rule(ROCKET_KIND).unwrap_or(rocket);
        let launcher = rule(LAUNCHER_KIND).unwrap_or(launcher);
        let particle = rule(PARTICLE_KIND).or(particle);
        for item in [Some(laser), Some(rocket), Some(launcher), particle]
            .into_iter()
            .flatten()
        {
            let Some(menu) = world.menu.get(&item) else {
                continue;
            };
            if menu.selected || !menu.available {
                continue;
            }
            if !due(self.asked.get(&item).copied(), ITEM_GAP, now) {
                continue;
            }
            self.asked.insert(item.clone(), now);
            orders.use_items.push(item);
        }
    }

    /// SAB on `npc` now.
    fn sab(&self, world: &World, profile: &Profile, npc: &Ship, now: Ms) -> bool {
        let sab = &profile.npc_killer.sab;
        let Some(hero) = &world.hero else {
            return false;
        };
        if !sab.enabled || !condition::holds(&sab.condition, world, Some(npc), now) {
            return false;
        }
        let Some((shield, shield_max)) = npc.shield else {
            return false;
        };
        if hero.shield_share() * 100.0 > f64::from(sab.hero_shield_at_most_percent) {
            return false;
        }
        let percent = if shield_max > 0 {
            f64::from(shield) / f64::from(shield_max) * 100.0
        } else {
            0.0
        };
        if sab.npc_shield_percent > 0 && percent <= f64::from(sab.npc_shield_percent) {
            return false;
        }
        i64::from(shield) > i64::from(sab.npc_shield_points)
    }

    /// The ship config and formation.
    fn mode(
        &self,
        world: &World,
        profile: &Profile,
        row: &NpcRow,
        npc: &Ship,
        radius: f64,
        now: Ms,
    ) -> ShipMode {
        let Some(hero) = &world.hero else {
            return profile.configs.roam;
        };
        let away = distance(hero.motion.at(now), npc.motion.at(now));
        let speed = f64::from(hero.speed.max(0));
        if profile.npc_killer.run_config_while_orbiting
            && npc.hull_share() < LOW_HULL
            && away > 2.0 * radius
        {
            return profile.configs.run;
        }
        if away > 3.0 * radius && flight_ms(away, radius, speed) > 5000.0 {
            return profile.configs.roam;
        }
        self.attack_mode(world, profile, row, npc, radius, now)
    }

    /// The attack config and formation, the roam formation still far off.
    fn attack_mode(
        &self,
        world: &World,
        profile: &Profile,
        row: &NpcRow,
        npc: &Ship,
        radius: f64,
        now: Ms,
    ) -> ShipMode {
        let Some(hero) = &world.hero else {
            return profile.configs.roam;
        };
        let away = distance(hero.motion.at(now), npc.motion.at(now));
        let speed = f64::from(hero.speed.max(0));
        approach_mode(
            attack_mode(profile.configs.offensive, row),
            profile.configs.roam,
            world.formation.as_deref(),
            (away, radius, speed),
        )
    }

    /// The radius it circles at: within laser range for one standing still (see
    /// [`fight_radius`]), a little inside it for one on the move, so it doesn't leave the range
    /// at the edge and the attack stop.
    fn effective_radius(
        &self,
        world: &World,
        profile: &Profile,
        npc: &Ship,
        radius: f64,
        now: Ms,
    ) -> f64 {
        let moving = npc.motion.moving(now);
        let radius = fight_radius(moving, radius);
        if radius > 650.0 {
            return radius;
        }
        let row = self.row(profile, npc);
        let low = npc.hull_share() < LOW_HULL;
        let mut r = radius;
        if low && row.flags.contains(&NpcFlag::AggressiveFollow) {
            let tighten = f64::from(profile.npc_killer.aggressive_follow_tighten_percent.min(50));
            r *= 1.0 - tighten / 100.0;
        }
        let attacking = world.attacking == Some(npc.user_id);
        if !attacking || now < world.out_of_range_until {
            r.min(550.0)
        } else if !moving {
            r.min(LASER_RANGE)
        } else {
            r.min(MOVING_RANGE)
        }
    }

    /// Circling it: a step round it at the radius, on the side with fewer dangers.
    #[allow(clippy::too_many_arguments)]
    fn orbit(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        npc: &Ship,
        radius: f64,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let r = self.effective_radius(world, profile, npc, radius, now);
        let size = world.size();
        let here = f(hero.motion.at(now));
        let n = f(npc.motion.at(now + 250));
        let angle = (here.1 - n.1).atan2(here.0 - n.0);
        let away = dist(here, n);
        let mut big_r = r + (r - away).clamp(-r / 2.0, r / 2.0);
        let on = |a: f64, rr: f64| (n.0 + rr * a.cos(), n.1 + rr * a.sin());
        let npc_speed = f64::from(npc.motion.speed().min(200.0) as i32);
        let reach =
            f64::from(hero.speed) * 0.625 + npc_speed * 0.625 - dist(here, on(angle, big_r));
        let step = (reach.max(0.0) / big_r).clamp(0.03, 0.52);
        let threat = Threats::new(world, |s| self.row(profile, s), npc, now);
        let score = |p: (f64, f64)| threat.small(p, areas, size);
        let max_iter = profile.npc_killer.max_orbit_iterations.clamp(1, 20) as i32;
        let (mut fwd, mut back, mut i) = (0.0, 0.0, 1);
        loop {
            fwd += score(on(angle + step * f64::from(i), big_r));
            back += score(on(angle - step * f64::from(i), big_r));
            if (fwd < 0.0) != (back < 0.0) || (fwd - back).abs() > 300.0 {
                break;
            }
            i += 1;
            if i > max_iter {
                break;
            }
        }
        let can_flip = due(self.flipped_at, 500, now);
        if i <= max_iter && (back > fwd) != self.backwards && can_flip {
            self.backwards = !self.backwards;
            self.flipped_at = Some(now);
        }
        big_r *= 1.0 + step * step / 24.0;
        let a = if self.backwards {
            angle - step
        } else {
            angle + step
        };
        let mut p = on(a, big_r);
        let big = |p: (f64, f64)| threat.full(p, areas, size);
        let near_edge = |p: (f64, f64)| {
            p.0 < 300.0
                || p.1 < 300.0
                || p.0 > f64::from(size.0) - 300.0
                || p.1 > f64::from(size.1) - 300.0
        };
        if near_edge(p) || big(p) < -200.0 || !open(areas, p, size) {
            // By a wall or a crowd: a spot further out, but round one standing still not past
            // the laser range (its shots missed from there).
            let cap = if !npc.motion.moving(now) && r <= LASER_RANGE {
                STANDING_SEARCH_RANGE
            } else {
                f64::MAX
            };
            let mut rings = [big_r, big_r + 150.0, big_r + 300.0]
                .map(|ring| ring.min(cap))
                .to_vec();
            rings.dedup();
            let mut best: Option<(f64, (f64, f64), f64)> = None;
            for ring in rings {
                for k in 1..=12 {
                    for side in [1.0, -1.0] {
                        let b = a + side * 0.26 * f64::from(k);
                        let q = on(b, ring);
                        let q = (
                            q.0.clamp(300.0, f64::from(size.0) - 300.0),
                            q.1.clamp(300.0, f64::from(size.1) - 300.0),
                        );
                        if !open(areas, q, size) {
                            continue;
                        }
                        // In firing range first (by an NPC at the map's edge most are not).
                        let s = big(q)
                            - if dist(q, n) <= FIRE_RANGE - 150.0 {
                                0.0
                            } else {
                                1e6
                            };
                        if best.is_none_or(|(bs, _, _)| s > bs) {
                            best = Some((s, q, b - a));
                        }
                    }
                }
            }
            if let Some((_, q, diff)) = best {
                p = q;
                if diff.abs() > 0.5 && can_flip {
                    self.backwards = diff < 0.0;
                    self.flipped_at = Some(now);
                }
            }
        }
        orders.move_to = Some((p.0.round() as i32, p.1.round() as i32));
    }

    /// Keeping at range without circling (the No circle flag): within laser range round one
    /// standing still, a little inside it round one on the move (see [`fight_radius`]).
    #[allow(clippy::too_many_arguments)]
    fn hold(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        npc: &Ship,
        r: f64,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let moving = npc.motion.moving(now);
        let mut r = fight_radius(moving, r);
        if moving && r <= 650.0 {
            r = r.min(MOVING_RANGE);
        }
        let size = world.size();
        let here = f(hero.motion.at(now));
        let n = f(npc.motion.at(now + 250));
        let away = dist(here, n);
        let threat = Threats::new(world, |s| self.row(profile, s), npc, now);
        if (0.85 * r..=r).contains(&away) && !threat.near(here, 0.8 * r) {
            return;
        }
        let angle = (here.1 - n.1).atan2(here.0 - n.0);
        let best = (0..8)
            .map(|i| {
                let b = angle + f64::from(i) * PI / 4.0;
                let q = (n.0 + 0.925 * r * b.cos(), n.1 + 0.925 * r * b.sin());
                let bonus = if i == 0 { 200.0 } else { 0.0 };
                (threat.full(q, areas, size) + bonus, q)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, q)) = best {
            let q = (
                q.0.clamp(200.0, f64::from(size.0) - 200.0),
                q.1.clamp(200.0, f64::from(size.1) - 200.0),
            );
            orders.move_to = Some((q.0.round() as i32, q.1.round() as i32));
        }
    }
}

/// The NPCs that make a spot dangerous: those not passive (or passive, not killed and firing at
/// anyone), other than the target, each with its radius.
struct Threats {
    npcs: Vec<((f64, f64), f64)>,
}

impl Threats {
    fn new(world: &World, row: impl Fn(&Ship) -> NpcRow, target: &Ship, now: Ms) -> Self {
        let npcs = (world.ships.values())
            .filter(|s| s.npc && s.user_id != target.user_id)
            .filter(|s| {
                let row = row(s);
                !row.flags.contains(&NpcFlag::Passive) || (s.laser_target.is_some() && !row.kill)
            })
            .map(|s| (f(s.motion.at(now)), table_radius(&row(s))))
            .collect();
        Self { npcs }
    }

    fn near(&self, p: (f64, f64), within: f64) -> bool {
        self.npcs.iter().any(|&(at, _)| dist(at, p) < within)
    }

    fn npc_cost(&self, p: (f64, f64)) -> f64 {
        (self.npcs.iter())
            .map(|&(at, rad)| (1.5 * rad - dist(at, p)).max(0.0))
            .sum()
    }

    /// The quick score for choosing a side.
    fn small(&self, p: (f64, f64), areas: &[Area], size: (i32, i32)) -> f64 {
        let edge = edge_distance(p, f(size));
        let mut s = if edge < 300.0 {
            -2000.0
        } else if edge < 2000.0 {
            -400.0
        } else {
            0.0
        };
        if !open(areas, p, size) {
            s -= 1000.0;
        }
        s - self.npc_cost(p)
    }

    /// The full score of a spot.
    fn full(&self, p: (f64, f64), areas: &[Area], size: (i32, i32)) -> f64 {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        if p.0 < 0.0 || p.1 < 0.0 || p.0 > w || p.1 > h {
            return -10_000.0;
        }
        let mut s = 0.0;
        for d in [p.0, p.1, w - p.0, h - p.1] {
            if d < 300.0 {
                s -= 10.0 * (300.0 - d);
            }
            if d < 2000.0 {
                s -= 1.5 * (2000.0 - d);
            }
        }
        if !open(areas, p, size) {
            s -= 5000.0;
        }
        s - self.npc_cost(p)
    }
}

/// The attack config and formation for an NPC: the offensive one; with its own formation or
/// Opposite config, that formation (none: left as it is) and the config, the other one with
/// Opposite config.
fn attack_mode(offensive: ShipMode, row: &NpcRow) -> ShipMode {
    let opposite = row.flags.contains(&NpcFlag::OppositeConfig);
    if row.formation.is_none() && !opposite {
        return offensive;
    }
    ShipMode {
        config: if opposite {
            3 - offensive.config
        } else {
            offensive.config
        },
        formation: row.formation,
    }
}

/// How long (ms) the flight to `r` from it takes.
fn flight_ms(away: f64, r: f64, speed: f64) -> f64 {
    if away <= r {
        0.0
    } else if speed > 0.0 {
        (away - r) / speed * 1000.0
    } else {
        f64::MAX
    }
}

/// Still on the way: the attack config with the roam formation, switching to the attack formation
/// within the radius, 0.7 s from 600 (or the radius past it), 3 s from the radius when already in
/// it, 3.2 s from 600 when in neither.
fn approach_mode(
    attack: ShipMode,
    roam: ShipMode,
    now: Option<&str>,
    (away, r, speed): (f64, f64, f64),
) -> ShipMode {
    let Some(roam_formation) = roam.formation else {
        return attack;
    };
    if away <= r {
        return attack;
    }
    let t = flight_ms(away, r.max(600.0), speed);
    if t <= 700.0 {
        return attack;
    }
    let attack_formation = attack.formation.map(Formation::item);
    if now == attack_formation && flight_ms(away, r, speed) <= 3000.0 {
        return attack;
    }
    if now != Some(roam_formation.item()) && now != attack_formation && t <= 3200.0 {
        return attack;
    }
    ShipMode {
        formation: Some(roam_formation),
        ..attack
    }
}

/// NEAREST: by priority, 10 after past 3000, 10 before for the current one wounded within 1500 when
/// finishing; then the nearest where it's heading, the others `bias` farther. `keep`: the current
/// one even when it wouldn't be picked.
fn gg_nearest<'a>(
    npcs: impl Iterator<Item = &'a GateNpc>,
    here: (f64, f64),
    keep: bool,
    bias: f64,
    finish: bool,
) -> Option<i32> {
    npcs.filter(|n| n.eligible || (n.current && keep))
        .map(|n| {
            let d = dist(here, n.at);
            let far = if d > 3000.0 { 10 } else { 0 };
            let done = finish && n.current && n.hull <= LOW_HULL && d <= 1500.0;
            let rank = n.priority + far - if done { 10 } else { 0 };
            let bias = if n.current { 0.0 } else { bias };
            ((rank, dist(here, n.ahead) + bias), n.id)
        })
        .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, id)| id)
}

/// The closest NPC: the current one while locked, shot or within 600, else by priority and
/// distance.
fn gg_closest(npcs: &[GateNpc], here: (f64, f64), locked: bool, attacking: bool) -> Option<i32> {
    let mut best: Option<((i32, f64), i32)> = None;
    for n in npcs
        .iter()
        .filter(|n| n.eligible || (n.current && attacking))
    {
        let d = dist(here, n.at);
        if n.current && (locked || attacking || d < 600.0) {
            return Some(n.id);
        }
        let key = (n.priority, d);
        if best.is_none_or(|(k, _)| key.0 < k.0 || (key.0 == k.0 && key.1 < k.1)) {
            best = Some((key, n.id));
        }
    }
    best.map(|(_, id)| id)
}

/// An NPC's weapon reach: 0.9 × its gate radius.
pub fn reach(row: &NpcRow) -> f64 {
    0.9 * table_radius(row)
}

/// The row's radius, the gate's 600 without one.
pub fn table_radius(row: &NpcRow) -> f64 {
    if row.radius > 0 {
        f64::from(row.radius)
    } else {
        GATE_RADIUS
    }
}

/// The table's row for this NPC (a new one's defaults until the table has it), whatever an
/// owner says.
pub fn table_row(profile: &Profile, ship: &Ship) -> NpcRow {
    (profile.npc_killer.npcs.get(&npc_key(&ship.name)))
        .cloned()
        .unwrap_or_default()
}

/// Who holds it now: none once no one fired at it for a while; held by `0|n|LSH` never expires.
fn lock_owner(ship: &Ship, now: Ms) -> Option<i32> {
    match ship.owner {
        Some((owner, None)) => Some(owner),
        Some((owner, Some(at))) if now < at + OWNERSHIP => Some(owner).filter(|&o| o != 0),
        _ => None,
    }
}

/// Energy Leech on: its effect on the hero, or its Tech's timer running.
fn leech(world: &World, now: Ms) -> bool {
    world.hero_has(ENERGY_LEECH)
        || (world.menu.get(LEECH))
            .and_then(|i| i.timer)
            .is_some_and(|(on, until, _)| on && now < until)
}

/// An "Invoke" NPC.
fn invoke(ship: &Ship) -> bool {
    ship.name.to_lowercase().contains("invoke")
}

/// The hero, or its P.E.T.; with Fleet Help on, any of our accounts on the game server too.
fn ours(world: &World, profile: &Profile, id: i32) -> bool {
    world.hero_is(id)
        || (world.pet.id > 0 && world.pet.id == id)
        || (profile.behaviours.fleet_help.enabled && world.hub.ours(id))
}

/// Ours or no one's.
fn free(world: &World, profile: &Profile, ship: &Ship, now: Ms) -> bool {
    lock_owner(ship, now).is_none_or(|owner| ours(world, profile, owner))
}

/// Another player on screen holds it.
fn attacked_by_other(world: &World, profile: &Profile, ship: &Ship, now: Ms) -> bool {
    lock_owner(ship, now).is_some_and(|owner| {
        !ours(world, profile, owner) && world.ships.get(&owner).is_some_and(|s| !s.npc)
    })
}

/// The radius an NPC is fought at: within laser range when it stands still (shots from its
/// row's radius past it missed, by a wall or in a crowd), unless the row has it far off on
/// purpose; the row's radius when it moves.
pub fn fight_radius(moving: bool, radius: f64) -> f64 {
    if moving || radius >= FAR_RADIUS {
        radius
    } else {
        radius.min(LASER_RANGE)
    }
}

fn f((x, y): (i32, i32)) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

/// A spot the hero may fly to: outside every obstacle.
fn open(areas: &[Area], p: (f64, f64), size: (i32, i32)) -> bool {
    pathfinder::closest_distance(areas, (p.0.round() as i32, p.1.round() as i32), size) < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};

    use crate::api::NpcRow;
    use crate::game::world::Motion;
    use orbiter_protocol::*;

    #[test]
    fn the_bundled_table_seeds_a_rows_radius() {
        // By the row's key: numbered variants share it (`Name *`).
        assert_eq!(bundled_radius("-=[ Streuner ]=- *"), Some(450));
        assert_eq!(bundled_radius("..::{ Boss Devolarium }::.."), Some(575));
        assert_eq!(bundled_radius("-=[ Not An Npc ]=-"), None);
        // A gate wave's or a map's variant: its base NPC's.
        assert_eq!(bundled_radius("-=[ Streuner ]=- ⦓ *"), Some(450));
        assert_eq!(bundled_radius("..::{ Boss Streuner }::.. S *"), Some(450));
        assert_eq!(unseeded_radius("-=[ Lordakia ]=- ⦓ *", 560), Some(450));
        assert_eq!(bundled_radius("-=[ Not An Npc ]=- ⦓ *"), None);
        // Only a row still at the generic radius takes it.
        assert_eq!(unseeded_radius("-=[ Devolarium ]=-", 560), Some(536));
        assert_eq!(unseeded_radius("-=[ Devolarium ]=-", 620), None);
        assert_eq!(unseeded_radius("-=[ Devolarium ]=-", 536), None);
        // The table's own 560: nothing to change.
        assert_eq!(unseeded_radius("-=[ Barracuda ]=-", 560), None);
    }

    /// A hero at 5000/5000 and two Streuners, one at 5600/5000 and one farther; Streuners
    /// killed, Lordakias not.
    fn world() -> (World, Profile) {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: 5000,
            y: 5000,
            speed: 400,
            ..Default::default()
        });
        for (id, name, x) in [
            (1, "-=[ Streuner ]=-", 5600),
            (2, "-=[ Streuner ]=-", 8000),
            (3, "-=[ Lordakia ]=-", 5200),
        ] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    userName: name.into(),
                    npc: true,
                    x,
                    y: 5000,
                    ..Default::default()
                },
            );
        }
        let mut profile = Profile::default();
        profile.npc_killer.npcs.insert(
            "-=[ Streuner ]=-".into(),
            NpcRow {
                kill: true,
                ..NpcRow::default()
            },
        );
        (world, profile)
    }

    /// With Avoid NPCs on, a listed NPC is never a target, nor one within its distance.
    #[test]
    fn an_npc_avoid_npcs_lists_and_those_near_it_are_never_targets() {
        let (world, mut profile) = world();
        let lordakia = "-=[ Lordakia ]=-".to_owned();
        let row = NpcRow {
            kill: true,
            ..NpcRow::default()
        };
        profile.npc_killer.npcs.insert(lordakia.clone(), row);
        profile.behaviours.avoid_npcs.npcs = vec![lordakia];
        let k = NpcKiller::new(1);
        let eligible = |profile: &Profile, id: i32| {
            let areas = pathfinder::obstacles(&world, profile);
            k.eligible(&world, profile, &world.ships[&id], &areas, 0)
        };
        assert!(eligible(&profile, 3) && eligible(&profile, 1));
        profile.behaviours.avoid_npcs.enabled = true;
        assert!(!eligible(&profile, 3));
        assert!(!eligible(&profile, 1));
        assert!(eligible(&profile, 2));
    }

    #[test]
    fn a_dragged_npc_is_pulled_towed_caught_up_with_and_fought_at_the_spot() {
        let spot = Some(((0, 0), "portal"));
        let mut d = Drag {
            npc: 0,
            phase: DragPhase::Pull,
            spot: None,
        };
        let mut step = |hero, npc_at, on_hero| d.decide(1, hero, npc_at, on_hero, 500.0, || spot);
        // Not on us yet: fought (pulled).
        assert!(!step((5000, 0), (5500, 0), false));
        // On us: towed; left 1000 behind, caught up with till 600, towed again.
        assert!(step((5000, 0), (5500, 0), true));
        assert!(!step((4000, 0), (5000, 0), true));
        assert!(!step((4000, 0), (4700, 0), true));
        assert!(step((4000, 0), (4500, 0), true));
        // At the spot: fought there; it runs 1500 off the spot: pulled again.
        assert!(!step((400, 0), (700, 0), true));
        assert!(!step((400, 0), (1400, 0), true));
        assert!(!step((400, 0), (1600, 0), false));
        assert_eq!(d.phase, DragPhase::Pull);
        // No spot on the map: fought where it is.
        let mut d = Drag {
            npc: 0,
            phase: DragPhase::Pull,
            spot: None,
        };
        assert!(!d.decide(2, (0, 0), (100, 0), true, 500.0, || None));
    }

    #[test]
    fn a_npc_flagged_drag_to_spot_firing_at_the_hero_is_towed_to_the_portal() {
        let (mut world, mut profile) = world();
        (profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .flags)
            .push(NpcFlag::DragToSpot);
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 9,
                x: 1000,
                y: 5000,
                ..Default::default()
            }),
            0,
        );
        let mut killer = NpcKiller::new(1);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 0, &mut orders);
        assert_ne!(orders.move_to, Some((1000, 5000)));
        world.ships.get_mut(&1).unwrap().laser_target = Some(7);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 600, &mut orders);
        assert_eq!(orders.move_to, Some((1000, 5000)));
        assert_eq!(orders.fire.map(|f| f.target), Some(1));
    }

    #[test]
    fn locks_fires_at_and_circles_the_nearest_npc_to_kill() {
        let (world, profile) = world();
        let mut killer = NpcKiller::new(1);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 0, &mut orders);
        let lock = orders.select.expect("locks");
        assert_eq!(lock.target, 1);
        assert_eq!((lock.pos_x, lock.pos_y), (5600, -5000));
        assert_eq!(orders.fire.map(|f| f.target), Some(1));
        // Round it, about its radius away.
        let to = orders.move_to.expect("circles");
        let away = distance(to, (5600, 5000));
        assert!((400.0..800.0).contains(&away), "{to:?} {away}");
        // Not again within half a second.
        let mut again = Orders::default();
        killer.tick(&world, &profile, 100, &mut again);
        assert!(again.select.is_none() && again.fire.is_none());
    }

    #[test]
    fn another_players_npc_is_left() {
        let (mut world, profile) = world();
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|n|LSH|1|99".into(),
            }),
            0,
        );
        let mut killer = NpcKiller::new(1);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 0, &mut orders);
        // The farther one, flown to (not yet near enough to lock).
        assert_eq!(killer.target, Some(2));
        assert!(orders.select.is_none() && orders.move_to.is_some_and(|(x, _)| x > 6000));
    }

    #[test]
    fn an_npc_we_opened_stays_ours_when_our_pet_or_another_player_joins() {
        let (mut world, profile) = world();
        world.pet.id = 70;
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 10,
                userName: "player".into(),
                x: 5900,
                y: 5000,
                ..Default::default()
            },
        );
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        let fire = |world: &mut World, attacker, now| {
            world.apply(
                &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                    attackerId: attacker,
                    targetId: 1,
                    ..Default::default()
                }),
                now,
            );
        };
        // The P.E.T. opens it: ours.
        fire(&mut world, 70, 100);
        fire(&mut world, 7, 200);
        fire(&mut world, 10, 300);
        killer.tick(&world, &profile, 400, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        assert!(killer.blacklist.is_empty());
        // Opened by the player: left.
        let (mut world, profile) = self::world();
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 10,
                x: 5900,
                y: 5000,
                ..Default::default()
            },
        );
        fire(&mut world, 10, 0);
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!(killer.target, Some(2));
    }

    #[test]
    fn after_a_kill_the_next_npc_is_picked_and_locked_on_the_next_tick() {
        let (mut world, profile) = world();
        world.ships.get_mut(&2).unwrap().motion = Motion::still(5000, 5700);
        let mut killer = NpcKiller::new(1);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 0, &mut orders);
        assert_eq!(orders.select.map(|s| s.target), Some(1));
        // Killed: the other one at once, locked though the last lock was a moment ago.
        world.ships.remove(&1);
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 100, &mut orders);
        assert_eq!(killer.target, Some(2));
        assert_eq!(orders.select.map(|s| s.target), Some(2));
    }

    #[test]
    fn with_nothing_to_kill_a_new_npc_is_picked_as_it_shows_up() {
        let (mut world, profile) = world();
        world.ships.remove(&2);
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        world.ships.remove(&1);
        killer.tick(&world, &profile, 100, &mut Orders::default());
        killer.tick(&world, &profile, 200, &mut Orders::default());
        assert_eq!(killer.target, None);
        world.apply(
            &Message::ShipCreateCommand(ShipCreateCommand {
                userId: 4,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                x: 5600,
                y: 5000,
                ..Default::default()
            }),
            300,
        );
        killer.tick(&world, &profile, 300, &mut Orders::default());
        assert_eq!(killer.target, Some(4));
    }

    #[test]
    fn a_stuck_attack_is_fired_again_and_given_up_after_10s() {
        let (mut world, profile) = world();
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        world.selected = Some(1);
        world.attacking = Some(1);
        world.fired_at = Some(0);
        world.ships.get_mut(&1).unwrap().hurt_at = Some(0);
        // Hurting it: not fired again.
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 2000, &mut orders);
        assert!(orders.fire.is_none());
        // Nothing for 3 s: fired again though the server says it's under way.
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 3500, &mut orders);
        assert_eq!(orders.fire.map(|f| f.target), Some(1));
        // The server confirms, still nothing: given up 10 s after it stuck.
        world.fired_at = Some(3600);
        killer.tick(&world, &profile, 13_000, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        killer.tick(&world, &profile, 13_600, &mut Orders::default());
        assert_ne!(killer.target, Some(1));
        assert!(killer.blacklist.contains_key(&1));
    }

    #[test]
    fn an_attack_the_server_never_starts_is_given_up_after_10s() {
        let (mut world, profile) = world();
        let mut killer = NpcKiller::new(1);
        world.selected = Some(1);
        // Fired at every half second, no AttackLaserRunCommand ever coming back.
        let mut fires = 0;
        for now in (0..9_000).step_by(250) {
            let mut orders = Orders::default();
            killer.tick(&world, &profile, now, &mut orders);
            fires += usize::from(orders.fire.is_some_and(|f| f.target == 1));
        }
        assert!(fires > 10, "{fires}");
        assert_eq!(killer.target, Some(1));
        for now in (9_000..12_000).step_by(250) {
            killer.tick(&world, &profile, now, &mut Orders::default());
        }
        assert_ne!(killer.target, Some(1));
        assert!(killer.blacklist.contains_key(&1));
    }

    #[test]
    fn a_fleeing_npc_whose_attack_ran_is_chased_on() {
        let (mut world, profile) = world();
        let mut killer = NpcKiller::new(1);
        world.selected = Some(1);
        world.attacking = Some(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        killer.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        // It flees, the attack stops; fired at again and again, never running: chased on.
        world.attacking = None;
        for now in (250..15_000).step_by(250) {
            killer.tick(&world, &profile, now, &mut Orders::default());
        }
        assert_eq!(killer.target, Some(1));
    }

    #[test]
    fn on_the_way_the_attack_formation_goes_on_shortly_before_600() {
        let attack = ShipMode::new(2, Formation::Arrow);
        let roam = ShipMode::new(1, Formation::Star);
        let star = Some(Formation::Star.item());
        let arrow = Some(Formation::Arrow.item());
        let on_the_way = ShipMode {
            formation: Some(Formation::Star),
            ..attack
        };
        // 400 speed: 0.7 s from 600 is 880.
        assert_eq!(
            approach_mode(attack, roam, star, (870.0, 500.0, 400.0)),
            attack
        );
        assert_eq!(
            approach_mode(attack, roam, star, (900.0, 500.0, 400.0)),
            on_the_way
        );
        // In the attack formation: kept 3 s from the radius.
        assert_eq!(
            approach_mode(attack, roam, arrow, (1600.0, 500.0, 400.0)),
            attack
        );
        // In neither: 3.2 s from 600.
        let pincer = Some(Formation::Pincer.item());
        assert_eq!(
            approach_mode(attack, roam, pincer, (1880.0, 500.0, 400.0)),
            attack
        );
        assert_eq!(
            approach_mode(attack, roam, pincer, (1900.0, 500.0, 400.0)),
            on_the_way
        );
        // No roam formation: the attack one.
        let none = ShipMode {
            formation: None,
            ..roam
        };
        assert_eq!(
            approach_mode(attack, none, star, (5000.0, 500.0, 400.0)),
            attack
        );
    }

    #[test]
    fn opposite_config_without_a_formation_leaves_the_formation_alone() {
        let offensive = ShipMode::new(1, Formation::Arrow);
        let mut row = NpcRow::default();
        assert_eq!(attack_mode(offensive, &row), offensive);
        row.flags.push(NpcFlag::OppositeConfig);
        let flipped = ShipMode {
            config: 2,
            formation: None,
        };
        assert_eq!(attack_mode(offensive, &row), flipped);
    }

    #[test]
    fn towing_an_npc_is_in_the_fight_config() {
        let (mut world, mut profile) = world();
        (profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .flags)
            .push(NpcFlag::DragToSpot);
        profile.configs.roam.config = 2;
        profile.configs.offensive.config = 1;
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 9,
                x: 1000,
                y: 5000,
                ..Default::default()
            }),
            0,
        );
        world.ships.get_mut(&1).unwrap().laser_target = Some(7);
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        let mut orders = Orders::default();
        killer.tick(&world, &profile, 600, &mut orders);
        assert_eq!(orders.move_to, Some((1000, 5000)));
        assert_eq!(orders.mode.map(|m| m.config), Some(1));
    }

    fn flag(profile: &mut Profile, flag: NpcFlag) {
        (profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .flags)
            .push(flag);
    }

    #[test]
    fn leech_only_npcs_are_killed_while_energy_leech_is_on() {
        let (mut world, mut profile) = world();
        flag(&mut profile, NpcFlag::LeechOnly);
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(killer.target, None);
        world.menu.insert(
            LEECH.into(),
            crate::game::world::MenuItem {
                timer: Some((true, 5000, 10_000)),
                ..Default::default()
            },
        );
        killer.tick(&world, &profile, 1000, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        // Off before it's shot: dropped.
        killer.tick(&world, &profile, 6000, &mut Orders::default());
        assert_eq!(killer.target, None);
        // The hero's leech effect does too.
        world.effects.insert(7, [ENERGY_LEECH].into());
        killer.tick(&world, &profile, 7000, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
    }

    #[test]
    fn a_passive_invoke_npc_is_left_10_minutes() {
        let (mut world, mut profile) = world();
        flag(&mut profile, NpcFlag::Passive);
        for id in [1, 2] {
            world.ships.get_mut(&id).unwrap().name = "Invoke XVI".into();
        }
        profile.npc_killer.npcs.insert(
            "Invoke XVI".into(),
            profile.npc_killer.npcs["-=[ Streuner ]=-"].clone(),
        );
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        killer.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!(killer.blacklist.get(&1), Some(&(100 + INVOKE_BLACKLIST)));
    }

    /// Fleet Help: a passive NPC firing at one of our accounts nearby is fought, and one it holds
    /// isn't left as another player's; off, or past the radius, it's left alone.
    #[test]
    fn with_fleet_help_a_passive_npc_firing_at_one_of_ours_nearby_is_fought() {
        use crate::game::hub::testing::who;
        use crate::game::hub::{Hub, Notes, Stamp};
        let (mut world, mut profile) = world();
        flag(&mut profile, NpcFlag::Passive);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 8,
                userName: "hero8".into(),
                x: 5900,
                y: 5000,
                ..Default::default()
            },
        );
        let mut hub = Hub::default();
        hub.exchange(&who("b", "de2", 8, 93), Notes::default(), Stamp(0));
        world.hub = hub.exchange(&who("a", "de2", 7, 93), Notes::default(), Stamp(0));
        let streuner = world.ships.get_mut(&1).unwrap();
        (streuner.laser_target, streuner.owner) = (Some(8), Some((8, None)));
        let fight = |profile: &Profile| {
            let mut killer = NpcKiller::new(1);
            killer.tick(&world, profile, 0, &mut Orders::default());
            killer.tick(&world, profile, 100, &mut Orders::default());
            killer.target
        };
        assert_eq!(fight(&profile), None);
        profile.behaviours.fleet_help.enabled = true;
        assert_eq!(fight(&profile), Some(1));
        profile.behaviours.fleet_help.radius = 800;
        assert_eq!(fight(&profile), None);
    }

    #[test]
    fn a_passive_npc_that_stopped_counting_as_provoked_is_dropped_unless_shot() {
        let (mut world, mut profile) = world();
        flag(&mut profile, NpcFlag::Passive);
        world.ships.get_mut(&1).unwrap().laser_target = Some(7);
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        world.ships.get_mut(&1).unwrap().laser_target = None;
        world.attacking = Some(1);
        killer.tick(&world, &profile, PROVOKED + 100, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        world.attacking = None;
        killer.tick(&world, &profile, PROVOKED + 200, &mut Orders::default());
        assert_eq!(killer.target, None);
        assert!(killer.blacklist.is_empty());
    }

    #[test]
    fn an_npc_under_ish_is_not_picked() {
        let (mut world, profile) = world();
        world.effects.insert(1, [INVINCIBILITY].into());
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(killer.target, Some(2));
    }

    #[test]
    fn the_current_npc_is_kept_when_nothing_qualifies() {
        let (mut world, mut profile) = world();
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
        world.ships.remove(&2);
        profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .kill = false;
        killer.tick(&world, &profile, 600, &mut Orders::default());
        assert_eq!(killer.target, Some(1));
    }

    #[test]
    fn an_npc_just_off_the_map_is_circled_from_inside_in_firing_range() {
        // An Ice Meteoroid at x -26, by the left edge; the ship comes from the right.
        let (mut world, profile) = world();
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: "<=< Ice Meteoroid >=>".into(),
                npc: true,
                x: -26,
                y: 12_183,
                ..Default::default()
            },
        );
        let size = world.size();
        let npc = world.ships[&9].clone();
        let mut killer = NpcKiller::new(1);
        let mut at = (700, 12_000);
        for t in 0..20u64 {
            world.hero.as_mut().unwrap().motion = Motion::still(at.0, at.1);
            let mut orders = Orders::default();
            killer.orbit(&world, &profile, &[], &npc, 560.0, t * 300, &mut orders);
            let to = orders.move_to.unwrap();
            assert!(to.0 >= 300 && to.1 <= size.1 - 300, "{to:?} off the map");
            let away = distance(to, (-26, 12_183));
            assert!(away <= FIRE_RANGE - 150.0, "{to:?} {away} out of range");
            at = to;
        }
    }

    /// Standing still, an NPC is fought within laser range (from a row's 700, shots missed by a
    /// wall or in a crowd), unless the row has it 1000 or more off; on the move, a little inside
    /// it, so it doesn't leave the range at the edge.
    #[test]
    fn a_standing_npc_is_fought_within_laser_range_and_a_moving_one_inside_it() {
        assert_eq!(fight_radius(false, 700.0), 600.0);
        assert_eq!(fight_radius(false, 450.0), 450.0);
        assert_eq!(fight_radius(false, 1000.0), 1000.0);
        assert_eq!(fight_radius(true, 700.0), 700.0);

        let (mut world, profile) = world();
        world.attacking = Some(1);
        let killer = NpcKiller::new(1);
        let radius = |world: &World, r| {
            let npc = &world.ships[&1];
            killer.effective_radius(world, &profile, npc, r, 0)
        };
        assert_eq!(radius(&world, 700.0), 600.0);
        assert_eq!(radius(&world, 1200.0), 1200.0);
        // On the move.
        world.ships.get_mut(&1).unwrap().motion = Motion {
            from: (5600, 5000),
            to: (9000, 5000),
            start: 0,
            duration: 10_000,
        };
        assert_eq!(radius(&world, 620.0), 560.0);
        assert_eq!(radius(&world, 700.0), 700.0);
    }

    /// By the map's edge, a spot round an NPC standing still is looked for no farther than 580.
    #[test]
    fn by_a_wall_a_standing_npc_is_circled_within_laser_range() {
        let (mut world, profile) = world();
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                x: 200,
                y: 5000,
                ..Default::default()
            },
        );
        let npc = world.ships[&9].clone();
        let mut killer = NpcKiller::new(1);
        // Right on it: the circle pushed out past the range.
        let mut at = (400, 5000);
        for t in 0..20u64 {
            world.hero.as_mut().unwrap().motion = Motion::still(at.0, at.1);
            let mut orders = Orders::default();
            killer.orbit(&world, &profile, &[], &npc, 560.0, t * 300, &mut orders);
            let to = orders.move_to.unwrap();
            let away = distance(to, (200, 5000));
            assert!(away <= STANDING_SEARCH_RANGE + 1.0, "{to:?} {away}");
            at = to;
        }
    }

    #[test]
    fn ignore_npc_distance_counts_once_the_npc_was_near_and_locked() {
        let (mut world, mut profile) = world();
        profile.npc_killer.ignore_npc_distance = 500;
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        // Locked (the game kept the lock through a repair) but never near yet: flown back to.
        world.selected = Some(1);
        killer.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!((killer.target, killer.blacklist.get(&1)), (Some(1), None));
        // Near once, then beyond the distance (it ran): dropped.
        profile.npc_killer.ignore_npc_distance = 20_000;
        killer.tick(&world, &profile, 200, &mut Orders::default());
        profile.npc_killer.ignore_npc_distance = 500;
        // Away a while first (a repair: no ticks): flown back to, not dropped.
        killer.tick(&world, &profile, 2_500, &mut Orders::default());
        assert_eq!((killer.target, killer.blacklist.get(&1)), (Some(1), None));
        // Near again, then beyond: dropped.
        profile.npc_killer.ignore_npc_distance = 20_000;
        killer.tick(&world, &profile, 2_600, &mut Orders::default());
        profile.npc_killer.ignore_npc_distance = 500;
        killer.tick(&world, &profile, 2_700, &mut Orders::default());
        assert_eq!(killer.blacklist.get(&1), Some(&(2_700 + SHORT_BLACKLIST)));
    }

    #[test]
    fn an_npc_deep_in_an_obstacle_is_given_up_even_while_shot() {
        use crate::api::ZoneShape;
        use crate::game::world::Zone;
        let (mut world, profile) = world();
        let mut killer = NpcKiller::new(1);
        killer.tick(&world, &profile, 0, &mut Orders::default());
        world.attacking = Some(1);
        world.zones.insert(
            "rock".into(),
            Zone {
                kind: "no_access".into(),
                shape: ZoneShape::Circle {
                    x: 5600,
                    y: 5000,
                    radius: 1000,
                },
                active: true,
                inverted: false,
            },
        );
        killer.tick(&world, &profile, 100, &mut Orders::default());
        assert_eq!(killer.blacklist.get(&1), Some(&(100 + SHORT_BLACKLIST)));
    }

    #[test]
    fn rcb_needs_the_min_rsb_count_and_a_row_sab_respects_no_sab() {
        let (mut world, mut profile) = world();
        flag(&mut profile, NpcFlag::UseRcb);
        flag(&mut profile, NpcFlag::NoSab);
        profile.npc_killer.rsb.enabled = true;
        profile.npc_killer.rsb.min_count = 50;
        profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .laser = Some(SAB.into());
        for (id, count) in [(RCB, 10), (SAB, 5000), (LCB, 5000)] {
            world.menu.insert(
                id.into(),
                crate::game::world::MenuItem {
                    available: true,
                    activatable: true,
                    count,
                    ..Default::default()
                },
            );
        }
        let mut orders = Orders::default();
        NpcKiller::new(1).tick(&world, &profile, 0, &mut orders);
        let lasers: Vec<_> = (orders.use_items.iter())
            .filter(|i| i.contains("laser"))
            .collect();
        assert_eq!(lasers, [LCB]);
    }

    #[test]
    fn a_passive_npc_firing_at_anyone_is_a_danger() {
        let (mut world, mut profile) = world();
        let mut lordakia = NpcRow::default();
        lordakia.flags.push(NpcFlag::Passive);
        profile
            .npc_killer
            .npcs
            .insert("-=[ Lordakia ]=-".into(), lordakia);
        let target = world.ships[&1].clone();
        assert!(
            Threats::new(&world, |s| table_row(&profile, s), &target, 0)
                .npcs
                .len()
                == 1
        );
        world.ships.get_mut(&3).unwrap().laser_target = Some(99);
        assert!(
            Threats::new(&world, |s| table_row(&profile, s), &target, 0)
                .npcs
                .len()
                == 2
        );
    }

    #[test]
    fn ammo_rules_pick_the_laser_while_their_condition_holds() {
        use crate::api::{AmmoRule, Clause, Comparator, Condition, Subject};
        let (mut world, mut profile) = world();
        for (id, count) in [
            ("ammunition_laser_lcb-10", 5000),
            ("ammunition_laser_ucb-100", 5000),
        ] {
            world.menu.insert(
                id.into(),
                crate::game::world::MenuItem {
                    available: true,
                    count,
                    ..Default::default()
                },
            );
        }
        let lasers = |killer: &mut NpcKiller, world: &World, profile: &Profile, now| {
            let mut orders = Orders::default();
            killer.tick(world, profile, now, &mut orders);
            orders
                .use_items
                .into_iter()
                .filter(|i| i.contains("laser"))
                .collect::<Vec<_>>()
        };
        let mut killer = NpcKiller::new(1);
        assert_eq!(
            lasers(&mut killer, &world, &profile, 0),
            ["ammunition_laser_lcb-10"]
        );
        // UCB-100 while the hero is not moving.
        profile.behaviours.ammo_rules.enabled = true;
        profile.behaviours.ammo_rules.rules.push(AmmoRule {
            enabled: true,
            items: vec![
                "ammunition_laser_ucb-100".into(),
                "ammunition_rocket_plt-2026".into(),
            ],
            condition: Condition {
                first: Clause {
                    subject: Subject::HeroIsMoving,
                    comparator: Comparator::IsFalse,
                    ..Clause::default()
                },
                ..Condition::default()
            },
        });
        let mut killer = NpcKiller::new(1);
        assert_eq!(
            lasers(&mut killer, &world, &profile, 0),
            ["ammunition_laser_ucb-100"]
        );
    }

    #[test]
    fn ammo_rules_load_a_particle_slug_aurum_too() {
        use crate::api::AmmoRule;
        let (mut world, mut profile) = world();
        for id in ["ammunition_slug_ths-d01", "ammunition_slug_aus-d01"] {
            world.menu.insert(
                id.into(),
                crate::game::world::MenuItem {
                    available: true,
                    count: 100,
                    ..Default::default()
                },
            );
        }
        profile.npc_killer.particle = Some("ammunition_slug_ths-d01".into());
        let slugs = |world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            NpcKiller::new(1).tick(world, profile, 0, &mut orders);
            (orders.use_items.into_iter())
                .filter(|i| i.contains("slug"))
                .collect::<Vec<_>>()
        };
        assert_eq!(slugs(&world, &profile), ["ammunition_slug_ths-d01"]);
        profile.behaviours.ammo_rules.enabled = true;
        profile.behaviours.ammo_rules.rules.push(AmmoRule {
            enabled: true,
            items: vec!["ammunition_slug_aus-d01".into()],
            ..AmmoRule::default()
        });
        assert_eq!(slugs(&world, &profile), ["ammunition_slug_aus-d01"]);
    }

    #[test]
    fn out_of_the_laser_ammo_it_never_moves_to_a_dearer_one() {
        let (mut world, profile) = world();
        let set = |world: &mut World, id: &str, count| {
            world.menu.insert(
                id.into(),
                crate::game::world::MenuItem {
                    available: count > 0,
                    count,
                    ..Default::default()
                },
            );
        };
        let laser = |world: &World| {
            let mut orders = Orders::default();
            NpcKiller::new(1).tick(world, &profile, 0, &mut orders);
            (orders.use_items.into_iter()).find(|i| i.contains("laser"))
        };
        // Low on LCB-10, plenty of MCB-25: still LCB-10 while any is left.
        set(&mut world, "ammunition_laser_lcb-10", 7);
        set(&mut world, "ammunition_laser_mcb-25", 460);
        assert_eq!(laser(&world).as_deref(), Some("ammunition_laser_lcb-10"));
        // Out of it: not the dearer MCB-25.
        set(&mut world, "ammunition_laser_lcb-10", 0);
        assert_ne!(laser(&world).as_deref(), Some("ammunition_laser_mcb-25"));
    }

    #[test]
    fn numbered_variants_share_a_row() {
        assert_eq!(npc_key("-=[ Streuner ]=-"), "-=[ Streuner ]=-");
        assert_eq!(npc_key("Saimon 12"), "Saimon *");
        assert_eq!(npc_key("Boss 2000"), "Boss 2000");
    }

    /// A hero at `hero` (id 7) and unnamed NPCs where said, in a gate fought as `combat`.
    fn gate(
        hero: (i32, i32),
        npcs: &[(i32, (i32, i32))],
        combat: GateCombat,
    ) -> (World, NpcKiller) {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: hero.0,
            y: hero.1,
            speed: 400,
            ..Default::default()
        });
        for &(id, (x, y)) in npcs {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    userName: format!("-=[ Npc {id} ]=-"),
                    npc: true,
                    x,
                    y,
                    ..Default::default()
                },
            );
        }
        let mut killer = NpcKiller::new(1);
        (killer.gate, killer.combat) = (true, combat);
        (world, killer)
    }

    fn hull(world: &mut World, id: i32, share: i64) {
        world.ships.get_mut(&id).unwrap().hull = Some((share, 100));
    }

    const DARKBOT: GateCombat = GateCombat::DarkBot { corner: false };
    const CORNER: GateCombat = GateCombat::DarkBot { corner: true };

    #[test]
    fn the_current_npc_is_kept_unless_another_is_40_nearer_with_darkbot_100_without() {
        let p = Profile::default();
        // The current one 1000 away, another 930.
        let npcs = [(1, (6000, 5000)), (2, (5000, 5930))];
        for (combat, kept) in [(DARKBOT, false), (CORNER, false), (GateCombat::Gate, true)] {
            let (world, mut k) = gate((5000, 5000), &npcs, combat);
            k.target = Some(1);
            let pick = k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0);
            assert_eq!(pick, Some(if kept { 1 } else { 2 }), "{combat:?}");
        }
    }

    #[test]
    fn without_darkbot_an_npc_firing_at_the_hero_goes_first() {
        let p = Profile::default();
        let npcs = [(1, (5500, 5000)), (2, (6200, 5000))];
        for (combat, first) in [(DARKBOT, 1), (GateCombat::Gate, 2)] {
            let (mut world, mut k) = gate((5000, 5000), &npcs, combat);
            fire(&mut world, 2, 0);
            assert_eq!(
                k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
                Some(first),
                "{combat:?}"
            );
        }
    }

    #[test]
    fn with_the_corner_rule_a_low_npc_near_a_corner_is_left_for_last() {
        let p = Profile::default();
        // 1 low near the top-left corner and nearer, 2 healthy farther.
        let npcs = [(1, (1000, 1000)), (2, (5500, 2500))];
        let (mut world, mut k) = gate((2500, 2500), &npcs, DARKBOT);
        hull(&mut world, 1, 20);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );

        let (mut world, mut k) = gate((2500, 2500), &npcs, CORNER);
        hull(&mut world, 1, 20);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
        // The others dead: the cornered one, circled close.
        world.ships.remove(&2);
        k.target = k.best(&world, &p, &pathfinder::obstacles(&world, &p), 500);
        assert_eq!(k.target, Some(1));
        assert_eq!(
            k.target(&world, &p).map(|t| t.2),
            Some(CORNER_ATTACK_RADIUS)
        );
        // The gate's own corner radius (Eternal Blacklight's).
        k.host.tuning.corner_radius = Some(700);
        assert_eq!(k.target(&world, &p).map(|t| t.2), Some(700.0));
        // Healthy, it's not cornered.
        let (world, mut k) = gate((2500, 2500), &npcs, CORNER);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );
    }

    /// `id` fires at the hero (7), last at `at`.
    fn fire(world: &mut World, id: i32, at: Ms) {
        let ship = world.ships.get_mut(&id).unwrap();
        (ship.laser_target, ship.laser_at) = (Some(7), Some(at));
    }

    #[test]
    fn with_the_corner_rule_the_nearer_cornered_npcs_go_first_not_one_gone_quiet_far_off() {
        let p = Profile::default();
        // Fiesta II (10500 x 6750), the hero up left: 1 and 2 low in the top-left corner, 3 and
        // 4 low in the bottom-right one, still locked on the hero from before they ran (no
        // abort came) but quiet for 15 s.
        let npcs = [
            (1, (200, 150)),
            (2, (300, 100)),
            (3, (10450, 6700)),
            (4, (10400, 6650)),
        ];
        let (mut world, mut k) = gate((2500, 2000), &npcs, CORNER);
        world.map_id = Some(495);
        for id in 1..=4 {
            hull(&mut world, id, 10);
        }
        for id in [3, 4] {
            fire(&mut world, id, 5000);
        }
        let now = 20_000;
        let pick = k.best(&world, &p, &pathfinder::obstacles(&world, &p), now);
        assert_eq!(pick, Some(2));
        assert!(k.corner_attack() && k.cornered.contains(&3));
        // Still shooting at the hero: not cornered, fought first.
        let (mut world, mut k) = gate((2500, 2000), &npcs, CORNER);
        world.map_id = Some(495);
        for id in 1..=4 {
            hull(&mut world, id, 10);
        }
        fire(&mut world, 3, now - 1000);
        let pick = k.best(&world, &p, &pathfinder::obstacles(&world, &p), now);
        assert_eq!(pick, Some(3));
    }

    #[test]
    fn with_the_corner_rule_a_low_runner_is_left_while_another_fights_near() {
        let p = Profile::default();
        // 1 low and running for the bottom-right corner (away from it still), 2 healthy near.
        let npcs = [(1, (9000, 6000)), (2, (8200, 7000))];
        let (mut world, mut k) = gate((8000, 6000), &npcs, CORNER);
        hull(&mut world, 1, 20);
        world.ships.get_mut(&1).unwrap().motion = Motion {
            from: (9000, 6000),
            to: (19000, 12000),
            start: 0,
            duration: 30_000,
        };
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
        assert!(k.left_fleeing.contains(&1));
        let (mut world, mut k) = gate((8000, 6000), &npcs, DARKBOT);
        hull(&mut world, 1, 20);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );
    }

    #[test]
    fn the_gates_own_picker_leaves_an_npc_in_a_corner_after_the_others_near() {
        let p = Profile::default();
        // 1 in the top-left corner and nearer, 2 farther in the open.
        let npcs = [(1, (300, 300)), (2, (3300, 1500))];
        let (world, mut k) = gate((1500, 1500), &npcs, GateCombat::Gate);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );
        k.target = Some(1);
        // In the corner long enough to count.
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 500),
            Some(1)
        );
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 700),
            Some(2)
        );
        // Unless it's nearly down: finished.
        let (mut world, mut k) = gate((1500, 1500), &npcs, GateCombat::Gate);
        hull(&mut world, 1, 30);
        k.target = Some(1);
        k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 700),
            Some(1)
        );
        // With DarkBot's corner rule it's not low, so not cornered.
        let (world, mut k) = gate((1500, 1500), &npcs, CORNER);
        k.target = Some(1);
        k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 700),
            Some(1)
        );
    }

    fn gg(hero: (i32, i32), npcs: &[(i32, (i32, i32))]) -> (World, NpcKiller) {
        let (world, mut k) = gate(hero, npcs, CORNER);
        k.gg = Some(GateTuning::galaxy_gate(
            &crate::api::GalaxyGateSettings::default(),
        ));
        (world, k)
    }

    fn running(world: &mut World, id: i32, to: (i32, i32)) {
        let ship = world.ships.get_mut(&id).unwrap();
        ship.motion = Motion {
            from: ship.motion.to,
            to,
            start: 0,
            duration: 30_000,
        };
    }

    #[test]
    fn in_the_galaxy_gate_an_npc_past_3000_goes_after_the_nearer_ones_by_priority() {
        let p = Profile::default();
        let npcs = [(1, (9000, 5000)), (2, (5000, 8100))];
        let (world, mut k) = gg((5000, 5000), &npcs);
        // 4000 off, priority 0, and 3100 off, priority 0: both past 3000, the nearer.
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
        let mut p = Profile::default();
        let far = NpcRow {
            priority: -5,
            ..NpcRow::default()
        };
        p.npc_killer.npcs.insert("-=[ Npc 1 ]=-".into(), far);
        let near = [(1, (9000, 5000)), (2, (5000, 6000))];
        let (world, mut k) = gg((5000, 5000), &near);
        // Priority −5 past 3000 is +5, after 0 near.
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
    }

    #[test]
    fn in_the_galaxy_gate_the_locked_target_close_is_kept_unless_another_kind_has_the_ship_in_range()
     {
        let p = Profile::default();
        // The current one 600 off, another 100 off: kept while locked.
        let npcs = [(1, (5600, 5000)), (2, (5000, 5100))];
        let (mut world, mut k) = gg((5000, 5000), &npcs);
        world.ships.get_mut(&2).unwrap().name = "-=[ Npc 1 ]=-".into();
        k.target = Some(1);
        world.selected = Some(1);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );
        // Not locked: the nearer one.
        world.selected = None;
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
        // Another kind with the ship in range: the nearer one too.
        world.selected = Some(1);
        world.ships.get_mut(&2).unwrap().name = "-=[ Npc 2 ]=-".into();
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 500),
            Some(2)
        );
    }

    #[test]
    fn in_the_galaxy_gate_a_wounded_target_is_kept_over_a_nearer_one_of_another_kind() {
        let p = Profile::default();
        // The current one 900 off at half its hull, another kind 100 off with the ship in range.
        let npcs = [(1, (5900, 5000)), (2, (5000, 5100))];
        let (mut world, mut k) = gg((5000, 5000), &npcs);
        world.ships.get_mut(&2).unwrap().name = "-=[ Npc 2 ]=-".into();
        hull(&mut world, 1, 50);
        k.target = Some(1);
        world.selected = Some(1);
        let areas = pathfinder::obstacles(&world, &p);
        assert_eq!(k.best(&world, &p, &areas, 0), Some(1));
        // Still mostly whole: the nearer one.
        hull(&mut world, 1, 90);
        assert_eq!(k.best(&world, &p, &areas, 500), Some(2));
    }

    #[test]
    fn in_the_galaxy_gate_an_out_ranger_running_for_its_corner_is_finished_not_left() {
        let mut p = Profile::default();
        let protegit = NpcRow {
            radius: 750,
            ..NpcRow::default()
        };
        p.npc_killer.npcs.insert("-=[ Npc 1 ]=-".into(), protegit);
        let npcs = [(1, (9000, 6000)), (2, (8200, 7000))];
        let (mut world, mut k) = gg((8000, 6000), &npcs);
        hull(&mut world, 1, 20);
        running(&mut world, 1, (19000, 12000));
        k.target = Some(1);
        world.selected = Some(1);
        world.attacking = Some(1);
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(1)
        );
        assert!(!k.left_fleeing.contains(&1));
        // A plain runner is left.
        let p = Profile::default();
        let (mut world, mut k) = gg((8000, 6000), &npcs);
        hull(&mut world, 1, 20);
        running(&mut world, 1, (19000, 12000));
        assert_eq!(
            k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0),
            Some(2)
        );
        assert!(k.left_fleeing.contains(&1));
    }

    #[test]
    fn in_the_galaxy_gate_the_cornered_cleanup_stands_at_its_corner_radius() {
        let p = Profile::default();
        let npcs = [(1, (1000, 1000))];
        let (mut world, mut k) = gg((2500, 2500), &npcs);
        hull(&mut world, 1, 20);
        k.target = k.best(&world, &p, &pathfinder::obstacles(&world, &p), 0);
        assert_eq!(k.target, Some(1));
        assert!(k.corner_attack());
        assert_eq!(k.target(&world, &p).map(|t| t.2), Some(599.0));
        assert_eq!(k.cornered(&world, 0), vec![(1000.0, 1000.0)]);
    }
}
