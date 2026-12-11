//! The Hades Gate module on the gate engine (see [`super::gate`]): the Hades group gate. Outside,
//! the ship waits on its company's X-1 for the group (at least [`MIN_GROUP`], all on this ship's
//! raid stage), then jumps the Hades portal. Inside, each of the three stages starts with the map
//! clear and the way home up: the leader waits for a full group ("Wait for players"), everyone goes
//! to the activation zone, the engine fights the waves in the module's repair range and takes the
//! portal on; on the last stage it waits for the Emperor in the middle and pins the end-of-gate
//! config below "Switch to it below boss HP". The group's kept on one stage by each member's raid
//! gate stage, and the module's fixes (ghost NPCs, a stuck gate, another gate, the other polarity,
//! a split group, the sticky bomb) are on their fns. It has no day, no "no attempts" action and no
//! Auto Rotation rule.
//!
//! The map is 203, the portal design 74 on X-1. Guesses: the group needs [`MIN_GROUP`] to
//! [`MAX_GROUP`]; the activation zone is the map's middle; a member waits for the group at its
//! start position; the start ring's bearings are every 45° from east; the boss's name has
//! "Emperor", the Uber's "Uber", the spores' "Spore" (left alone); polarity +1 is effect 65; the
//! stage portal is any portal but the way home (one of a regular gate's designs, or the one portal
//! at a stage's start); the gate messages are keys anywhere in a log line; the GROUP slot is the
//! hero's place among the members by id; the NPCs pushed to the middle are the Ubers. Stages come
//! from the raid gate stage alone.

use super::gate::{
    EXIT_DESIGNS, Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, PortalJump, Tuning,
    WayOn, group_slot, past_nearest_edge,
};
use super::gate_spinner::GateSpinner;
use crate::api::BoardGate;
use crate::api::{HadesStartPosition, Profile};
use crate::game::behaviours::group::{BoardHold, GroupOrder};
use crate::game::bot::Orders;
use crate::game::company::{HOME_MAPS, home_map};
use crate::game::geometry::{bearing, distance, point};
use crate::game::items::ISH;
use crate::game::rng::Rng;
use crate::game::said::Shown;
use crate::game::world::{Ms, Portal, World, due, map_name, secs};
use std::collections::{BTreeMap, BTreeSet};

/// The Hades Gate module.
pub type HadesGate = GateRun<Hades>;

impl HadesGate {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Hades::new(seed), seed)
    }
}

/// Hades: one map, its stages on it (203, by design 74 from X-1).
static HADES: Gate = Gate {
    key: "hades",
    maps: &[203],
    entry: Entry::Portal(74),
};

/// The group it needs, and a full one (guesses).
const MIN_GROUP: usize = 2;
const MAX_GROUP: usize = 8;
/// The boss, the Uber before it and the passive spores, by a part of their names (guesses).
const BOSS: &str = "Emperor";
const UBER: &str = "Uber";
const SPORE: &str = "Spore";
/// The hero's polarity (+, -) and the sticky bomb, as effects.
const PLUS: i16 = 65;
const MINUS: i16 = 66;
const STICKY_BOMB: i16 = 56;
/// Fleeing the other polarity below this share of the hull, this much farther once fleeing, this
/// far each step, never nearer the edge than this.
const POLARITY_HP: f64 = 0.5;
const POLARITY_HYSTERESIS: u32 = 200;
const FLEE_STEP: f64 = 600.0;
const FLEE_EDGE: f64 = 500.0;
/// A member this far from the activation zone is outside it.
const ACTIVATION_ZONE: f64 = 500.0;
/// Roaming round a waiting point: within this of it.
const WAIT_REACH: f64 = 300.0;
/// No leader inside this long: home to wait for the re-invite.
const LOST_LEADER: Ms = 20_000;
/// A stage this old before its members' stages are compared.
const STAGE_SETTLE: Ms = 30_000;
/// The gate's messages count three times within this.
const MESSAGE_WINDOW: Ms = 30_000;
/// A ghost NPC: attacked this long, this near, its hull unchanged.
const GHOST: Ms = 20_000;
const GHOST_REACH: f64 = 750.0;
/// A member kicked to wait for a later stage is held back from the invites this long; a
/// disbanded group isn't formed again for this long.
const HOLD_FOR_STAGE: Ms = 900_000;
const DISBAND_HOLD: Ms = 15_000;
/// Disbanding: a kick at most this often; the leader leaving anyway after this long.
const DISBAND_KICK_GAP: Ms = 1000;
const DISBAND_TIMEOUT: Ms = 30_000;
/// The group reset: kicks this long, the kicks given this long all told to land; the leader leaves
/// for the others' stage only with this many of them on it; a kick again at most this often.
const RESET_KICKS: Ms = 3000;
const RESET_SETTLE: Ms = 10_000;
const MAJORITY_LEAVES: usize = 4;
const KICK_GAP: Ms = 1000;
/// Outside, not going in while the group's on two stages, at most this long; a member letting the
/// leader in first, at most this long.
const MIXED_MAX: Ms = 30_000;
const LEADER_FIRST: Ms = 20_000;
/// Roaming round a waiting point: a new point this often.
const WAIT_ROAM: Ms = 5000;
/// The stuck gate: no NPCs nor portals this long, a death in the radiation.
const STUCK: Ms = 90_000;
/// On an X-1 out of a group this long: a reconnect, to refresh the state; the wait doubled for
/// each reconnect that brought no group, up to the most.
const NO_GROUP: Ms = 30_000;
const NO_GROUP_MOST: Ms = 600_000;
/// Fighting the boss on the polarity's side, or an NPC pushed to the middle: this far from it, the
/// boss gone round at most this far a step, kept this far inside the map; an NPC this near the
/// middle is left there.
const SIDE_REACH: f64 = 550.0;
const SIDE_STEP: f64 = std::f64::consts::PI / 3.0;
const SIDE_EDGE: f64 = 500.0;
const CENTRED: f64 = 300.0;
/// The NPCs pushed to the middle (a guess).
const PUSHED: &str = UBER;

/// The group split over two copies of the gate: said this long before anything's done, the side
/// that's not to leave leaving too after this long, at most so many times a run.
const SPLIT_SETTLE: Ms = 8000;
const SPLIT_GIVE_UP: Ms = 45_000;
const SPLIT_REJOINS: u32 = 3;

/// What's done about a split group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Split {
    None,
    Wait,
    Leave,
    Kick,
}

/// The split's answer, `since` it was seen, the members here (seen on the map) and the ones in the
/// other copy: none for a while; this copy left when it's the one to go (or the split's lasted), up
/// to [`SPLIT_REJOINS`] times; else the leader with enough here kicks the others, the rest wait.
fn split_action(
    since: Ms,
    (me, leader): (i32, i32),
    here: &[i32],
    absent: &[i32],
    rejoins: u32,
    min_group: usize,
) -> Split {
    if absent.is_empty() || since < SPLIT_SETTLE {
        return Split::None;
    }
    let leave = leaves_split(me, leader, here, absent) || since >= SPLIT_GIVE_UP;
    if leave && rejoins < SPLIT_REJOINS {
        Split::Leave
    } else if leader == me && here.len() + 1 >= min_group {
        Split::Kick
    } else {
        Split::Wait
    }
}

/// This copy's the one to leave: the leader's in the other; else, the leader not here, the smaller
/// side, or of two the same size the one without the lowest id.
fn leaves_split(me: i32, leader: i32, here: &[i32], absent: &[i32]) -> bool {
    if absent.is_empty() {
        return false;
    }
    if absent.contains(&leader) {
        return true;
    }
    if leader == me || here.contains(&leader) {
        return false;
    }
    let ours = here.len() + 1;
    if ours != absent.len() {
        return ours < absent.len();
    }
    let lowest = here.iter().copied().fold(me, i32::min);
    absent.iter().any(|&id| id < lowest)
}

/// A message seen three times within the window.
#[derive(Default, Clone, Copy)]
struct Debounce {
    count: u32,
    first: Ms,
}

impl Debounce {
    /// One more; whether that makes three.
    fn record(&mut self, now: Ms) -> bool {
        if self.count == 0 || now > self.first + MESSAGE_WINDOW {
            (self.count, self.first) = (0, now);
        }
        self.count += 1;
        if self.count >= 3 {
            self.count = 0;
            return true;
        }
        false
    }
}

/// The Hades kind: the stage, the group's state and the fixes'.
#[derive(Default)]
pub struct Hades {
    rng: Rng,
    /// The stage it's on (0: not known), since when.
    stage: i32,
    stage_at: Ms,
    /// Inside since (for the wait after a jump), and inside last tick.
    arrived: Option<Ms>,
    was_inside: bool,
    /// On an X-1 out of a group since then, and the reconnects since the last group.
    no_group: Option<Ms>,
    no_group_reconnects: u32,
    /// A run's been done (the P.E.T. put away outside since).
    ran: bool,
    /// Home to wait for a re-invite; since when no leader's inside.
    reinvite: bool,
    lost_leader: Option<Ms>,
    /// The group to reset (wrong stage) or disband (already completed).
    wrong_stage: bool,
    disband: bool,
    /// The group reset's kicks since then, the last kick; the disband since then, its last
    /// kick, and the members it kicked.
    reset_since: Option<Ms>,
    kicked_at: Option<Ms>,
    disband_since: Option<Ms>,
    disband_kick_at: Option<Ms>,
    disband_kicked: BTreeSet<i32>,
    /// The map last tick.
    last_map: Option<u32>,
    /// Outside: letting the leader in first since then, the group on two stages since then.
    leader_first: Option<(Ms, bool)>,
    mixed_since: Option<Ms>,
    /// Inside, no NPCs nor portals since then (the stuck gate), and dying in the radiation.
    empty_since: Option<Ms>,
    radiating: bool,
    /// The waiting point on the ring resolved for this stage, and the last roam round it.
    ring: Option<(i32, i32)>,
    roamed_at: Option<Ms>,
    seen_message: u32,
    completed_msgs: Debounce,
    wrong_msgs: Debounce,
    /// Waiting for a stage to start last tick; members kicked this run, members to invite back at
    /// a stage, and since when each member's out of place.
    waiting: bool,
    kicked: BTreeSet<i32>,
    held: BTreeMap<i32, i32>,
    out_of_place: BTreeMap<i32, Ms>,
    /// The Uber seen this stage, and down: the Emperor next.
    uber_seen: bool,
    emperor_next: bool,
    /// The end-of-gate config pinned.
    pinned: bool,
    /// The sticky bomb on since, ISH fired for it.
    sticky: Option<Ms>,
    ish_fired: bool,
    fleeing: bool,
    /// The NPC attacked, its hull and shield, since when unchanged.
    ghost: Option<(i32, (i64, i32), Ms)>,
    /// A random point of the ring, for this run.
    random_point: Option<usize>,
    /// Where it waits for the NPCs now.
    idle: Option<(i32, i32)>,
    portal_jump: PortalJump,
    /// The group split over two copies since then, leaving this one, and the rejoins this run.
    split_since: Option<Ms>,
    split_leaving: bool,
    split_rejoins: u32,
    status: Shown,
    /// The account's own Hades gate spun and placed.
    spinner: GateSpinner,
    /// Held at the portal for the group board's members.
    board_hold: BoardHold,
}

