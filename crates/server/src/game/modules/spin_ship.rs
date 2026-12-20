//! Spin on ship, the Galaxy Gate's: a spin's hull reward goes onto the ship flown, so the gates
//! are spun on another (a cheap one never flown). The ship flown only looks at what's due; once a
//! batch of [`SWITCH_SPINS`] can be paid, outside any gate, on a map with a station, it docks there
//! and switches to the spin ship (`HangarShipActivateShipRequest`). The game puts the account
//! where the spin ship is parked, docked: there it spins until nothing's left, never flown (the
//! bot holds everything else meanwhile, see [`on_spin_ship`]), then switches back from its dock.
//! A refused switch to the spin ship pauses it; a refused switch back is asked again.

use super::gate_spinner::{GateSpinner, Spins};
use crate::api::GalaxyGateSettings;
use crate::game::atlas::GG_MAPS;
use crate::game::behaviours::auto_loadout::{EquipOrder, dock_spot};
use crate::game::bot::{FleetAsk, Orders};
use crate::game::fmt::item_name;
use crate::game::geometry::distance;
use crate::game::said::Said;
use crate::game::world::{Ms, World};

/// The spins a trip to the spin ship is worth: an x100 batch.
pub const SWITCH_SPINS: i64 = 100;
/// Not docked in this long: given up (to the spin ship) or asked again (back).
const DOCK_BUDGET: Ms = 120_000;
/// A switch not answered in this long: given up, or asked again.
const ANSWER: Ms = 15_000;
/// After a failed switch to the spin ship, none for this long.
const PAUSE: Ms = 1_800_000;
/// The roster asked again at most this often while it's needed.
const LIST_GAP: Ms = 30_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    /// On the ship flown: spins only looked at.
    #[default]
    Main,
    /// Docking on this map and switching to the spin ship.
    ToSpin,
    /// On the spin ship, spinning where it is.
    Spinning,
    /// Switching back from the spin ship's dock.
    Back,
}

/// A ship: its id and loot id.
type Ship = (i64, String);

#[derive(Default)]
pub struct SpinShip {
    /// A gate's ready to run: no trip started meanwhile, the gate goes first.
    pub gate_ready: bool,
    phase: Phase,
    /// The ship to go back to.
    back: Option<Ship>,
    /// The ship to go back to as kept over a restart (its id), the account's.
    pub kept_back: Option<i64>,
    /// When the phase began, and the switch asked.
    since: Ms,
    asked: Option<Ms>,
    paused_until: Ms,
    listed: Option<Ms>,
    said: Said,
}

