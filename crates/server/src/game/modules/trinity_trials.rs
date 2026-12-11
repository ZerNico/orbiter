//! The Trinity Trials module on the gate engine (see [`super::gate`]). Outside, the ship goes to
//! its company's X-1 (or stays on its X-8) and jumps the Trinity portal; the server opens the
//! gate's window, and 1.5 s later the module asks to enter: an attribute with a free run left, else
//! with a ticket the first open one; from the difficulty set (Nightmare, set to the hardest
//! available), no harder than the window says is open, down one step for each entry refused (the
//! server's "not enough resources" within 3 s of the request: the next one 0.3 s later) or that
//! brought no instance in 6 s (a minute while jumping). With no attribute to enter, no difficulty
//! left to try, or the run just over having taken the last attempt, the gate's out for the day and
//! the "no attempts" action applies. Inside, the engine fights each wave, collecting nothing,
//! idling in the middle of the map, the P.E.T. out as the page says; the log's
//! `log_msg_gg_completed_trinitytrials` on its map ends the run (the gate not out for it: more
//! attempts are looked for), and the server ejects the ship. After a run the P.E.T.'s put away
//! outside (the gate engine does so on leaving, and only the gate puts it back out).
//!
//! The portal is taken to be design 304, and the gate's maps are learned ([`GateMaps`]), the map
//! the ship lands on after its enter request and those it reaches from there through a portal on;
//! NPCs are fought as the NPC table has them.

use super::gate::{
    Day, Entry, FightSetup, Floor, Gate, GateKind, GateMaps, GateRun, Outside, WINDOW_HOLD,
    WindowEntry, base_map, design_portal, level_name, wave_line,
};
use crate::api::{NoAttempts, Profile};
use crate::game::bot::{Orders, TrinityOrder};
use crate::game::world::{Ms, TrinityWindow, World};

/// The Trinity Trials module.
pub type TrinityTrials = GateRun<Trinity>;

impl TrinityTrials {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Trinity::default(), seed)
    }
}

const KEY: &str = "trinity_trials";

/// The gate: the Trinity portal (design 304, on X-1 and X-8; a guess) opens its window. Its maps
/// aren't known (it's an instance, −7 "GG Trinity"): see [`GateMaps`].
static GATE: Gate = Gate {
    key: KEY,
    maps: &[],
    entry: Entry::Window(304),
};

/// After the enter request, the instance is waited for this long, or this long with a jump under
/// way.
const ENTER_WAIT: Ms = 6000;
const ENTER_JUMP_MAX: Ms = 60_000;
/// "Not enough resources" this soon after the enter request is its refusal; the next difficulty's
/// asked for this long after.
const REFUSAL_WINDOW: Ms = 3000;
const REFUSED_RETRY_GAP: Ms = 300;
/// The hardest difficulty, Nightmare.
const HARDEST: i32 = 5;

/// The difficulty tried first: the one set (the hardest, Nightmare, set to the hardest
/// available), no harder than the window says is open (`open`, when it says).
fn first_difficulty(set: i32, open: i32) -> i32 {
    let first = if set == 0 {
        HARDEST
    } else {
        set.clamp(1, HARDEST)
    };
    if open >= 1 { first.min(open) } else { first }
}

/// The difficulty after `at` is refused: a step down, or none (−1).
fn next_difficulty(at: i32) -> i32 {
    if at > 1 { at - 1 } else { -1 }
}

/// The Trinity Trials kind: the window answered, the difficulty ladder, the run's difficulty.
#[derive(Default)]
pub struct Trinity {
    /// The enter request: when, and the map the ship was on then.
    entering: Option<(Ms, Option<u32>)>,
    /// The portal jumped, the window answered.
    window: WindowEntry,
    /// The difficulty to try next (0: not started, below 1: none left); back to 0 in the gate,
    /// and when the setting or the day changes (the setting, the next daily reset it's for).
    cursor: i32,
    ladder: Option<(i32, i64)>,
    /// The run's difficulty (0: none).
    active: i32,
    /// The attempts left once the run entered is over, and that run having been the last.
    left_after: Option<i32>,
    last_run: bool,
    was_inside: bool,
    /// A run's been done (the P.E.T. put away outside since).
    ran: bool,
    /// The gate's maps, as learned.
    maps: GateMaps,
    status: Option<String>,
}

