//! Gate spinning, a gate module's own (Galaxy Gate, Hades): while it runs, the first of its gates
//! that isn't "2/2" (built and on the map) is spun in batches of 100, 10, 5 or 1 by how far it's
//! built, within the uridium price cap and reserve (or free energy only); a built gate is placed
//! on the map. Looking only ([`GateSpinner::look`]), it does all but spin: what it would spin is
//! kept for another ship (the Galaxy Gate's spin ship).

use crate::api::{GateSpinSettings, fraction};
use crate::game::bot::Orders;
use crate::game::said::Said;
use crate::game::world::{Ms, World, due, gg_gate};

/// Its info is asked for again when older than this, not twice within 5 s; after asking, a
/// short wait.
const INFO_STALE: Ms = 20_000;
const INFO_GAP: Ms = 5000;
const INFO_WAIT: Ms = 1500;
/// After anything in the way.
const IDLE: Ms = 10_000;
/// A spin unanswered this long counts as lost.
const SPIN_TIMEOUT: Ms = 5000;
/// After asking to place a gate; how long it may take to show up, the wait meanwhile, and the
/// tries.
const AFTER_PLACE: Ms = 5000;
const PLACE_CONFIRM: Ms = 15_000;
const PLACE_RETRY: Ms = 3000;
const PLACE_TRIES: u32 = 3;

/// The client's galaxy gate builder window.
const GG_WINDOW: &str = "ggBuilder";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum GgOrder {
    Info,
    Spin {
        gate: i8,
        amount: i64,
        multiplier: bool,
    },
    Place(i8),
}

/// What the spinner could spin, as of its last look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Spins {
    /// Not looked since [`GateSpinner::forget`].
    #[default]
    Unknown,
    /// A batch is due and paid for, this many spins affordable: the free energy, then the
    /// uridium within the price cap and over the reserve.
    Due(i64),
    /// Nothing to spin: off, every gate blocked, or too dear.
    Done,
}