impl SpinShip {
    /// Spins the gates as the settings say, on the spin ship if one's set; true: it holds the
    /// ship (docking, switching, on the spin ship).
    pub fn tick(
        &mut self,
        world: &World,
        s: &GalaxyGateSettings,
        spinner: &mut GateSpinner,
        gates: &[&'static str],
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if s.spin_ship_hangar <= 0 {
            if self.phase != Phase::Main {
                *self = Self::default();
            }
            spinner.tick(world, &s.spin, gates, now, orders);
            return false;
        }
        let Some(spin) = spin_loot(world, s.spin_ship_hangar) else {
            self.show("the spin ship's hangar is not on this account".into());
            spinner.look(world, &s.spin, gates, now, orders);
            return self.phase != Phase::Main;
        };
        let name = item_name(&spin);
        let flown = flown_loot(world);
        let on_spin = flown
            .as_deref()
            .is_some_and(|l| l.eq_ignore_ascii_case(&spin));
        // The spin ship is never flown: whatever the phase, on it, it only spins or switches back.
        if on_spin && matches!(self.phase, Phase::Main | Phase::ToSpin) {
            if self.phase == Phase::ToSpin {
                self.switched(world, &spin, orders);
            }
            self.start(Phase::Spinning, now, spinner);
            self.log(format!("spinning on {name}"));
        }
        match self.phase {
            Phase::Main => {
                spinner.look(world, &s.spin, gates, now, orders);
                let due = matches!(spinner.spins(), Spins::Due(n) if n >= SWITCH_SPINS);
                let in_gate = world.map_id.is_some_and(|m| GG_MAPS.contains(&m));
                if !due
                    || in_gate
                    || self.gate_ready
                    || now < self.paused_until
                    || world.death.is_some()
                {
                    return false;
                }
                // The switch where it is: a station on this map.
                let Some(hero) = &world.hero else {
                    return false;
                };
                let here = hero.motion.at(now);
                if !world.equip_ready && dock_spot(world, hero.faction, here).is_none() {
                    return false;
                }
                let Some(back) = flown_ship(world) else {
                    self.list(world, now, orders);
                    return false;
                };
                if spin_ship(world, &spin).is_none() {
                    self.list(world, now, orders);
                    return false;
                }
                orders.ask.push(FleetAsk::SpinBack(Some(back.0)));
                self.back = Some(back);
                self.start(Phase::ToSpin, now, spinner);
                self.log(format!("a batch is due: switching to {name} to spin"));
                true
            }
            Phase::ToSpin => {
                let Some((id, _)) = spin_ship(world, &spin) else {
                    self.list(world, now, orders);
                    self.show(format!("waiting for the roster to switch to {name}"));
                    return true;
                };
                match self.switch(world, id, true, now, orders) {
                    Ok(()) => {
                        self.show(format!("docking to switch to {name}"));
                        true
                    }
                    Err(why) => {
                        self.log(format!(
                            "no switch to {name} ({why}): spinning paused 30 min"
                        ));
                        self.paused_until = now + PAUSE;
                        self.start(Phase::Main, now, spinner);
                        self.back = None;
                        false
                    }
                }
            }
            Phase::Spinning => {
                if flown.is_some() && !on_spin {
                    // Off the spin ship by some other way: on the ship flown, as at the start.
                    self.log(format!("not on {name} any more"));
                    orders.ask.push(FleetAsk::SpinBack(None));
                    self.start(Phase::Main, now, spinner);
                    self.back = None;
                    return false;
                }
                hold(world, now, orders);
                if world.death.is_none() {
                    spinner.tick(world, &s.spin, gates, now, orders);
                }
                if spinner.spins() != Spins::Done || orders.gg.is_some() {
                    self.show(format!("Spinning on {name}"));
                    return true;
                }
                if self.back.is_none() {
                    // Not known since a restart: the one kept, else the only other ship.
                    let kept = (self.kept_back)
                        .and_then(|id| world.hangar_ships.iter().find(|(s, _, _)| *s == id))
                        .map(|(id, l, _)| (*id, l.clone()));
                    self.back = kept.or_else(|| {
                        spin_ship(world, &spin).and_then(|(id, _)| other_ship(world, id))
                    });
                }
                let Some((_, back)) = self.back.clone() else {
                    self.list(world, now, orders);
                    self.show(format!(
                        "Spun on {name}, no ship to go back to: switch by hand"
                    ));
                    return true;
                };
                self.log(format!(
                    "batch spun on {name}: switching back to {}",
                    item_name(&back)
                ));
                self.start(Phase::Back, now, spinner);
                true
            }
            Phase::Back => {
                let Some(back) = self.back.clone() else {
                    self.start(Phase::Spinning, now, spinner);
                    return true;
                };
                let back_name = item_name(&back.1);
                if flown
                    .as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(&back.1))
                {
                    self.switched(world, &back.1, orders);
                    orders.ask.push(FleetAsk::SpinBack(None));
                    self.log(format!("Back on {back_name}"));
                    self.start(Phase::Main, now, spinner);
                    self.back = None;
                    return false;
                }
                match self.switch(world, back.0, false, now, orders) {
                    Ok(()) => self.show(format!("switching back to {back_name}")),
                    Err(why) => {
                        // Never flown on: asked again.
                        self.log(format!(
                            "no switch back to {back_name} ({why}): trying again"
                        ));
                        (self.since, self.asked) = (now, None);
                    }
                }
                true
            }
        }
    }

    /// Off the ship flown: say so, so no one switches the profile away meanwhile.
    pub fn holds(&self) -> Option<String> {
        (self.phase != Phase::Main).then(|| "Galaxy Gate is spinning on its spin ship".into())
    }

    /// What it's at, while it holds the ship.
    pub fn status(&self) -> Option<&str> {
        (self.phase != Phase::Main)
            .then(|| self.said.get())
            .flatten()
    }

