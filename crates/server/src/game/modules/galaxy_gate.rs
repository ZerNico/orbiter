//! The Galaxy Gate module, its α/β/γ core, on the gate engine (see [`super::gate`]): the enabled
//! gate with the lowest priority that's on the map with more lives than it keeps is run. Outside,
//! the ship goes home (travel takes it there) and jumps through the gate's portal; inside, the
//! engine runs it wave by wave, until it's left at the exit once done (or at a wave). With no gate
//! to run, no travel. The enabled gates are spun and placed meanwhile (its Spinning settings), on
//! its spin ship if one is set (see [`super::spin_ship`]). No post-gate cooldown: the next gate's
//! info is always on the map when picked.

use super::gate::{
    Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn, any_on, on_or_out,
    up_left,
};
use super::gate_combat::GateTuning;
use crate::api::{GateRow, Profile};
use crate::game::bot::Orders;
use crate::game::company::home_map;
use crate::game::modules::gate_spinner::{GateSpinner, GgOrder};
use crate::game::modules::spin_ship::SpinShip;
use crate::game::world::{Ms, Portal, World, due, secs};
use std::collections::BTreeMap;

#[cfg(test)]
use super::gate::PAST_EDGE;
#[cfg(test)]
use crate::game::bot::Module;

/// The α–Kuiper gates' module.
pub type GalaxyGate = GateRun<GalaxyGates>;

impl GalaxyGate {
    pub fn new(seed: u64) -> Self {
        GateRun::with(GalaxyGates::default(), seed)
    }
}

/// An α–Kuiper gate: the gate, its name in the gate builder and its default priority.
struct Abg {
    gate: Gate,
    mode: &'static str,
    priority: i32,
}

/// A gate's NPCs end their names with its symbol and the spawn (`α12`); the last spawn, where
/// known.
fn symbol(gate: &Gate) -> (char, Option<u32>) {
    match gate.key {
        "alpha" => ('α', Some(40)),
        "beta" => ('β', Some(40)),
        "gamma" => ('γ', Some(40)),
        "delta" => ('δ', Some(29)),
        "epsilon" => ('ε', None),
        "zeta" => ('ζ', None),
        "kappa" => ('κ', None),
        "lambda" => ('λ', Some(21)),
        "kronos" => ('K', None),
        _ => ('ς', None),
    }
}

/// Its settings key, its name in the gate builder, its maps, and the design of the portal into
/// it on the home map; its default priority. α, β and γ go on to a second and third map (520–525,
/// "Alpha 2", "Alpha 3"…), through portals from the first.
static GATES: [Abg; 10] = [
    abg("alpha", "alpha", &[51, 520, 521], 2, 100),
    abg("beta", "beta", &[52, 522, 523], 3, 110),
    abg("gamma", "gamma", &[53, 524, 525], 4, 120),
    abg("delta", "delta", &[55], 5, 130),
    abg("epsilon", "epsilon", &[70], 53, 140),
    abg("zeta", "zeta", &[71, 72, 73], 54, 150),
    abg("kappa", "kappa", &[74], 70, 160),
    abg("lambda", "lambda", &[75], 71, 170),
    abg("kronos", "kronos", &[76], 72, 180),
    abg("kuiper", "streuner", &[300, 301, 302, 303, 304], 82, 190),
];

const fn abg(
    key: &'static str,
    mode: &'static str,
    maps: &'static [u32],
    portal: i32,
    priority: i32,
) -> Abg {
    Abg {
        gate: Gate {
            key,
            maps,
            entry: Entry::Portal(portal),
        },
        mode,
        priority,
    }
}

/// A gate by its settings key, and its name in the gate builder.
pub fn by_key(key: &str) -> Option<(&'static Gate, &'static str)> {
    (GATES.iter())
        .find(|g| g.gate.key == key)
        .map(|g| (&g.gate, g.mode))
}

/// The gates by settings key, and their default priority, for the settings page.
pub fn gates() -> impl Iterator<Item = (&'static str, i32)> {
    GATES.iter().map(|g| (g.gate.key, g.priority))
}

/// The designs of the portals into the gates (on the home maps).
pub const ENTRY_DESIGNS: [i32; 10] = [2, 3, 4, 5, 53, 54, 70, 71, 72, 82];

/// The gate builder asked again on a new map at most this often.
const INFO_GAP: Ms = 10_000;

fn abg_of(gate: &Gate) -> &'static Abg {
    (GATES.iter())
        .find(|g| g.gate.key == gate.key)
        .expect("an α–Kuiper gate")
}

/// The gate a map belongs to.
fn gate_of(map: Option<u32>) -> Option<&'static Abg> {
    let map = map?;
    GATES.iter().find(|g| g.gate.maps.contains(&map))
}

