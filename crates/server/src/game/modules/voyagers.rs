//! The Voyagers' Ascent module on the gate engine (see [`super::gate`]). Outside, the ship goes to
//! its company's X-1 (or stays on its X-8) and jumps the Voyagers portal; the server opens the
//! gate's window, and 1.5 s later the module asks to enter the level set (the highest open, or the
//! one set if lower), free while free runs are left, else for a token. With none of either left,
//! the gate's out for the day and the "no attempts" action applies. Inside, the engine fights each
//! wave, collecting nothing, idling in the middle of the map; the server ejects the ship once it's
//! done.
//!
//! The gate's maps are learned ([`GateMaps`]): the map the ship lands on after its enter request
//! and those it reaches from there through a portal on (509, "GG Voyagers' Ascent", is also
//! "Kristallon Apotheosis", so it isn't taken alone); the wave count is unknown; NPCs are fought as
//! the NPC table has them.

use super::gate::{
    Day, ENTER_WAIT, Entry, FightSetup, Floor, Gate, GateKind, GateMaps, GateRun, Outside,
    WindowEntry, base_map, design_portal, level_name, wave_line, wave_no,
};
use crate::api::{NoAttempts, Profile};
use crate::game::bot::{Orders, VoyagersOrder};
use crate::game::world::{DAY, Ms, VoyagersWindow, World, due, map_name};

/// The Voyager's Ascent module.
pub type VoyagersAscent = GateRun<Voyagers>;

impl VoyagersAscent {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Voyagers::default(), seed)
    }
}

const KEY: &str = "voyagers_ascent";

/// The gate: the Voyagers portal (design 306, on X-1 and X-8) opens its window. Its maps are
/// learned (see [`GateMaps`]).
static GATE: Gate = Gate {
    key: KEY,
    maps: &[],
    entry: Entry::Window(306),
};

/// The gate's info asked for at most this often while none came.
const INFO_GAP: Ms = 60_000;

/// The wave an NPC's name says it's from: the number it ends with (a guess: the trailing digits).
fn wave_of(name: &str) -> Option<u32> {
    let name = name.trim_end();
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    (digits > 0 && digits < name.len())
        .then(|| name[name.len() - digits..].parse().ok())
        .flatten()
}

/// The Voyager's Ascent kind: the window answered, the run's level, start and wave.
#[derive(Default)]
pub struct Voyagers {
    /// The enter request: when, and the map the ship was on then.
    entering: Option<(Ms, Option<u32>)>,
    /// The portal jumped, the window answered.
    window: WindowEntry,
    info_asked: Option<Ms>,
    /// In the gate last tick; when the last run ended.
    was_inside: bool,
    run_ended: Option<Ms>,
    level: i32,
    started: Option<Ms>,
    wave: u32,
    /// The gate's maps, as learned.
    maps: GateMaps,
    status: Option<String>,
    now: Ms,
}

impl Voyagers {
    /// The window, if one came within 30 s that's not been answered.
    fn unanswered<'w>(&self, world: &'w World, now: Ms) -> Option<&'w VoyagersWindow> {
        (world.voyagers.as_ref()).filter(|w| self.window.fresh(w.at, now))
    }

    /// The stars the run is on for now: 3 within the 3-star time, and so on.
    fn stars(&self, world: &World) -> u32 {
        let (Some(started), Some(w)) = (self.started, &world.voyagers) else {
            return 0;
        };
        let secs = i64::try_from(self.now.saturating_sub(started) / 1000).unwrap_or(i64::MAX);
        (w.star_s.iter().zip([3, 2, 1]))
            .find(|(limit, _)| **limit > 0 && secs <= i64::from(**limit))
            .map_or(0, |(_, stars)| stars)
    }

    /// The level to enter: the highest open, or the one set if lower.
    fn level(profile: &Profile, w: &VoyagersWindow) -> i32 {
        match i32::from(profile.voyagers_ascent.difficulty_level) {
            0 => w.max_open_level,
            set => set.min(w.max_open_level),
        }
    }

    /// After a run, or a failed entry: ready for the next.
    fn reset(&mut self) {
        self.entering = None;
        self.window.reset();
        (self.level, self.started, self.wave) = (0, None, 0);
    }
}

