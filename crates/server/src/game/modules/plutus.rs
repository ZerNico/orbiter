//! The Gauntlet of Plutus module on the gate engine (see [`super::gate`]). The server says the
//! gauntlet's state (`PlutusStatusCommand`): not running (or not said yet), done for today, open,
//! or inside. Open, the P.E.T. goes in, the ship goes to its company's X-8 (Normal) or X-1 (Easy,
//! "Easy mode") and jumps the gauntlet's portal; inside, the engine fights each wave and takes the
//! portal on along the gauntlet's maps (the one the atlas knows leads on, see [`along_chain`]; one
//! it knows nothing of only with the map clear, and on the boss map not one that was there as the
//! ship came, its way home), boxes collected after each wave. On the boss map, Plutus's warheads go
//! first, then his turrets, then Plutus, the kill burst config pinned while he's below 30 % (not
//! while repairing); with a heal generator up the ship holds next to it, over the repair flee; with
//! Plutus's slow on the hero, EMP-01 ("Auto EMP"). Done for today, it's out: from the boss map by
//! the trove (whose only way leads home), else home; elsewhere by a portal known to lead off the
//! gauntlet, or a regular gate's. Unlike the other gates it has no "no attempts" action: its day is
//! done when the gauntlet's done or not running, and Auto Rotation's daily latch reads that.
//!
//! The maps are 410–415 and the trove 469 for Normal, 450–455 and 470 for Easy, entered by portals
//! 24 on X-8 and 235 on X-1); the boss map is taken to be the last before the trove ("GoP …
//! Final"); the NPCs are matched by the client's names ("Plutus Warhead", "Plutus Turret", "Plutus
//! Boss"); the slow (effect 9, which no visual modifier maps to) is taken to be the hero's speed
//! below 60 % of the most it's been; the boss map's way home is the portal there on arrival.

use super::gate::{
    Day, Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn, along_chain,
    exit_portal, on_or_out,
};
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::company::company_map;
use crate::game::geometry::{Nearest, bearing, distance, point};
use crate::game::items::EMP;
use crate::game::world::{Ms, PlutusStatus, Portal, Ship, World, due};
use std::collections::{BTreeMap, BTreeSet};

/// The Gauntlet of Plutus module.
pub type GauntletOfPlutus = GateRun<Plutus>;

impl GauntletOfPlutus {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Plutus::default(), seed)
    }
}

const KEY: &str = "gauntlet_of_plutus";

/// The gauntlets: their maps in order (five waves, the boss map, the trove), and the portal into
/// them on X-8 (Normal) and X-1 (Easy).
static NORMAL: Gate = Gate {
    key: "gop_normal",
    maps: &[410, 411, 412, 413, 414, 415, 469],
    entry: Entry::Portal(24),
};
static EASY: Gate = Gate {
    key: "gop_easy",
    maps: &[450, 451, 452, 453, 454, 455, 470],
    entry: Entry::Portal(235),
};
/// The boss map's place in the maps (a guess: "GoP … Final").
const BOSS: usize = 5;

/// The NPCs, by a part of their names (guesses: the client's names).
const WARHEAD: &str = "Warhead";
const TURRET: &str = "Turret";
const PLUTUS: &str = "Plutus";
/// The kill burst below this share of Plutus's hull.
const BURST_BELOW: f64 = 0.3;
/// The heal generator's `AssetType` (`GOP_GENERATOR_GREEN`, 63), held this far from, a little round
/// from where the ship is.
const HEAL_GENERATOR: &str = "gop_generator_green";
const HOLD_AWAY: f64 = 250.0;
const HOLD_TURN: f64 = 0.25;
/// EMP-01 against the slow, at most this often; slowed below this share (%) of the hero's most
/// speed (a guess: the slow is effect 9, which isn't read).
const SLOWED_BELOW: i32 = 60;
const EMP_GAP: Ms = 5000;
/// The portals on the boss map this long after landing there: the way home.
const ARRIVAL: Ms = 5000;