/// Where travel takes the ship: nowhere in a gate, nor with no gate to run, else the faction's
/// home map.
pub fn travel_target(world: &World, profile: &Profile) -> Option<u32> {
    if gate_of(world.map_id).is_some() {
        return None;
    }
    pick(world, profile)?;
    home(world)
}

/// The faction's home map, its station's dock where ships are switched.
fn home(world: &World) -> Option<u32> {
    home_map(world.hero.as_ref()?.faction)
}

fn row(profile: &Profile, gate: &Abg) -> GateRow {
    (profile.galaxy_gate.gates.get(gate.gate.key))
        .cloned()
        .unwrap_or(GateRow {
            priority: gate.priority,
            ..GateRow::default()
        })
}

/// The gate to run: enabled, on the map with lives to spare, not at its jump-out wave; the lowest
/// priority.
fn pick(world: &World, profile: &Profile) -> Option<&'static Abg> {
    (GATES.iter())
        .map(|g| (g, row(profile, g)))
        .filter(|(g, r)| r.enabled && runnable(world, g, r) && !jumped_out(world, g, r))
        .min_by_key(|(g, r)| (r.priority, g.gate.key))
        .map(|(g, _)| g)
}

fn runnable(world: &World, gate: &Abg, row: &GateRow) -> bool {
    world
        .gg
        .gates
        .get(gate.mode)
        .is_some_and(|i| i.lives > 0 && i.lives > row.min_lives)
}

fn jumped_out(world: &World, gate: &Abg, row: &GateRow) -> bool {
    row.jump_out_wave > 0
        && world
            .gg
            .gates
            .get(gate.mode)
            .is_some_and(|i| i32::from(i.wave) >= row.jump_out_wave)
}

/// The enabled gates the spinner builds, highest priority first (Kronos can't be spun). Spinning
/// for Kronos, while it's known to be short: only those it still needs finished.
fn to_spin(world: &World, profile: &Profile, for_kronos: bool) -> Vec<&'static str> {
    let kronos = for_kronos.then(|| world.gg.kronos_short()).flatten();
    let mut gates: Vec<_> = (GATES.iter())
        .filter(|g| g.gate.key != "kronos")
        .filter(|g| {
            kronos
                .as_ref()
                .is_none_or(|short| short.contains(&g.gate.key))
        })
        .map(|g| (g, row(profile, g)))
        .filter(|(_, r)| r.enabled)
        .collect();
    gates.sort_by_key(|(g, r)| (r.priority, g.gate.key));
    gates.into_iter().map(|(g, _)| g.mode).collect()
}

/// The gates handed to the spinner: those to spin, and Kronos (enabled) at its priority, which is
/// never spun but placed once its parts are complete.
fn with_kronos(profile: &Profile, spin: Vec<&'static str>) -> Vec<&'static str> {
    let Some(kronos) = GATES.iter().find(|g| g.gate.key == "kronos") else {
        return spin;
    };
    let row_of = |mode: &str| {
        (GATES.iter())
            .find(|g| g.mode == mode)
            .map(|g| (row(profile, g).priority, g.gate.key))
    };
    let kronos_row = row(profile, kronos);
    if !kronos_row.enabled {
        return spin;
    }
    let mut list = spin;
    let at = (list.iter())
        .position(|m| row_of(m).is_some_and(|k| k > (kronos_row.priority, kronos.gate.key)))
        .unwrap_or(list.len());
    list.insert(at, kronos.mode);
    list
}

/// The α–Kuiper gates' kind: the gate builder asked for lives and waves on each new map; the
/// enabled gates spun.
#[derive(Default)]
pub struct GalaxyGates {
    map: Option<u32>,
    info_asked: Option<Ms>,
    /// Outside with no gate to run.
    idle: bool,
    spinner: GateSpinner,
    /// The spins done on another ship.
    spin_ship: SpinShip,
    /// Spinning for Kronos, and it needs none of the enabled gates.
    kronos_done: bool,
    /// The spin ship holds the ship.
    on_spin_ship: bool,
}

impl GalaxyGates {
    /// On along a gate of several maps (Zeta, Kuiper): a portal known to lead to another of its
    /// maps; else, as for one map, any but a way out.
    fn next_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        let on = |to: u32| gate.maps.contains(&to) && Some(to) != world.map_id;
        let along = (gate.maps.len() > 1)
            .then(|| {
                (world.portals.iter())
                    .find(|(id, _)| leads.get(id).is_some_and(|&to| on(to)))
                    .map(|(_, p)| p)
            })
            .flatten();
        along.or_else(|| any_on(world))
    }
}

