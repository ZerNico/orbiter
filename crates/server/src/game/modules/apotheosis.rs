//! The Kristallon Apotheosis module on the gate engine (see [`super::gate`]). The event's progress
//! (`ApotheosisProgressCommand`: its phase, the hero's points, the boss's level, the seconds left)
//! is asked for at most every 10 s while the event's item shows; what's done follows its phase:
//!
//! - collecting points (Participate in farming): the working map farmed, "Collecting server
//!   points: a/b";
//! - the boss (Participate in boss fights): to the X-1 set (Boss entry map) and through the
//!   Apotheosis portal (design 307) into Emperor Kristallon's arena, where the engine fights,
//!   then out by its exit; after landing there, or the portals going, nothing's done for 300 s
//!   with no NPCs (the boss awaited where it is), and calm with no progress for 360 s, a
//!   reconnect;
//! - otherwise (between rounds, a phase not taken part in, its time up): "Next round in Ns" or
//!   "Waiting for the next selected phase", and the "When event is inactive or waiting" action;
//!   a pause lasts at most till the phase's countdown ends (60 s at least), or the recheck with
//!   none, and ends as soon as a phase taken part in opens.
//!
//! With no progress, or none within 45 s: "Waiting for current event progress", nothing done (Auto
//! Rotation keeps the rule selected meanwhile). In another gate: "Leave the current gate to start
//! Apotheosis". Its day never completes and isn't reset daily; a run in the arena holds switches.
//! Auto Rotation's Kristallon Apotheosis rule owns it while on (by the rule's id: the event has no
//! gate key), its action left to the rotation then.
//!
//! Guesses: the arena is 509 ("Kristallon Apotheosis") or a map learned as Voyager's Ascent's are
//! ([`GateMaps`]: landed on just after jumping the portal); points are farmed by the NPC and box
//! tables; no NPC's left alone in the arena; its way out any portal there, none known.

use super::KillCollect;
use super::gate::{
    self, Day, Entry, FightSetup, Floor, Gate, GateKind, GateMaps, GateRun, Outside, PORTAL_REACH,
    Tuning, exit_portal,
};
use crate::api::{ApotheosisEntryMap, GateSource, KristallonApotheosisSettings, Profile};
use crate::game::bot::{FleetAsk, Module, Orders};
use crate::game::company::home_map;
use crate::game::gates;
use crate::game::geometry::distance;
use crate::game::requests;
use crate::game::rng::Rng;
use crate::game::world::{Apotheosis, ApotheosisPhase, Ms, Portal, World, due, map_name};
use std::collections::BTreeMap;

/// The Kristallon Apotheosis module.
pub type KristallonApotheosis = GateRun<Kristallon>;

impl KristallonApotheosis {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Kristallon::new(seed), seed)
    }
}

/// Auto Rotation's rule for it, by id.
const RULE: &str = "kristallon_apotheosis";
/// The arena ("Kristallon Apotheosis", 509).
const ARENA: u32 = 509;

/// Emperor Kristallon's arena, entered through the Apotheosis portal (design 307, on X-1).
static GATE: Gate = Gate {
    key: RULE,
    maps: &[ARENA],
    entry: Entry::Portal(307),
};

/// The progress asked for at most this often.
const ASK_GAP: Ms = 10_000;
/// The event's item in the client's feature bar, and its window.
const WINDOW: &str = "apotheosis";
/// A pause lasts at least this long (s) while the phase counts down.
const MIN_PAUSE: i64 = 60;
/// Waiting: about this near where it was, a new place this often.
const ROAM_REACH: i32 = 300;
const ROAM_GAP: Ms = 5000;

/// What it's at outside.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Work {
    Farm,
    EnterBoss,
    Wait,
}

/// What to do now: the phase's, if it's taken part in and its time isn't up.
fn next_work(state: &Apotheosis, s: &KristallonApotheosisSettings, now: Ms) -> Work {
    if !state.fresh(now) || state.remaining <= 0 || state.countdown(now) == 0 {
        return Work::Wait;
    }
    match state.phase {
        ApotheosisPhase::Collecting if s.farm_points => Work::Farm,
        ApotheosisPhase::Boss if s.enter_boss => Work::EnterBoss,
        _ => Work::Wait,
    }
}