impl Hades {
    /// The portal to the next stage: with more than one up, any but the way home.
    fn next_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        if world.portals.len() < 2 {
            return None;
        }
        (world.portals.iter())
            .filter(|(_, p)| !EXIT_DESIGNS.contains(&p.design))
            .find(|(id, _)| leads.get(id).is_none_or(|to| gate.maps.contains(to)))
            .map(|(_, p)| p)
    }

    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            ..Self::default()
        }
    }

    /// The status, logged when it changes.
    fn show(&mut self, what: impl Into<String>) {
        self.status.show(Self::NAME, what);
    }

    /// To a portal and through it.
    fn jump(&mut self, world: &World, portal: &Portal, now: Ms, orders: &mut Orders) {
        (self.portal_jump).jump(world, (portal.x, portal.y), now, orders);
    }

    /// Roaming round `at`, a new point within reach of it every 5 s or once off it.
    fn wait_at(&mut self, world: &World, at: (i32, i32), now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let off = distance(hero.motion.to, at) > 1.5 * WAIT_REACH;
        if !off && !due(self.roamed_at, WAIT_ROAM, now) {
            return;
        }
        self.roamed_at = Some(now);
        let reach = WAIT_REACH as i32;
        let mut step = || self.rng.below(2 * reach + 1) - reach;
        orders.move_to = Some((at.0 + step(), at.1 + step()));
    }

    /// The way home: a regular gate's portal, else the one portal there is.
    fn home_portal(world: &World) -> Option<&Portal> {
        (world.portals.values())
            .find(|p| EXIT_DESIGNS.contains(&p.design))
            .or_else(|| (world.portals.len() == 1).then(|| world.portals.values().next())?)
    }

    /// In another gate, with "Leave a wrong gate" on.
    fn wrong_gate(world: &World, profile: &Profile) -> bool {
        profile.hades.wrong_gate_exit && world.in_galaxy_gate()
    }

    /// The activation zone (a guess: the map's middle).
    fn activation(world: &World) -> (i32, i32) {
        world.middle()
    }

    /// Where it waits for the NPCs: the middle for the Emperor, else its start position on the
    /// ring, resolved once a stage.
    fn start_point(&mut self, world: &World, profile: &Profile) -> (i32, i32) {
        if let Some(at) = self.ring {
            return at;
        }
        let at = self.ring_point(world, profile);
        self.ring = Some(at);
        at
    }

    fn ring_point(&mut self, world: &World, profile: &Profile) -> (i32, i32) {
        let centre = world.middle();
        let s = &profile.hades;
        let point = match s.start_position {
            HadesStartPosition::Centre => return centre,
            HadesStartPosition::Random => {
                if self.random_point.is_none() {
                    self.random_point = Some(self.rng.below(8) as usize);
                }
                self.random_point.unwrap_or(0)
            }
            HadesStartPosition::Group => group_slot(world, 8),
            p => p as usize - HadesStartPosition::One as usize,
        };
        ring_point(centre, point, f64::from(s.start_ring_radius))
    }

    /// The hero's polarity: +1, -1, or 0.
    fn polarity(world: &World) -> i32 {
        if world.hero_has(PLUS) {
            1
        } else if world.hero_has(MINUS) {
            -1
        } else {
            0
        }
    }

    /// Players with the other polarity's effect within `range`.
    fn polarity_threats(world: &World, range: u32, now: Ms) -> Vec<(i32, i32)> {
        let Some(hero) = &world.hero else {
            return Vec::new();
        };
        let effect = match Self::polarity(world) {
            0 => return Vec::new(),
            p if p > 0 => MINUS,
            _ => PLUS,
        };
        let here = hero.motion.at(now);
        (world.ships.values())
            .filter(|s| !s.npc && s.user_id != hero.user_id)
            .filter(|s| world.has_modifier(s.user_id, effect))
            .map(|s| s.motion.at(now))
            .filter(|&at| distance(here, at) < f64::from(range))
            .collect()
    }

    /// Stage from the hero's raid gate stage, else its group's.
    fn update_stage(&mut self, world: &World, now: Ms) {
        let mine = world.raid_gate.map_or(0, |(_, s)| s);
        let stage = if (1..=3).contains(&mine) {
            mine
        } else if self.stage <= 0 {
            majority(world)
        } else {
            self.stage
        };
        if stage != self.stage {
            if stage > 0 {
                tracing::info!("{}: stage {stage}", Self::NAME);
            }
            (self.stage, self.stage_at) = (stage, now);
            (self.uber_seen, self.emperor_next) = (false, false);
        }
    }

    /// The gate's messages: three within 30 s act.
    fn messages(&mut self, world: &World, now: Ms) {
        let Some((seq, key, _)) = world.hadesgate else {
            return;
        };
        if seq == self.seen_message {
            return;
        }
        self.seen_message = seq;
        let completed = key == "msg_hadesgate_already_completed";
        // A wrong stage means nothing while the group's being disbanded.
        if !completed && self.disband {
            return;
        }
        let (debounce, what, act) = if completed {
            (
                &mut self.completed_msgs,
                "Gate already completed",
                "disbanding group",
            )
        } else {
            (&mut self.wrong_msgs, "Wrong stage", "resetting group")
        };
        if debounce.record(now) {
            tracing::info!("{}: {what} x3 - {act}", Self::NAME);
            if completed {
                self.disband = true;
            } else {
                self.wrong_stage = true;
            }
        } else {
            tracing::info!(
                "{}: {what} ({}/3) - waiting for confirmation",
                Self::NAME,
                debounce.count
            );
        }
    }

    /// Disbanding, ticked while it holds the ship: no group formed meanwhile (15 s, kept up each
    /// tick); a member leaves; the leader kicks one member a second, then leaves once they're gone
    /// or after 30 s. Whether it's done.
    fn disbanding(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        let Some(group) = &world.group else {
            tracing::info!("{}: Group disbanded - auto-invite will rebuild", Self::NAME);
            self.disband_done(orders);
            return true;
        };
        let since = *self.disband_since.get_or_insert_with(|| {
            self.disband_kicked.clear();
            now
        });
        orders.group_pause = Some(now + DISBAND_HOLD);
        let me = world.hero_id().unwrap_or(0);
        let others: Vec<_> = (group.members.iter())
            .filter(|&(&id, _)| id != me)
            .collect();
        if group.leader != me {
            tracing::info!("{}: Group already completed - leaving group", Self::NAME);
        } else if others.is_empty() {
            tracing::info!(
                "{}: All members kicked - leaving group, auto-invite will rebuild",
                Self::NAME
            );
        } else if now >= since + DISBAND_TIMEOUT {
            tracing::warn!(
                "{}: Disband timed out with {} member(s) left - leaving group anyway",
                Self::NAME,
                others.len()
            );
        } else {
            if due(self.disband_kick_at, DISBAND_KICK_GAP, now) {
                let next = others
                    .iter()
                    .find(|(id, _)| !self.disband_kicked.contains(id));
                match next {
                    Some(&(&id, m)) => {
                        self.show(format!("Disbanding group - kicking {}", m.name));
                        orders.group.push(GroupOrder::Kick(id));
                        self.disband_kicked.insert(id);
                    }
                    None => self.show(format!(
                        "Disbanding group - waiting for {} kick(s) to land",
                        others.len()
                    )),
                }
                self.disband_kick_at = Some(now);
            } else {
                self.show(format!("Disbanding group ({} left)", others.len()));
            }
            return false;
        }
        orders.group.push(GroupOrder::Leave);
        self.disband_done(orders);
        true
    }

    /// The disband over: group forming again.
    fn disband_done(&mut self, orders: &mut Orders) {
        if self.disband_since.is_some() {
            orders.group_pause = Some(0);
        }
        (self.disband, self.disband_since, self.disband_kick_at) = (false, None, None);
        self.disband_kicked.clear();
    }

    /// The wrong stage cleared.
    fn reset_done(&mut self) {
        (self.wrong_stage, self.reset_since) = (false, None);
    }

    /// The group reset on a wrong stage, ticked while it holds the ship. A member waits till no
    /// one's on another stage (the leader's sorted it out). The leader: with most of the others on
    /// another stage, kicks the ones on neither, then leaves for the re-invite; else kicks the
    /// members on another stage for 3 s, then gives the kicks 10 s all told.
    fn reset_group(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let others = || world.group_others();
        if !world.leading() {
            let stage = self.stage;
            if stage > 0 && others().any(|(_, m)| m.stage > 0 && m.stage != stage) {
                return self.show("Wrong stage - waiting for leader to resolve");
            }
            tracing::info!(
                "{}: Leader left - group aligned, auto-invite will re-invite via tag",
                Self::NAME
            );
            return self.reset_done();
        }
        let majority = majority(world);
        if majority <= 0 {
            return self.show("Wrong stage - no group stage data, waiting for user");
        }
        // Most of the others on another stage: the rest kicked, then out.
        let on_majority = others().filter(|(_, m)| m.stage == majority).count();
        if self.stage > 0 && majority != self.stage && on_majority >= MAJORITY_LEAVES {
            if let Some((&id, m)) = others().find(|(_, m)| m.stage > 0 && m.stage != majority) {
                self.show(format!(
                    "Kicking {} (stage {} != majority {majority})",
                    m.name, m.stage
                ));
                self.kick_spaced(id, now, orders);
                return;
            }
            tracing::info!(
                "{}: Leader on wrong stage (us={}, majority={majority}), leaving group, waiting for re-invite",
                Self::NAME,
                self.stage
            );
            self.show(format!(
                "Wrong stage - leaving group (majority on stage {majority})"
            ));
            orders.group.push(GroupOrder::Leave);
            self.reinvite = true;
            return self.reset_done();
        }
        let since = *self.reset_since.get_or_insert_with(|| {
            tracing::info!("{}: Kicking members on wrong stage", Self::NAME);
            now
        });
        let spent = now.saturating_sub(since);
        let stage = self.stage;
        if spent < RESET_KICKS {
            match others().find(|(_, m)| m.stage > 0 && m.stage != stage) {
                Some((&id, m)) => {
                    self.show(format!("Kicking {} (stage {} != {stage})", m.name, m.stage));
                    if self.kick_spaced(id, now, orders) {
                        self.kick_hold(id, m.stage, now, orders);
                    }
                }
                None => self.reset_done(),
            }
        } else if spent < RESET_SETTLE {
            self.show(format!(
                "Waiting for kicks to process ({}s)",
                (RESET_SETTLE - spent) / 1000
            ));
        } else {
            tracing::info!("{}: Group reset complete - resuming", Self::NAME);
            self.reset_done();
        }
    }

    /// The stuck gate: no NPCs nor portals for 90 s, a death in the radiation to reset it, given up
    /// if either shows; whether it's at it.
    fn stuck(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        let empty = world.portals.is_empty() && !world.ships.values().any(|n| n.npc);
        if !empty {
            if self.radiating {
                tracing::warn!(
                    "{}: NPCs/portals appeared - aborting radiation reset",
                    Self::NAME
                );
            }
            (self.empty_since, self.radiating) = (None, false);
            return false;
        }
        let since = *self.empty_since.get_or_insert(now);
        self.radiating |= now >= since + STUCK;
        let Some(hero) = world.hero.as_ref().filter(|_| self.radiating) else {
            return false;
        };
        self.show("Gate stuck - dying in radiation to reset");
        let to = past_nearest_edge(world, hero.motion.at(now));
        orders.stop_firing = true;
        orders.out_of_map = Some(to);
        true
    }

    /// A kick, at most once a [`KICK_GAP`]; whether it went.
    fn kick_spaced(&mut self, id: i32, now: Ms, orders: &mut Orders) -> bool {
        if !due(self.kicked_at, KICK_GAP, now) {
            return false;
        }
        self.kicked_at = Some(now);
        orders.group.push(GroupOrder::Kick(id));
        true
    }

    /// A kicked member: kept back from the invites till the stage starts, or for 15 minutes when
    /// it's on another stage (invited back when the group's there).
    fn kick_hold(&mut self, id: i32, theirs: i32, now: Ms, orders: &mut Orders) {
        self.kicked.insert(id);
        if self.stage > 0 && theirs > 0 && theirs != self.stage {
            let at = if theirs > self.stage {
                theirs
            } else {
                i32::MAX
            };
            self.held.insert(id, at);
            orders.invite_holds.push((id, now + HOLD_FOR_STAGE));
        } else {
            orders.invite_holds.push((id, Ms::MAX));
        }
    }

    /// Why a member's out of place at a stage's start.
    fn out_of_place_why(&self, world: &World, m: &crate::game::world::Member) -> Option<String> {
        if m.logged_out {
            return Some("logged out".into());
        }
        if m.map != HADES.maps[0] {
            return Some(format!("not inside the gate (map {})", m.map));
        }
        if self.stage > 0 && m.stage > 0 && m.stage != self.stage {
            return Some(format!("on stage {}, we are on {}", m.stage, self.stage));
        }
        let zone = Self::activation(world);
        (distance(m.at, zone) > ACTIVATION_ZONE).then(|| "outside the activation zone".into())
    }

    /// The leader's kicks while a stage waits to start, and the invites back once it does.
    fn stragglers(
        &mut self,
        world: &World,
        profile: &Profile,
        waiting: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let leader = world.leading();
        if !waiting {
            let started = std::mem::take(&mut self.waiting);
            self.out_of_place.clear();
            if started && leader {
                let back: Vec<i32> = (self.kicked.iter())
                    .filter(|id| !self.held.contains_key(id))
                    .copied()
                    .collect();
                if !self.kicked.is_empty() {
                    for &id in &back {
                        orders.invite_holds.push((id, 0));
                        orders.group.push(GroupOrder::InviteId(id));
                    }
                    let later = if self.held.is_empty() {
                        String::new()
                    } else {
                        format!(", {} on another stage later", self.held.len())
                    };
                    tracing::info!(
                        "{}: Stage started - invited {} kicked member(s) back{later}",
                        Self::NAME,
                        back.len()
                    );
                }
                let stage = self.stage;
                let due: Vec<i32> = (self.held.iter())
                    .filter(|&(_, &at)| stage >= at)
                    .map(|(&id, _)| id)
                    .collect();
                for id in due {
                    self.held.remove(&id);
                    orders.invite_holds.push((id, 0));
                    orders.group.push(GroupOrder::InviteId(id));
                    tracing::info!(
                        "{}: Stage {stage} started - invited member {id} back (it was waiting on it)",
                        Self::NAME
                    );
                }
            }
            if started {
                self.kicked.clear();
            }
            return;
        }
        self.waiting = true;
        if !leader {
            self.out_of_place.clear();
            return;
        }
        let s = &profile.hades;
        for (&id, m) in world.group_others() {
            if self.kicked.contains(&id) {
                continue;
            }
            let Some(why) = self.out_of_place_why(world, m) else {
                self.out_of_place.remove(&id);
                continue;
            };
            let since = *self.out_of_place.entry(id).or_insert(now);
            let limit = if why.starts_with("outside the activation zone") {
                s.kick_stragglers_s
            } else {
                s.kick_elsewhere_s
            };
            if limit == 0 || now.saturating_sub(since) < secs(limit) {
                continue;
            }
            self.out_of_place.remove(&id);
            orders.group.push(GroupOrder::Kick(id));
            self.kick_hold(id, m.stage, now, orders);
            tracing::info!(
                "{}: Kicked {} - {why} for {}s while the stage waited",
                Self::NAME,
                m.name,
                now.saturating_sub(since) / 1000
            );
        }
    }

    /// Outside, the group's members on another raid stage than this ship's: not going in for 30 s
    /// at most, the game putting the group on two stages.
    fn mixed(&mut self, world: &World, now: Ms) -> Option<String> {
        let me = world.hero_id().unwrap_or(0);
        let mine = world.raid_gate.map_or(0, |(_, s)| s);
        let others: Vec<_> = (world.group.iter().flat_map(|g| g.members.iter()))
            .filter(|&(&id, _)| id != me)
            .map(|(_, m)| m)
            .collect();
        let split =
            (1..=3).contains(&mine) && others.iter().any(|m| m.stage > 0 && m.stage != mine);
        if !split {
            self.mixed_since = None;
            return None;
        }
        let since = *self.mixed_since.get_or_insert_with(|| {
            let stages: Vec<String> = (others.iter())
                .map(|m| format!("{}={}", m.name, m.stage))
                .collect();
            tracing::info!(
                "{}: Not entering: the game puts this group on two stages (this ship {mine}; {}) - for 30 s at most",
                Self::NAME,
                stages.join(" ")
            );
            now
        });
        (now < since + MIXED_MAX).then(|| {
            format!(
                "Waiting - the group has ships on another Hades stage (this ship: stage {mine})"
            )
        })
    }

    /// Outside, a member lets the leader into the gate first: the leader logged in and not in it,
    /// for 20 s at most.
    fn leader_first(&mut self, world: &World, now: Ms) -> bool {
        let me = world.hero_id().unwrap_or(0);
        let leader = (world.group.as_ref())
            .filter(|g| g.leader != me)
            .and_then(|g| g.members.get(&g.leader))
            .filter(|m| !m.logged_out && m.map != HADES.maps[0]);
        let Some(leader) = leader else {
            self.leader_first = None;
            return false;
        };
        let (since, gave_up) = self.leader_first.get_or_insert_with(|| {
            tracing::info!(
                "{}: Letting the group leader {} (on map {}) into the gate first",
                Self::NAME,
                leader.name,
                leader.map
            );
            (now, false)
        });
        if now < *since + LEADER_FIRST {
            return true;
        }
        if !*gave_up {
            *gave_up = true;
            tracing::info!(
                "{}: The group leader {} has not entered in 20 s - going in without it",
                Self::NAME,
                leader.name
            );
        }
        false
    }

    /// The run's over: the members waiting on a stage invited back.
    fn run_over(&mut self, world: &World, orders: &mut Orders) {
        let leader = world.leading();
        if !self.held.is_empty() {
            for &id in self.held.keys() {
                orders.invite_holds.push((id, 0));
                if leader {
                    orders.group.push(GroupOrder::InviteId(id));
                }
            }
            tracing::info!(
                "{}: Run over - invited {} member(s) back for the next one",
                Self::NAME,
                self.held.len()
            );
            self.held.clear();
        }
        for &id in &self.kicked {
            orders.invite_holds.push((id, 0));
        }
        self.kicked.clear();
        self.out_of_place.clear();
        self.waiting = false;
        self.pinned = false;
        self.random_point = None;
        (self.split_since, self.split_leaving, self.split_rejoins) = (None, false, 0);
        // The stage and the run's flags gone with it.
        (self.stage, self.stage_at, self.reinvite) = (0, 0, false);
        self.reset_done();
        self.disband_done(orders);
        (self.completed_msgs, self.wrong_msgs) = Default::default();
        (self.sticky, self.ish_fired) = (None, false);
        (self.lost_leader, self.no_group) = (None, None);
        (self.empty_since, self.radiating) = (None, false);
    }

    /// The group split over two copies of the gate, with no NPCs about: members on the map not seen
    /// while both they and the hero are at the activation zone are in another copy. This copy's
    /// left by its home portal to land in theirs, or the leader kicks them, or it waits; whether
    /// it's busy with it.
    fn split(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        if self.split_leaving {
            if let Some(p) = Self::home_portal(world).cloned() {
                self.show("Group split over two gates - leaving this one to join the group");
                self.jump(world, &p, now, orders);
                return true;
            }
            self.split_leaving = false;
            return false;
        }
        let (Some(group), Some(hero)) = (&world.group, &world.hero) else {
            (self.split_since, self.split_leaving) = (None, false);
            return false;
        };
        let me = hero.user_id;
        let zone = Self::activation(world);
        let near = distance(hero.motion.at(now), zone) <= ACTIVATION_ZONE;
        let (mut here, mut absent) = (Vec::new(), Vec::new());
        let map = world.map_id;
        for (&id, m) in group
            .members
            .iter()
            .filter(|&(&id, m)| id != me && !m.logged_out && Some(m.map) == map)
        {
            if world.ships.contains_key(&id) {
                here.push(id);
            } else if near && distance(m.at, zone) <= ACTIVATION_ZONE {
                absent.push(id);
            }
        }
        if absent.is_empty() {
            self.split_since = None;
            return false;
        }
        let since = *self.split_since.get_or_insert_with(|| {
            tracing::info!(
                "{}: Group split - {} here, {} in another copy of the gate",
                Self::NAME,
                here.len() + 1,
                absent.len()
            );
            now
        });
        let action = split_action(
            now - since,
            (me, group.leader),
            &here,
            &absent,
            self.split_rejoins,
            MIN_GROUP,
        );
        match action {
            Split::None => false,
            Split::Leave => {
                self.split_rejoins += 1;
                (self.split_since, self.split_leaving) = (None, true);
                tracing::info!(
                    "{}: Group split ({} here, {} there) - leaving this copy of the gate (rejoin {})",
                    Self::NAME,
                    here.len() + 1,
                    absent.len(),
                    self.split_rejoins
                );
                true
            }
            Split::Kick => {
                absent.retain(|id| !self.kicked.contains(id));
                for &id in &absent {
                    tracing::info!(
                        "{}: Kicking {} - in another copy of the gate",
                        Self::NAME,
                        group.members.get(&id).map_or("", |m| m.name.as_str())
                    );
                    orders.group.push(GroupOrder::Kick(id));
                    self.kick_hold(id, 0, now, orders);
                }
                false
            }
            Split::Wait => {
                self.show(format!(
                    "{} of the group in another copy of the gate - waiting",
                    absent.len()
                ));
                false
            }
        }
    }

    /// The Uber down, no Emperor yet: the Emperor's next.
    fn emperor(&mut self, world: &World) {
        let names = world
            .ships
            .values()
            .filter(|n| n.npc)
            .map(|n| n.name.as_str());
        let (uber_seen, next) = emperor_phase(names, self.uber_seen);
        if next && !self.emperor_next {
            tracing::info!(
                "{}: Uber down - heading to the centre for the Emperor",
                Self::NAME
            );
        }
        (self.uber_seen, self.emperor_next) = (uber_seen, next);
    }

    /// The sticky bomb on the hero, with ISH on: ISH-01 after the delay, once.
    fn sticky_bomb(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.hades;
        let on = world.hero_has(STICKY_BOMB);
        if !s.ish_enabled || !on {
            (self.sticky, self.ish_fired) = (None, false);
            return;
        }
        let since = *self.sticky.get_or_insert_with(|| {
            tracing::info!(
                "{}: Sticky bomb detected, ISH in {}ms",
                Self::NAME,
                s.ish_delay_ms
            );
            now
        });
        // Once, after the delay, whether it's ready or not.
        if !self.ish_fired && now >= since + Ms::from(s.ish_delay_ms) {
            self.ish_fired = true;
            orders.use_items.push(ISH.to_owned());
            tracing::info!("{}: ISH fired for sticky bomb", Self::NAME);
        }
    }

    /// The NPC attacked this near, its hull and its shield unchanged for 20 s: a ghost; not
    /// attacking it, or farther, the watch starts again.
    fn ghost(&mut self, world: &World, now: Ms) -> bool {
        let here = world.hero_at(now);
        let target = (world.attacking).and_then(|id| world.ships.get(&id));
        let Some(n) = target
            .filter(|n| n.npc)
            .filter(|n| here.is_some_and(|at| distance(at, n.motion.at(now)) <= GHOST_REACH))
        else {
            self.ghost = None;
            return false;
        };
        let hull = (
            n.hull.map_or(-1, |(hp, _)| hp),
            n.shield.map_or(-1, |(s, _)| s),
        );
        match self.ghost {
            Some((id, was, since)) if id == n.user_id && was == hull => {
                if now >= since + GHOST {
                    self.ghost = None;
                    return true;
                }
            }
            _ => self.ghost = Some((n.user_id, hull, now)),
        }
        false
    }
}