impl GateKind for GalaxyGates {
    const NAME: &'static str = "galaxy gate";
    const REVIVE_IN_GATE: bool = true;

    /// DarkBot-style combat, the corner rule as its settings say, with its combat tuning: the
    /// top-left drag, the corners, the walls, the herd back-off, the straight repair flee.
    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        let s = &profile.galaxy_gate;
        FightSetup {
            gate: Some(GateTuning::galaxy_gate(s)),
            diagnostics: s.log_combat_diagnostics,
            ..FightSetup::default()
        }
    }

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        gate_of(world.map_id).map(|g| &g.gate)
    }

    fn idle_point(&self, world: &World) -> (i32, i32) {
        up_left(world)
    }

    /// The gate builder asked, the gates spun; outside with no gate to run, nothing else.
    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        // The gate builder asked again on each new map, and while nothing is known of it (a new
        // connection): lives and wave as they are now.
        let stale = world.map_id != self.map || world.gg.gates.is_empty();
        if stale && due(self.info_asked, INFO_GAP, now) && orders.gg.is_none() {
            self.map = world.map_id;
            self.info_asked = Some(now);
            orders.gg = Some(GgOrder::Info);
        }
        let for_kronos = profile.galaxy_gate.spin_for_kronos;
        let spin = to_spin(world, profile, for_kronos);
        // Spinning for Kronos with its parts done for every enabled gate: nothing spun.
        self.kronos_done =
            for_kronos && spin.is_empty() && !to_spin(world, profile, false).is_empty();
        let s = &profile.galaxy_gate;
        let list = with_kronos(profile, spin);
        self.spin_ship.gate_ready = pick(world, profile).is_some();
        self.on_spin_ship = (self.spin_ship).tick(world, s, &mut self.spinner, &list, now, orders);
        self.idle = gate_of(world.map_id).is_none() && pick(world, profile).is_none();
        self.on_spin_ship || self.idle
    }

    fn holds(&self) -> Option<String> {
        self.spin_ship.holds()
    }

    fn floor(&mut self, floor: &super::gate::Floor) {
        self.spin_ship.kept_back = floor.spin_back;
    }

    fn joined(&mut self) {
        self.spin_ship.joined();
    }

    fn status(&self) -> Option<String> {
        if self.on_spin_ship {
            return self.spin_ship.status().map(str::to_owned);
        }
        self.idle.then(|| match self.spinner.status() {
            _ if self.kronos_done => "No gate ready, Kronos needs none of the enabled gates".into(),
            Some(spinning) => format!("No gate ready, spinning: {spinning}"),
            None => "No gate enabled".into(),
        })
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        _now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        pick(world, profile).map_or(Outside::Took, |g| Outside::Go(&g.gate))
    }

    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        // To the spin ship and back: where it is, never flown anywhere.
        if self.spin_ship.holds().is_some() {
            return None;
        }
        travel_target(world, profile)
    }

    fn tuning(&self, world: &World, profile: &Profile, gate: &Gate) -> Tuning {
        let s = &profile.galaxy_gate;
        let abg = abg_of(gate);
        let row = row(profile, abg);
        let lives = world.gg.gates.get(abg.mode).map_or(0, |i| i.lives);
        Tuning {
            collect_boxes: s.collect_boxes,
            collect_before_jump: s.collect_before_jump,
            end_gate: Some((
                s.end_gate_config,
                s.end_gate_lead_hp_percent,
                s.end_gate_clear_s,
            )),
            // Never on its last lives.
            stuck_reset: (s.stuck_radiation_reset && lives > row.min_lives.max(1))
                .then(|| secs(s.stuck_reset_s.max(180))),
        }
    }

    fn exit(&self, world: &World, profile: &Profile, gate: &Gate) -> bool {
        let abg = abg_of(gate);
        let row = row(profile, abg);
        let lives = world.gg.gates.get(abg.mode).map(|i| i.lives);
        lives.is_some_and(|l| l <= row.min_lives) || jumped_out(world, abg, &row)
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

    fn wave(&self, world: &World, gate: &Gate) -> Option<i16> {
        world.gg.gates.get(abg_of(gate).mode).map(|i| i.wave)
    }

    fn spawns(&self, gate: &Gate) -> Option<(char, Option<u32>)> {
        Some(symbol(gate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::modules::gate::GateExit;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::GgGate;
    use orbiter_protocol::ShipInitializationCommand;

    fn world(map: i32) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 1,
            ..Default::default()
        });
        let alpha = GgGate {
            id: 1,
            lives: 3,
            ..GgGate::default()
        };
        world.gg.gates.insert("alpha".into(), alpha);
        world
    }

    fn profile() -> Profile {
        let mut profile = Profile {
            module: crate::api::ModuleKind::GalaxyGate,
            ..Profile::default()
        };
        let row = GateRow {
            enabled: true,
            priority: 100,
            ..GateRow::default()
        };
        profile.galaxy_gate.gates.insert("alpha".into(), row);
        profile
    }

    #[test]
    fn goes_home_and_into_the_gate_through_its_portal() {
        let profile = profile();
        let mut world = world(1);
        assert_eq!(travel_target(&world, &profile), Some(1));
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 2,
            },
        );
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert!(orders.jump);
        // Inside: travel has nowhere to go; no gate lives left after it: exit portal.
        let mut world = super::tests::world(51);
        assert_eq!(travel_target(&world, &profile), None);
        assert!(gate.in_gate(&world));
        assert!(gate.revive_in_gate(&world));
        world.gg.gates.get_mut("alpha").unwrap().lives = 0;
        world.portals.insert(
            8,
            Portal {
                x: 1050,
                y: 1000,
                design: 1,
            },
        );
        world.portals.insert(
            9,
            Portal {
                x: 5000,
                y: 3000,
                design: 6,
            },
        );
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 5000, &mut orders);
        assert!(orders.jump);
    }

    #[test]
    fn the_second_and_third_maps_of_alpha_beta_and_gamma_are_their_gates() {
        let profile = profile();
        let gate = GalaxyGate::new(1);
        for (map, key) in [
            (520, "alpha"),
            (521, "alpha"),
            (522, "beta"),
            (523, "beta"),
            (524, "gamma"),
            (525, "gamma"),
        ] {
            let world = world(map);
            assert_eq!(gate_of(world.map_id).map(|g| g.gate.key), Some(key));
            // In it: no travel out, revived there, fought as its gate.
            assert_eq!(travel_target(&world, &profile), None);
            assert!(gate.in_gate(&world));
            assert!(gate.revive_in_gate(&world));
            assert!(world.in_galaxy_gate());
        }
    }

    #[test]
    fn with_no_gate_to_run_it_stays_put_and_after_a_gate_goes_on_at_once() {
        let mut profile = profile();
        let mut world = world(1);
        world.gg.gates.get_mut("alpha").unwrap().lives = 0;
        // None to run: no travel home, nothing done.
        assert_eq!(travel_target(&world, &profile), None);
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(gate.status(&profile).as_deref(), Some("No gate enabled"));
        // Nothing claimed: the P.E.T. as the page says.
        assert!(!gate.pet_away(&world));
        // Out of a gate with another to run: into it on the next tick, no pause.
        let mut world = super::tests::world(51);
        gate.tick(&world, &profile, 2000, &mut Orders::default());
        world = super::tests::world(1);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 2,
            },
        );
        profile.galaxy_gate.post_gate_wait_s = 60;
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 3000, &mut orders);
        assert!(orders.jump);
        // Outside on the way in: the P.E.T. put away; inside, the page's again.
        assert!(gate.pet_away(&world));
        assert!(!gate.pet_away(&super::tests::world(51)));
    }

    #[test]
    fn a_ready_gate_goes_before_the_spin_ship_which_then_holds_the_profile() {
        let mut profile = profile();
        profile.galaxy_gate.spin_ship_hangar = 2;
        profile.galaxy_gate.spin.energy_only = true;
        let mut world = world(1);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 2,
            },
        );
        world.hangars = vec![(1, "ship_solace".into()), (2, "ship_phoenix".into())];
        world.hangar_ships = vec![
            (10, "ship_solace".into(), true),
            (20, "ship_phoenix".into(), false),
        ];
        (world.gg.info_at, world.gg.spin_cost, world.gg.free) = (Some(0), 100, 300);
        let beta = GgGate {
            id: 2,
            ..GgGate::default()
        };
        world.gg.gates.insert("beta".into(), beta);
        // Docked at the home station.
        world.equip_ready = true;
        // Alpha ready to run: into it, no trip to the spin ship meanwhile.
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert!(orders.jump && orders.equip.is_empty());
        assert!(gate.holds_switch(&world, &profile, 1000).is_none());
        // No gate ready: the batch is spun on the spin ship.
        world.gg.gates.get_mut("alpha").unwrap().lives = 0;
        let mut gate = GalaxyGate::new(1);
        // The gate builder asked first, on the new map.
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.gg, Some(GgOrder::Info));
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 2000, &mut orders);
        // Not into Alpha, nothing spun on the Solace; switching where it is, the profile held.
        assert!(!orders.jump && orders.gg.is_none());
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 2500, &mut orders);
        let activate = crate::game::behaviours::auto_loadout::EquipOrder::Activate(20);
        assert_eq!((orders.jump, orders.equip), (false, vec![activate]));
        let atlas = crate::game::atlas::Atlas::known();
        assert_eq!(gate.travel(&world, &profile, &atlas, 2000), None);
        assert!(gate.holds_switch(&world, &profile, 2000).is_some());
        // Unset: into Alpha as ever.
        world.gg.gates.get_mut("alpha").unwrap().lives = 3;
        profile.galaxy_gate.spin_ship_hangar = 0;
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert!(orders.jump);
    }

    #[test]
    fn with_no_gate_to_run_it_spins_the_enabled_gates_by_priority() {
        let mut profile = profile();
        let kappa = GateRow {
            enabled: true,
            priority: 50,
            ..GateRow::default()
        };
        profile.galaxy_gate.gates.insert("kappa".into(), kappa);
        let kronos = GateRow {
            enabled: true,
            priority: 10,
            ..GateRow::default()
        };
        profile.galaxy_gate.gates.insert("kronos".into(), kronos);
        assert_eq!(
            to_spin(&World::default(), &profile, false),
            ["kappa", "alpha"]
        );
        let mut world = world(1);
        world.hero.as_mut().unwrap().uridium = 2_000_000;
        world.gg.gates.get_mut("alpha").unwrap().lives = 0;
        let kappa = GgGate {
            id: 7,
            ..GgGate::default()
        };
        world.gg.gates.insert("kappa".into(), kappa);
        world.gg.info_at = Some(1000);
        let mut gate = GalaxyGate::new(1);
        // The builder asked on the new map first, then Kappa spun.
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.gg, Some(GgOrder::Info));
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 2000, &mut orders);
        assert!(matches!(orders.gg, Some(GgOrder::Spin { gate: 7, .. })));
        assert!(
            gate.status(&profile)
                .unwrap()
                .starts_with("No gate ready, spinning: spun kappa")
        );
        // Spinning off: nothing.
        profile.galaxy_gate.spin.enabled = false;
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 9000, &mut orders);
        assert_eq!(orders.gg, None);
    }

    #[test]
    fn spinning_for_kronos_only_the_gates_it_still_needs_are_spun() {
        use crate::game::world::{GgProgress, progress_gate};
        let mut profile = profile();
        for (gate, priority) in [("delta", 20), ("kappa", 50), ("lambda", 60)] {
            let row = GateRow {
                enabled: true,
                priority,
                ..GateRow::default()
            };
            profile.galaxy_gate.gates.insert(gate.into(), row);
        }
        let all = ["delta", "kappa", "lambda", "alpha"];
        let mut world = World::default();
        // Not known yet: as without it.
        assert_eq!(to_spin(&world, &profile, true), all);
        let progress = [
            ("alpha", 4, 4),
            ("beta", 3, 3),
            ("gamma", 1, 1),
            ("delta", 1, 1),
            ("epsilon", 0, 4),
            ("zeta", 0, 1),
            ("kappa", 1, 2),
            ("lambda", 2, 5),
        ]
        .map(|(name, current, total)| GgProgress {
            name: name.into(),
            gate: progress_gate(name),
            current,
            total,
        });
        let kronos = GgGate {
            id: 12,
            parts: 12,
            total: 21,
            progress: progress.to_vec(),
            ..GgGate::default()
        };
        world.gg.gates.insert("kronos".into(), kronos);
        // Alpha and Delta done for Kronos: Kappa, then Lambda.
        assert_eq!(to_spin(&world, &profile, true), ["kappa", "lambda"]);
        assert_eq!(to_spin(&world, &profile, false), all);
        // Kappa and Lambda done too: none of the enabled gates.
        let kronos = world.gg.gates.get_mut("kronos").unwrap();
        for p in &mut kronos.progress {
            if matches!(p.gate, Some("kappa" | "lambda")) {
                p.current = p.total;
            }
        }
        assert!(to_spin(&world, &profile, true).is_empty());
        // Built: spun as usual again.
        world.gg.gates.get_mut("kronos").unwrap().parts = 21;
        assert_eq!(to_spin(&world, &profile, true), all);
    }

    #[test]
    fn in_its_gate_the_wave_is_the_gate_builders() {
        let gate = GalaxyGate::new(1);
        let mut world = world(51);
        world.gg.gates.get_mut("alpha").unwrap().wave = 12;
        assert_eq!(gate.gate_wave(&world), Some(12));
        assert_eq!(gate.gate_wave(&super::tests::world(1)), None);
    }

    #[test]
    fn on_zeta_the_wave_portal_is_one_known_to_lead_on_along_the_gate() {
        let gates = GalaxyGates::default();
        let zeta = by_key("zeta").unwrap().0;
        let mut world = world(72);
        for (id, x) in [(1, 1000), (2, 2000), (3, 3000)] {
            world.portals.insert(
                id,
                Portal {
                    x,
                    y: 1000,
                    design: 6,
                },
            );
        }
        // Known to lead on to another of its maps: that one; none known: the first.
        let leads = BTreeMap::from([(1, 20), (2, 73)]);
        let p = gates.next_portal(&world, zeta, &leads).unwrap();
        assert_eq!(p.x, 2000);
        let p = gates.next_portal(&world, zeta, &BTreeMap::new()).unwrap();
        assert_eq!(p.x, 1000);
    }

    #[test]
    fn a_calm_gate_with_no_progress_for_3_minutes_reconnects() {
        let mut profile = profile();
        profile.galaxy_gate.stuck_radiation_reset = false;
        let world = world(51);
        let mut gate = GalaxyGate::new(1);
        let mut tick = |now| {
            let mut orders = Orders::default();
            gate.tick(&world, &profile, now, &mut orders);
            orders.recover
        };
        assert_eq!(tick(1000), None);
        assert_eq!(tick(180_000), None);
        assert_eq!(tick(181_000), Some(crate::api::Recovery::Reconnect));
        // Once, then another 3 minutes.
        assert_eq!(tick(200_000), None);
        assert_eq!(tick(361_000), Some(crate::api::Recovery::Reconnect));
    }

    #[test]
    fn asked_to_leave_it_takes_the_exit_portal_and_enters_no_gate() {
        let profile = profile();
        let mut asked = GateExit::default();
        asked.request("Urgent quest");
        asked.request("Stuck Detector");
        assert_eq!(asked.owners(), ["Stuck Detector", "Urgent quest"]);
        // Inside, lives to spare: the exit portal, not the next wave's.
        let mut world = world(51);
        for (id, x, design) in [(8, 5000, 6), (9, 1050, 1)] {
            world.portals.insert(id, Portal { x, y: 1000, design });
        }
        let mut gate = GalaxyGate::new(1);
        gate.gate_exit(&asked);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert!(orders.jump);
        // Outside, at the gate's portal: not entered while asked, entered once let go.
        let mut world = super::tests::world(1);
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 2,
            },
        );
        let mut gate = GalaxyGate::new(1);
        gate.gate_exit(&asked);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 1000, &mut orders);
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Not entering galaxy gate - waiting for Stuck Detector, Urgent quest")
        );
        // Nor travelled to: held where it is, the P.E.T. put away.
        let atlas = crate::game::atlas::Atlas::default();
        let mut far = super::tests::world(2);
        far.gg.gates = world.gg.gates.clone();
        assert_eq!(gate.travel(&far, &profile, &atlas, 1500), None);
        assert!(gate.pet_away(&world));
        asked.release("Urgent quest");
        asked.release("Stuck Detector");
        assert!(!asked.wants_exit());
        gate.gate_exit(&asked);
        gate.tick(&world, &profile, 5000, &mut orders);
        assert!(orders.jump);
    }

    #[test]
    fn the_end_of_gate_config_comes_on_for_the_last_wave_and_a_clear_map() {
        use orbiter_protocol::ShipCreateCommand;
        let profile = profile();
        let end = profile.galaxy_gate.end_gate_config;
        let npc = |world: &mut World, name: &str| {
            spawn(
                world,
                ShipCreateCommand {
                    userId: 9,
                    userName: name.into(),
                    npc: true,
                    x: 1300,
                    y: 1000,
                    ..Default::default()
                },
            );
        };
        // The last spawn, every NPC low: on.
        let mut world = world(51);
        let mut gate = GalaxyGate::new(1);
        npc(&mut world, "-=[ Streuner ]=- \u{3b1}40");
        world.ships.get_mut(&9).unwrap().hull = Some((100, 1000));
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert_eq!(orders.mode, Some(end));
        // Another run: a clear map, on after 3 s, off when NPCs come.
        let mut world = super::tests::world(51);
        let mut gate = GalaxyGate::new(2);
        let mut mode = |world: &World, now| {
            let mut orders = Orders::default();
            gate.tick(world, &profile, now, &mut orders);
            orders.mode
        };
        assert_ne!(mode(&world, 20_000), Some(end));
        assert_eq!(mode(&world, 24_000), Some(end));
        npc(&mut world, "-=[ Streuner ]=- \u{3b1}3");
        assert_ne!(mode(&world, 25_000), Some(end));
    }

    fn add_npc(world: &mut World, id: i32, name: &str, hull: (i64, i64)) {
        use orbiter_protocol::ShipCreateCommand;
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        world.ships.get_mut(&id).unwrap().hull = Some(hull);
    }

    #[test]
    fn the_end_of_gate_config_outranks_the_repair_and_another_asking_to_leave_turns_it_not_on() {
        let profile = profile();
        let end = profile.galaxy_gate.end_gate_config;
        // The last spawn nearly down, the hull low: repairing in the end-of-gate config.
        let mut world = world(51);
        add_npc(&mut world, 9, "-=[ Streuner ]=- \u{3b1}40", (100, 1000));
        let hero = world.hero.as_mut().unwrap();
        (hero.hitpoints, hero.hitpoints_max) = (100, 1000);
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert!(orders.stop_firing);
        assert_eq!(orders.mode, Some(end));
        // A portal up, another feature asking to leave: not the end of the gate.
        let mut world = super::tests::world(51);
        world.portals.insert(
            8,
            Portal {
                x: 5000,
                y: 1000,
                design: 1,
            },
        );
        let mut asked = GateExit::default();
        asked.request("Urgent quest");
        let mut gate = GalaxyGate::new(2);
        gate.gate_exit(&asked);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert_ne!(orders.mode, Some(end));
    }

    #[test]
    fn idle_it_keeps_its_config_and_waiting_for_the_end_roams_round_the_middle() {
        let profile = profile();
        let end = profile.galaxy_gate.end_gate_config;
        let world = world(51);
        let (w, h) = world.size();
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        // No config of its own, about (0.4 W, 0.4 H).
        assert_eq!(orders.mode, None);
        let (x, y) = orders.move_to.unwrap();
        assert!((x - w * 2 / 5).abs() <= 300 && (y - h * 2 / 5).abs() <= 300);
        // Clear for long enough, the last spawn unread: the end-of-gate config, round the middle.
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 26_000, &mut orders);
        assert_eq!(orders.mode, Some(end));
        let (x, y) = orders.move_to.unwrap();
        assert!((x - w / 2).abs() <= 300 && (y - h / 2).abs() <= 300);
    }

    #[test]
    fn at_the_wave_portal_boxes_wait_for_collect_boxes_repair_drifts_and_no_way_on_holds() {
        let mut profile = profile();
        profile.galaxy_gate.collect_boxes = true;
        profile.galaxy_gate.collect_before_jump = true;
        let row = crate::api::BoxSettings {
            collect: true,
            ..Default::default()
        };
        profile.collect.boxes.insert("BONUS_BOX".into(), row);
        let mut world = world(51);
        let e = crate::game::world::Entity {
            kind: "box",
            detail: "BONUS_BOX".into(),
            hash: "b".into(),
            x: 1100,
            y: 1000,
            in_sight: true,
            unseen_since: None,
            near_since: None,
            retries: 0,
            collected_until: 0,
            refused_at_cargo: 0,
        };
        world.entities.insert("b".into(), e);
        world.portals.insert(
            8,
            Portal {
                x: 1050,
                y: 1000,
                design: 6,
            },
        );
        // The box first, but with Collect boxes off: through the portal, the box left.
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert!(!orders.jump);
        profile.galaxy_gate.collect_boxes = false;
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert!(orders.jump);
        // Repairing before the jump: its config, no stop.
        let hero = world.hero.as_mut().unwrap();
        (hero.hitpoints, hero.hitpoints_max) = (100, 1000);
        let mut gate = GalaxyGate::new(2);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert_eq!(orders.mode, Some(profile.safety.repair_config));
        assert!(!orders.stop && !orders.jump);
        // Leaving with no exit portal and no NPCs: waiting, nothing done.
        let hero = world.hero.as_mut().unwrap();
        hero.hitpoints = 1000;
        world.gg.gates.get_mut("alpha").unwrap().lives = 0;
        let mut gate = GalaxyGate::new(3);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert!(!orders.jump && orders.move_to.is_none());
        // Leaving: the end-of-gate config.
        assert_eq!(orders.mode, Some(profile.galaxy_gate.end_gate_config));
    }

    #[test]
    fn an_insta_shielded_npc_isnt_picked_and_with_none_to_pick_it_roams_the_map() {
        let profile = profile();
        let mut world = world(51);
        add_npc(&mut world, 9, "-=[ Streuner ]=- \u{3b1}3", (500, 1000));
        world
            .effects
            .entry(9)
            .or_default()
            .insert(crate::game::world::effect::INVINCIBILITY);
        world.portals.insert(
            8,
            Portal {
                x: 1050,
                y: 1000,
                design: 6,
            },
        );
        let mut gate = GalaxyGate::new(1);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        // Not fired at nor selected; still the wave's (the portal is jumped with NPCs, not
        // swept for boxes), the roam config, somewhere on the map.
        assert!(orders.select.is_none() && orders.fire.is_none());
        assert_eq!(orders.mode, Some(profile.configs.run));
        world.portals.clear();
        let mut gate = GalaxyGate::new(2);
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 20_000, &mut orders);
        assert!(orders.select.is_none() && orders.fire.is_none());
        assert_eq!(orders.mode, Some(profile.configs.roam));
        let (x, y) = orders.move_to.unwrap();
        let (w, h) = world.size();
        assert!((0..=w).contains(&x) && (0..=h).contains(&y));
        // Its shield down: fought.
        world.effects.clear();
        let mut orders = Orders::default();
        gate.tick(&world, &profile, 21_000, &mut orders);
        assert!(orders.select.is_some() || orders.fire.is_some());
    }

    #[test]
    fn only_damage_on_the_target_is_progress() {
        let profile = profile();
        let mut world = world(51);
        add_npc(&mut world, 9, "-=[ Streuner ]=- \u{3b1}3", (500, 1000));
        add_npc(&mut world, 10, "-=[ Streuner ]=- \u{3b1}3", (500, 1000));
        let mut gate = GalaxyGate::new(1);
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            gate.tick(world, &profile, now, &mut orders);
            orders
        };
        let target = tick(&world, 1000).select.unwrap().target;
        let other = if target == 9 { 10 } else { 9 };
        // Another NPC hit: no progress, the reconnect at 3/5 of 300 s.
        world.ships.get_mut(&other).unwrap().hull = Some((400, 1000));
        tick(&world, 100_000);
        assert_eq!(
            tick(&world, 181_000).recover,
            Some(crate::api::Recovery::Reconnect)
        );
        // The target hit: progress.
        world.ships.get_mut(&target).unwrap().hull = Some((400, 1000));
        tick(&world, 200_000);
        assert_eq!(tick(&world, 330_000).recover, None);
    }

    #[test]
    fn kronos_enabled_is_handed_on_at_its_priority_to_be_placed() {
        let mut profile = Profile::default();
        let rows = &mut profile.galaxy_gate.gates;
        for (gate, priority) in [("kronos", 0), ("delta", 1), ("zeta", 4)] {
            let row = GateRow {
                enabled: true,
                priority,
                min_lives: 1,
                jump_out_wave: 0,
            };
            rows.insert(gate.into(), row);
        }
        let spin = to_spin(&World::default(), &profile, false);
        assert_eq!(spin, ["delta", "zeta"]);
        assert_eq!(
            with_kronos(&profile, spin.clone()),
            ["kronos", "delta", "zeta"]
        );
        // Kronos off: left out.
        profile.galaxy_gate.gates.get_mut("kronos").unwrap().enabled = false;
        assert_eq!(with_kronos(&profile, spin), ["delta", "zeta"]);
    }

    #[test]
    fn a_stuck_gate_reconnects_then_dies_in_the_radiation() {
        use orbiter_protocol::ShipCreateCommand;
        let profile = profile();
        let mut world = world(51);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Streuner ]=- \u{3b1}3".into(),
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        world.ships.get_mut(&9).unwrap().hull = Some((500, 1000));
        let mut gate = GalaxyGate::new(1);
        let tick = |gate: &mut GalaxyGate, world: &World, now| {
            let mut orders = Orders::default();
            gate.tick(world, &profile, now, &mut orders);
            orders
        };
        tick(&mut gate, &world, 1000);
        assert_eq!(tick(&mut gate, &world, 150_000).recover, None);
        // 3/5 of 300 s with no progress: a reconnect, once.
        assert_eq!(
            tick(&mut gate, &world, 181_000).recover,
            Some(crate::api::Recovery::Reconnect)
        );
        gate.joined();
        assert_eq!(tick(&mut gate, &world, 200_000).recover, None);
        // Still stuck at 300 s: out past the nearest edge (left, x 1000).
        let orders = tick(&mut gate, &world, 301_000);
        assert_eq!(orders.out_of_map, Some((-PAST_EDGE, 1000)));
        // Damage on the NPC: progress, the reset off.
        world.ships.get_mut(&9).unwrap().hull = Some((400, 1000));
        assert_eq!(tick(&mut gate, &world, 302_000).out_of_map, None);
        // One life left: never.
        world.gg.gates.get_mut("alpha").unwrap().lives = 1;
        assert_eq!(tick(&mut gate, &world, 700_000).recover, None);
        assert_eq!(tick(&mut gate, &world, 800_000).out_of_map, None);
    }
}