/// The Gauntlet of Plutus kind: what it reads of the boss map.
#[derive(Default)]
pub struct Plutus {
    boss_map: bool,
    /// The nearest heal generator on the boss map.
    generator: Option<(i32, i32)>,
    /// The kill burst config pinned.
    pinned: bool,
    emp_at: Option<Ms>,
    /// The hero's most speed: its normal one.
    top_speed: i32,
    /// On the boss map since; the portals there then (its way home), by id.
    boss_since: Option<Ms>,
    home: BTreeSet<i32>,
    status: Option<String>,
}

/// The gauntlet the settings choose.
fn gate(profile: &Profile) -> &'static Gate {
    if profile.gauntlet_of_plutus.easy_version {
        &EASY
    } else {
        &NORMAL
    }
}

/// The nearest NPC whose name has `part`.
fn nearest(world: &World, part: &str, now: Ms) -> Option<i32> {
    let here = world.hero_at(now)?;
    (world.ships.values())
        .filter(|n| n.npc && n.name.contains(part))
        .nearest(here, |s| s.motion.at(now))
        .map(|n| n.user_id)
}

impl Plutus {
    /// Along the gauntlet: one whose way isn't known only with the map clear, and not the boss
    /// map's way home.
    fn next_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        let clear = !world.ships.values().any(|n| n.npc);
        along_chain(world, gate, leads, |id| clear && !self.home.contains(&id))
    }

    fn unpin(&mut self) {
        if self.pinned {
            tracing::info!("{}: kill burst config off", Self::NAME);
            self.pinned = false;
        }
    }

    /// The pin for Plutus at his hull now.
    fn burst(&mut self, world: &World, plutus: i32) {
        let share = world.ships.get(&plutus).map_or(1.0, Ship::hull_share);
        if share > 0.0 && share < BURST_BELOW {
            if !self.pinned {
                tracing::info!("{}: Plutus below 30 %: kill burst config on", Self::NAME);
                self.pinned = true;
            }
        } else {
            self.unpin();
        }
    }

    /// The hero's slowed: its speed well below its normal (the slow's effect, a guess).
    fn slowed(&self, world: &World) -> bool {
        (world.hero.as_ref())
            .is_some_and(|h| h.speed > 0 && h.speed * 100 < self.top_speed * SLOWED_BELOW)
    }

    /// The point held by the generator: this far from it, a little round from the ship.
    fn hold_point(world: &World, g: (i32, i32), now: Ms) -> Option<(i32, i32)> {
        Some(point(
            g,
            bearing(g, world.hero_at(now)?) - HOLD_TURN,
            HOLD_AWAY,
        ))
    }
}

impl GateKind for Plutus {
    /// The P.E.T. stays in while the gauntlet's open and the ship's outside it.
    fn pet_enabled(&self, world: &World) -> Option<bool> {
        let open = matches!(
            world.plutus_status(),
            PlutusStatus::Available | PlutusStatus::Inside
        );
        (open && gate_of(world).is_none()).then_some(false)
    }

