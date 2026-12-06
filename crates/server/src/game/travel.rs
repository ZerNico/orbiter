//! Getting to the working map, ticked after the safety step and before the module.

use std::collections::BTreeMap;

use super::atlas::{self, Atlas, Gate};
use super::bot::{ExpeditionOrder, Orders};
use super::company::home_map;
use super::jump_cpu::{self, JumpCpu};
use super::levels;
use super::rng::Rng;
use super::world::{Ms, World, due};
use crate::api::{PlaceKind, Profile, RunMode};
use crate::game::geometry::{Nearest, distance, point};

/// A galaxy gate's exits: they lead to the company's home map.
const GATE_EXITS: [i32; 3] = [1, 55, 302];
/// The gates with that exit: α β γ δ ε ζ1-3, Cold Wave, Hades, PF, QZ,
/// VoT 1-8, Streuner 1-4, the GoP and PToR finals, TD, Fiesta, ∞ BL, Astral, the DSE lobby and
/// Apotheosis. Not the others (Kappa, LoW, the GoP, DSE, Hellfire and Genome stages…): their
/// portals may lead on to a stage, so there's no way out of them.
const HOME_EXIT_MAPS: [u32; 48] = [
    51, 52, 53, 55, 70, 71, 72, 73, 77, 78, 203, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236,
    300, 301, 302, 303, 415, 455, 460, 461, 462, 463, 464, 465, 466, 467, 468, 469, 470, 471, 472,
    473, 482, 494, 495, 496, 497, 498, 510,
];

/// Two gates this near are the same one.
const SAME_GATE: f64 = 500.0;

/// Gets the hero to the profile's working map: the next gate of the fewest-jumps way there,
/// never a gate whose way isn't known. It flies to within [`GATE_REACH`] of the gate and, stopped
/// there, jumps, at most every [`JUMP_GAP`].
pub struct Travel {
    rng: Rng,
    /// When it last asked to jump.
    jumped_at: Option<Ms>,
    /// The map the gate it last headed for leads to.
    heading: Option<u32>,
    /// Levels maps need that the server taught by refusing a jump, until the hero levels up,
    /// and the refusal last read and the level then.
    learned: BTreeMap<u32, u32>,
    refusal_read: Option<Ms>,
    level: u32,
    cpu: JumpCpu,
    /// The map it was asked for but knows no way to (too low a level, or no known gates).
    out_of_reach: Option<u32>,
    /// Gates on this map the server refused a jump through, until a level up or another map,
    /// and the PvP map refusal last read.
    refused_gates: Vec<(u32, (i32, i32))>,
    pvp_refusal_read: Option<Ms>,
    /// The map the trip is on, since when (its clock paused while travel didn't run), and when
    /// travel last ran.
    clock: Option<(u32, Ms, Ms)>,
    /// It had the ship on its last tick: the P.E.T. is put away.
    travelling: bool,
    /// The Deep Space Echoes hall's exit last asked for, and the `LEAVE` window last answered.
    hall_at: Option<Ms>,
    hall_leave_read: Option<Ms>,
}

/// How near a gate the hero must be to jump.
pub(crate) const GATE_REACH: f64 = 200.0;
/// The least time between jump requests.
pub(crate) const JUMP_GAP: Ms = 2500;
/// After a map change, a wait for the new map's gates to settle. There is no wait for the
/// server's jump cooldown after a login or arrival: the jump block is reset on a new connection and
/// only backs off when the server refuses (`jump15`, see
/// `World::jump_blocked_until`).
const MAP_CHANGE_WAIT: Ms = 500;
/// On one map this long (or crossing it at the ship's speed and 20 s more), the trip gives up
/// and starts over.
const MAP_TIMEOUT: Ms = 60_000;
/// Travel not run for longer than this: the trip's clock was paused (safety and the like had
/// the ship).
const CLOCK_PAUSE: Ms = 1000;
/// The Deep Space Echoes hall, and its exit's design.
const DSE_HALL: u32 = 473;
const DSE_EXIT: i32 = 302;
/// Its exit asked for at most this often.
const HALL_GAP: Ms = 3000;

impl Travel {
    /// The jump CPU counts down to a jump: anything fired now would cancel it.
    pub fn jumping(&self) -> bool {
        self.cpu.busy()
    }