    /// A new connection: a switch asked on the last one is asked again; the roster too.
    pub fn joined(&mut self) {
        (self.asked, self.listed) = (None, None);
    }

    fn start(&mut self, phase: Phase, now: Ms, spinner: &mut GateSpinner) {
        (self.phase, self.since, self.asked) = (phase, now, None);
        spinner.forget();
    }

    /// The roster asked for, at most every [`LIST_GAP`].
    fn list(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        if world.hero.is_some() && self.listed.is_none_or(|at| now >= at + LIST_GAP) {
            self.listed = Some(now);
            orders.equip.push(EquipOrder::List);
        }
    }

    /// Docked, the switch to `ship` asked; answered no, or not docked or answered in time: why.
    /// Undocked, to this map's station's dock if `fly`, else (on the spin ship) only once dead
    /// and back at a station, as it stays still.
    fn switch(
        &mut self,
        world: &World,
        ship: i64,
        fly: bool,
        now: Ms,
        orders: &mut Orders,
    ) -> Result<(), String> {
        if !world.equip_ready || world.death.is_some() {
            if self.asked.take().is_some() {
                tracing::info!("spin ship: left the dock while switching");
            }
            if !fly {
                hold(world, now, orders);
                self.since = now;
                return Ok(());
            }
            if now >= self.since + DOCK_BUDGET {
                return Err(format!("not docked in {} min", DOCK_BUDGET / 60_000));
            }
            if to_dock(world, now, orders) {
                return Ok(());
            }
            return Err("no station on this map".into());
        }
        hold(world, now, orders);
        let Some(asked) = self.asked else {
            orders.equip.push(EquipOrder::Activate(ship));
            self.asked = Some(now);
            return Ok(());
        };
        match &world.ship_activated {
            Some((false, _, at)) if *at >= asked => Err("refused here".into()),
            _ if now >= asked + ANSWER => Err("no answer".into()),
            _ => Ok(()),
        }
    }

    /// Switched to `loot`: the fleet told its hangar is the active one.
    fn switched(&self, world: &World, loot: &str, orders: &mut Orders) {
        if let Some(hangar) = world.hangar_of(loot) {
            orders.ask.push(FleetAsk::HangarActivated(hangar));
        }
    }

    fn log(&mut self, line: String) {
        tracing::info!("spin ship: {line}");
        self.said.changed(&line);
    }

    fn show(&mut self, line: String) {
        if self.said.changed(&line) {
            tracing::debug!("spin ship: {line}");
        }
    }
}

/// To this map's station's dock; false: none here.
fn to_dock(world: &World, now: Ms, orders: &mut Orders) -> bool {
    let Some(hero) = &world.hero else { return true };
    let here = hero.motion.at(now);
    let Some((at, _)) = dock_spot(world, hero.faction, here) else {
        return false;
    };
    if distance(hero.motion.to, at) > 50.0 && distance(here, at) > 50.0 {
        orders.move_to = Some(at);
    }
    true
}

/// Still, where it is.
fn hold(world: &World, now: Ms, orders: &mut Orders) {
    if let Some(hero) = &world.hero {
        orders.stop = hero.motion.moving(now);
    }
}

/// The ship in hangar `hangar`'s loot id, by the login's hangars.
fn spin_loot(world: &World, hangar: i64) -> Option<String> {
    let (_, loot) = world.hangars.iter().find(|(id, _)| *id == hangar)?;
    (!loot.is_empty()).then(|| loot.clone())
}

/// The ship of this loot id in the roster, if only one is.
fn spin_ship(world: &World, loot: &str) -> Option<Ship> {
    let mut ships = (world.hangar_ships.iter()).filter(|(_, l, _)| l.eq_ignore_ascii_case(loot));
    match (ships.next(), ships.next()) {
        (Some((id, l, _)), None) => Some((*id, l.clone())),
        _ => None,
    }
}

/// The ship flown, by the roster.
fn flown_ship(world: &World) -> Option<Ship> {
    (world.hangar_ships.iter())
        .find(|(_, _, active)| *active)
        .map(|(id, l, _)| (*id, l.clone()))
}