    const NAME: &'static str = "gauntlet of plutus";
    const RULE: Option<&'static str> = Some(KEY);

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        gate_of(world)
    }

    fn pre_tick(&mut self, world: &World, _profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        self.status = None;
        if let Some(hero) = &world.hero {
            self.top_speed = self.top_speed.max(hero.speed);
        }
        let Some(gate) = self.inside(world) else {
            (self.boss_map, self.generator, self.boss_since) = (false, None, None);
            self.home.clear();
            self.unpin();
            return false;
        };
        self.boss_map = world.map_id == Some(gate.maps[BOSS]);
        // Just on the boss map: the portals there lead home.
        if self.boss_map {
            let since = *self.boss_since.get_or_insert(now);
            if now < since + ARRIVAL {
                self.home.extend(world.portals.keys());
            }
        } else {
            self.boss_since = None;
            self.home.clear();
        }
        // Off the boss map, or a portal up (Plutus down): no burst.
        if !self.boss_map || !world.portals.is_empty() {
            self.unpin();
        }
        let here = world.hero_at(now);
        self.generator = here.filter(|_| self.boss_map).and_then(|here| {
            (world.stations.values())
                .filter(|s| s.kind == HEAL_GENERATOR)
                .map(|s| (s.x, s.y))
                .nearest(here, |&p| p)
        });
        // What it's at.
        let npcs = world.ships.values().filter(|n| n.npc).count();
        self.status = Some(match (self.generator, here) {
            (Some(g), Some(here)) => format!("Generator + combat | d={}", distance(here, g) as i32),
            _ if npcs > 0 => {
                let fight = if self.boss_map { "Boss fight" } else { "Wave" };
                let target = (world.attacking)
                    .and_then(|id| world.ships.get(&id))
                    .map_or("acquiring", |n| n.name.as_str());
                format!("{fight}: {target} | {npcs} NPCs")
            }
            _ => "Waiting for wave".into(),
        });
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        _now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        match world.plutus_status() {
            PlutusStatus::Ended => Outside::Wait("Event not active".into()),
            PlutusStatus::Completed => Outside::Wait("Completed for today".into()),
            PlutusStatus::Available | PlutusStatus::Inside => {
                let gate = gate(profile);
                let Entry::Portal(design) = gate.entry else {
                    return Outside::Took;
                };
                let portal = world.portals.values().any(|p| p.design == design);
                let on_entry = self.entry_map(world, profile) == world.map_id;
                self.status = Some(if !on_entry {
                    "Traveling to entry map".into()
                } else if portal {
                    let level = if gate.key == EASY.key {
                        "Easy"
                    } else {
                        "Normal"
                    };
                    format!("Jumping into {level}")
                } else {
                    "Waiting for the entrance portal".into()
                });
                Outside::Go(gate)
            }
        }
    }

    /// The company's X-8 for Normal, its X-1 for Easy; while the gauntlet's open.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        if !matches!(
            world.plutus_status(),
            PlutusStatus::Available | PlutusStatus::Inside
        ) {
            return None;
        }
        let slot = if profile.gauntlet_of_plutus.easy_version {
            1
        } else {
            8
        };
        company_map(slot, world.hero.as_ref()?.faction)
    }

    fn tuning(&self, _world: &World, profile: &Profile, _gate: &Gate) -> Tuning {
        let collect = profile.gauntlet_of_plutus.collect_after_wave;
        Tuning {
            collect_boxes: collect,
            collect_before_jump: collect,
            ..Tuning::default()
        }
    }

    /// Done for today: out by the exit portal.
    fn exit(&self, world: &World, _profile: &Profile, _gate: &Gate) -> bool {
        world.plutus_status() == PlutusStatus::Completed
    }

    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        let next = self.next_portal(world, gate, leads);
        on_or_out(next, npcs, || self.exit_portal(world, gate, leads))
    }

    /// From the boss map the trove first (its only way leads home), else home; elsewhere a
    /// portal known to lead off the gauntlet or a regular gate's, and from the trove any.
    fn exit_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        let trove = gate.maps.last().copied();
        let find = |f: &dyn Fn(i32) -> bool| {
            (world.portals.iter())
                .find(|&(&id, _)| f(id))
                .map(|(_, p)| p)
        };
        let to_trove = |id| leads.get(&id).copied() == trove;
        let unknown = |id| !leads.contains_key(&id) && !self.home.contains(&id);
        if self.boss_map
            && let Some(p) = find(&|id| to_trove(id)).or_else(|| find(&unknown))
        {
            return Some(p);
        }
        exit_portal(world, gate, leads)
            .or_else(|| find(&|id| self.boss_map && self.home.contains(&id)))
            .or_else(|| find(&|_| world.map_id == trove))
    }

    /// On the boss map: a warhead, then a turret, then Plutus; the one fought kept if it's of the
    /// kind.
    fn target(&mut self, world: &World, _profile: &Profile, _gate: &Gate, now: Ms) -> Option<i32> {
        if !self.boss_map {
            return None;
        }
        let current = (world.selected).and_then(|id| world.ships.get(&id));
        for part in [WARHEAD, TURRET] {
            if let Some(id) = nearest(world, part, now) {
                self.unpin();
                let keep = current.filter(|n| n.npc && n.name.contains(part));
                return Some(keep.map_or(id, |n| n.user_id));
            }
        }
        let plutus = nearest(world, PLUTUS, now)?;
        self.burst(world, plutus);
        Some(plutus)
    }

    /// By the heal generator (held there, over the repair flee).
    fn hold(&self, world: &World, _target: Option<i32>, now: Ms) -> Option<(i32, i32)> {
        Self::hold_point(world, self.generator?, now)
    }

    /// The kill burst config while pinned; EMP-01 against the slow on the boss map.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.gauntlet_of_plutus;
        // Not over the repair config.
        if self.pinned && !repairing {
            orders.mode = Some(s.end_gate_config);
        }
        let slowed = self.slowed(world);
        let ready = world.usable(EMP);
        if self.boss_map && s.auto_emp && slowed && ready && due(self.emp_at, EMP_GAP, now) {
            self.emp_at = Some(now);
            orders.use_items.push(EMP.to_owned());
            tracing::info!("{}: Auto-EMP fired", Self::NAME);
        }
    }

    /// The generator's point, else the middle of the map.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        if let Some((x, y)) = self.generator {
            return (x, y);
        }
        world.middle()
    }

    fn day(&self, world: &World, _floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Gauntlet of Plutus",
            complete: matches!(
                world.plutus_status(),
                PlutusStatus::Completed | PlutusStatus::Ended
            ),
            resets_daily: true,
            ..Day::default()
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.gauntlet_of_plutus.log_status
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.gauntlet_of_plutus.corner_rule)
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