/// Point `index` of the ring round `centre` (the bearings, every 45° from east, a guess).
fn ring_point(centre: (i32, i32), index: usize, radius: f64) -> (i32, i32) {
    point(centre, (index % 8) as f64 * 45f64.to_radians(), radius)
}

/// The stage most of the other members are on, 0 if none says.
fn majority(world: &World) -> i32 {
    let me = world.hero_id().unwrap_or(0);
    let mut counts = [0; 4];
    let others = (world.group.iter()).flat_map(|g| g.members.iter());
    for (_, m) in others.filter(|&(&id, _)| id != me) {
        if (1..=3).contains(&m.stage) {
            counts[m.stage as usize] += 1;
        }
    }
    let mut best = 0;
    for stage in 1..=3 {
        if counts[stage] > counts[best] {
            best = stage;
        }
    }
    best as i32
}

/// The Uber seen this stage, and the Emperor next: the Uber seen and gone, no Emperor.
fn emperor_phase<'a>(names: impl Iterator<Item = &'a str>, uber_seen: bool) -> (bool, bool) {
    let (mut uber, mut boss) = (false, false);
    for name in names {
        if name.contains(SPORE) {
            continue;
        }
        boss |= name.contains(BOSS);
        uber |= name.contains(UBER);
    }
    let seen = uber_seen || uber;
    (seen && !boss, seen && !uber && !boss)
}