    /// The map last asked for that it knows no way to; the module runs where the hero is.
    pub fn out_of_reach(&self) -> Option<u32> {
        self.out_of_reach
    }

    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            jumped_at: None,
            heading: None,
            learned: BTreeMap::new(),
            refusal_read: None,
            level: 0,
            cpu: JumpCpu::default(),
            out_of_reach: None,
            refused_gates: Vec::new(),
            pvp_refusal_read: None,
            clock: None,
            travelling: false,
            hall_at: None,
            hall_leave_read: None,
        }
    }

    /// Whether it had the ship since last asked (the P.E.T. is put away on every travel tick).
    pub fn take_travelling(&mut self) -> bool {
        std::mem::take(&mut self.travelling)
    }

    /// `true` when the hero is on the working map (or none is set, or no gate is in sight): the
    /// module goes on.
    #[cfg(test)]
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        self.tick_to(profile.working_map, world, profile, atlas, now, orders)
    }

    /// Travel to `target`: `true` when the hero is there (or none is set, or no gate is in
    /// sight).
    pub fn tick_to(
        &mut self,
        target: Option<u32>,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let done = self.step(target, world, profile, atlas, now, orders);
        if done {
            self.clock = None;
        } else {
            self.travelling = true;
        }
        done
    }

    fn step(
        &mut self,
        target: Option<u32>,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        self.out_of_reach = None;
        let (Some(target), Some(map), Some(hero)) = (target, world.map_id, &world.hero) else {
            return true;
        };
        let here = hero.motion.at(now);
        if hero.level != self.level {
            self.level = hero.level;
            self.learned.clear();
            self.refused_gates.clear();
        }
        self.refused_gates.retain(|&(on, _)| on == map);
        // A refusal blacklists the gate at the hero ("Jump rejected"): for
        // the level, which is learned too, or into a PvP map.
        let mut refused = false;
        if let Some((at, level)) = world.jump_refused
            && self.refusal_read != Some(at)
        {
            self.refusal_read = Some(at);
            refused = true;
            if let Some(to) = self.heading {
                self.learned.insert(to, level);
            }
        }
        if let Some(at) = world.pvp_gate_refused
            && self.pvp_refusal_read != Some(at)
        {
            self.pvp_refusal_read = Some(at);
            refused = true;
        }
        if refused
            && let Some(p) = (world.portals.values())
                .filter(|p| distance(here, (p.x, p.y)) < SAME_GATE)
                .nearest(here, |b| (b.x, b.y))
        {
            tracing::warn!(
                "travel: Jump rejected - blacklisting the gate at ({}, {}) until a level up or another map",
                p.x,
                p.y
            );
            self.refused_gates.push((map, (p.x, p.y)));
        }
        if map == target {
            return true;
        }
        // Too low a level for a map: never there, nor through it.
        let learned = &self.learned;
        let allowed = |to: u32| {
            !profile.travel.respect_map_levels
                || hero.level == 0
                || hero.level >= levels::required(to, hero.faction, learned)
        };
        if now < world.map_since + MAP_CHANGE_WAIT {
            return false;
        }
        // On one map a minute, travel running: it starts over from a new spot near the gate.
        let mut restart = false;
        let clock = self.clock.get_or_insert((map, now, now));
        if clock.0 != map {
            *clock = (map, now, now);
        }
        if now > clock.2 + CLOCK_PAUSE {
            clock.1 += now - clock.2;
        }
        clock.2 = now;
        // A minute, or more where crossing the map takes longer at this speed.
        let limit = if hero.speed > 0 {
            let (w, h) = world.size();
            let across = f64::from(w).hypot(f64::from(h)) / f64::from(hero.speed);
            MAP_TIMEOUT.max((across * 1000.0) as Ms + 20_000)
        } else {
            MAP_TIMEOUT
        };
        if now >= clock.1 + limit {
            tracing::warn!(
                "travel: Travel timeout after {}s - giving up on map {}",
                limit / 1000,
                super::world::map_name(map)
            );
            clock.1 = now;
            self.jumped_at = None;
            restart = true;
        }
        // The live gate at a known one's place, unless it's another company's own.
        let near = |(x, y): (i32, i32)| {
            (world.portals.iter())
                .filter(|(_, p)| distance((p.x, p.y), (x, y)) < SAME_GATE)
                .find(|(id, _)| (world.portal_company.get(id)).is_none_or(|&c| c == hero.faction))
                .map(|(_, p)| (p.x, p.y))
        };
        // A gate it may take: to a map its level allows, not
        // refused here, not one the user set to Never as a safe place, not in an avoided zone.
        let refused_gates = &self.refused_gates;
        let usable = |g: &Gate| {
            allowed(g.to)
                && !(g.map == map
                    && (refused_gates.iter()).any(|&(_, r)| distance(r, (g.x, g.y)) < SAME_GATE))
                && portal_usable(profile, g)
        };
        // Only gates whose way is known: never a jump into the unknown.
        // By the jump CPU when the way is long enough: asked for
        // the map, or the one 5-x and BL maps are reached from, the last stretch by portal.
        if profile.travel.use_jump_cpu || self.cpu.busy() {
            // Not for a map the level doesn't allow, nor to its approach then.
            let to = jump_cpu::approach(target);
            let jumps = atlas.jumps_by(map, to, usable);
            let min = profile.travel.jump_cpu_min_portals as usize;
            let worth = allowed(target) && allowed(to) && jumps.is_none_or(|j| j >= min);
            if (self.cpu.busy() || worth) && self.cpu.tick(world, to, now, orders) {
                return false;
            }
        }
        // Of the gates to that next map, one this company may take (its own first).
        // None of them up yet (just arrived, say): towards a known one's place, where it may
        // come up.
        let route = (atlas.route(map, target, Some(here), usable)).and_then(|first| {
            let gates =
                || (atlas.gates.iter()).filter(|g| g.map == map && g.to == first.to && usable(g));
            gates()
                .find_map(|g| Some((near((g.x, g.y))?, g.to)))
                .or_else(|| {
                    let up = |g: &&Gate| {
                        (world.portals.values())
                            .any(|p| distance((p.x, p.y), (g.x, g.y)) < SAME_GATE)
                    };
                    (!gates().any(|g| up(&g)))
                        .then(|| {
                            gates().find(|g| atlas::known_leads_to(map, g.x, g.y) == Some(g.to))
                        })
                        .flatten()
                        .map(|g| ((g.x, g.y), g.to))
                })
        });
        // In a galaxy gate with an exit (design 1, 55 or 302), it leads home,
        // and the way goes on from there; none up yet (waves left),
        // it waits.
        let exit = || {
            (HOME_EXIT_MAPS.contains(&map)).then_some(())?;
            let (_, p) = (world.portals.iter())
                .filter(|(_, p)| GATE_EXITS.contains(&p.design))
                .nearest(here, |a| (a.1.x, a.1.y))?;
            Some(((p.x, p.y), home_map(hero.faction)?))
        };
        let Some((gate, to)) = route.or_else(exit) else {
            self.out_of_reach = Some(target);
            return true;
        };
        self.heading = Some(to);
        let live = (world.portals.values()).any(|p| distance((p.x, p.y), gate) < SAME_GATE);
        if hero.motion.moving(now) || distance(here, gate) > GATE_REACH || !live {
            // Somewhere around it (a random angle, up to 200 off), not onto it.
            if restart || distance(hero.motion.to, gate) > GATE_REACH {
                let angle = f64::from(self.rng.below(360)).to_radians();
                let off = f64::from(self.rng.below(GATE_REACH as i32));
                orders.move_to = Some(point(gate, angle, off));
            }
            return false;
        }
        // The Deep Space Echoes hall's exit is an asset to activate, or its window says leave
        // (`ExpeditionBackRequest`).
        if map == DSE_HALL
            && let Some((&id, _)) =
                (world.portals.iter()).find(|(_, p)| p.design == DSE_EXIT && (p.x, p.y) == gate)
        {
            if due(self.hall_at, HALL_GAP, now) {
                self.hall_at = Some(now);
                let leave = (world.expedition.ui.as_ref())
                    .filter(|(ui, at)| ui == "LEAVE" && self.hall_leave_read != Some(*at));
                if let Some((_, at)) = leave {
                    self.hall_leave_read = Some(*at);
                    tracing::info!(
                        "travel: Leaving the Deep Space Echoes hall (ExpeditionBackRequest)"
                    );
                    orders.expedition.push(ExpeditionOrder::Back);
                } else {
                    orders.expedition.push(ExpeditionOrder::Asset(id));
                }
            }
            return false;
        }
        jump_when_ready(world, &mut self.jumped_at, now, orders);
        false
    }
}