/// The ship flown's loot id: by the roster once read on this connection (an activation answer
/// moves it), else by the active hangar (the login's, which an activation answer moves too).
fn flown_loot(world: &World) -> Option<String> {
    if let Some((_, loot)) = flown_ship(world) {
        return Some(loot);
    }
    let hangar = world.hangar?;
    let (_, loot) = world.hangars.iter().find(|(id, _)| *id == hangar)?;
    (!loot.is_empty()).then(|| loot.clone())
}

/// The only ship besides `spin`, if there's one.
fn other_ship(world: &World, spin: i64) -> Option<Ship> {
    let mut others = (world.hangar_ships.iter()).filter(|(id, _, _)| *id != spin);
    match (others.next(), others.next()) {
        (Some((id, l, _)), None) => Some((*id, l.clone())),
        _ => None,
    }
}

/// The Galaxy Gate's spin ship is the one flown: the bot holds it still (nothing but the module's
/// spins and switch back, and the revive), Auto Loadout leaves it as it is.
pub fn on_spin_ship(world: &World, s: &GalaxyGateSettings) -> bool {
    let Some(spin) = spin_loot(world, s.spin_ship_hangar).filter(|_| s.spin_ship_hangar > 0) else {
        return false;
    };
    flown_loot(world).is_some_and(|l| l.eq_ignore_ascii_case(&spin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ZoneShape;
    use crate::game::modules::gate_spinner::GgOrder;
    use crate::game::testing::{hero, with_hero};
    use crate::game::world::{GgGate, Zone};

    const SOLACE: i64 = 1970010;
    const PHOENIX: i64 = 1967290;

    /// On 1-1 flying the Solace, the Phoenix in hangar 2; Alpha empty, `free` spins of energy; a
    /// dock at (3000, 3000).
    fn world(free: i64) -> World {
        let mut world = with_hero(hero(1));
        world.hangars = vec![(1, "ship_solace".into()), (2, "ship_phoenix".into())];
        world.hangar = Some(1);
        world.hangar_ships = vec![
            (SOLACE, "ship_solace".into(), true),
            (PHOENIX, "ship_phoenix".into(), false),
        ];
        (world.gg.info_at, world.gg.spin_cost, world.gg.free) = (Some(0), 100, free);
        world.gg.amounts = vec![1, 5, 10, 100];
        let alpha = GgGate {
            id: 1,
            ..GgGate::default()
        };
        world.gg.gates.insert("alpha".into(), alpha);
        let zone = Zone {
            kind: "equippable_zone".into(),
            shape: ZoneShape::Circle {
                x: 3000,
                y: 3000,
                radius: 500,
            },
            active: true,
            inverted: false,
        };
        world.zones.insert("dock".into(), zone);
        world
    }

    fn settings(hangar: i64) -> GalaxyGateSettings {
        let mut s = GalaxyGateSettings {
            spin_ship_hangar: hangar,
            ..GalaxyGateSettings::default()
        };
        s.spin.energy_only = true;
        s
    }

    struct Run {
        ship: SpinShip,
        spinner: GateSpinner,
        s: GalaxyGateSettings,
    }

    impl Run {
        fn new(hangar: i64) -> Self {
            Self {
                ship: SpinShip::default(),
                spinner: GateSpinner::default(),
                s: settings(hangar),
            }
        }

        fn tick(&mut self, world: &World, now: Ms) -> (bool, Orders) {
            let mut orders = Orders::default();
            let held = self.ship.tick(
                world,
                &self.s,
                &mut self.spinner,
                &["alpha"],
                now,
                &mut orders,
            );
            (held, orders)
        }
    }

    fn activated(world: &mut World, loot: &str, ok: bool, now: Ms) {
        world.apply(
            &orbiter_protocol::Message::HangarShipActivateShipCommand(
                orbiter_protocol::HangarShipActivateShipCommand {
                    result: i32::from(ok),
                    currentShipLootId: loot.into(),
                    ..Default::default()
                },
            ),
            now,
        );
    }

    fn spun(orders: &Orders) -> bool {
        matches!(orders.gg, Some(GgOrder::Spin { .. }))
    }

    #[test]
    fn unset_it_spins_on_the_ship_flown_as_ever() {
        let mut run = Run::new(0);
        let (held, orders) = run.tick(&world(500), 1000);
        assert!(!held && spun(&orders));
    }

    #[test]
    fn under_a_batch_nothing_is_spun_nor_switched() {
        let mut run = Run::new(2);
        let (held, orders) = run.tick(&world(SWITCH_SPINS - 1), 1000);
        assert!(!held && !spun(&orders) && orders.equip.is_empty());
        assert_eq!(run.ship.holds(), None);
    }

    #[test]
    fn never_from_inside_a_gate() {
        let mut run = Run::new(2);
        let mut world = world(500);
        world.map_id = Some(51);
        let (held, orders) = run.tick(&world, 1000);
        assert!(!held && !spun(&orders) && orders.equip.is_empty());
        assert_eq!(run.ship.holds(), None);
    }

    #[test]
    fn no_trip_while_a_gate_is_ready_to_run() {
        let mut run = Run::new(2);
        let world = world(500);
        run.ship.gate_ready = true;
        let (held, orders) = run.tick(&world, 1000);
        assert!(!held && !spun(&orders) && orders.equip.is_empty());
        assert_eq!(run.ship.holds(), None);
        // Run and done: the trip then.
        run.ship.gate_ready = false;
        let (held, _) = run.tick(&world, 2000);
        assert!(held && run.ship.holds().is_some());
    }

    #[test]
    fn a_batch_is_spun_on_the_spin_ship_and_it_switches_back() {
        let mut run = Run::new(2);
        let mut world = world(500);
        // Due: off to the dock, nothing spun on the Solace; the Solace kept to come back to.
        let (held, orders) = run.tick(&world, 1000);
        assert!(held && !spun(&orders));
        assert_eq!(orders.ask, vec![FleetAsk::SpinBack(Some(SOLACE))]);
        assert!(run.ship.holds().is_some());
        let (held, orders) = run.tick(&world, 1100);
        assert!(held);
        assert_eq!(orders.move_to, Some((3000, 3000)));
        // Docked: the Phoenix activated, once.
        world.equip_ready = true;
        let (_, orders) = run.tick(&world, 2000);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(PHOENIX)]);
        let (_, orders) = run.tick(&world, 3000);
        assert!(orders.equip.is_empty());
        activated(&mut world, "ship_phoenix", true, 3500);
        // On the Phoenix: spun, Auto Loadout leaving it be; the fleet told.
        let (held, orders) = run.tick(&world, 4000);
        assert!(held && spun(&orders));
        assert_eq!(orders.ask, vec![FleetAsk::HangarActivated(2)]);
        assert_eq!(run.ship.status(), Some("Spinning on PHOENIX"));
        assert!(on_spin_ship(&world, &run.s));
        // The energy gone: back to the Solace.
        (world.gg.free, world.gg.spins) = (0, 1);
        let (held, orders) = run.tick(&world, 10_000);
        assert!(held && !spun(&orders));
        let (_, orders) = run.tick(&world, 11_000);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
        activated(&mut world, "ship_solace", true, 11_500);
        let (held, orders) = run.tick(&world, 12_000);
        assert!(!held);
        assert_eq!(
            orders.ask,
            vec![FleetAsk::HangarActivated(1), FleetAsk::SpinBack(None)]
        );
        assert_eq!(run.ship.holds(), None);
        assert_eq!(run.ship.said.get(), Some("Back on SOLACE"));
        assert!(!on_spin_ship(&world, &run.s));
    }

    #[test]
    fn a_refused_switch_pauses_it_without_spinning_on_the_ship_flown() {
        let mut run = Run::new(2);
        let mut world = world(500);
        world.equip_ready = true;
        run.tick(&world, 1000);
        run.tick(&world, 2000);
        activated(&mut world, "ship_solace", false, 2500);
        let (held, orders) = run.tick(&world, 3000);
        assert!(!held && !spun(&orders));
        assert_eq!(run.ship.holds(), None);
        // Paused: no new trip meanwhile.
        let (held, orders) = run.tick(&world, 60_000);
        assert!(!held && orders.equip.is_empty() && !spun(&orders));
        world.gg.info_at = Some(3000 + PAUSE);
        assert!(run.tick(&world, 3000 + PAUSE).0);
    }

    /// Seen live: the switch moved the account to the Phoenix's station on another map, a new
    /// connection with no roster; the login (and an activation answer) say where it is.
    #[test]
    fn put_on_the_spin_ship_elsewhere_it_spins_there_before_the_roster_comes() {
        let mut run = Run::new(2);
        let mut world = world(500);
        world.equip_ready = true;
        run.tick(&world, 1000);
        let (_, orders) = run.tick(&world, 2000);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(PHOENIX)]);
        // Another game server: no roster; the login says the Phoenix's hangar.
        run.ship.joined();
        let mut there = world.clone();
        (there.hangar_ships, there.hangar, there.map_id) = (Vec::new(), Some(2), Some(92));
        there.equip_ready = false;
        there.zones.clear();
        let (held, orders) = run.tick(&there, 3000);
        assert!(held && spun(&orders), "{:?}", run.ship.said.get());
        // Undocked, it never flies to a dock.
        assert_eq!((orders.move_to, orders.stop), (None, false));
        assert!(on_spin_ship(&there, &run.s));
        // Or by an activation answer before the roster.
        let mut run = Run::new(2);
        run.ship.back = Some((SOLACE, "ship_solace".into()));
        run.ship.phase = Phase::ToSpin;
        world.hangar_ships.clear();
        activated(&mut world, "ship_phoenix", true, 4000);
        assert_eq!(world.hangar, Some(2));
        let (held, orders) = run.tick(&world, 5000);
        assert!(held && spun(&orders));
        // Spun: back from where it is once docked, with the roster asked for its ids.
        (world.gg.free, world.gg.spins) = (0, 1);
        world.equip_ready = false;
        run.tick(&world, 6000);
        let (held, orders) = run.tick(&world, 7000);
        assert!(held);
        assert_eq!((orders.move_to, orders.equip.is_empty()), (None, true));
        world.equip_ready = true;
        let (_, orders) = run.tick(&world, 8000);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
    }

    #[test]
    fn after_a_restart_on_the_spin_ship_it_goes_back_to_the_ship_kept() {
        // Three ships, so no telling which: the one kept says the Solace.
        let mut world = world(0);
        world.hangars.push((3, "ship_goliath".into()));
        world.hangar_ships = vec![
            (SOLACE, "ship_solace".into(), false),
            (PHOENIX, "ship_phoenix".into(), true),
            (7, "ship_goliath".into(), false),
        ];
        world.hangar = Some(2);
        world.equip_ready = true;
        let mut run = Run::new(2);
        run.tick(&world, 1000);
        assert_eq!(
            run.ship.said.get(),
            Some("Spun on PHOENIX, no ship to go back to: switch by hand")
        );
        let mut run = Run::new(2);
        run.ship.kept_back = Some(SOLACE);
        run.tick(&world, 1000);
        let (_, orders) = run.tick(&world, 2000);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
    }

    #[test]
    fn no_trip_from_a_map_without_a_station() {
        let mut run = Run::new(2);
        let mut world = world(500);
        world.zones.clear();
        let (held, orders) = run.tick(&world, 1000);
        assert!(!held && !spun(&orders) && orders.equip.is_empty());
    }

    #[test]
    fn a_refused_switch_back_is_asked_again_never_leaving_on_the_spin_ship() {
        let mut run = Run::new(2);
        let mut world = world(0);
        world.equip_ready = true;
        // Started on the Phoenix (a restart): spun on, then back to the only other ship.
        world.hangar_ships[0].2 = false;
        world.hangar_ships[1].2 = true;
        let (held, _) = run.tick(&world, 1000);
        assert!(held);
        let (held, orders) = run.tick(&world, 2000);
        assert!(held);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
        activated(&mut world, "ship_phoenix", false, 2500);
        assert!(run.tick(&world, 3000).0);
        // Asked again; no answer in time: asked again.
        let (held, orders) = run.tick(&world, 4000);
        assert!(held);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
        run.tick(&world, 4000 + ANSWER);
        let (held, orders) = run.tick(&world, 5000 + ANSWER);
        assert!(held);
        assert_eq!(orders.equip, vec![EquipOrder::Activate(SOLACE)]);
        // A disconnect: the roster comes again with the switch done.
        run.ship.joined();
        activated(&mut world, "ship_solace", true, 30_000);
        assert!(!run.tick(&world, 31_000).0);
    }
}