impl Trinity {
    /// The window, if one came within 30 s that's not been answered.
    fn ready<'w>(&self, world: &'w World, now: Ms) -> Option<&'w TrinityWindow> {
        (world.trinity_window.as_ref()).filter(|w| self.window.fresh(w.at, now))
    }

    /// The window's been held 1.5 s: answered this tick.
    fn due<'w>(&self, world: &'w World, now: Ms) -> Option<&'w TrinityWindow> {
        self.ready(world, now).filter(|_| {
            self.window
                .ready_at
                .is_some_and(|at| now >= at + WINDOW_HOLD)
        })
    }

    /// The window's answered without an entry: out of attempts, the ladder over.
    fn give_up(&mut self, w: &TrinityWindow, why: String) -> Outside {
        self.window.answer(w.at);
        self.cursor = 0;
        Outside::Out { why, today: true }
    }
}

impl GateKind for Trinity {
    const NAME: &'static str = "trinity trials";
    const KEY: Option<&'static str> = Some(KEY);
    /// Its run's end, the gate not out for it.
    const COMPLETION: Option<(&'static str, i64)> = Some(("log_msg_gg_completed_trinitytrials", 0));

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world
            .map_id
            .filter(|&m| self.maps.contains(m))
            .map(|_| &GATE)
    }

    fn pre_tick(&mut self, world: &World, _profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        self.status = None;
        self.maps.note(Self::NAME, world, self.entering, now);
        let inside = self.inside(world).is_some();
        if inside {
            (self.entering, self.cursor) = (None, 0);
            let line = if self.active > 0 {
                level_name(self.active)
            } else {
                "Trinity Trials".into()
            };
            self.status = Some(wave_line(&line, world));
        } else if self.was_inside {
            self.active = 0;
            self.window.reset();
            self.last_run = self.left_after.take() == Some(0);
        }
        self.was_inside = inside;
        self.ran |= inside;
        false
    }

    fn gate_map(&self, map: u32) -> bool {
        self.maps.contains(map)
    }

    /// The run's over: logged, more attempts looked for once out.
    fn completed(&mut self) {
        tracing::info!(
            "{}: Gate run completed, checking for more attempts",
            Self::NAME
        );
        self.active = 0;
    }

    /// Put away outside after a run (out as the page says only inside).
    fn pet_away(&self, world: &World) -> bool {
        self.ran && self.inside(world).is_none()
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        // Another setting, or a new day: the ladder from the top again.
        let set = i32::from(profile.trinity_trials.difficulty);
        if self.ladder != Some((set, floor.next_reset)) {
            (self.ladder, self.cursor) = (Some((set, floor.next_reset)), 0);
        }
        // The run just over took the last attempt: out without the window again.
        if std::mem::take(&mut self.last_run) {
            self.cursor = 0;
            return Outside::Out {
                why: "Run ended, that was the last attempt (no free run, no ticket left)".into(),
                today: true,
            };
        }
        if let Some((at, _)) = self.entering {
            let refused = (world.short_at).is_some_and(|t| t >= at && t <= at + REFUSAL_WINDOW);
            let wait = if world.jumping_from.is_some() {
                ENTER_JUMP_MAX
            } else {
                ENTER_WAIT
            };
            if refused && world.jumping_from.is_none() {
                // Refused: the window again, the next difficulty at once.
                tracing::info!(
                    "{}: {} refused, trying the next difficulty",
                    Self::NAME,
                    level_name(self.active)
                );
                (self.entering, self.active, self.window.answered) = (None, 0, None);
                self.window.ready_at = Some(now - WINDOW_HOLD + REFUSED_RETRY_GAP);
            } else if now < at + wait {
                return Outside::Wait("Entering - waiting for the instance".into());
            } else {
                // No instance: refused; the next window tries the next difficulty.
                tracing::info!("{}: no instance after the enter request", Self::NAME);
                (self.entering, self.active) = (None, 0);
            }
        }
        // The window held 1.5 s: an attribute to enter and a difficulty to try, or out.
        if let Some(w) = self.due(world, now) {
            if w.entry_attribute().is_none() {
                return self.give_up(w, "No attempts available (no free run, no tickets)".into());
            }
            let first = first_difficulty(set, w.open_difficulty);
            if self.cursor == 0 {
                self.cursor = first;
            }
            if self.cursor < 1 {
                let why = format!(
                    "No difficulty up to {} accepted the entry, gate unavailable",
                    level_name(first)
                );
                return self.give_up(w, why);
            }
        }
        Outside::Go(&GATE)
    }