/// `(x, y)` kept `SIDE_EDGE` inside a map of `size`.
fn inside_map((x, y): (f64, f64), (w, h): (i32, i32)) -> (i32, i32) {
    let (w, h) = (f64::from(w), f64::from(h));
    (
        x.clamp(SIDE_EDGE, (w - SIDE_EDGE).max(SIDE_EDGE)) as i32,
        y.clamp(SIDE_EDGE, (h - SIDE_EDGE).max(SIDE_EDGE)) as i32,
    )
}

/// Where to fight the boss from on the hero's polarity's side: the side is west of it for +, east
/// for −; from the hero's bearing round the boss a step of 60° at a time (clockwise), straight to
/// the side once within a step of it, `SIDE_REACH` from the boss.
fn polarity_side(hero: (i32, i32), npc: (i32, i32), polarity: i32, size: (i32, i32)) -> (i32, i32) {
    let side = if polarity > 0 {
        std::f64::consts::PI
    } else {
        0.0
    };
    let bearing = bearing(npc, hero);
    let off = (bearing - side).to_degrees().rem_euclid(360.0).to_radians();
    let to = if off <= SIDE_STEP {
        side
    } else {
        bearing - SIDE_STEP
    };
    let (nx, ny) = (f64::from(npc.0), f64::from(npc.1));
    inside_map(
        (nx + to.cos() * SIDE_REACH, ny + to.sin() * SIDE_REACH),
        size,
    )
}