/// The gauntlet whose map the ship is on.
fn gate_of(world: &World) -> Option<&'static Gate> {
    let map = world.map_id?;
    [&NORMAL, &EASY].into_iter().find(|g| g.maps.contains(&map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{self, gate_tick, hero, with_hero};
    use orbiter_protocol::{
        AssetCreateCommand, AssetType, AssetTypeModule, Message, Mode, PlutusInfoCommand,
        PlutusStatusCommand,
    };

    fn world(map: i32, mode: Option<Mode>) -> World {
        let mut world = with_hero(hero(map));
        if let Some(mode) = mode {
            world.apply(
                &Message::PlutusStatusCommand(PlutusStatusCommand {
                    lifes: 3,
                    mode,
                    timeLeft: 3_600_000,
                }),
                0,
            );
        }
        world
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32) {
        testing::npc(world, id, name, (x, 1000));
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::GauntletOfPlutus,
            ..Profile::default()
        }
    }

    fn tick(gate: &mut GauntletOfPlutus, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(gate, world, profile, &Setup::default(), now)
    }

    #[test]
    fn the_servers_mode_is_the_gauntlets_state() {
        let mut w = World::default();
        assert_eq!(w.plutus_status(), PlutusStatus::Ended);
        for (mode, status) in [
            (Mode::DONE, PlutusStatus::Completed),
            (Mode::FAIL, PlutusStatus::Completed),
            (Mode::RUNNING, PlutusStatus::Available),
            (Mode::INSIDE, PlutusStatus::Inside),
            (Mode::LASTDAY_FINISHED, PlutusStatus::Ended),
        ] {
            w.apply(
                &Message::PlutusInfoCommand(PlutusInfoCommand {
                    status: Some(Box::new(PlutusStatusCommand {
                        mode,
                        ..Default::default()
                    })),
                    ..Default::default()
                }),
                0,
            );
            assert_eq!(w.plutus_status(), status);
        }
    }

    #[test]
    fn outside_it_goes_to_the_x8_and_jumps_the_gauntlets_portal_while_open() {
        let profile = profile();
        let atlas = Default::default();
        // Not running: nowhere; its day done.
        let mut gate = GauntletOfPlutus::new(1);
        let mut world = world(20, None);
        tick(&mut gate, &world, &profile, 0);
        assert_eq!(gate.status(&profile).as_deref(), Some("Event not active"));
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), None);
        assert!(gate.daily(&world).unwrap().complete);
        // Done today.
        let done = super::tests::world(20, Some(Mode::DONE));
        tick(&mut gate, &done, &profile, 0);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Completed for today")
        );
        // Open: Normal from the X-8, Easy from the X-1; the P.E.T. in.
        world.plutus = done.plutus.clone();
        world.plutus.as_mut().unwrap().mode = 2;
        assert!(!gate.daily(&world).unwrap().complete);
        assert_eq!(gate.pet_enabled(&world), Some(false));
        let one = super::tests::world(1, Some(Mode::RUNNING));
        assert_eq!(gate.travel(&one, &profile, &atlas, 0), Some(20));
        tick(&mut gate, &one, &profile, 0);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Traveling to entry map")
        );
        let mut easy = profile.clone();
        easy.gauntlet_of_plutus.easy_version = true;
        assert_eq!(gate.travel(&one, &easy, &atlas, 0), Some(1));
        // On the X-8: its portal (not the Easy one) jumped.
        for (id, x, design) in [(7, 1100, 24), (8, 3000, 235)] {
            world.portals.insert(id, Portal { x, y: 1000, design });
        }
        assert!(tick(&mut gate, &world, &profile, 1000).jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Jumping into Normal")
        );
    }

    #[test]
    fn the_portal_on_is_the_one_known_to_lead_along_the_gauntlet() {
        // The boss map: one portal to the trove, one home, neither a regular gate's design.
        let mut world = world(415, Some(Mode::INSIDE));
        for (id, x) in [(1, 2000), (2, 9000)] {
            world.portals.insert(
                id,
                Portal {
                    x,
                    y: 1000,
                    design: 6,
                },
            );
        }
        let mut kind = Plutus::default();
        let pick = |kind: &mut Plutus, leads: &[(i32, u32)]| {
            let leads = leads.iter().copied().collect();
            kind.next_portal(&world, &NORMAL, &leads).map(|p| p.x)
        };
        assert_eq!(pick(&mut kind, &[]), Some(2000));
        assert_eq!(pick(&mut kind, &[(1, 20), (2, 469)]), Some(9000));
        // Only the way home known: the other one.
        assert_eq!(pick(&mut kind, &[(1, 20)]), Some(9000));
        // Both lead off: none (the engine's exit then).
        assert_eq!(pick(&mut kind, &[(1, 20), (2, 1)]), None);
        // Back to an earlier map isn't on.
        assert_eq!(pick(&mut kind, &[(1, 414), (2, 1)]), None);
    }

    #[test]
    fn on_the_boss_map_warheads_then_turrets_then_plutus_with_the_burst_below_30_percent() {
        let mut profile = profile();
        profile.gauntlet_of_plutus.end_gate_config.config = 2;
        let mut world = world(415, Some(Mode::INSIDE));
        npc(&mut world, 10, "-=[ Plutus Boss ]=-", 3000);
        npc(&mut world, 11, "-=[ Plutus Turret ]=-", 2500);
        npc(&mut world, 12, "-=[ Plutus Warhead ]=-", 4000);
        npc(&mut world, 13, "-=[ Plutus Warhead ]=-", 1500);
        let mut gate = GauntletOfPlutus::new(1);
        assert!(gate.in_gate(&world));
        tick(&mut gate, &world, &profile, 0);
        let mut kind = Plutus {
            boss_map: true,
            ..Plutus::default()
        };
        let mut pick = |world: &World| kind.target(world, &profile, &NORMAL, 0);
        assert_eq!(pick(&world), Some(13));
        world.ships.remove(&13);
        world.ships.remove(&12);
        assert_eq!(pick(&world), Some(11));
        world.ships.remove(&11);
        assert_eq!(pick(&world), Some(10));
        // Plutus low: the burst config pinned, until the portal's up.
        world.ships.get_mut(&10).unwrap().hull = Some((20, 100));
        let orders = tick(&mut gate, &world, &profile, 1000);
        assert!(gate.kind_pinned());
        assert_eq!(orders.mode.map(|m| m.config), Some(2));
        world.ships.remove(&10);
        world.portals.insert(
            1,
            Portal {
                x: 5000,
                y: 5000,
                design: 6,
            },
        );
        tick(&mut gate, &world, &profile, 2000);
        assert!(!gate.kind_pinned());
        // Not on the boss map: the engine's own pick.
        let wave = super::tests::world(411, Some(Mode::INSIDE));
        let mut kind = Plutus::default();
        kind.pre_tick(&wave, &profile, 0, &mut Orders::default());
        assert_eq!(kind.target(&wave, &profile, &NORMAL, 0), None);
    }

    #[test]
    fn by_a_heal_generator_it_holds_250_from_it_and_fires_emp_on_the_slow() {
        let mut profile = profile();
        profile.gauntlet_of_plutus.auto_emp = true;
        let mut world = world(415, Some(Mode::INSIDE));
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 50,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::GOP_GENERATOR_GREEN,
                })),
                posX: 5000,
                posY: 1000,
                ..Default::default()
            }),
            0,
        );
        npc(&mut world, 10, "-=[ Plutus Boss ]=-", 7000);
        world.hero.as_mut().unwrap().speed = 400;
        world.menu.insert(
            EMP.into(),
            crate::game::world::MenuItem {
                available: true,
                activatable: true,
                ..Default::default()
            },
        );
        let mut gate = GauntletOfPlutus::new(1);
        // At its normal speed: not slowed.
        let orders = tick(&mut gate, &world, &profile, 0);
        assert!(orders.use_items.is_empty());
        // To the generator's side facing the ship, a little round.
        let (x, y) = orders.move_to.expect("to the generator");
        assert!((distance((x, y), (5000, 1000)) - HOLD_AWAY).abs() < 2.0);
        assert!(x < 5000);
        // Its speed well down: the slow, EMP-01.
        world.hero.as_mut().unwrap().speed = 150;
        let orders = tick(&mut gate, &world, &profile, 1);
        assert_eq!(orders.use_items, [EMP]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Generator + combat | d=4000")
        );
        // Not again within 5 s; a little slower isn't the slow.
        assert!(tick(&mut gate, &world, &profile, 3000).use_items.is_empty());
        assert_eq!(tick(&mut gate, &world, &profile, 5001).use_items, [EMP]);
        world.hero.as_mut().unwrap().speed = 340;
        assert!(
            tick(&mut gate, &world, &profile, 20_000)
                .use_items
                .is_empty()
        );
    }

    /// The boss map with its way home (portal 1, there on arrival), Plutus up.
    fn boss_map(mode: Mode) -> (World, Plutus) {
        let mut world = world(415, Some(mode));
        world.portals.insert(
            1,
            Portal {
                x: 2000,
                y: 1000,
                design: 6,
            },
        );
        npc(&mut world, 10, "-=[ Plutus Boss ]=-", 7000);
        let mut kind = Plutus::default();
        kind.pre_tick(&world, &profile(), 0, &mut Orders::default());
        (world, kind)
    }

    #[test]
    fn on_the_boss_map_the_way_home_isnt_taken_on_nor_an_unknown_portal_with_npcs_up() {
        let (mut world, mut kind) = boss_map(Mode::INSIDE);
        let none = BTreeMap::new();
        assert_eq!(kind.next_portal(&world, &NORMAL, &none), None);
        // A portal later (the trove's), Plutus still up: not without knowing where it leads.
        world.portals.insert(
            2,
            Portal {
                x: 9000,
                y: 1000,
                design: 6,
            },
        );
        kind.pre_tick(&world, &profile(), 10_000, &mut Orders::default());
        assert_eq!(kind.next_portal(&world, &NORMAL, &none), None);
        let to_trove = [(2, 469)].into_iter().collect();
        assert_eq!(
            kind.next_portal(&world, &NORMAL, &to_trove).map(|p| p.x),
            Some(9000)
        );
        // Plutus down: the unknown one, never home.
        world.ships.remove(&10);
        assert_eq!(
            kind.next_portal(&world, &NORMAL, &none).map(|p| p.x),
            Some(9000)
        );
        world.portals.remove(&2);
        assert_eq!(kind.next_portal(&world, &NORMAL, &none), None);
    }

    #[test]
    fn done_on_the_boss_map_it_leaves_by_the_trove_else_home_whatever_their_designs() {
        let (mut world, mut kind) = boss_map(Mode::DONE);
        world.ships.remove(&10);
        let none = BTreeMap::new();
        // Only the way home.
        assert_eq!(
            kind.exit_portal(&world, &NORMAL, &none).map(|p| p.x),
            Some(2000)
        );
        // The trove's up: it first.
        world.portals.insert(
            2,
            Portal {
                x: 9000,
                y: 1000,
                design: 6,
            },
        );
        kind.pre_tick(&world, &profile(), 10_000, &mut Orders::default());
        assert_eq!(
            kind.exit_portal(&world, &NORMAL, &none).map(|p| p.x),
            Some(9000)
        );
        // In the trove: its portal, whatever it is.
        let mut trove = super::tests::world(469, Some(Mode::DONE));
        trove.portals.insert(
            3,
            Portal {
                x: 4000,
                y: 1000,
                design: 6,
            },
        );
        kind.pre_tick(&trove, &profile(), 20_000, &mut Orders::default());
        assert_eq!(
            kind.exit_portal(&trove, &NORMAL, &none).map(|p| p.x),
            Some(4000)
        );
        // Through the engine: out from the boss map.
        let (world, _) = boss_map(Mode::DONE);
        let mut gate = GauntletOfPlutus::new(1);
        let mut world = world;
        world.ships.remove(&10);
        world.portals.get_mut(&1).unwrap().x = 1050;
        assert!(tick(&mut gate, &world, &profile(), 0).jump);
    }

    #[test]
    fn the_kill_burst_config_isnt_over_the_repair_config() {
        let mut profile = profile();
        profile.gauntlet_of_plutus.end_gate_config.config = 2;
        profile.safety.repair_config.config = 1;
        let world = world(415, Some(Mode::INSIDE));
        let mut kind = Plutus {
            pinned: true,
            ..Plutus::default()
        };
        let mut orders = Orders {
            mode: Some(profile.safety.repair_config),
            ..Orders::default()
        };
        kind.after_inside(&world, &profile, &NORMAL, true, 0, &mut orders);
        assert_eq!(orders.mode.map(|m| m.config), Some(1));
        let mut orders = Orders::default();
        kind.after_inside(&world, &profile, &NORMAL, false, 0, &mut orders);
        assert_eq!(orders.mode.map(|m| m.config), Some(2));
    }

    #[test]
    fn done_for_today_inside_it_leaves_by_the_exit() {
        let profile = profile();
        let mut world = world(412, Some(Mode::DONE));
        for (id, x, design) in [(1, 5000, 6), (2, 1050, 1)] {
            world.portals.insert(id, Portal { x, y: 1000, design });
        }
        let mut gate = GauntletOfPlutus::new(1);
        let orders = tick(&mut gate, &world, &profile, 0);
        assert!(orders.jump);
        assert!(gate.daily(&world).unwrap().mid_run);
    }

    impl GauntletOfPlutus {
        fn kind_pinned(&self) -> bool {
            self.kind().pinned
        }
    }
}