    fn enter(
        &mut self,
        world: &World,
        _profile: &Profile,
        gate: &'static Gate,
        _floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        // The window's open: held 1.5 s, then the entry asked for.
        if let Some(w) = self.ready(world, now) {
            if !self.window.held(now) {
                self.status = Some("Gate ready, entering...".into());
                return true;
            }
            // `outside` saw to it there's an attribute and a difficulty.
            let (Some(attribute), difficulty) = (w.entry_attribute(), self.cursor) else {
                return true;
            };
            let free = w.free_attribute().is_some();
            self.cursor = next_difficulty(difficulty);
            self.left_after = Some(w.left_after_entry());
            orders.trinity.push(TrinityOrder::Enter {
                attribute,
                difficulty,
            });
            self.window.answer(w.at);
            self.window.jumped_at = None;
            (self.entering, self.active) = (Some((now, world.map_id)), difficulty);
            let paid = if free { "(free run)" } else { "(ticket)" };
            let what = format!(
                "Entering {}, attribute {attribute}, {paid}",
                level_name(difficulty)
            );
            tracing::info!("{}: {what}", Self::NAME);
            self.status = Some(what);
            return true;
        }
        self.window.ready_at = None;
        // Jumped: the window waited for, then the portal jumped again.
        let portal = design_portal(world, gate).filter(|_| world.hero.is_some());
        if let Some(why) = self.window.approach(world, portal, now) {
            self.status = Some(why.into());
            return true;
        }
        if portal.is_some() {
            self.status = Some("Jumping into Trinity Trials portal".into());
        }
        false
    }