/// Until when (wall clock) a pause lasts: the action's, but no longer than the phase's countdown
/// (60 s at least), or the recheck when there's none.
fn pause_deadline(countdown: i64, wall: i64, until: i64, recheck_s: u32) -> i64 {
    let secs = if countdown > 0 {
        countdown.max(MIN_PAUSE)
    } else {
        i64::from(recheck_s)
    };
    until.min(wall + secs * 1000)
}

/// The X-1 the arena's entered from: the company's, or the one set.
pub fn entry_map(set: ApotheosisEntryMap, faction: i32) -> Option<u32> {
    match set {
        ApotheosisEntryMap::OwnFaction => home_map(faction),
        ApotheosisEntryMap::Map11 => Some(1),
        ApotheosisEntryMap::Map21 => Some(5),
        ApotheosisEntryMap::Map31 => Some(9),
    }
}

/// The Kristallon Apotheosis kind: the progress asked for, the work of the phase, the "When event
/// is inactive or waiting" action.
pub struct Kristallon {
    asked: Option<Ms>,
    /// What it decided last (none: no progress yet), for travel.
    work: Option<Work>,
    /// The phase, if the progress is fresh (for the arena's portal rules).
    phase: Option<ApotheosisPhase>,
    boss_level: i32,
    /// The arena's maps, as learned; the portal last near, when and from where.
    maps: GateMaps,
    at_portal: Option<(Ms, Option<u32>)>,
    /// The action, while waiting: paused until then (wall clock), applied (stopped, switched),
    /// farming the working map; what it said.
    paused_until: Option<i64>,
    acted: Option<String>,
    farming: bool,
    farm: KillCollect,
    roam: Option<(Ms, (i32, i32))>,
    rng: Rng,
    status: Option<String>,
}

impl Kristallon {
    fn new(seed: u64) -> Self {
        Self {
            asked: None,
            work: None,
            phase: None,
            boss_level: 0,
            maps: GateMaps::default(),
            at_portal: None,
            paused_until: None,
            acted: None,
            farming: false,
            farm: KillCollect::new(seed.rotate_left(13)),
            roam: None,
            rng: Rng::new(seed),
            status: None,
        }
    }

    /// Not waiting any more: the action's over.
    fn working(&mut self) {
        (self.paused_until, self.acted, self.farming, self.roam) = (None, None, false, None);
    }

    /// Roams about where it was when the wait began.
    fn roam(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let (at, around) = match self.roam {
            Some((at, around)) => (at, around),
            None => (0, hero.motion.at(now)),
        };
        if now < at + ROAM_GAP && self.roam.is_some() {
            return;
        }
        self.roam = Some((now, around));
        orders.move_to = Some(gate::around(&mut self.rng, around, ROAM_REACH));
    }

    /// Between phases: what's said, and the action.
    fn wait(
        &mut self,
        world: &World,
        profile: &Profile,
        state: &Apotheosis,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) {
        let countdown = state.countdown(now);
        let why = if state.phase == ApotheosisPhase::Waiting {
            format!("Next round in {countdown}s")
        } else {
            "Waiting for the next selected phase".to_owned()
        };
        if self.paused_until.is_some_and(|until| floor.wall < until) {
            self.status = Some(format!("{why}; paused"));
            self.roam(world, now, orders);
            return;
        }
        self.paused_until = None;
        let config = &profile.kristallon_apotheosis.inactive;
        if self.farming && !floor.owned {
            self.farm.tick(world, profile, now, orders);
            self.status = Some(format!("{why}; farming the working map until it opens"));
            return;
        }
        if let Some(said) = self.acted.clone().filter(|_| !floor.owned) {
            self.status = Some(said);
            return;
        }
        let (fallback, status) = gates::fallback(
            config,
            &why,
            profile.module,
            floor.owned,
            0,
            &floor.profiles,
            floor.wall,
        );
        self.farming = false;
        if let gates::Fallback::Module(_) = fallback {
            // Run instead until the phase's countdown ends (or the recheck): it's let go once
            // its key's open again.
            let until = pause_deadline(countdown, floor.wall, i64::MAX, config.recheck_s);
            let mark = gates::unavailable_until(RULE, until, GateSource::NoAttempts, floor.wall);
            orders.ask.push(FleetAsk::Gate(mark));
        }
        gates::ask(&fallback, &status, RULE, profile.module, &mut orders.ask);
        match fallback {
            gates::Fallback::Routed => self.roam(world, now, orders),
            gates::Fallback::Paused(until) => {
                let until = pause_deadline(countdown, floor.wall, until, config.recheck_s);
                tracing::info!("{}: {status}", Self::NAME);
                self.paused_until = Some(until);
                self.roam(world, now, orders);
            }
            gates::Fallback::Stopped | gates::Fallback::Profile(_) | gates::Fallback::Module(_) => {
                self.acted = Some(status.clone());
            }
            gates::Fallback::Farming => {
                self.farming = true;
                self.farm.tick(world, profile, now, orders);
            }
        }
        self.status = Some(status);
    }
}