/// Whether the user lets travel take a gate: not a safe place
/// set to Never there (within 100), and not in an avoided zone of its map.
fn portal_usable(profile: &Profile, gate: &Gate) -> bool {
    let never = (profile.safety_places.get(&gate.map)).is_some_and(|places| {
        places.iter().any(|p| {
            p.kind == PlaceKind::Portal
                && p.run_mode == RunMode::Never
                && (p.x - gate.x).abs() < 100
                && (p.y - gate.y).abs() < 100
        })
    });
    let avoided = (profile.avoided.get(&gate.map))
        .is_some_and(|zone| zone.contains((gate.x, gate.y), atlas::map_size(gate.map)));
    !never && !avoided
}

/// The jump through the gate the hero is at, unless the server holds jumps back
/// (`World::jump_blocked_until`) or one went out within [`JUMP_GAP`].
pub fn jump_when_ready(world: &World, jumped_at: &mut Option<Ms>, now: Ms, orders: &mut Orders) {
    if now >= world.jump_blocked_until && due(*jumped_at, JUMP_GAP, now) {
        orders.jump = true;
        *jumped_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{gate, with_hero};

    #[test]
    fn never_through_a_map_above_the_heros_level_and_learns_refusals() {
        use crate::game::atlas::{Atlas, Gate};
        use orbiter_protocol::LegacyModule;
        // On 1-1 at level 5; 1-2 is the way to 1-3 and needs level 1, 1-3 needs 2.
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 1,
            factionId: 1,
            level: 5,
            x: 7000,
            y: 7000,
            speed: 500,
            ..Default::default()
        });
        gate(&mut world, 1, (7000, 7000), 1);
        let mut atlas = Atlas::default();
        // Where the gate table has none, so these are learned.
        for (map, to) in [(1, 2), (2, 3)] {
            atlas.learn(Gate {
                map,
                x: 7000,
                y: 7000,
                to,
            });
        }
        let profile = Profile {
            working_map: Some(3),
            ..Profile::default()
        };
        let mut travel = Travel::new(1);
        let mut orders = Orders::default();
        assert!(!travel.tick(&world, &profile, &atlas, 1000, &mut orders));
        assert!(orders.jump);
        // The server refuses: 1-2 wants level 9. Now there's no way, and the module goes on.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|k|9".into(),
            }),
            1100,
        );
        assert!(travel.tick(&world, &profile, &atlas, 5000, &mut Orders::default()));
        // A level up forgets what it learned.
        world.hero.as_mut().unwrap().level = 6;
        assert!(!travel.tick(&world, &profile, &atlas, 9000, &mut Orders::default()));
    }
    use orbiter_protocol::{Message, ShipInitializationCommand};

    #[test]
    fn travels_to_the_working_map_gate_by_gate() {
        use crate::game::atlas::{Atlas, Gate};
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 1,
            x: 10000,
            y: 6000,
            speed: 500,
            ..Default::default()
        });
        for (id, x, y, design) in [
            (1, 18500, 2000, 1),
            (2, 2000, 11500, 1),
            (3, 2000, 2000, 34),
        ] {
            gate(&mut world, id, (x, y), design);
        }
        let mut profile = Profile {
            working_map: Some(3),
            ..Profile::default()
        };
        let mut atlas = Atlas::default();
        atlas.learn(Gate {
            map: 1,
            x: 2000,
            y: 11500,
            to: 2,
        });
        atlas.learn(Gate {
            map: 2,
            x: 100,
            y: 100,
            to: 3,
        });
        let mut travel = Travel::new(1);
        let orders = Orders::default;

        // Just arrived: it waits for the map's gates to settle.
        let mut o = orders();
        assert!(!travel.tick(&world, &profile, &atlas, MAP_CHANGE_WAIT - 1, &mut o));
        assert_eq!(o, orders());
        // Then it flies near the gate of the known way.
        let mut o = orders();
        assert!(!travel.tick(&world, &profile, &atlas, 3000, &mut o));
        let to = o.move_to.unwrap();
        assert!(distance(to, (2000, 11500)) <= GATE_REACH);

        // At the gate, stopped: it jumps, and not again before the gap.
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand { x: 2050, y: 11450 }),
            3000,
        );
        let mut o = orders();
        travel.tick(&world, &profile, &atlas, 3000, &mut o);
        assert!(o.jump);
        let mut o = orders();
        travel.tick(&world, &profile, &atlas, 4000, &mut o);
        assert!(!o.jump);
        let mut o = orders();
        travel.tick(&world, &profile, &atlas, 3000 + JUMP_GAP, &mut o);
        assert!(o.jump);

        // The server says the gate is cooling down (`0|A|STM|jump15`): no jump for 5 s.
        let at = 3000 + JUMP_GAP;
        world.apply(
            &Message::LegacyModule(orbiter_protocol::LegacyModule {
                message: "0|A|STM|jump15".into(),
            }),
            at,
        );
        let mut o = orders();
        travel.tick(&world, &profile, &atlas, at + 4000, &mut o);
        assert!(!o.jump, "jumped during the cooldown");
        let mut o = orders();
        travel.tick(&world, &profile, &atlas, at + 5000, &mut o);
        assert!(o.jump);

        // With no way known it jumps nowhere: the module goes on where it is.
        // It says so.
        let mut o = orders();
        let mut lost = Travel::new(1);
        assert!(lost.tick(&world, &profile, &Atlas::default(), 3000, &mut o));
        assert!(!o.jump && o.move_to.is_none());
        assert_eq!(lost.out_of_reach(), profile.working_map);
        assert_eq!(travel.out_of_reach(), None);

        // On the working map, or with none, the module goes on.
        profile.working_map = Some(1);
        assert!(travel.tick(&world, &profile, &atlas, 9000, &mut orders()));
        profile.working_map = None;
        assert!(travel.tick(&world, &profile, &atlas, 9000, &mut orders()));
    }

    /// Seen against OpenOrbit: on 5-1 the ship took the first gate to 5-2 in the table, another
    /// company's, and was refused there.
    #[test]
    fn on_5_1_takes_its_own_companys_gate_to_5_2() {
        use crate::game::atlas::Atlas;
        use orbiter_protocol::JumpgateCreateCommand;
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 91,
            factionId: 1,
            level: 20,
            x: 20000,
            y: 13500,
            speed: 500,
            ..Default::default()
        });
        // As the server sends them to an MMO pilot: one gate per company, by its decoration.
        for (id, x, y, company) in [(1, 5200, 6800, 3), (2, 2900, 13500, 2), (3, 5200, 20600, 1)] {
            world.apply(
                &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                    gateId: id,
                    designId: 51,
                    x,
                    y,
                    isVisibleOnMinimap: company == 1,
                    showBubble: company == 1,
                    decoratorAssetTypes: vec![company],
                    ..Default::default()
                }),
                0,
            );
        }
        let profile = Profile {
            working_map: Some(92),
            ..Profile::default()
        };
        let mut orders = Orders::default();
        let at = 60_000;
        assert!(!Travel::new(1).tick(&world, &profile, &Atlas::known(), at, &mut orders));
        let to = orders.move_to.expect("flies to a gate");
        assert!(distance(to, (5200, 20600)) <= GATE_REACH, "{to:?}");
    }

    #[test]
    fn in_a_galaxy_gate_leaves_by_its_exit_for_home_and_waits_while_none_is_up() {
        use crate::game::atlas::Atlas;
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 51,
            factionId: 2,
            level: 20,
            x: 10000,
            y: 6000,
            speed: 500,
            ..Default::default()
        });
        let profile = Profile {
            working_map: Some(6),
            ..Profile::default()
        };
        let at = 60_000;
        let mut travel = Travel::new(1);
        let mut orders = Orders::default();
        travel.tick(&world, &profile, &Atlas::known(), at, &mut orders);
        assert_eq!(orders.move_to, None, "no exit up yet: waits");
        assert_eq!(travel.out_of_reach(), Some(6));
        gate(&mut world, 1, (12000, 6000), 1);
        let mut orders = Orders::default();
        assert!(!travel.tick(&world, &profile, &Atlas::known(), at, &mut orders));
        let to = orders.move_to.expect("flies to the exit");
        assert!(distance(to, (12000, 6000)) <= GATE_REACH, "{to:?}");
        assert_eq!(travel.heading, Some(5), "the company's home map");
        // In a GoP stage, a portal of that design leads on to the next stage: no way out.
        world.map_id = Some(450);
        let mut travel = Travel::new(1);
        let mut orders = Orders::default();
        travel.tick(&world, &profile, &Atlas::known(), at, &mut orders);
        assert_eq!(orders.move_to, None);
        assert_eq!(travel.out_of_reach(), Some(6));
    }

    /// The hero on `map` at `at`, level 20 of the first company, with live gates at `gates`.
    fn on(map: i32, at: (i32, i32), gates: &[(i32, i32)]) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: map,
            factionId: 1,
            level: 20,
            x: at.0,
            y: at.1,
            speed: 500,
            ..Default::default()
        });
        for (id, &(x, y)) in (1..).zip(gates) {
            gate(&mut world, id, (x, y), 1);
        }
        world
    }

    fn to(map: u32) -> Profile {
        Profile {
            working_map: Some(map),
            ..Profile::default()
        }
    }

    #[test]
    fn no_gate_up_yet_it_flies_to_the_known_ones_place_and_jumps_once_it_is() {
        // On 1-1 for 1-2, its gate at 18500,11500 not sent yet.
        let mut world = on(1, (18450, 11450), &[]);
        let (profile, atlas) = (to(2), Atlas::known());
        let mut travel = Travel::new(1);
        let mut o = Orders::default();
        assert!(!travel.tick(&world, &profile, &atlas, 1000, &mut o));
        assert!(!o.jump, "no jump where no gate is");
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(5000, 5000);
        let mut o = Orders::default();
        assert!(!travel.tick(&world, &profile, &atlas, 2000, &mut o));
        assert!(distance(o.move_to.unwrap(), (18500, 11500)) <= GATE_REACH);
        // Up, and the hero there: it jumps.
        let world = on(1, (18450, 11450), &[(18500, 11500)]);
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 3000, &mut o);
        assert!(o.jump);
    }

    /// A gate set to Never as a safe place, or in an avoided zone, is no way.
    #[test]
    fn never_through_a_gate_set_to_never_or_in_an_avoided_zone() {
        use crate::api::{JumpMode, SafetyPlace, ZoneGrid};
        let world = on(1, (10000, 6000), &[(18500, 11500)]);
        let atlas = Atlas::known();
        let mut profile = to(2);
        assert!(!Travel::new(1).tick(&world, &profile, &atlas, 1000, &mut Orders::default()));
        profile.safety_places.insert(
            1,
            vec![SafetyPlace {
                kind: PlaceKind::Portal,
                x: 18450,
                y: 11550,
                run_mode: RunMode::Never,
                jump_mode: JumpMode::Never,
            }],
        );
        let mut travel = Travel::new(1);
        assert!(travel.tick(&world, &profile, &atlas, 1000, &mut Orders::default()));
        assert_eq!(travel.out_of_reach(), Some(2));
        let mut profile = to(2);
        let mut zone = ZoneGrid::new(10);
        zone.paint((8, 8), (9, 9), true);
        profile.avoided.insert(1, zone);
        assert!(Travel::new(1).tick(&world, &profile, &atlas, 1000, &mut Orders::default()));
    }

    /// A gate that refused the jump (a PvP map) isn't taken again on this map; another way is.
    #[test]
    fn a_gate_refusing_the_jump_is_left_for_another_way() {
        // On 4-1 at its gate to 4-2: straight there.
        let gates = [(18500, 2000), (10500, 6750), (1500, 6000), (18500, 11500)];
        let mut world = on(13, (18500, 2000), &gates);
        let (profile, atlas) = (to(14), Atlas::known());
        let mut travel = Travel::new(1);
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 1000, &mut o);
        assert!(o.jump);
        world.apply(
            &Message::LegacyModule(orbiter_protocol::LegacyModule {
                message: "0|A|STM|jumpgate_failed_pvp_map".into(),
            }),
            1100,
        );
        // By 4-4 now.
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 2000, &mut o);
        assert!(!o.jump);
        assert!(distance(o.move_to.unwrap(), (10500, 6750)) <= GATE_REACH);
        // Elsewhere, it's forgotten.
        let mut travel2 = Travel::new(1);
        travel2.refused_gates = travel.refused_gates.clone();
        let world = on(12, (10000, 1500), &[(10000, 1500)]);
        travel2.tick(&world, &to(15), &atlas, 3000, &mut Orders::default());
        assert!(travel2.refused_gates.is_empty());
    }

    #[test]
    fn a_minute_on_one_map_and_it_starts_over() {
        // At the place of 1-1's gate to 1-2, which never comes up; a fast ship (a minute is
        // enough to cross).
        let mut world = on(1, (18450, 11450), &[]);
        world.hero.as_mut().unwrap().speed = 2000;
        let (profile, atlas) = (to(2), Atlas::known());
        let mut travel = Travel::new(1);
        let mut moved = Vec::new();
        for now in (1..=62).map(|s| s * 1000) {
            let mut o = Orders::default();
            travel.tick(&world, &profile, &atlas, now, &mut o);
            if o.move_to.is_some() {
                moved.push(now);
            }
        }
        assert_eq!(moved, [61_000]);
        // A slow ship (crossing 1-1 takes over a minute) gets that long and 20 s more.
        let mut slow = world.clone();
        slow.hero.as_mut().unwrap().speed = 200;
        let mut travel = Travel::new(1);
        let mut gave_up = None;
        for now in (1..=200).map(|s| s * 1000) {
            let mut o = Orders::default();
            travel.tick(&slow, &profile, &atlas, now, &mut o);
            if o.move_to.is_some() {
                gave_up = Some(now);
                break;
            }
        }
        assert!(gave_up.is_some_and(|at| at > 100_000), "{gave_up:?}");
        // Its clock stops while travel doesn't run.
        let mut travel = Travel::new(1);
        let mut moved = 0;
        for now in [1000, 30_000, 60_000, 62_000] {
            let mut o = Orders::default();
            travel.tick(&world, &profile, &atlas, now, &mut o);
            moved += usize::from(o.move_to.is_some());
        }
        assert_eq!(moved, 0);
    }

    /// No CPU jump for a map the level doesn't allow, not even to its approach.
    #[test]
    fn no_jump_cpu_towards_a_map_above_the_level() {
        use orbiter_protocol::MenuItemStatusCommand;
        let mut world = on(1, (10000, 6000), &[(18500, 11500)]);
        world.hero.as_mut().unwrap().level = 11;
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: jump_cpu::JUMP_CPU.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        let mut profile = to(91);
        profile.travel.use_jump_cpu = true;
        let mut o = Orders::default();
        // 5-1 wants 12: no way, and no CPU to 4-5 either.
        assert!(Travel::new(1).tick(&world, &profile, &Atlas::known(), 1000, &mut o));
        assert_eq!(o.move_to, None);
        world.hero.as_mut().unwrap().level = 12;
        let mut o = Orders::default();
        assert!(!Travel::new(1).tick(&world, &profile, &Atlas::known(), 1000, &mut o));
        assert_eq!(o.move_to, Some((18500, 11500)), "to the CPU's spot");
    }

    /// The Deep Space Echoes hall is left by activating its exit, or by `ExpeditionBackRequest`
    /// once the hall says leave.
    #[test]
    fn leaves_the_deep_space_echoes_hall_by_its_exit_asset() {
        let mut world = on(473, (5000, 5000), &[]);
        gate(&mut world, 7, (5050, 5050), DSE_EXIT);
        let (profile, atlas) = (to(1), Atlas::known());
        let mut travel = Travel::new(1);
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 1000, &mut o);
        assert_eq!(o.expedition, [ExpeditionOrder::Asset(7)]);
        assert!(!o.jump);
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 2000, &mut o);
        assert!(o.expedition.is_empty(), "every 3 s");
        world.expedition.ui = Some(("LEAVE".into(), 2500));
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 4000, &mut o);
        assert_eq!(o.expedition, [ExpeditionOrder::Back]);
        let mut o = Orders::default();
        travel.tick(&world, &profile, &atlas, 7000, &mut o);
        assert_eq!(o.expedition, [ExpeditionOrder::Asset(7)]);
    }
}