    /// The company's X-1, or its X-8 where it is (both have the portal); none in the gate.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        base_map(world)
    }

    fn no_attempts(&self, profile: &Profile) -> NoAttempts {
        profile.trinity_trials.no_attempts.clone()
    }

    /// Done for the day while the gate's known out.
    fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Trinity Trials",
            complete: floor.known_out(),
            resets_daily: true,
            entering: self.entering.is_some(),
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.trinity_trials.log_status
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.trinity_trials.corner_rule)
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{GateSource, ModuleKind};
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::{FleetAsk, Module};
    use crate::game::gates;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::Portal;
    use orbiter_protocol::{
        Message, ShipCreateCommand, ShipInitializationCommand, TrinityTrialsGateWindowCommand,
        TupleTwoModule,
    };

    const H: i64 = 3600 * 1000;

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

    /// A window: the open attributes and the free runs each has left, the tickets.
    fn window(world: &mut World, open: &[(i32, i32)], tickets: i32, now: Ms) {
        let tuple = |(a, n): &(i32, i32)| {
            Some(Box::new(TupleTwoModule {
                param0: a.to_string(),
                param1: format!(" {n}"),
            }))
        };
        world.apply(
            &Message::TrinityTrialsGateWindowCommand(TrinityTrialsGateWindowCommand {
                openAttributes: open.iter().map(tuple).collect(),
                curLootAmount: tickets,
                ..Default::default()
            }),
            now,
        );
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            next_reset: 24 * H,
            ..Setup::default()
        }
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::TrinityTrials,
            ..Profile::default()
        }
    }

    fn tick(gate: &mut TrinityTrials, world: &World, profile: &Profile, now: Ms) -> Orders {
        tick_on(gate, world, profile, &setup(), now)
    }

    fn tick_on(
        gate: &mut TrinityTrials,
        world: &World,
        profile: &Profile,
        setup: &Setup,
        now: Ms,
    ) -> Orders {
        let mut orders = Orders::default();
        gate.gate_floor(setup);
        gate.tick(world, profile, now, &mut orders);
        orders
    }

    fn entered(orders: &Orders) -> Option<(i32, i32)> {
        orders.trinity.iter().find_map(|o| match o {
            TrinityOrder::Enter {
                attribute,
                difficulty,
            } => Some((*attribute, *difficulty)),
            _ => None,
        })
    }

    fn marks(orders: &Orders) -> Vec<gates::GateMark> {
        (orders.ask.iter())
            .filter_map(|a| match a {
                FleetAsk::Gate(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_window_reads_attributes_and_picks_the_entry() {
        let mut world = world(1);
        window(&mut world, &[(1, 0), (3, 2)], 0, 0);
        let w = world.trinity_window.clone().unwrap();
        assert_eq!(w.open, vec![(1, 0), (3, 2)]);
        assert_eq!(
            (w.free_attribute(), w.entry_attribute()),
            (Some(3), Some(3))
        );
        window(&mut world, &[(1, 0), (3, 0)], 4, 0);
        let w = world.trinity_window.clone().unwrap();
        assert_eq!((w.free_attribute(), w.entry_attribute()), (None, Some(1)));
        window(&mut world, &[(1, 0)], 0, 0);
        assert_eq!(world.trinity_window.unwrap().entry_attribute(), None);
    }

    #[test]
    fn the_difficulty_set_is_the_highest_tried_and_ladders_down() {
        assert_eq!(first_difficulty(0, 0), 5);
        assert_eq!(first_difficulty(2, 0), 2);
        assert_eq!(first_difficulty(9, 0), 5);
        // No harder than the window says is open.
        assert_eq!(first_difficulty(0, 3), 3);
        assert_eq!(first_difficulty(4, 2), 2);
        assert_eq!(first_difficulty(2, 4), 2);
        assert_eq!(next_difficulty(5), 4);
        assert_eq!(next_difficulty(1), -1);
    }

    #[test]
    fn the_attempts_left_after_an_entry() {
        let w = |open: Vec<(i32, i32)>, tickets| TrinityWindow {
            open,
            tickets,
            ..Default::default()
        };
        assert_eq!(w(vec![(1, 1), (2, 2)], 3).left_after_entry(), 5);
        assert_eq!(w(vec![(1, 1)], 0).left_after_entry(), 0);
        assert_eq!(w(vec![(1, 0)], 2).left_after_entry(), 1);
        assert_eq!(w(vec![(1, 0)], 1).left_after_entry(), 0);
    }

    #[test]
    fn jumps_the_portal_then_enters_once_the_window_has_been_open_1_5_s() {
        let profile = profile();
        let mut world = world(1);
        let mut gate = TrinityTrials::new(1);
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), Some(1));
        // The portal: to it and through it, once; the window waited for.
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 304,
            },
        );
        assert!(tick(&mut gate, &world, &profile, 1000).jump);
        assert!(!tick(&mut gate, &world, &profile, 4000).jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Waiting for gate window...")
        );
        // The window: held 1.5 s, then Nightmare asked for, the free attribute.
        window(&mut world, &[(1, 0), (2, 1)], 3, 5000);
        assert_eq!(entered(&tick(&mut gate, &world, &profile, 5000)), None);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Gate ready, entering...")
        );
        let orders = tick(&mut gate, &world, &profile, 6500);
        assert_eq!(entered(&orders), Some((2, 5)));
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering Nightmare, attribute 2, (free run)")
        );
        assert!(gate.daily(&world).unwrap().mid_run);
        let orders = tick(&mut gate, &world, &profile, 8000);
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering - waiting for the instance")
        );
        // No instance: the next window tries Expert.
        tick(&mut gate, &world, &profile, 22_000);
        window(&mut world, &[(1, 0), (2, 1)], 3, 23_000);
        tick(&mut gate, &world, &profile, 23_000);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 24_500)),
            Some((2, 4))
        );
    }

    #[test]
    fn the_map_landed_on_after_entering_is_the_gate() {
        let mut profile = profile();
        profile.trinity_trials.difficulty = 2;
        let mut world = world(1);
        window(&mut world, &[(4, 0)], 1, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 1500)),
            Some((4, 2))
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering Normal, attribute 4, (ticket)")
        );
        let mut inside = super::tests::world(778);
        spawn(
            &mut inside,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Trinity ]=-".into(),
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        tick(&mut gate, &inside, &profile, 5000);
        assert!(gate.in_gate(&inside));
        assert_eq!(
            gate.travel(&inside, &profile, &Default::default(), 5000),
            None
        );
        assert_eq!(gate.status(&profile).as_deref(), Some("Normal: 1 NPCs"));
        assert!(gate.daily(&inside).unwrap().mid_run);
        // Out again: the run's over.
        tick(&mut gate, &world, &profile, 600_000);
        assert!(!gate.daily(&world).unwrap().mid_run);
    }

    #[test]
    fn no_free_run_and_no_ticket_is_out_for_today_and_done() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, &[(1, 0), (2, 0)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        let orders = tick(&mut gate, &world, &profile, 1500);
        assert_eq!(entered(&orders), None);
        let marks = marks(&orders);
        assert_eq!(
            marks[0].out.map(|o| (o.until, o.source)),
            Some((24 * H, GateSource::DailyDone))
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("No attempts available (no free run, no tickets); paused")
        );
        // Done for today once the fleet keeps the mark.
        let mut setup = setup();
        setup.gates.apply(&marks[0], setup.wall);
        tick_on(&mut gate, &world, &profile, &setup, 2000);
        assert!(gate.daily(&world).unwrap().complete);
    }

    #[test]
    fn a_difficulty_set_refused_steps_down_to_easy_then_is_out_for_today() {
        let mut profile = profile();
        profile.trinity_trials.difficulty = 2;
        let mut world = world(1);
        window(&mut world, &[(1, 1)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 1500)),
            Some((1, 2))
        );
        // No instance, a new window: Easy.
        tick(&mut gate, &world, &profile, 17_000);
        window(&mut world, &[(1, 1)], 0, 18_000);
        tick(&mut gate, &world, &profile, 18_000);
        let orders = tick(&mut gate, &world, &profile, 19_500);
        assert_eq!(entered(&orders), Some((1, 1)));
        // Refused too: out for today.
        tick(&mut gate, &world, &profile, 35_000);
        window(&mut world, &[(1, 1)], 0, 36_000);
        tick(&mut gate, &world, &profile, 36_000);
        let orders = tick(&mut gate, &world, &profile, 37_500);
        assert_eq!(entered(&orders), None);
        assert_eq!(marks(&orders).len(), 1);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("No difficulty up to Normal accepted the entry, gate unavailable; paused")
        );
    }

    #[test]
    fn the_first_difficulty_is_no_harder_than_the_window_opens() {
        let profile = profile();
        let mut world = world(1);
        world.apply(
            &Message::TrinityTrialsGateWindowCommand(TrinityTrialsGateWindowCommand {
                openAttributes: vec![Some(Box::new(TupleTwoModule {
                    param0: "1".into(),
                    param1: "1".into(),
                }))],
                openDifficulty: 3,
                ..Default::default()
            }),
            0,
        );
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 1500)),
            Some((1, 3))
        );
    }

    #[test]
    fn the_run_that_took_the_last_attempt_is_out_for_today_on_leaving() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, &[(1, 1)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        assert!(entered(&tick(&mut gate, &world, &profile, 1500)).is_some());
        tick(&mut gate, &super::tests::world(779), &profile, 3000);
        let orders = tick(&mut gate, &world, &profile, 60_000);
        assert_eq!(marks(&orders).len(), 1);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Run ended, that was the last attempt (no free run, no ticket left); paused")
        );
    }

    #[test]
    fn the_ladder_starts_at_the_top_again_for_another_setting_or_a_new_day() {
        let mut profile = profile();
        let mut world = world(1);
        let mut gate = TrinityTrials::new(1);
        // Nightmare refused (no instance): Expert next.
        window(&mut world, &[(1, 1)], 0, 0);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 1500)),
            Some((1, 5))
        );
        tick(&mut gate, &world, &profile, 17_000);
        // A new day: Nightmare again.
        let next_day = Setup {
            wall: 30 * H,
            next_reset: 48 * H,
            ..Setup::default()
        };
        window(&mut world, &[(1, 1)], 0, 18_000);
        tick_on(&mut gate, &world, &profile, &next_day, 18_000);
        let orders = tick_on(&mut gate, &world, &profile, &next_day, 19_500);
        assert_eq!(entered(&orders), Some((1, 5)));
        // Refused again, then set to Normal: Normal, not Expert.
        tick_on(&mut gate, &world, &profile, &next_day, 35_000);
        profile.trinity_trials.difficulty = 2;
        window(&mut world, &[(1, 1)], 0, 36_000);
        tick_on(&mut gate, &world, &profile, &next_day, 36_000);
        let orders = tick_on(&mut gate, &world, &profile, &next_day, 37_500);
        assert_eq!(entered(&orders), Some((1, 2)));
    }

    #[test]
    fn a_refused_difficulty_steps_down_at_once() {
        let profile = profile();
        let mut world = world(1);
        let mut gate = TrinityTrials::new(1);
        window(&mut world, &[(1, 1)], 0, 0);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 1500)),
            Some((1, 5))
        );
        // "Not enough resources" a second after: Expert 0.3 s later, the same window.
        let line = orbiter_protocol::LegacyModule {
            message: "0|A|STM|ttip_not_enough_resources".into(),
        };
        world.apply(&Message::LegacyModule(line), 2500);
        assert_eq!(entered(&tick(&mut gate, &world, &profile, 2600)), None);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 2900)),
            Some((1, 4))
        );
        // No word and no instance: given up after 6 s, the next window tries Hard.
        tick(&mut gate, &world, &profile, 8000);
        assert_eq!(gate.kind().active, 4);
        tick(&mut gate, &world, &profile, 9000);
        assert_eq!(gate.kind().active, 0);
        window(&mut world, &[(1, 1)], 0, 10_000);
        tick(&mut gate, &world, &profile, 10_000);
        assert_eq!(
            entered(&tick(&mut gate, &world, &profile, 11_500)),
            Some((1, 3))
        );
    }

    #[test]
    fn the_gates_map_is_the_modules_own() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, &[(1, 1)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        assert!(entered(&tick(&mut gate, &world, &profile, 1500)).is_some());
        tick(&mut gate, &super::tests::world(779), &profile, 3000);
        assert!(gate.in_gate(&super::tests::world(779)));
        assert!(!TrinityTrials::new(2).in_gate(&super::tests::world(779)));
    }

    #[test]
    fn the_completion_line_ends_the_run_without_putting_the_gate_out() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, &[(1, 1)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        tick(&mut gate, &world, &profile, 1500);
        let mut inside = super::tests::world(779);
        tick(&mut gate, &inside, &profile, 3000);
        assert_eq!(gate.kind().active, 5);
        let line = orbiter_protocol::LegacyModule {
            message: "0|A|STD|log_msg_gg_completed_trinitytrials".into(),
        };
        inside.apply(&Message::LegacyModule(line), 4000);
        let orders = tick(&mut gate, &inside, &profile, 4000);
        assert_eq!(gate.kind().active, 0);
        assert!(!orders.ask.iter().any(|a| matches!(a, FleetAsk::Gate(_))));
    }

    #[test]
    fn the_pet_is_put_away_outside_and_as_the_page_says_inside() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, &[(1, 1)], 0, 0);
        let mut gate = TrinityTrials::new(1);
        tick(&mut gate, &world, &profile, 0);
        // The engine puts it away on every tick outside, before a run too.
        assert!(gate.pet_away(&world));
        tick(&mut gate, &world, &profile, 1500);
        let inside = super::tests::world(779);
        tick(&mut gate, &inside, &profile, 3000);
        assert!(!gate.pet_away(&inside));
        tick(&mut gate, &world, &profile, 60_000);
        assert!(gate.pet_away(&world));
    }
}