/// Where to fight an NPC from to push it to the middle: `SIDE_REACH` beyond it, away from the
/// middle; none with it there already.
fn push_to_centre(npc: (i32, i32), size: (i32, i32)) -> Option<(i32, i32)> {
    let (cx, cy) = (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
    let (dx, dy) = (f64::from(npc.0) - cx, f64::from(npc.1) - cy);
    let d = dx.hypot(dy);
    if d < CENTRED {
        return None;
    }
    let (nx, ny) = (f64::from(npc.0), f64::from(npc.1));
    Some(inside_map(
        (nx + dx / d * SIDE_REACH, ny + dy / d * SIDE_REACH),
        size,
    ))
}

/// Away from the threats: 600 on along their summed push (1/distance), kept off the edge.
fn flee_point(here: (i32, i32), threats: &[(i32, i32)], size: (i32, i32)) -> Option<(i32, i32)> {
    let first = *threats.first()?;
    let (mut dx, mut dy) = (0.0, 0.0);
    for &(x, y) in threats {
        let (ax, ay) = (f64::from(here.0 - x), f64::from(here.1 - y));
        let d = ax.hypot(ay).max(1.0);
        dx += ax / d / d;
        dy += ay / d / d;
    }
    if dx.hypot(dy) < 1e-6 {
        (dx, dy) = (f64::from(here.0 - first.0), f64::from(here.1 - first.1));
        if dx.hypot(dy) < 1e-6 {
            (dx, dy) = (1.0, 0.0);
        }
    }
    let len = dx.hypot(dy);
    let clamp = |v: f64, max: i32| v.clamp(FLEE_EDGE, (f64::from(max) - FLEE_EDGE).max(FLEE_EDGE));
    Some((
        clamp(f64::from(here.0) + dx / len * FLEE_STEP, size.0) as i32,
        clamp(f64::from(here.1) + dy / len * FLEE_STEP, size.1) as i32,
    ))
}

impl GateKind for Hades {
    const NAME: &'static str = "hades";
    const UNHEEDED_EXITS: &'static [&'static str] = &["Stuck Detector"];

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world
            .map_id
            .filter(|m| HADES.maps.contains(m))
            .map(|_| &HADES)
    }

    /// Each tick: the gate's messages, its gate spun, the group disbanded on one, the run's end.
    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.status.now = None;
        self.messages(world, now);
        (self.spinner).tick(world, &profile.hades.spin, &["hades"], now, orders);
        // A new map, or no group: the gate's errors seen till now are stale.
        let map_changed = self.last_map.is_some() && self.last_map != world.map_id;
        if map_changed {
            // A stage's grace starts again; the ring's point and a random one picked again.
            (self.stage_at, self.ring, self.random_point) = (now, None, None);
            (self.empty_since, self.radiating) = (None, false);
        }
        self.last_map = world.map_id;
        if map_changed || world.group.is_none() {
            (self.completed_msgs, self.wrong_msgs) = Default::default();
            if self.wrong_stage {
                let why = if map_changed {
                    "Map changed"
                } else {
                    "No group"
                };
                tracing::info!("{}: {why} - clearing stale gate error flags", Self::NAME);
                self.wrong_stage = false;
            }
        }
        let inside = self.inside(world).is_some();
        if self.was_inside && !inside {
            self.arrived = None;
            // Home, not to wait for a re-invite: the run's over.
            if world.map_id.is_some_and(|m| HOME_MAPS.contains(&m)) && !self.reinvite {
                tracing::info!(
                    "{}: Gate completed (teleported from Hades to home map)",
                    Self::NAME
                );
                self.run_over(world, orders);
            }
        }
        self.was_inside = inside;
        self.ran |= inside;
        if self.disband && !self.disbanding(world, now, orders) {
            return true;
        }
        // On an X-1 out of a group a while: a reconnect, to refresh the state.
        if world.map_id.is_some_and(|m| HOME_MAPS.contains(&m)) && world.group.is_none() {
            let since = *self.no_group.get_or_insert(now);
            let wait = (NO_GROUP << self.no_group_reconnects.min(5)).min(NO_GROUP_MOST);
            if now >= since + wait {
                tracing::info!(
                    "{}: No group for {}s on home map, reconnecting to refresh state",
                    Self::NAME,
                    wait / 1000
                );
                self.no_group = None;
                self.no_group_reconnects += 1;
                orders.recover = Some(crate::api::Recovery::Reconnect);
                return true;
            }
        } else {
            self.no_group = None;
            if world.group.is_some() {
                self.no_group_reconnects = 0;
            }
        }
        false
    }

    /// The P.E.T. put away while a stage waits to start, and outside after a run (the engine's on
    /// leaving); out as the page says otherwise in the gate.
    fn pet_away(&self, world: &World) -> bool {
        match self.inside(world) {
            Some(_) => self.waiting,
            None => self.ran,
        }
    }

    /// On the group board as Hades, at its stage (0 outside).
    fn board(&self, world: &World) -> Option<(BoardGate, i32)> {
        let stage = if self.inside(world).is_some() {
            self.stage.max(0)
        } else {
            0
        };
        Some((BoardGate::Hades, stage))
    }

    /// Out of another gate first ("Leave a wrong gate").
    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        _f: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        if Self::wrong_gate(world, profile) {
            let portal = (world.portals.values())
                .find(|p| EXIT_DESIGNS.contains(&p.design))
                .or_else(|| world.portals.values().next())
                .cloned();
            match portal {
                Some(p) => {
                    self.show("Wrong gate, jumping out");
                    self.jump(world, &p, now, orders);
                }
                // No portal out yet: the wave fought till it spawns.
                None if world.ships.values().any(|n| n.npc) => {
                    return Outside::Fight("Wrong gate, killing NPCs until portal spawns".into());
                }
                None => self.show("Wrong gate, waiting for portal"),
            }
            return Outside::Took;
        }
        let size = world.group.as_ref().map_or(0, |g| g.members.len());
        let me = world.hero_id().unwrap_or(0);
        if self.reinvite {
            let majority = majority(world);
            if world.group.is_some() && (majority <= 0 || majority == self.stage) {
                tracing::info!("{}: Re-invited and stage aligned, resuming", Self::NAME);
                self.reinvite = false;
            } else if profile.group.invite_tag.is_none() && world.board.leader(me).is_none() {
                return Outside::Wait("WARNING: No INVITE_TAG set - cannot be re-invited!".into());
            } else {
                return Outside::Wait(format!(
                    "Waiting for group re-invite (stage {})",
                    self.stage
                ));
            }
        }
        let Some(hero) = &world.hero else {
            return Outside::Took;
        };
        let Some(entry) = home_map(hero.faction) else {
            return Outside::Wait("waiting for the hero's faction".into());
        };
        if world.map_id != Some(entry) {
            self.show(format!("Traveling to {}", map_name(entry)));
            return Outside::Go(&HADES);
        }
        if let Some(wait) = self.mixed(world, now) {
            return Outside::Wait(wait);
        }
        if size < MIN_GROUP {
            return Outside::Wait(format!(
                "Waiting for group ({size}/{MIN_GROUP}) before entering"
            ));
        }
        if let Some(wait) = self.board_hold.wait(world, now) {
            return Outside::Wait(wait);
        }
        if self.leader_first(world, now) {
            return Outside::Wait("Waiting for the group leader to enter first".into());
        }
        if (world.portals.values()).any(|p| Entry::Portal(p.design) == HADES.entry) {
            self.show("Jumping into Hades");
        } else {
            self.show("Waiting for Hades portal on X-1");
        }
        Outside::Go(&HADES)
    }

    fn waiting_portal(&self, _world: &World) -> String {
        "Waiting for Hades portal on X-1".into()
    }

    /// The company's X-1; none in another gate (left by itself) or waiting for a re-invite.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        let elsewhere = world.in_galaxy_gate();
        if elsewhere || self.reinvite {
            return None;
        }
        world.hero.as_ref().and_then(|h| home_map(h.faction))
    }

    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            // Not while the Emperor's awaited, nor before a stage's portal: the group's waiting.
            collect_boxes: !self.emperor_next,
            collect_before_jump: false,
            end_gate: None,
            // Its own (`stuck`).
            stuck_reset: None,
        }
    }

    fn repair_range(&self, _world: &World, profile: &Profile) -> Option<(u32, u32)> {
        Some((
            profile.hades.repair_from_percent,
            profile.hades.repair_until_percent,
        ))
    }

    /// Never home by itself: the server takes it there at the end.
    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        _npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        WayOn::by(self.next_portal(world, gate, leads))
    }

    fn jump_with_npcs(&self) -> bool {
        false
    }

    /// Fighting the boss with a polarity: from its side; an NPC pushed to the middle: from beyond
    /// it.
    fn hold(&self, world: &World, target: Option<i32>, now: Ms) -> Option<(i32, i32)> {
        let npc = world.ships.get(&target?)?;
        let at = npc.motion.at(now);
        let polarity = Self::polarity(world);
        if polarity != 0 && npc.name.contains(BOSS) {
            let hero = world.hero_at(now)?;
            return Some(polarity_side(hero, at, polarity, world.size()));
        }
        if npc.name.contains(PUSHED) {
            return push_to_centre(at, world.size());
        }
        None
    }

    /// The spores (`PASSIVE`).
    fn skip_npcs(&self, world: &World, _profile: &Profile, _now: Ms) -> Vec<i32> {
        (world.ships.values())
            .filter(|n| n.npc && n.name.contains(SPORE))
            .map(|n| n.user_id)
            .collect()
    }

    /// The middle for the Emperor, else its start position.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        if self.emperor_next {
            return world.middle();
        }
        self.idle.unwrap_or(world.middle())
    }

    /// Inside: its fixes, the stage, the group; true while it has the ship (waiting after a jump,
    /// for a re-invite, for a stage to start, fleeing the polarity).
    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.hades;
        let arrived = *self.arrived.get_or_insert(now);
        let npcs = (world.ships.values()).any(|n| n.npc && !n.name.contains(SPORE));
        // A wrong stage with the wave up: the stage is evidently on, nothing to reset.
        if s.group_reset_on_error && self.wrong_stage {
            if !npcs {
                self.reset_group(world, now, orders);
                return true;
            }
            self.reset_done();
            self.wrong_msgs = Debounce::default();
        }
        if s.ghost_npc_reconnect && self.ghost(world, now) {
            self.show("Ghost NPC detected - reconnecting");
            orders.recover = Some(crate::api::Recovery::Reconnect);
            return true;
        }
        if s.stuck_gate_radiation_death && self.stuck(world, now, orders) {
            return true;
        }
        let portals = world.portals.len();
        if !npcs && portals == 0 && now < arrived + Ms::from(s.arrival_wait_ms) {
            orders.mode = Some(profile.configs.roam);
            self.show("Landed - waiting before moving");
            return true;
        }
        self.update_stage(world, now);
        self.emperor(world);
        self.sticky_bomb(world, profile, now, orders);
        if npcs {
            // The ring's point resolved again for the next stage's wait.
            self.ring = None;
        }
        self.idle = Some(self.start_point(world, profile));
        if self.pinned && portals > 0 {
            self.pinned = false;
        }
        // Home to wait for the re-invite.
        let me = world.hero_id().unwrap_or(0);
        let leader_inside = world.group.as_ref().is_some_and(|g| {
            g.leader == me
                || (g.members.get(&g.leader)).is_some_and(|m| HADES.maps.contains(&m.map))
        });
        if !self.reinvite && !leader_inside && !npcs {
            let since = *self.lost_leader.get_or_insert(now);
            if now >= since + LOST_LEADER {
                tracing::info!(
                    "{}: No group leader inside the gate for 20s, jumping out to wait for re-invite",
                    Self::NAME
                );
                (self.reinvite, self.lost_leader) = (true, None);
            }
        } else {
            self.lost_leader = None;
        }
        if self.reinvite {
            if leader_inside {
                tracing::info!("{}: Group leader back inside, resuming", Self::NAME);
                self.reinvite = false;
            } else {
                match Self::home_portal(world).cloned() {
                    Some(p) => {
                        self.show("Jumping home to wait for re-invite");
                        orders.mode = Some(profile.configs.roam);
                        self.jump(world, &p, now, orders);
                    }
                    None => self.show("Waiting for a portal home"),
                }
                return true;
            }
        }
        if s.split_instance_rejoin && !npcs && self.split(world, now, orders) {
            return true;
        } else if npcs || !s.split_instance_rejoin {
            self.split_since = None;
        }
        // A stage's start: the map clear, the way home the one portal.
        let waiting = portals == 1 && !npcs;
        self.stragglers(world, profile, waiting, now, orders);
        if waiting {
            if self.stage > 0
                && now >= self.stage_at + STAGE_SETTLE
                && !self.wrong_stage
                && (world.group.iter().flat_map(|g| g.members.iter()))
                    .any(|(&id, m)| id != me && m.stage > 0 && m.stage != self.stage)
            {
                tracing::warn!(
                    "{}: Stage mismatch detected via raidGateStage (us={}, group={})",
                    Self::NAME,
                    self.stage,
                    majority(world)
                );
                self.wrong_stage = true;
            }
            let size = world.group.as_ref().map_or(0, |g| g.members.len());
            let leader = world.leading();
            orders.mode = Some(profile.configs.roam);
            if s.wait_players && self.kicked.is_empty() && leader && size < MAX_GROUP {
                self.show(format!("Waiting for group ({size}/{MAX_GROUP})"));
                let at = self.idle.unwrap_or_else(|| Self::activation(world));
                self.wait_at(world, at, now, orders);
            } else {
                self.show("Moving to activation zone");
                self.wait_at(world, Self::activation(world), now, orders);
            }
            return true;
        }
        // Away from the other polarity, low on hull, with no portal up.
        let hp = world.hero_hull();
        let range = s.polarity_safe_distance + if self.fleeing { POLARITY_HYSTERESIS } else { 0 };
        let threats = Self::polarity_threats(world, range, now);
        self.fleeing = portals == 0
            && s.polarity_flee
            && Self::polarity(world) != 0
            && hp < POLARITY_HP
            && !threats.is_empty();
        if self.fleeing {
            let sign = if Self::polarity(world) > 0 { "+" } else { "-" };
            self.show(format!("Fleeing polarity! (sign={sign})"));
            orders.mode = Some(profile.configs.roam);
            let wide =
                Self::polarity_threats(world, s.polarity_safe_distance + POLARITY_HYSTERESIS, now);
            if let Some(hero) = &world.hero
                && let Some(to) = flee_point(hero.motion.at(now), &wide, world.size())
            {
                orders.move_to = Some(to);
            }
            return true;
        }
        false
    }

    /// The end-of-gate config pinned with the boss low, and what it's at.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.hades;
        if orders.jump {
            // A stage's grace starts again.
            self.stage_at = now;
        }
        let boss = (world.ships.values()).find(|n| n.npc && n.name.contains(BOSS));
        if let Some(b) = boss
            && !self.pinned
            && world.portals.is_empty()
            && let Some((hp, max)) = b.hull
            && max > 0
            && (hp as f64) < f64::from(s.switch_end_config_percent) / 100.0 * max as f64
        {
            tracing::info!(
                "{}: Boss below {}% - locking END_GATE_CONFIG",
                Self::NAME,
                s.switch_end_config_percent
            );
            self.pinned = true;
        }
        if self.pinned && !repairing {
            orders.mode = Some(s.end_gate_config);
        }
        let npcs = (world.ships.values())
            .filter(|n| n.npc && !n.name.contains(SPORE))
            .count();
        let what = if repairing {
            "Repairing".to_owned()
        } else if orders.jump
            || (orders.move_to.is_some() && !world.portals.is_empty() && npcs == 0)
        {
            "Jumping to next stage".to_owned()
        } else if let Some(b) = boss {
            format!(
                "Fighting {}",
                if b.name.is_empty() {
                    "Emperor boss"
                } else {
                    &b.name
                }
            )
        } else if npcs > 0 {
            format!("Killing NPCs ({npcs})")
        } else if self.emperor_next {
            "Waiting for the Emperor at the centre".to_owned()
        } else if !world.portals.is_empty() {
            "Waiting for wave portal".to_owned()
        } else {
            let stage = if self.stage > 0 {
                format!("stage {}", self.stage)
            } else {
                "stage ?".to_owned()
            };
            format!("Waiting for NPCs ({stage})")
        };
        self.show(what);
    }

    /// DarkBot-style combat, without the corner rule.
    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup {
            diagnostics: profile.hades.log_combat_diagnostics,
            ..FightSetup::darkbot(false)
        }
    }

    fn status(&self) -> Option<String> {
        self.status.now.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::modules::gate::PAST_EDGE;
    use crate::game::testing::{self, ME, gate_tick, hero, spawn, with_hero};
    use crate::game::world::{Group, Member, Motion};
    use orbiter_protocol::{
        AnyPlayerAttributeModule, GroupMemberUpdateCommand, LegacyModule, Message,
        PlayerUpdateCommand, RaidGateGameStageModule, ShipCreateCommand,
    };

    /// The hero (id 1, company 1) on `map` at (1000, 1000).
    fn world(map: i32) -> World {
        with_hero(hero(map))
    }

    /// A group led by `leader`: the hero and the members (id, map, stage, where).
    fn group(world: &mut World, leader: i32, members: &[(i32, u32, i32, (i32, i32))]) {
        let member = |map, stage, at| Member {
            name: format!("m{map}"),
            map,
            stage,
            at,
            active: true,
            ..Member::default()
        };
        let mut all: BTreeMap<i32, Member> = [(ME, member(0, 0, (0, 0)))].into();
        for &(id, map, stage, at) in members {
            all.insert(id, member(map, stage, at));
        }
        world.group = Some(Group {
            leader,
            max_size: 8,
            open: false,
            members: all,
        });
    }

    fn portal(world: &mut World, id: i32, x: i32, design: i32) {
        world.portals.insert(id, Portal { x, y: 1000, design });
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32) {
        testing::npc(world, id, name, (x, 1000));
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::Hades,
            ..Profile::default()
        }
    }

    fn tick(h: &mut HadesGate, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(h, world, profile, &Setup::default(), now)
    }

    fn status(h: &HadesGate) -> String {
        h.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn the_world_keeps_the_raid_gate_stages_and_the_gate_messages() {
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 0, (0, 0))]);
        let stage = |s| {
            Some(Box::new(AnyPlayerAttributeModule::RaidGateGameStageModule(
                Box::new(RaidGateGameStageModule {
                    isInGate: true,
                    gameStage: s,
                }),
            )))
        };
        w.apply(
            &Message::PlayerUpdateCommand(PlayerUpdateCommand {
                updates: vec![stage(2)],
            }),
            0,
        );
        assert_eq!(w.raid_gate, Some((true, 2)));
        w.apply(
            &Message::GroupMemberUpdateCommand(GroupMemberUpdateCommand {
                playerId: 2,
                updates: vec![stage(3)],
            }),
            0,
        );
        let m = &w.group.as_ref().unwrap().members[&2];
        assert_eq!((m.in_gate, m.stage), (true, 3));
        let legacy = |message: &str| {
            Message::LegacyModule(LegacyModule {
                message: message.into(),
            })
        };
        w.apply(&legacy("0|A|STM|msg_hadesgate_wrong_gate_stage"), 5);
        assert_eq!(w.hadesgate, Some((1, "msg_hadesgate_wrong_gate_stage", 5)));
        w.apply(&legacy("0|A|STM|msg_hadesgate_already_completed"), 6);
        assert_eq!(w.hadesgate, Some((2, "msg_hadesgate_already_completed", 6)));
    }

    #[test]
    fn outside_it_goes_to_the_x1_waits_for_the_group_and_jumps_the_portal() {
        let profile = profile();
        let atlas = Default::default();
        let mut h = HadesGate::new(1);
        let away = world(2);
        assert_eq!(h.travel(&away, &profile, &atlas, 0), Some(1));
        tick(&mut h, &away, &profile, 0);
        assert_eq!(status(&h), "Traveling to 1-1");
        // On the X-1 alone: waiting for the group.
        let mut x1 = world(1);
        portal(&mut x1, 1, 1100, 74);
        let orders = tick(&mut h, &x1, &profile, 1000);
        assert!(!orders.jump);
        assert_eq!(status(&h), "Waiting for group (0/2) before entering");
        // Grouped: through the Hades portal, not another.
        group(&mut x1, ME, &[(2, 1, 0, (0, 0))]);
        portal(&mut x1, 2, 5000, 1);
        // A third account on the group board, going for Hades and not here yet: held for it.
        let on_board = |user_id, map, group_leader| crate::api::BoardEntry {
            account: String::new(),
            user_id,
            gate: BoardGate::Hades,
            stage: 0,
            map,
            group_leader,
            leader: false,
        };
        x1.board = crate::game::behaviours::group::Board::new(vec![
            on_board(ME, 1, ME),
            on_board(2, 1, ME),
            on_board(3, 5, 0),
        ]);
        let orders = tick(&mut h, &x1, &profile, 1500);
        assert!(!orders.jump);
        assert_eq!(status(&h), "Waiting for board (2/3 ready)");
        x1.board = Default::default();
        let orders = tick(&mut h, &x1, &profile, 2000);
        assert!(orders.jump);
        assert_eq!(status(&h), "Jumping into Hades");
        // No portal: waiting for it.
        x1.portals.clear();
        tick(&mut h, &x1, &profile, 10_000);
        assert_eq!(status(&h), "Waiting for Hades portal on X-1");
    }

    #[test]
    fn a_stage_starts_at_the_activation_zone_after_the_wait_on_landing() {
        let mut profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 1, (0, 0))]);
        w.raid_gate = Some((true, 1));
        assert!(h.in_gate(&w));
        // Just in, nothing there: still a while, on the roam config.
        let orders = tick(&mut h, &w, &profile, 0);
        assert_eq!(orders.move_to, None);
        assert_eq!(orders.mode, Some(profile.configs.roam));
        assert_eq!(status(&h), "Landed - waiting before moving");
        // The way home the one portal, no NPCs: a stage's start, to the activation zone.
        portal(&mut w, 1, 900, 1);
        let orders = tick(&mut h, &w, &profile, 3000);
        let (width, height) = w.size();
        let near =
            |to: Option<(i32, i32)>, at| to.is_some_and(|to| distance(to, at) <= 1.5 * WAIT_REACH);
        assert!(near(orders.move_to, (width / 2, height / 2)));
        assert!(!orders.jump);
        assert_eq!(status(&h), "Moving to activation zone");
        // The P.E.T. put away while the stage waits to start.
        assert!(h.pet_away(&w));
        // "Wait for players", leading a group short of full: at its start position.
        profile.hades.wait_players = true;
        let orders = tick(&mut h, &w, &profile, 4000);
        assert_eq!(status(&h), "Waiting for group (2/8)");
        let at = ring_point((width / 2, height / 2), 0, 1700.0);
        assert!(near(orders.move_to, at));
    }

    #[test]
    fn of_a_group_split_over_two_copies_the_leaders_stays_the_others_leave() {
        // The leader there: leave. The leader here: the other side leaves.
        assert!(leaves_split(ME, 2, &[], &[2]));
        assert!(!leaves_split(ME, ME, &[], &[2]));
        assert!(!leaves_split(ME, 3, &[3], &[2]));
        // No leader on either: the smaller side, else the side without the lowest id.
        assert!(leaves_split(ME, 9, &[], &[2, 3]));
        assert!(!leaves_split(ME, 9, &[4], &[2]));
        assert!(leaves_split(5, 9, &[4], &[2, 3]));
        assert!(!leaves_split(2, 9, &[4], &[3, 5]));
        assert!(leaves_split(4, 9, &[5], &[2, 6]));
        // Settled first; leaving at most 3 times; the leader kicks with enough of the group here.
        let split =
            |since, leader, rejoins| split_action(since, (ME, leader), &[3], &[2], rejoins, 2);
        assert_eq!(split(7_999, 2, 0), Split::None);
        assert_eq!(split(8_000, 2, 0), Split::Leave);
        assert_eq!(split(8_000, 2, 3), Split::Wait);
        assert_eq!(split(8_000, ME, 0), Split::Kick);
        assert_eq!(split(45_000, ME, 0), Split::Leave);
        assert_eq!(split(45_000, ME, 3), Split::Kick);
        assert_eq!(split(8_000, 3, 0), Split::Wait);
    }

    #[test]
    fn split_from_the_leader_it_leaves_this_copy_by_the_way_home() {
        let mut profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        let (width, height) = w.size();
        let zone = (width / 2, height / 2);
        w.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand {
                x: zone.0,
                y: zone.1,
            }),
            0,
        );
        // The leader at the zone too, but not seen: in another copy.
        group(&mut w, 2, &[(2, 203, 1, zone)]);
        w.raid_gate = Some((true, 1));
        portal(&mut w, 1, zone.0 + 100, 1);
        tick(&mut h, &w, &profile, 3000);
        tick(&mut h, &w, &profile, 4000);
        assert_ne!(
            status(&h),
            "Group split over two gates - leaving this one to join the group"
        );
        tick(&mut h, &w, &profile, 12_000);
        let orders = tick(&mut h, &w, &profile, 12_500);
        assert_eq!(
            status(&h),
            "Group split over two gates - leaving this one to join the group"
        );
        assert_eq!(orders.move_to, Some((zone.0 + 100, 1000)));
        // Off: nothing of it.
        profile.hades.split_instance_rejoin = false;
        let mut h = HadesGate::new(1);
        tick(&mut h, &w, &profile, 3000);
        tick(&mut h, &w, &profile, 12_000);
        tick(&mut h, &w, &profile, 12_500);
        assert_ne!(
            status(&h),
            "Group split over two gates - leaving this one to join the group"
        );
    }

    #[test]
    fn the_leader_kicks_a_straggler_and_invites_it_back_as_the_stage_starts() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        let (width, height) = w.size();
        let zone = (width / 2, height / 2);
        // 2 at the zone, 3 away from it, 4 outside the gate.
        group(
            &mut w,
            ME,
            &[(2, 203, 1, zone), (3, 203, 1, (0, 0)), (4, 1, 0, (0, 0))],
        );
        w.raid_gate = Some((true, 1));
        portal(&mut w, 1, 900, 1);
        tick(&mut h, &w, &profile, 3000);
        // 4 after 15 s, 3 after 45 s; 2 never.
        let orders = tick(&mut h, &w, &profile, 18_000);
        assert_eq!(orders.group, [GroupOrder::Kick(4)]);
        assert_eq!(orders.invite_holds, [(4, Ms::MAX)]);
        w.group.as_mut().unwrap().members.remove(&4);
        assert!(tick(&mut h, &w, &profile, 30_000).group.is_empty());
        let orders = tick(&mut h, &w, &profile, 48_000);
        assert_eq!(orders.group, [GroupOrder::Kick(3)]);
        w.group.as_mut().unwrap().members.remove(&3);
        // The stage starts (NPCs come): both invited back, their holds off.
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 3000);
        let orders = tick(&mut h, &w, &profile, 50_000);
        assert_eq!(
            orders.group[..2],
            [GroupOrder::InviteId(3), GroupOrder::InviteId(4)]
        );
        assert!(orders.invite_holds.contains(&(3, 0)) && orders.invite_holds.contains(&(4, 0)));
    }

    #[test]
    fn a_member_on_a_later_stage_waits_for_the_group_to_get_there() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 3, (0, 0))]);
        w.raid_gate = Some((true, 2));
        portal(&mut w, 1, 900, 1);
        tick(&mut h, &w, &profile, 3000);
        let orders = tick(&mut h, &w, &profile, 19_000);
        assert_eq!(orders.group, [GroupOrder::Kick(2)]);
        assert_eq!(orders.invite_holds, [(2, 19_000 + HOLD_FOR_STAGE)]);
        w.group.as_mut().unwrap().members.remove(&2);
        // Stage 2 starts: not yet; stage 3's start: invited back.
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 3000);
        assert!(tick(&mut h, &w, &profile, 20_000).group.is_empty());
        w.ships.clear();
        w.raid_gate = Some((true, 3));
        tick(&mut h, &w, &profile, 30_000);
        npc(&mut w, 11, "-=[ Hades Lordakium ]=-", 3000);
        let orders = tick(&mut h, &w, &profile, 31_000);
        assert_eq!(orders.group, [GroupOrder::InviteId(2)]);
    }

    #[test]
    fn with_no_leader_inside_it_goes_home_for_the_re_invite() {
        let mut profile = profile();
        profile.group.invite_tag = Some("hades".into());
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, 2, &[(2, 1, 1, (0, 0))]);
        w.raid_gate = Some((true, 1));
        portal(&mut w, 1, 1050, 1);
        portal(&mut w, 2, 5000, 0);
        tick(&mut h, &w, &profile, 3000);
        tick(&mut h, &w, &profile, 22_000);
        let orders = tick(&mut h, &w, &profile, 23_500);
        assert!(orders.jump);
        assert_eq!(status(&h), "Jumping home to wait for re-invite");
        // Home, out of the group: waiting for it, not going back in.
        let mut home = world(1);
        portal(&mut home, 1, 1100, 74);
        let orders = tick(&mut h, &home, &profile, 30_000);
        assert!(!orders.jump);
        assert_eq!(status(&h), "Waiting for group re-invite (stage 1)");
        assert_eq!(h.travel(&home, &profile, &Default::default(), 30_000), None);
        // Re-invited, the group on our stage: in again.
        group(&mut home, 2, &[(2, 203, 1, (0, 0))]);
        let orders = tick(&mut h, &home, &profile, 31_000);
        assert!(orders.jump);
    }

    #[test]
    fn the_gate_said_done_three_times_disbands_the_group() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(1);
        group(&mut w, ME, &[(2, 1, 0, (0, 0)), (3, 1, 0, (0, 0))]);
        for (seq, at) in [(1, 0), (2, 1000)] {
            w.hadesgate = Some((seq, "msg_hadesgate_already_completed", at));
            assert!(tick(&mut h, &w, &profile, at).group.is_empty());
        }
        w.hadesgate = Some((3, "msg_hadesgate_already_completed", 2000));
        // The leader: one kick a second, no group formed meanwhile.
        let orders = tick(&mut h, &w, &profile, 2000);
        assert_eq!(orders.group, [GroupOrder::Kick(2)]);
        assert_eq!(orders.group_pause, Some(2000 + DISBAND_HOLD));
        assert_eq!(status(&h), "Disbanding group - kicking m1");
        // A wrong stage meanwhile counts for nothing.
        for seq in 4..=6 {
            w.hadesgate = Some((seq, "msg_hadesgate_wrong_gate_stage", 2500));
            tick(&mut h, &w, &profile, 2500);
        }
        assert!(!h.kind().wrong_stage);
        assert_eq!(
            tick(&mut h, &w, &profile, 3000).group,
            [GroupOrder::Kick(3)]
        );
        let orders = tick(&mut h, &w, &profile, 4000);
        assert!(orders.group.is_empty());
        assert_eq!(
            status(&h),
            "Disbanding group - waiting for 2 kick(s) to land"
        );
        // The kicks landed: it leaves, group forming again.
        group(&mut w, ME, &[]);
        let orders = tick(&mut h, &w, &profile, 5000);
        assert_eq!(orders.group, [GroupOrder::Leave]);
        assert_eq!(orders.group_pause, Some(0));
        // Kicks that never land: it leaves anyway after 30 s.
        let mut h = HadesGate::new(1);
        group(&mut w, ME, &[(2, 1, 0, (0, 0))]);
        h.kind_mut().disband = true;
        assert_eq!(tick(&mut h, &w, &profile, 0).group, [GroupOrder::Kick(2)]);
        assert!(tick(&mut h, &w, &profile, 29_000).group.is_empty());
        assert_eq!(
            tick(&mut h, &w, &profile, 30_000).group,
            [GroupOrder::Leave]
        );
        // A member just leaves.
        let mut h = HadesGate::new(1);
        group(&mut w, 2, &[(2, 1, 0, (0, 0))]);
        h.kind_mut().disband = true;
        assert_eq!(tick(&mut h, &w, &profile, 0).group, [GroupOrder::Leave]);
        // Three again, but spread over more than 30 s: nothing.
        let mut d = Debounce::default();
        assert!(!d.record(0) && !d.record(20_000) && !d.record(40_000));
    }

    /// The stage's start (the way home the one portal, no NPCs), the hero on `stage`.
    fn stage_start(stage: i32) -> World {
        let mut w = world(203);
        w.raid_gate = Some((true, stage));
        portal(&mut w, 1, 900, 1);
        w
    }

    /// The gate's "wrong stage" three times, from `now`.
    fn wrong_stage(h: &mut HadesGate, w: &mut World, profile: &Profile, now: Ms) -> Orders {
        let mut orders = Orders::default();
        for i in 0..3 {
            let seq = w.hadesgate.map_or(0, |(seq, ..)| seq) + 1;
            w.hadesgate = Some((seq, "msg_hadesgate_wrong_gate_stage", now));
            orders = tick(h, w, profile, now + i);
        }
        orders
    }

    #[test]
    fn the_wrong_stage_kicks_the_members_elsewhere_for_3_s_and_gives_them_10() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = stage_start(1);
        group(&mut w, ME, &[(2, 203, 2, (0, 0)), (3, 203, 1, (0, 0))]);
        tick(&mut h, &w, &profile, 0);
        let orders = wrong_stage(&mut h, &mut w, &profile, 1000);
        assert_eq!(orders.group, [GroupOrder::Kick(2)]);
        // Again a second on, while it's still there.
        assert!(tick(&mut h, &w, &profile, 1500).group.is_empty());
        assert_eq!(
            tick(&mut h, &w, &profile, 2002).group,
            [GroupOrder::Kick(2)]
        );
        // Kicking over, the kicks are waited for.
        let orders = tick(&mut h, &w, &profile, 4002);
        assert!(orders.group.is_empty());
        assert_eq!(status(&h), "Waiting for kicks to process (7s)");
        assert!(h.kind().wrong_stage);
        tick(&mut h, &w, &profile, 11_002);
        assert!(!h.kind().wrong_stage);
        // All on our stage within the 3 s: over at once.
        let mut h = HadesGate::new(1);
        w.hadesgate = None;
        tick(&mut h, &w, &profile, 0);
        wrong_stage(&mut h, &mut w, &profile, 1000);
        w.group.as_mut().unwrap().members.remove(&2);
        tick(&mut h, &w, &profile, 1500);
        assert!(!h.kind().wrong_stage);
    }

    #[test]
    fn the_wrong_stage_with_most_elsewhere_the_leader_kicks_the_odd_ones_and_leaves() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = stage_start(1);
        let on2 = (2..=5).map(|id| (id, 203, 2, (0, 0)));
        let members: Vec<_> = on2.chain([(6, 203, 3, (0, 0))]).collect();
        group(&mut w, ME, &members);
        tick(&mut h, &w, &profile, 0);
        let orders = wrong_stage(&mut h, &mut w, &profile, 1000);
        assert_eq!(orders.group, [GroupOrder::Kick(6)]);
        w.group.as_mut().unwrap().members.remove(&6);
        let orders = tick(&mut h, &w, &profile, 3000);
        assert_eq!(orders.group, [GroupOrder::Leave]);
        assert!(h.kind().reinvite && !h.kind().wrong_stage);
    }

    #[test]
    fn a_member_on_the_wrong_stage_waits_till_the_group_is_aligned() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = stage_start(1);
        group(&mut w, 2, &[(2, 203, 2, (0, 0))]);
        tick(&mut h, &w, &profile, 0);
        let orders = wrong_stage(&mut h, &mut w, &profile, 1000);
        assert!(orders.group.is_empty());
        assert_eq!(status(&h), "Wrong stage - waiting for leader to resolve");
        tick(&mut h, &w, &profile, 5000);
        assert!(h.kind().wrong_stage);
        // The leader's gone: aligned.
        group(&mut w, 2, &[]);
        tick(&mut h, &w, &profile, 6000);
        assert!(!h.kind().wrong_stage);
    }

    #[test]
    fn a_wrong_stage_is_dropped_with_the_wave_up_or_a_new_map() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = stage_start(1);
        group(&mut w, ME, &[(2, 203, 2, (0, 0))]);
        tick(&mut h, &w, &profile, 0);
        h.kind_mut().wrong_stage = true;
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 3000);
        assert!(tick(&mut h, &w, &profile, 1000).group.is_empty());
        assert!(!h.kind().wrong_stage);
        // On another map: stale.
        h.kind_mut().wrong_stage = true;
        let mut away = world(2);
        group(&mut away, ME, &[(2, 2, 0, (0, 0))]);
        tick(&mut h, &away, &profile, 2000);
        assert!(!h.kind().wrong_stage);
    }

    #[test]
    fn home_after_a_run_the_stage_and_its_flags_are_gone_but_not_on_the_way_to_a_re_invite() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = stage_start(3);
        group(&mut w, ME, &[(2, 203, 3, (0, 0))]);
        tick(&mut h, &w, &profile, 0);
        assert_eq!(h.kind().stage, 3);
        let mut x1 = world(1);
        group(&mut x1, ME, &[(2, 1, 0, (0, 0))]);
        h.kind_mut().reinvite = true;
        tick(&mut h, &x1, &profile, 1000);
        assert_eq!(h.kind().stage, 3);
        // Back in and out again, not waiting for a re-invite: over.
        h.kind_mut().reinvite = false;
        tick(&mut h, &w, &profile, 2000);
        h.kind_mut().sticky = Some(2000);
        tick(&mut h, &x1, &profile, 3000);
        let kind = h.kind();
        assert_eq!((kind.stage, kind.sticky, kind.reinvite), (0, None, false));
    }

    #[test]
    fn outside_it_waits_for_a_group_split_over_stages_and_lets_the_leader_in_first() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut x1 = world(1);
        portal(&mut x1, 1, 1000, 74);
        // This ship on stage 1, the other on 2: not in, for 30 s at most.
        x1.raid_gate = Some((false, 1));
        group(&mut x1, ME, &[(2, 1, 2, (0, 0))]);
        let orders = tick(&mut h, &x1, &profile, 0);
        assert!(!orders.jump);
        assert_eq!(
            status(&h),
            "Waiting - the group has ships on another Hades stage (this ship: stage 1)"
        );
        assert!(tick(&mut h, &x1, &profile, 30_000).jump);
        // A member: the leader in first, for 20 s at most.
        let mut h = HadesGate::new(1);
        x1.raid_gate = None;
        group(&mut x1, 2, &[(2, 1, 0, (0, 0))]);
        let orders = tick(&mut h, &x1, &profile, 0);
        assert!(!orders.jump);
        assert_eq!(status(&h), "Waiting for the group leader to enter first");
        assert!(tick(&mut h, &x1, &profile, 20_000).jump);
        // The leader inside: straight in.
        let mut h = HadesGate::new(1);
        group(&mut x1, 2, &[(2, 203, 1, (0, 0))]);
        assert!(tick(&mut h, &x1, &profile, 0).jump);
    }

    #[test]
    fn no_boxes_before_a_stage_portal_nor_while_the_emperor_is_awaited() {
        let mut kind = Hades::new(1);
        let w = world(203);
        let tuning = kind.tuning(&w, &profile(), &HADES);
        assert_eq!(
            (
                tuning.collect_boxes,
                tuning.collect_before_jump,
                tuning.stuck_reset
            ),
            (true, false, None)
        );
        kind.emperor_next = true;
        assert!(!kind.tuning(&w, &profile(), &HADES).collect_boxes);
    }

    #[test]
    fn with_no_npcs_nor_portals_for_90_s_it_dies_in_the_radiation() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 1, (0, 0))]);
        w.raid_gate = Some((true, 1));
        tick(&mut h, &w, &profile, 0);
        assert_eq!(tick(&mut h, &w, &profile, 89_999).out_of_map, None);
        let orders = tick(&mut h, &w, &profile, 90_000);
        assert_eq!(orders.out_of_map, Some((-PAST_EDGE, 1000)));
        assert!(orders.stop_firing);
        assert_eq!(status(&h), "Gate stuck - dying in radiation to reset");
        // An NPC shows: given up.
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 3000);
        assert_eq!(tick(&mut h, &w, &profile, 91_000).out_of_map, None);
        // The Stuck Detector's ask to leave isn't heeded.
        assert_eq!(Hades::UNHEEDED_EXITS, ["Stuck Detector"]);
    }

    #[test]
    fn a_ghost_npc_is_one_attacked_near_its_hull_and_shield_unchanged_for_20_s() {
        let mut kind = Hades::new(1);
        let mut w = world(203);
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 1500);
        w.ships.get_mut(&10).unwrap().hull = Some((1000, 1000));
        w.ships.get_mut(&10).unwrap().shield = Some((500, 500));
        w.attacking = Some(10);
        assert!(!kind.ghost(&w, 0));
        // Its shield down: the watch starts again.
        w.ships.get_mut(&10).unwrap().shield = Some((400, 500));
        assert!(!kind.ghost(&w, 10_000));
        assert!(!kind.ghost(&w, 29_999));
        assert!(kind.ghost(&w, 30_000));
        // Out of reach: no watch.
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 5000);
        assert!(!kind.ghost(&w, 31_000));
        assert!(kind.ghost.is_none());
    }

    #[test]
    fn low_on_hull_it_flees_players_of_the_other_polarity() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 1, (0, 0))]);
        w.raid_gate = Some((true, 1));
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 5000);
        spawn(
            &mut w,
            ShipCreateCommand {
                userId: 2,
                userName: "Mate".into(),
                x: 1200,
                y: 1000,
                ..Default::default()
            },
        );
        w.effects.entry(ME).or_default().insert(PLUS);
        w.effects.entry(2).or_default().insert(MINUS);
        // Hull fine: it fights.
        tick(&mut h, &w, &profile, 3000);
        assert!(!status(&h).starts_with("Fleeing"));
        w.hero.as_mut().unwrap().hitpoints = 40_000;
        let orders = tick(&mut h, &w, &profile, 4000);
        assert_eq!(status(&h), "Fleeing polarity! (sign=+)");
        assert_eq!(orders.move_to, Some((500, 1000)));
        assert!(orders.fire.is_none());
    }

    #[test]
    fn the_sticky_bomb_gets_ish_after_the_delay_once() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 1, (0, 0))]);
        npc(&mut w, 10, "-=[ Hades Lordakium ]=-", 5000);
        w.effects.entry(ME).or_default().insert(STICKY_BOMB);
        assert!(tick(&mut h, &w, &profile, 3000).use_items.is_empty());
        assert!(tick(&mut h, &w, &profile, 4000).use_items.is_empty());
        // After the delay, whether it shows ready or not.
        assert_eq!(tick(&mut h, &w, &profile, 5000).use_items, [ISH]);
        assert!(tick(&mut h, &w, &profile, 6000).use_items.is_empty());
        // ISH off: nothing, not even the detection.
        let mut profile = profile;
        profile.hades.ish_enabled = false;
        let mut h = HadesGate::new(1);
        tick(&mut h, &w, &profile, 3000);
        assert!(tick(&mut h, &w, &profile, 5000).use_items.is_empty());
        assert!(h.kind().sticky.is_none());
    }

    #[test]
    fn the_end_config_is_pinned_with_the_emperor_low_and_he_is_awaited_in_the_middle() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(203);
        group(&mut w, ME, &[(2, 203, 3, (0, 0))]);
        w.raid_gate = Some((true, 3));
        // The Uber, then gone: the Emperor's next, awaited in the middle.
        npc(&mut w, 10, "-=[ Uber Lordakium ]=-", 5000);
        tick(&mut h, &w, &profile, 3000);
        w.ships.clear();
        tick(&mut h, &w, &profile, 10_000);
        assert_eq!(status(&h), "Waiting for the Emperor at the centre");
        let (width, height) = w.size();
        assert_eq!(h.kind().idle_point(&w), (width / 2, height / 2));
        // The Emperor below 10 %: the end-of-gate config.
        npc(&mut w, 11, "-=[ Emperor Lordakium ]=-", 5000);
        w.ships.get_mut(&11).unwrap().hull = Some((50, 1000));
        let orders = tick(&mut h, &w, &profile, 11_000);
        assert_eq!(orders.mode, Some(profile.hades.end_gate_config));
        assert!(status(&h).starts_with("Fighting"));
        assert_eq!(
            emperor_phase(["Spore Stalker"].into_iter(), false),
            (false, false)
        );
    }

    #[test]
    fn the_next_stage_portal_is_never_the_way_home() {
        let kind = Hades::new(1);
        let mut w = world(203);
        let leads = BTreeMap::new();
        portal(&mut w, 1, 900, 1);
        assert!(kind.next_portal(&w, &HADES, &leads).is_none());
        portal(&mut w, 2, 4000, 3);
        assert_eq!(
            kind.next_portal(&w, &HADES, &leads).map(|p| p.x),
            Some(4000)
        );
        // Its own repair range.
        assert_eq!(kind.repair_range(&w, &profile()), Some((50, 90)));
        // Spores are left alone.
        npc(&mut w, 9, "-=[ Spore Stalker ]=-", 3000);
        assert_eq!(kind.skip_npcs(&w, &profile(), 0), [9]);
        let _ = Motion::still(0, 0);
    }

    #[test]
    fn the_boss_is_fought_from_the_polaritys_side_and_the_pushed_from_beyond() {
        let size = (10_000, 10_000);
        // East of the boss, +: round it 60° a step towards the west.
        assert_eq!(
            polarity_side((6000, 5000), (5000, 5000), 1, size),
            (5275, 4523)
        );
        // −: the east's its side, there already.
        assert_eq!(
            polarity_side((6000, 5000), (5000, 5000), -1, size),
            (5550, 5000)
        );
        // Within a step of the west: straight there.
        assert_eq!(
            polarity_side((4000, 4900), (5000, 5000), 1, size),
            (4450, 5000)
        );
        // Pushed to the middle: from beyond it; at the middle, none; kept off the edge.
        assert_eq!(push_to_centre((6000, 5000), size), Some((6550, 5000)));
        assert_eq!(push_to_centre((5100, 5000), size), None);
        assert_eq!(push_to_centre((9300, 5000), size), Some((9500, 5000)));
    }

    #[test]
    fn fighting_the_boss_with_a_polarity_it_holds_its_side() {
        let mut w = world(203);
        npc(&mut w, 50, "Emperor Kristallon", 3000);
        let h = HadesGate::new(1);
        assert_eq!(h.kind().hold(&w, Some(50), 0), None);
        w.effects.insert(ME, [PLUS].into());
        // The hero west of it already: its side.
        assert_eq!(h.kind().hold(&w, Some(50), 0), Some((2450, 1000)));
    }

    #[test]
    fn in_another_gate_it_fights_the_wave_till_a_portal_spawns_then_jumps_out() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut w = world(51);
        tick(&mut h, &w, &profile, 0);
        assert_eq!(status(&h), "Wrong gate, waiting for portal");
        npc(&mut w, 10, "-=[ Streuner ]=-", 1200);
        let orders = tick(&mut h, &w, &profile, 1000);
        assert_eq!(status(&h), "Wrong gate, killing NPCs until portal spawns");
        assert_ne!(orders, Orders::default());
        // The portal up: out by it, no config of its own.
        portal(&mut w, 1, 1100, 1);
        let orders = tick(&mut h, &w, &profile, 2000);
        assert_eq!(status(&h), "Wrong gate, jumping out");
        assert_eq!((orders.jump, orders.mode), (true, None));
    }

    #[test]
    fn on_an_x1_with_no_group_for_30_s_it_reconnects() {
        let profile = profile();
        let mut h = HadesGate::new(1);
        let mut home = world(1);
        assert_eq!(tick(&mut h, &home, &profile, 0).recover, None);
        assert_eq!(tick(&mut h, &home, &profile, 29_000).recover, None);
        let reconnect = Some(crate::api::Recovery::Reconnect);
        assert_eq!(tick(&mut h, &home, &profile, 30_000).recover, reconnect);
        // Still none after it: a minute, then two.
        assert_eq!(tick(&mut h, &home, &profile, 31_000).recover, None);
        assert_eq!(tick(&mut h, &home, &profile, 90_000).recover, None);
        assert_eq!(tick(&mut h, &home, &profile, 91_000).recover, reconnect);
        tick(&mut h, &home, &profile, 92_000);
        assert_eq!(tick(&mut h, &home, &profile, 211_000).recover, None);
        assert_eq!(tick(&mut h, &home, &profile, 212_000).recover, reconnect);
        // In a group: none, and the wait back to 30 s after.
        group(&mut home, ME, &[(2, 1, 0, (0, 0))]);
        assert_eq!(tick(&mut h, &home, &profile, 300_000).recover, None);
        home.group = None;
        tick(&mut h, &home, &profile, 400_000);
        assert_eq!(tick(&mut h, &home, &profile, 430_000).recover, reconnect);
    }
}