#[derive(Default)]
pub struct GateSpinner {
    paused_until: Ms,
    said: Said,
    info_asked_at: Option<Ms>,
    spin_sent_at: Option<Ms>,
    seen_spins: u32,
    seen_completed: u32,
    placing: Option<(&'static str, Ms)>,
    place_tries: u32,
    place_failed: Option<&'static str>,
    target: Option<Option<&'static str>>,
    /// The builder window opened.
    window: bool,
    spins: Spins,
}

impl GateSpinner {
    /// Spins `gates` (gate builder names, highest priority first; Beta and Gamma as Alpha, their
    /// parts pool) when `s` says so.
    pub fn tick(
        &mut self,
        world: &World,
        s: &GateSpinSettings,
        gates: &[&'static str],
        now: Ms,
        orders: &mut Orders,
    ) {
        self.run(world, s, gates, true, now, orders);
    }

    /// As [`GateSpinner::tick`], all but the spins: what's due is only noted ([`Self::spins`]).
    pub fn look(
        &mut self,
        world: &World,
        s: &GateSpinSettings,
        gates: &[&'static str],
        now: Ms,
        orders: &mut Orders,
    ) {
        self.run(world, s, gates, false, now, orders);
    }

    /// What it could spin, as of its last look.
    pub fn spins(&self) -> Spins {
        self.spins
    }

    /// Looked at afresh: what it could spin not known, no wait.
    pub fn forget(&mut self) {
        (self.spins, self.paused_until) = (Spins::Unknown, 0);
    }

    fn run(
        &mut self,
        world: &World,
        s: &GateSpinSettings,
        gates: &[&'static str],
        spin: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !s.enabled || gates.is_empty() {
            self.spins = Spins::Done;
            return;
        }
        if orders.gg.is_some() {
            return;
        }
        self.tick_on(world, s, gates, spin, now, orders);
        // The window opened before the first request, as the client does.
        if orders.gg.is_some() && !self.window && world.features.get(GG_WINDOW) != Some(&true) {
            self.window = true;
            orders.windows.push(GG_WINDOW);
        }
    }

    /// What it's at.
    pub fn status(&self) -> Option<&str> {
        self.said.get()
    }

    fn tick_on(
        &mut self,
        world: &World,
        s: &GateSpinSettings,
        gates: &[&'static str],
        spin: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        if world.gg.spins != self.seen_spins {
            self.seen_spins = world.gg.spins;
            self.spin_sent_at = None;
        }
        if world.gg.completed != self.seen_completed {
            self.seen_completed = world.gg.completed;
            (self.paused_until, self.place_failed) = (0, None);
            // The gate's state as the server has it now, before anything else.
            self.ask_info(now, orders);
            if orders.gg.is_some() {
                return;
            }
        }
        if now < self.paused_until {
            return;
        }
        let mut list: Vec<&'static str> = Vec::new();
        for &g in gates {
            let g = if matches!(g, "beta" | "gamma") {
                "alpha"
            } else {
                g
            };
            if !list.contains(&g) {
                list.push(g);
            }
        }
        let offered = |name: &str| world.gg.gates.is_empty() || world.gg.gates.contains_key(name);
        if !list.iter().any(|g| offered(g)) {
            (self.paused_until, self.spins) = (now + IDLE, Spins::Done);
            self.say(format!("{} not offered on this account", list.join(", ")));
            return;
        }
        if world.gg.info_at.is_none_or(|at| now > at + INFO_STALE) {
            self.ask_info(now, orders);
            self.paused_until = now + INFO_WAIT;
            self.say("refreshing gate state".into());
            return;
        }
        // Alpha, Beta and Gamma share their parts: one pool.
        let pool = |name: &'static str| -> Vec<&'static str> {
            let all = if name == "alpha" {
                vec!["alpha", "beta", "gamma"]
            } else {
                vec![name]
            };
            all.into_iter().filter(|g| offered(g)).collect()
        };
        let info = |name: &str| world.gg.gates.get(name);
        let placeable = |name: &str| info(name).is_some_and(|g| g.lives <= 0 && g.built(name));
        let full = |name: &str| info(name).is_some_and(|g| g.lives > 0 && g.built(name));
        if let Some((placing, sent)) = self.placing {
            if info(placing).is_some_and(|g| g.lives > 0) {
                tracing::info!("gate spinner: {placing} is on the map");
                (self.placing, self.place_failed, self.place_tries) = (None, None, 0);
            } else if now < sent + PLACE_CONFIRM {
                self.paused_until = now + PLACE_RETRY;
                self.say(format!("waiting for {placing} to appear on the map"));
                return;
            } else {
                self.placing = None;
                if self.place_tries >= PLACE_TRIES {
                    self.place_failed = Some(placing);
                    self.paused_until = now + IDLE;
                    tracing::info!(
                        "gate spinner: {placing} never appeared on the map after {PLACE_TRIES} tries; place it by hand"
                    );
                    return;
                }
                tracing::info!(
                    "gate spinner: no sign of {placing} on the map 15 s after asking; trying again"
                );
            }
        }
        if s.auto_place {
            for &g in list.iter().filter(|g| offered(g)) {
                if let Some(p) = pool(g).into_iter().find(|p| placeable(p))
                    && self.place_failed != Some(p)
                {
                    self.place_tries += 1;
                    orders.gg = Some(GgOrder::Place(gg_gate(p).0));
                    self.placing = Some((p, now));
                    self.paused_until = now + AFTER_PLACE;
                    self.say(format!(
                        "placing {p} (try {}/{PLACE_TRIES})",
                        self.place_tries
                    ));
                    return;
                }
            }
        }
        let blocked = |g: &'static str| -> Option<String> {
            // Kronos comes from finishing the other gates: placed when complete, never spun.
            if g == "kronos" {
                return Some("kronos is built by finishing the other gates".into());
            }
            let pool = pool(g);
            if !offered(g) || pool.is_empty() {
                return Some(format!("{g} not offered"));
            }
            // A 2/2 sibling throws the shared rolls away, unless spinning past it.
            let blocked = if s.spin_past_full_sibling {
                pool.iter().all(|p| full(p))
            } else {
                pool.iter().any(|p| full(p))
            };
            if blocked {
                return Some(format!("{g} is 2/2 (built + on map)"));
            }
            pool.iter().find(|p| placeable(p)).map(|p| {
                if self.place_failed == Some(*p) {
                    format!("{g} ready but not placed (server refused)")
                } else {
                    format!("{g} ready but not placed (auto-place off)")
                }
            })
        };
        let reasons: Vec<(&'static str, Option<String>)> =
            list.iter().map(|&g| (g, blocked(g))).collect();
        let target = reasons.iter().find(|(_, r)| r.is_none()).map(|(g, _)| *g);
        if self.target != Some(target) && list.len() > 1 {
            let why: Vec<&str> = reasons.iter().filter_map(|(_, r)| r.as_deref()).collect();
            match target {
                Some(t) => tracing::info!("gate spinner: {} -> spinning {t}", why.join(", ")),
                None => tracing::info!("gate spinner: {} -> all blocked, waiting", why.join(", ")),
            }
        }
        self.target = Some(target);
        let Some(target) = target else {
            (self.paused_until, self.spins) = (now + IDLE, Spins::Done);
            let why: Vec<String> = reasons.into_iter().filter_map(|(_, r)| r).collect();
            // One gate: its reason; several: "All priority gates blocked (…)".
            let status = match why.as_slice() {
                [one] => format!("{one}, waiting"),
                _ => format!("All priority gates blocked ({}), waiting", why.join(", ")),
            };
            self.say(status);
            return;
        };
        // Past a 2/2 sibling: spun as one of the others.
        let pool: Vec<&'static str> = (pool(target).into_iter())
            .filter(|p| !s.spin_past_full_sibling || !full(p))
            .collect();
        let Some(&spin_gate) = pool.first() else {
            self.spins = Spins::Done;
            return;
        };
        if !due(self.spin_sent_at, SPIN_TIMEOUT, now) {
            self.say(format!("waiting for the spin answer on {spin_gate}"));
            return;
        }
        let completion = (pool.iter())
            .filter_map(|p| info(p).map(|i| (p, i)))
            .map(|(p, i)| (i.parts as f64 / i.total(p) as f64).min(1.0))
            .fold(0.0, f64::max);
        let mut n = if completion < fraction(s.x100_until_percent) {
            100
        } else if completion < fraction(s.x10_until_percent) {
            10
        } else if completion < fraction(s.x5_until_percent) {
            5
        } else {
            1
        };
        if s.energy_only {
            n = n.min(world.gg.free);
        }
        let n = amount(world, n);
        if let Some(why) = too_dear(world, s, n) {
            (self.paused_until, self.spins) = (now + IDLE, Spins::Done);
            self.say(why);
            return;
        }
        let affordable = affordable(world, s);
        self.spins = Spins::Due(affordable);
        if !spin {
            self.paused_until = now + IDLE;
            self.say(format!(
                "{spin_gate} x{n} due, {affordable} spins kept for the spin ship"
            ));
            return;
        }
        let multiplier = s.use_multiplier && info(spin_gate).is_some_and(|i| i.multiplier >= 1);
        orders.gg = Some(GgOrder::Spin {
            gate: gg_gate(spin_gate).0,
            amount: n,
            multiplier,
        });
        self.spin_sent_at = Some(now);
        self.paused_until = now + Ms::from(s.wait_ms);
        self.say(format!(
            "spun {spin_gate} x{n} ({:.0}%)",
            completion * 100.0
        ));
    }

    fn ask_info(&mut self, now: Ms, orders: &mut Orders) {
        if due(self.info_asked_at, INFO_GAP, now) {
            self.info_asked_at = Some(now);
            orders.gg = Some(GgOrder::Info);
        }
    }

    /// What it does now, logged at debug level when that changed.
    fn say(&mut self, status: String) {
        if self.said.changed(&status) {
            tracing::debug!("gate spinner: {status}");
        }
    }
}

/// The largest spin amount the server offers up to `n` (its smallest, if none is).
pub fn amount(world: &World, n: i64) -> i64 {
    let offered: &[i64] = if world.gg.amounts.is_empty() {
        &[1, 5, 10, 100]
    } else {
        &world.gg.amounts
    };
    (offered.iter().rev().find(|&&a| a <= n))
        .or(offered.first())
        .copied()
        .unwrap_or(1)
}

/// The spins that can be paid now: the free energy, then (unless free energy only) the uridium
/// over the reserve at the spin price, while that's within the cap.
fn affordable(world: &World, s: &GateSpinSettings) -> i64 {
    let (free, price) = (world.gg.free.max(0), world.gg.spin_cost);
    if s.energy_only || price <= 0 || price > i64::from(s.max_spin_cost) {
        return free;
    }
    free + (world.uridium() - i64::from(s.min_uri)).max(0) / price
}

/// Why `n` spins can't be paid now: free energy goes first, the rest is uridium at the spin
/// price, which mustn't be over the cap nor take uridium under the reserve.
fn too_dear(world: &World, s: &GateSpinSettings, n: i64) -> Option<String> {
    let cost = (n - world.gg.free).max(0) * world.gg.spin_cost;
    if cost <= 0 {
        return None;
    }
    if s.energy_only {
        return Some(format!("free energy only, not enough for x{n}"));
    }
    if world.gg.spin_cost > i64::from(s.max_spin_cost) {
        return Some(format!(
            "spin cost {} > cap {}",
            world.gg.spin_cost, s.max_spin_cost
        ));
    }
    let uridium = world.uridium();
    if uridium - cost < i64::from(s.min_uri) {
        return Some(format!(
            "x{n} costs {cost}, would drop below the reserve {}",
            s.min_uri
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::world::{Gg, GgGate};
    use orbiter_protocol::{Message, ShipInitializationCommand};

    fn world() -> World {
        let mut world = World {
            gg: Gg {
                info_at: Some(0),
                spin_cost: 100,
                amounts: vec![1, 5, 10, 100],
                ..Gg::default()
            },
            ..World::default()
        };
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                uridium: 2_000_000,
                ..Default::default()
            }),
            0,
        );
        for (name, id) in [("alpha", 1), ("beta", 2), ("gamma", 3), ("delta", 4)] {
            let g = GgGate {
                id,
                ..GgGate::default()
            };
            world.gg.gates.insert(name.into(), g);
        }
        world
    }

    fn spin(gate: i8, amount: i64) -> Option<GgOrder> {
        Some(GgOrder::Spin {
            gate,
            amount,
            multiplier: false,
        })
    }

    #[test]
    fn on_by_default_keeping_a_million_uridium() {
        let s = GateSpinSettings::default();
        assert!(s.enabled && !s.energy_only && !s.spin_past_full_sibling);
        assert_eq!(
            (s.min_uri, s.max_spin_cost, s.wait_ms),
            (1_000_000, 100, 1000)
        );
    }

    #[test]
    fn spins_the_first_gate_not_2_of_2_in_batches_by_completion() {
        let s = GateSpinSettings::default();
        let mut world = world();
        let mut spinner = GateSpinner::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            spinner.tick(world, &s, &["gamma", "delta"], now, &mut orders);
            orders.gg
        };
        // Alpha empty (Gamma is its pool): x100.
        assert_eq!(tick(&world, 1000), spin(1, 100));
        // Unanswered: waits; answered, after the wait: Alpha at 40 %: x10.
        assert_eq!(tick(&world, 2500), None);
        world.gg.spins += 1;
        world.gg.gates.get_mut("alpha").unwrap().parts = 14;
        assert_eq!(tick(&world, 3000), spin(1, 10));
        // Alpha built: placed.
        world.gg.spins += 1;
        world.gg.gates.get_mut("alpha").unwrap().parts = 34;
        assert_eq!(tick(&world, 4500), Some(GgOrder::Place(1)));
        // On the map and built: 2/2, so Delta.
        world.gg.gates.get_mut("alpha").unwrap().lives = 3;
        world.gg.info_at = Some(9000);
        assert_eq!(tick(&world, 10_000), spin(4, 100));
        // x100 would take uridium under the million kept: it waits.
        world.gg.spins += 1;
        world.hero.as_mut().unwrap().uridium = 1_005_000;
        assert_eq!(tick(&world, 12_000), None);
    }

    #[test]
    fn kronos_complete_is_placed_never_spun() {
        let s = GateSpinSettings::default();
        let mut world = world();
        let kronos = GgGate {
            id: 12,
            parts: 21,
            total: 21,
            ..GgGate::default()
        };
        world.gg.gates.insert("kronos".into(), kronos);
        let mut spinner = GateSpinner::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            spinner.tick(world, &s, &["kronos", "delta"], now, &mut orders);
            orders.gg
        };
        // Its parts complete: placed first.
        assert_eq!(tick(&world, 1000), Some(GgOrder::Place(12)));
        // On the map: Delta spun next, Kronos never.
        world.gg.gates.get_mut("kronos").unwrap().lives = 5;
        world.gg.info_at = Some(9000);
        assert_eq!(tick(&world, 10_000), spin(4, 100));
        // Not complete: nothing for Kronos, Delta spun.
        let mut world = self::world();
        let short = GgGate {
            id: 12,
            parts: 17,
            total: 21,
            ..GgGate::default()
        };
        world.gg.gates.insert("kronos".into(), short);
        let mut spinner = GateSpinner::default();
        let mut orders = Orders::default();
        spinner.tick(&world, &s, &["kronos", "delta"], 1000, &mut orders);
        assert_eq!(orders.gg, spin(4, 100));
    }

    #[test]
    fn off_or_no_gates_nothing_is_asked() {
        let world = world();
        let mut spinner = GateSpinner::default();
        let mut orders = Orders::default();
        let off = GateSpinSettings {
            enabled: false,
            ..GateSpinSettings::default()
        };
        spinner.tick(&world, &off, &["alpha"], 1000, &mut orders);
        spinner.tick(&world, &GateSpinSettings::default(), &[], 1000, &mut orders);
        assert_eq!((orders.gg, orders.windows.len()), (None, 0));
    }

    #[test]
    fn a_full_sibling_stops_the_pool_unless_spinning_past_it() {
        let mut world = world();
        let beta = world.gg.gates.get_mut("beta").unwrap();
        (beta.lives, beta.parts) = (3, 1000);
        let mut s = GateSpinSettings::default();
        let mut orders = Orders::default();
        GateSpinner::default().tick(&world, &s, &["alpha"], 1000, &mut orders);
        assert_eq!(orders.gg, None);
        s.spin_past_full_sibling = true;
        let mut orders = Orders::default();
        GateSpinner::default().tick(&world, &s, &["alpha"], 1000, &mut orders);
        assert_eq!(orders.gg, spin(1, 100));
    }

    #[test]
    fn looking_it_spins_nothing_and_says_what_it_could() {
        let mut world = world();
        let mut s = GateSpinSettings {
            energy_only: true,
            ..GateSpinSettings::default()
        };
        world.gg.free = 150;
        let mut spinner = GateSpinner::default();
        assert_eq!(spinner.spins(), Spins::Unknown);
        let mut orders = Orders::default();
        spinner.look(&world, &s, &["alpha"], 1000, &mut orders);
        assert_eq!((orders.gg, spinner.spins()), (None, Spins::Due(150)));
        // Uridium over the reserve counts too, at the spin price.
        s.energy_only = false;
        spinner.forget();
        spinner.look(&world, &s, &["alpha"], 2000, &mut orders);
        assert_eq!(spinner.spins(), Spins::Due(150 + 10_000));
        // No energy, free energy only: done.
        (s.energy_only, world.gg.free) = (true, 0);
        spinner.forget();
        spinner.look(&world, &s, &["alpha"], 3000, &mut orders);
        assert_eq!((orders.gg, spinner.spins()), (None, Spins::Done));
        // Spinning off: done too.
        spinner.forget();
        let off = GateSpinSettings {
            enabled: false,
            ..s
        };
        spinner.look(&world, &off, &["alpha"], 4000, &mut orders);
        assert_eq!(spinner.spins(), Spins::Done);
    }

    #[test]
    fn every_priority_gate_blocked_it_says_so_and_waits() {
        let s = GateSpinSettings::default();
        let mut world = world();
        for g in ["alpha", "beta", "gamma", "delta"] {
            let gate = world.gg.gates.get_mut(g).unwrap();
            (gate.lives, gate.parts) = (3, 1000);
        }
        let mut spinner = GateSpinner::default();
        let mut orders = Orders::default();
        spinner.tick(&world, &s, &["alpha", "delta"], 1000, &mut orders);
        assert_eq!(orders.gg, None);
        let said = spinner.status().unwrap();
        assert!(
            said.starts_with("All priority gates blocked (") && said.ends_with("), waiting"),
            "{said}"
        );
    }
}