impl GateKind for Voyagers {
    const NAME: &'static str = "voyager's ascent";
    const KEY: Option<&'static str> = Some(KEY);

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world
            .map_id
            .filter(|&m| self.maps.contains(m))
            .map(|_| &GATE)
    }

    fn pre_tick(&mut self, world: &World, _profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        (self.status, self.now) = (None, now);
        self.maps.note(Self::NAME, world, self.entering, now);
        let inside = self.inside(world).is_some();
        if inside {
            self.entering = None;
            self.started.get_or_insert(now);
            let waves = world.ships.values().filter(|n| n.npc);
            self.wave = waves
                .filter_map(|n| wave_of(&n.name))
                .fold(self.wave, u32::max);
            let mut line = if self.level > 0 {
                level_name(self.level)
            } else {
                "Voyager's Ascent".into()
            };
            if self.wave > 0 {
                line += &format!(", wave {}", self.wave);
            }
            let stars = self.stars(world);
            if stars > 0 {
                line += &format!(", {stars} ★");
            }
            self.status = Some(wave_line(&line, world));
        } else if self.was_inside {
            tracing::info!(
                "{}: Run finished - checking for another attempt",
                Self::NAME
            );
            self.reset();
            self.run_ended = Some(now);
        }
        self.was_inside = inside;
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        if let Some((at, _)) = self.entering {
            if now < at + ENTER_WAIT {
                return Outside::Wait("Entering - waiting for the instance".into());
            }
            tracing::info!("{}: no instance after the enter request", Self::NAME);
            self.reset();
        }
        // A fresh window (since the last run and the daily reset): with no free run and no token
        // it's done for today; with no level open, out for now.
        let age = i64::try_from(now.saturating_sub(world.voyagers.as_ref().map_or(now, |w| w.at)))
            .unwrap_or(i64::MAX);
        if let Some(w) = self.unanswered(world, now)
            && self.run_ended.is_none_or(|end| w.at > end)
            && floor.wall.saturating_sub(age) > floor.next_reset - DAY
        {
            let why = if w.free_left() <= 0 && w.tokens <= 0 {
                Some(("No free attempts or tokens left", true))
            } else if Self::level(profile, w) < 1 {
                Some(("Cannot enter gate - no level open", false))
            } else {
                None
            };
            if let Some((why, today)) = why {
                self.window.answered = Some(w.at);
                let why = why.into();
                return Outside::Out { why, today };
            }
        }
        Outside::Go(&GATE)
    }

    fn enter(
        &mut self,
        world: &World,
        profile: &Profile,
        gate: &'static Gate,
        _floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        // No info yet: asked for, now and then (`VoyagersUIRequest`).
        let none = world.voyagers.is_none() && !world.voyagers_pass;
        if none && due(self.info_asked, INFO_GAP, now) {
            self.info_asked = Some(now);
            orders.voyagers = Some(VoyagersOrder::Info);
        }
        // The window's open: held 1.5 s, then the level asked for.
        if let Some(w) = self.unanswered(world, now) {
            if !self.window.held(now) {
                self.status = Some("Gate ready, entering...".into());
                return true;
            }
            self.window.answer(w.at);
            let level = Self::level(profile, w);
            let free = w.free_used < w.max_free;
            // As the server refuses.
            if level < 1 || level > w.max_open_level || (!free && w.tokens <= 0) {
                tracing::info!("{}: Cannot enter gate", Self::NAME);
                self.status = Some("Cannot enter gate".into());
                return true;
            }
            orders.voyagers = Some(VoyagersOrder::Enter { level, free });
            self.reset();
            (self.entering, self.level, self.started) =
                (Some((now, world.map_id)), level, Some(now));
            let what = format!("Entering level {}", level_name(level));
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
            self.status = Some("Jumping into Voyagers portal".into());
        }
        false
    }

    /// The company's X-1, or its X-8 where it is (both have the portal); none in the gate.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        base_map(world)
    }

    fn waiting_portal(&self, world: &World) -> String {
        let on = world.map_id.map(map_name).unwrap_or_default();
        format!("On {on} - waiting for Voyagers portal")
    }

    fn wave(&self, _world: &World, _gate: &Gate) -> Option<i16> {
        wave_no(self.wave)
    }

    fn no_attempts(&self, profile: &Profile) -> NoAttempts {
        profile.voyagers_ascent.no_attempts.clone()
    }

    /// Done for the day while the gate's known out.
    fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Voyager's Ascent",
            complete: floor.known_out(),
            resets_daily: true,
            entering: self.entering.is_some(),
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.voyagers_ascent.log_status
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.voyagers_ascent.corner_rule)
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
        Message, ShipCreateCommand, ShipInitializationCommand, VoyagersGateWindowCommand,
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

    fn window(world: &mut World, free_used: i32, tokens: i32, now: Ms) {
        world.apply(
            &Message::VoyagersGateWindowCommand(VoyagersGateWindowCommand {
                Star3Seconds: 300,
                Star2Seconds: 600,
                Star1Seconds: 900,
                maxOpenLevel: 3,
                maxFreeNum: 2,
                freeChallengedNum: free_used,
                curLootAmount: tokens,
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
            module: ModuleKind::VoyagersAscent,
            ..Profile::default()
        }
    }

    fn tick(gate: &mut VoyagersAscent, world: &World, profile: &Profile, now: Ms) -> Orders {
        tick_on(gate, world, profile, &setup(), now)
    }

    fn tick_on(
        gate: &mut VoyagersAscent,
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

    fn marks(orders: &Orders) -> Vec<gates::GateMark> {
        (orders.ask.iter())
            .filter_map(|a| match a {
                FleetAsk::Gate(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    /// Entered from map 1 at `now`, with a fresh window there.
    fn entered(gate: &mut VoyagersAscent, now: Ms) -> World {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, 0, 0, now);
        tick(gate, &world, &profile, now);
        let orders = tick(gate, &world, &profile, now + 1500);
        assert!(matches!(orders.voyagers, Some(VoyagersOrder::Enter { .. })));
        world
    }

    #[test]
    fn levels_and_waves_by_name() {
        assert_eq!(level_name(3), "Hard");
        assert_eq!(level_name(7), "Level 7");
        assert_eq!(wave_of("-=[ Voyager ]=- 12"), Some(12));
        assert_eq!(wave_of("-=[ Voyager ]=- \u{3b1}4"), Some(4));
        assert_eq!(wave_of("-=[ Lordakia ]=-"), None);
        assert_eq!(wave_of("42"), None);
    }

    #[test]
    fn jumps_the_portal_then_enters_the_level_once_the_window_has_been_open_1_5_s() {
        let profile = profile();
        let mut world = world(1);
        let mut gate = VoyagersAscent::new(1);
        // No window yet: asked for, the X-1 is where it goes.
        let orders = tick(&mut gate, &world, &profile, 1000);
        assert_eq!(orders.voyagers, Some(VoyagersOrder::Info));
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 1000), Some(1));
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("On 1-1 - waiting for Voyagers portal")
        );
        // The portal: to it and through it, once; the window waited for.
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 306,
            },
        );
        assert!(tick(&mut gate, &world, &profile, 2000).jump);
        let orders = tick(&mut gate, &world, &profile, 5000);
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Waiting for gate window...")
        );
        // The window: held 1.5 s, then the highest open level asked for, free.
        window(&mut world, 0, 0, 6000);
        assert_eq!(tick(&mut gate, &world, &profile, 6000).voyagers, None);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Gate ready, entering...")
        );
        let orders = tick(&mut gate, &world, &profile, 7500);
        assert_eq!(
            orders.voyagers,
            Some(VoyagersOrder::Enter {
                level: 3,
                free: true
            })
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering level Hard")
        );
        assert!(gate.daily(&world).unwrap().mid_run);
        // Then waiting for the instance, no jump.
        let orders = tick(&mut gate, &world, &profile, 9000);
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering - waiting for the instance")
        );
    }

    #[test]
    fn the_map_landed_on_after_entering_is_the_gate_and_its_waves_counted() {
        let mut profile = profile();
        profile.voyagers_ascent.difficulty_level = 1;
        let mut world = world(1);
        window(&mut world, 2, 1, 0);
        let mut gate = VoyagersAscent::new(1);
        tick(&mut gate, &world, &profile, 0);
        let orders = tick(&mut gate, &world, &profile, 1500);
        // No free run left: a token's.
        assert_eq!(
            orders.voyagers,
            Some(VoyagersOrder::Enter {
                level: 1,
                free: false
            })
        );
        let mut inside = super::tests::world(777);
        inside.voyagers = world.voyagers.clone();
        spawn(
            &mut inside,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Voyager ]=- 3".into(),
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
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Easy, wave 3, 3 ★: 1 NPCs")
        );
        // Out again: the run's over.
        tick(&mut gate, &world, &profile, 600_000);
        assert!(!gate.daily(&world).unwrap().mid_run);
    }

    #[test]
    fn a_fresh_window_with_no_free_run_and_no_token_is_out_for_today() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, 2, 0, 0);
        let mut gate = VoyagersAscent::new(1);
        let orders = tick(&mut gate, &world, &profile, 0);
        let out = marks(&orders);
        assert_eq!(
            out[0].out.map(|o| (o.until, o.source)),
            Some((24 * H, GateSource::DailyDone))
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("No free attempts or tokens left; paused")
        );
        assert!(gate.daily(&world).unwrap().complete);
        // Held meanwhile: no info asked for.
        let mut setup = setup();
        setup.gates.apply(&out[0], setup.wall);
        let mut world = super::tests::world(1);
        let orders = tick_on(&mut gate, &world, &profile, &setup, 100_000);
        assert_eq!(orders.voyagers, None);
        assert!(gate.daily(&world).unwrap().complete);
        // The next day, open again: not done, though the window's still yesterday's.
        window(&mut world, 2, 0, 0);
        setup.wall = 25 * H;
        setup.next_reset = 48 * H;
        let orders = tick_on(&mut gate, &world, &profile, &setup, 200_000);
        assert!(!gate.daily(&world).unwrap().complete);
        assert_eq!(marks(&orders), vec![]);
    }

    #[test]
    fn a_window_from_before_the_daily_reset_or_older_than_30_s_doesnt_mark_it_out() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, 2, 0, 0);
        let mut gate = VoyagersAscent::new(1);
        assert_eq!(marks(&tick(&mut gate, &world, &profile, 31_000)), vec![]);
        // Fresh, but from before the reset (10 s ago, the reset 5 s ago).
        window(&mut world, 2, 0, 40_000);
        let setup = Setup {
            wall: 24 * H + 5000,
            next_reset: 48 * H,
            ..Setup::default()
        };
        let orders = tick_on(&mut gate, &world, &profile, &setup, 50_000);
        assert_eq!(marks(&orders), vec![]);
    }

    #[test]
    fn no_level_open_is_out_for_now_not_a_jump_every_10_s() {
        let profile = profile();
        let mut world = world(1);
        window(&mut world, 0, 0, 0);
        world.voyagers.as_mut().unwrap().max_open_level = 0;
        let mut gate = VoyagersAscent::new(1);
        let orders = tick(&mut gate, &world, &profile, 0);
        assert_eq!(
            marks(&orders)[0].out.map(|o| o.source),
            Some(GateSource::NoAttempts)
        );
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Cannot enter gate - no level open; paused")
        );
    }

    #[test]
    fn the_gates_maps_are_learned_per_module_and_never_an_ordinary_map_or_after_a_death() {
        let profile = profile();
        // Landed on X-1 again (refused, a flee): not the gate.
        let mut gate = VoyagersAscent::new(1);
        entered(&mut gate, 0);
        tick(&mut gate, &world(2), &profile, 3000);
        assert!(!gate.in_gate(&world(2)));
        // Died, then somewhere new: not the gate either.
        let mut gate = VoyagersAscent::new(1);
        let mut dead = entered(&mut gate, 0);
        dead.death = Some(Default::default());
        tick(&mut gate, &dead, &profile, 2000);
        tick(&mut gate, &world(777), &profile, 3000);
        assert!(!gate.in_gate(&world(777)));
        // Learned by one module, not by another (another account's).
        let mut gate = VoyagersAscent::new(1);
        entered(&mut gate, 0);
        tick(&mut gate, &world(777), &profile, 3000);
        assert!(gate.in_gate(&world(777)));
        assert!(!VoyagersAscent::new(2).in_gate(&world(777)));
        // 509 is also Kristallon Apotheosis': not taken alone.
        assert!(!VoyagersAscent::new(2).in_gate(&world(509)));
    }

    #[test]
    fn a_map_reached_inside_through_a_portal_on_is_the_gates_too() {
        let profile = profile();
        let mut gate = VoyagersAscent::new(1);
        entered(&mut gate, 0);
        let mut inside = world(777);
        inside.portals.insert(
            5,
            Portal {
                x: 1050,
                y: 1000,
                design: 6,
            },
        );
        tick(&mut gate, &inside, &profile, 3000);
        tick(&mut gate, &world(778), &profile, 5000);
        assert!(gate.in_gate(&world(778)));
        assert!(gate.daily(&world(778)).unwrap().mid_run);
        // Out by the server's eject (to X-1): no more learned.
        tick(&mut gate, &world(1), &profile, 9000);
        assert!(!gate.in_gate(&world(1)));
    }
}