/// In the arena: the spawn grace and the stall refresh.
const SPAWN_GRACE: Ms = 300_000;
const STALL_REFRESH: Ms = 360_000;

impl GateKind for Kristallon {
    const NAME: &'static str = "kristallon apotheosis";
    const RULE: Option<&'static str> = Some(RULE);

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        let map = world.map_id?;
        (map == ARENA || self.maps.contains(map)).then_some(&GATE)
    }

    fn pre_tick(
        &mut self,
        world: &World,
        _profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        self.status = None;
        self.maps.note(Self::NAME, world, self.at_portal, now);
        let state = world.apotheosis.as_ref().filter(|a| a.fresh(now));
        self.phase = state.map(|a| a.phase);
        if let Some(a) = &world.apotheosis {
            self.boss_level = a.boss_level;
        }
        // The progress, while the event's item shows: its window opened, then asked.
        if world.features.get(WINDOW) == Some(&true) && due(self.asked, ASK_GAP, now) {
            self.asked = Some(now);
            orders.windows.push(WINDOW);
            orders.request(requests::apotheosis_info());
        }
        if self.inside(world).is_some() {
            self.working();
            let doing = if world.ships.values().any(|s| s.npc) {
                "Fighting"
            } else if !world.portals.is_empty() {
                "Leaving"
            } else {
                "Idle"
            };
            self.status = Some(format!("Boss arena: {doing} (level {})", self.boss_level));
        }
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        if world.in_galaxy_gate() {
            return Outside::Wait("Leave the current gate to start Apotheosis".into());
        }
        let Some(state) = world.apotheosis.as_ref().filter(|a| a.fresh(now)) else {
            self.work = None;
            return Outside::Wait("Waiting for current event progress".into());
        };
        let work = next_work(state, &profile.kristallon_apotheosis, now);
        self.work = Some(work);
        match work {
            Work::EnterBoss => {
                self.working();
                let set = profile.kristallon_apotheosis.entry_map;
                let Some((hero, entry)) = (world.hero.as_ref())
                    .and_then(|h| Some((h, home_map(h.faction).and(entry_map(set, h.faction))?)))
                else {
                    return Outside::Wait("Waiting for faction".into());
                };
                if world.map_id != Some(entry) {
                    return Outside::Wait(format!(
                        "Traveling to {} for Emperor Kristallon",
                        map_name(entry)
                    ));
                }
                // At the portal: the map landed on next is the arena.
                let here = hero.motion.at(now);
                let near = (world.portals.values()).find(|p| Entry::Portal(p.design) == GATE.entry);
                self.status = Some(match near {
                    Some(p) => {
                        if distance(here, (p.x, p.y)) <= PORTAL_REACH * 1.5 {
                            self.at_portal = Some((now, world.map_id));
                        }
                        "Entering Emperor Kristallon arena".into()
                    }
                    None => self.waiting_portal(world),
                });
                // The engine takes it from here (its portal, or waiting for it).
                Outside::Go(&GATE)
            }
            Work::Farm => {
                self.working();
                if let Some(map) = profile.working_map.filter(|&m| world.map_id != Some(m)) {
                    let why = format!("Traveling to {} for event points", map_name(map));
                    return Outside::Wait(why);
                }
                self.farm.tick(world, profile, now, orders);
                self.status = Some(format!(
                    "Collecting server points: {}/{}",
                    state.points, state.total_points
                ));
                Outside::Took
            }
            Work::Wait => {
                self.wait(world, profile, state, now, floor, orders);
                Outside::Took
            }
        }
    }

    /// The X-1 set, for the boss; the working map, farming points or the action's farm.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        match self.work? {
            Work::EnterBoss => {
                let faction = world.hero.as_ref()?.faction;
                home_map(faction).and(entry_map(profile.kristallon_apotheosis.entry_map, faction))
            }
            Work::Farm => profile.working_map,
            Work::Wait if self.farming => profile.working_map,
            Work::Wait => None,
        }
    }

    /// In the arena, the boss awaited 300 s where it is after landing or the portals going.
    const SPAWN_GRACE: Ms = SPAWN_GRACE;

    /// No progress for 360 s, calm: a reconnect.
    fn stall_refresh(&self) -> Option<Ms> {
        Some(STALL_REFRESH)
    }

    /// Boxes collected (the engine's default).
    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: true,
            collect_before_jump: true,
            ..Tuning::default()
        }
    }

    /// Out by the arena's exit once one's up.
    fn exit(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> bool {
        true
    }

    /// A portal's taken with NPCs about only between rounds.
    fn jump_with_npcs(&self) -> bool {
        self.phase == Some(ApotheosisPhase::Waiting)
    }

    /// The arena's way out: a known one, else any portal there (a guess: its exit's design isn't
    /// known).
    fn exit_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        exit_portal(world, gate, leads).or_else(|| world.portals.values().next())
    }

    fn waiting_portal(&self, _world: &World) -> String {
        "Waiting for Apotheosis entrance portal".into()
    }

    /// Never complete, not reset daily; in a run while in the arena.
    fn day(&self, _world: &World, _floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Kristallon Apotheosis",
            complete: false,
            resets_daily: false,
            ..Day::default()
        })
    }

    /// DarkBot-style combat, without the corner rule.
    fn fight_setup(&self, _profile: &Profile) -> FightSetup {
        FightSetup::darkbot(false)
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ModuleKind, NoAttemptsAction, RotationPlan, RotationRule, RuleKind};
    use crate::game::behaviours::rotation::Setup;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        ApotheosisProgressCommand, Message, Phase, ShipCreateCommand, ShipInitializationCommand,
    };

    const H: i64 = 3600 * 1000;

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 2,
            ..Default::default()
        })
    }

    fn progress(world: &mut World, phase: Phase, remaining: i64, now: Ms) {
        world.apply(
            &Message::ApotheosisProgressCommand(ApotheosisProgressCommand {
                phase,
                currentPoints: 40,
                totalPoints: 100,
                bossLevel: 3,
                remainingSeconds: remaining,
                ..Default::default()
            }),
            now,
        );
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::KristallonApotheosis,
            working_map: Some(7),
            ..Profile::default()
        }
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            ..Setup::default()
        }
    }

    fn tick(
        m: &mut KristallonApotheosis,
        world: &World,
        p: &Profile,
        s: &Setup,
        now: Ms,
    ) -> Orders {
        let mut orders = Orders::default();
        m.gate_floor(s);
        m.tick(world, p, now, &mut orders);
        orders
    }

    fn status(m: &KristallonApotheosis) -> String {
        m.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn the_phase_says_what_to_do() {
        let s = KristallonApotheosisSettings::default();
        let mut w = world(1);
        progress(&mut w, Phase::COLLECTING, 600, 0);
        let a = w.apotheosis.clone().unwrap();
        assert_eq!(next_work(&a, &s, 1000), Work::Farm);
        // Stale, or its time up: waiting.
        assert_eq!(next_work(&a, &s, 46_000), Work::Wait);
        progress(&mut w, Phase::COLLECTING, 30, 0);
        assert_eq!(a.countdown(10_000), 590);
        assert_eq!(
            next_work(w.apotheosis.as_ref().unwrap(), &s, 31_000),
            Work::Wait
        );
        progress(&mut w, Phase::BOSS, 600, 0);
        let a = w.apotheosis.clone().unwrap();
        assert_eq!(next_work(&a, &s, 0), Work::EnterBoss);
        let off = KristallonApotheosisSettings {
            enter_boss: false,
            ..s.clone()
        };
        assert_eq!(next_work(&a, &off, 0), Work::Wait);
        progress(&mut w, Phase::WAITING, 600, 0);
        assert_eq!(next_work(w.apotheosis.as_ref().unwrap(), &s, 0), Work::Wait);
    }

    #[test]
    fn a_pause_ends_with_the_countdown_or_the_recheck() {
        // The action's hour, cut to the countdown, at least a minute.
        assert_eq!(pause_deadline(300, 0, 3_600_000, 3600), 300_000);
        assert_eq!(pause_deadline(10, 0, 3_600_000, 3600), 60_000);
        assert_eq!(pause_deadline(0, 0, 3_600_000, 600), 600_000);
        assert_eq!(pause_deadline(7200, 0, 3_600_000, 600), 3_600_000);
        assert_eq!(entry_map(ApotheosisEntryMap::OwnFaction, 2), Some(5));
        assert_eq!(entry_map(ApotheosisEntryMap::Map31, 1), Some(9));
    }

    #[test]
    fn asks_for_progress_while_its_item_shows_and_waits_for_it() {
        let p = profile();
        let mut w = world(5);
        let mut m = KristallonApotheosis::new(1);
        let orders = tick(&mut m, &w, &p, &setup(), 0);
        assert!(!orders.requests.contains(&requests::apotheosis_info()));
        assert_eq!(status(&m), "Waiting for current event progress");
        w.features.insert("apotheosis".into(), true);
        let orders = tick(&mut m, &w, &p, &setup(), 1000);
        assert!(orders.requests.contains(&requests::apotheosis_info()));
        assert_eq!(orders.windows, vec!["apotheosis"]);
        assert!(
            !tick(&mut m, &w, &p, &setup(), 5000)
                .requests
                .contains(&requests::apotheosis_info())
        );
        assert!(
            tick(&mut m, &w, &p, &setup(), 11_000)
                .requests
                .contains(&requests::apotheosis_info())
        );
        // In another gate: nothing.
        progress(&mut w, Phase::BOSS, 600, 11_000);
        let gg = world(51);
        let mut gg = gg;
        gg.apotheosis = w.apotheosis.clone();
        tick(&mut m, &gg, &p, &setup(), 12_000);
        assert_eq!(status(&m), "Leave the current gate to start Apotheosis");
    }

    #[test]
    fn the_boss_phase_takes_it_to_the_x1_and_through_the_portal_into_the_arena() {
        let p = profile();
        let atlas = crate::game::atlas::Atlas::default();
        let mut w = world(7);
        progress(&mut w, Phase::BOSS, 600, 0);
        let mut m = KristallonApotheosis::new(1);
        tick(&mut m, &w, &p, &setup(), 0);
        assert_eq!(status(&m), "Traveling to 2-1 for Emperor Kristallon");
        assert_eq!(m.travel(&w, &p, &atlas, 0), Some(5));
        let mut x1 = world(5);
        x1.apotheosis = w.apotheosis.clone();
        tick(&mut m, &x1, &p, &setup(), 1000);
        assert_eq!(status(&m), "Waiting for Apotheosis entrance portal");
        x1.portals.insert(
            4,
            Portal {
                x: 1100,
                y: 1000,
                design: 307,
            },
        );
        assert!(tick(&mut m, &x1, &p, &setup(), 2000).jump);
        assert_eq!(status(&m), "Entering Emperor Kristallon arena");
        // Landed on an unknown map just after: the arena, learned.
        let mut arena = world(511);
        arena.apotheosis = w.apotheosis.clone();
        spawn(
            &mut arena,
            ShipCreateCommand {
                userId: 9,
                userName: "Emperor Kristallon".into(),
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        tick(&mut m, &arena, &p, &setup(), 5000);
        assert!(m.in_gate(&arena));
        // Destroyed in the arena: revived as configured.
        assert!(!m.revive_in_gate(&arena));
        assert_eq!(status(&m), "Boss arena: Fighting (level 3)");
        assert!(m.daily(&arena).is_some_and(|d| d.mid_run && !d.complete));
        assert!(m.in_gate(&world(509)));
        // A portal up with the boss about in the boss phase: not taken.
        arena.portals.insert(
            5,
            Portal {
                x: 1000,
                y: 1000,
                design: 1,
            },
        );
        assert!(!tick(&mut m, &arena, &p, &setup(), 6000).jump);
    }

    #[test]
    fn collecting_farms_the_working_map() {
        let p = profile();
        let mut w = world(5);
        progress(&mut w, Phase::COLLECTING, 600, 0);
        let mut m = KristallonApotheosis::new(1);
        tick(&mut m, &w, &p, &setup(), 0);
        assert_eq!(
            status(&m),
            format!("Traveling to {} for event points", map_name(7))
        );
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(m.travel(&w, &p, &atlas, 0), Some(7));
        let mut on = world(7);
        on.apotheosis = w.apotheosis.clone();
        tick(&mut m, &on, &p, &setup(), 1000);
        assert_eq!(status(&m), "Collecting server points: 40/100");
    }

    #[test]
    fn waiting_pauses_till_the_next_round_unless_auto_rotation_owns_it() {
        let p = profile();
        let mut w = world(5);
        progress(&mut w, Phase::WAITING, 120, 0);
        let mut m = KristallonApotheosis::new(1);
        let mut s = setup();
        tick(&mut m, &w, &p, &s, 0);
        assert_eq!(status(&m), "Next round in 120s; paused");
        assert_eq!(m.kind().paused_until, Some(10 * H + 120_000));
        // Said again: still counting down.
        progress(&mut w, Phase::WAITING, 70, 50_000);
        s.wall += 60_000;
        tick(&mut m, &w, &p, &s, 60_000);
        assert_eq!(status(&m), "Next round in 60s; paused");
        // Owned by a running plan's rule: left to Auto Rotation.
        let mut m = KristallonApotheosis::new(1);
        let mut rule = RotationRule::new(RuleKind::KristallonApotheosis);
        rule.enabled = true;
        s.plan = Some(RotationPlan {
            rules: vec![rule],
            ..RotationPlan::default()
        });
        let orders = tick(&mut m, &w, &p, &s, 60_000);
        assert_eq!(orders.ask, vec![]);
        assert_eq!(
            status(&m),
            "Next round in 60s; Auto Rotation picks what is next"
        );
    }

    #[test]
    fn a_phase_not_taken_part_in_stops_once_or_farms() {
        let mut p = profile();
        p.kristallon_apotheosis.farm_points = false;
        p.kristallon_apotheosis.inactive.fallback.action = NoAttemptsAction::StopBot;
        let mut w = world(7);
        progress(&mut w, Phase::COLLECTING, 600, 0);
        let mut m = KristallonApotheosis::new(1);
        let orders = tick(&mut m, &w, &p, &setup(), 0);
        let stop = "Waiting for the next selected phase; stopped";
        assert_eq!(orders.ask, vec![FleetAsk::Pause(stop.into())]);
        assert_eq!(tick(&mut m, &w, &p, &setup(), 1000).ask, vec![]);
        assert_eq!(status(&m), stop);
        p.kristallon_apotheosis.inactive.fallback.action = NoAttemptsAction::FarmWorkingMap;
        let mut m = KristallonApotheosis::new(1);
        tick(&mut m, &w, &p, &setup(), 0);
        assert_eq!(
            status(&m),
            "Waiting for the next selected phase; farming the working map until it opens"
        );
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(m.travel(&w, &p, &atlas, 0), Some(7));
    }
}
