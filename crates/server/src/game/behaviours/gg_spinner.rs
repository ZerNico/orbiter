//! GG Spinner: galaxy gates spun in the
//! background, the first of the priority gates that isn't "2/2" (built and on the map): in
//! batches of 100, 10, 5 or 1 by how far it's built, within the uridium price cap and reserve
//! (or free energy only); a built gate is placed on the map.

use crate::api::{GgGateKind, GgSpinnerSettings, Profile, fraction};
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

fn wire(kind: GgGateKind) -> &'static str {
    match kind {
        GgGateKind::Alpha => "alpha",
        GgGateKind::Delta => "delta",
        GgGateKind::Epsilon => "epsilon",
        GgGateKind::Zeta => "zeta",
        GgGateKind::Kappa => "kappa",
        GgGateKind::Lambda => "lambda",
        GgGateKind::Hades => "hades",
        GgGateKind::Kuiper => "streuner",
    }
}

#[derive(Default)]
pub struct GgSpinner {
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
}

impl GgSpinner {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.behaviours.gg_spinner;
        if !s.enabled {
            return;
        }
        self.tick_on(world, s, now, orders);
        // The window opened before the first request, as the client does.
        if orders.gg.is_some() && !self.window && world.features.get(GG_WINDOW) != Some(&true) {
            self.window = true;
            orders.windows.push(GG_WINDOW);
        }
    }

    fn tick_on(&mut self, world: &World, s: &GgSpinnerSettings, now: Ms, orders: &mut Orders) {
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
        for kind in [Some(s.gate), s.gate_2, s.gate_3, s.gate_4]
            .into_iter()
            .flatten()
        {
            if !list.contains(&wire(kind)) {
                list.push(wire(kind));
            }
        }
        let offered = |name: &str| world.gg.gates.is_empty() || world.gg.gates.contains_key(name);
        if !list.iter().any(|g| offered(g)) {
            self.paused_until = now + IDLE;
            self.say(
                s,
                format!("{} not offered on this account", list.join(", ")),
            );
            return;
        }
        if world.gg.info_at.is_none_or(|at| now > at + INFO_STALE) {
            self.ask_info(now, orders);
            self.paused_until = now + INFO_WAIT;
            self.say(s, "refreshing gate state".into());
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
        if let Some((placing, sent)) = self.placing {
            if info(placing).is_some_and(|g| g.lives > 0) {
                tracing::info!("gg spinner: {placing} is on the map");
                (self.placing, self.place_failed, self.place_tries) = (None, None, 0);
            } else if now < sent + PLACE_CONFIRM {
                self.paused_until = now + PLACE_RETRY;
                self.say(s, format!("waiting for {placing} to appear on the map"));
                return;
            } else {
                self.placing = None;
                if self.place_tries >= PLACE_TRIES {
                    self.place_failed = Some(placing);
                    self.paused_until = now + IDLE;
                    tracing::info!(
                        "gg spinner: {placing} never appeared on the map after {PLACE_TRIES} tries; place it by hand"
                    );
                    return;
                }
                tracing::info!(
                    "gg spinner: no sign of {placing} on the map 15 s after asking; trying again"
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
                    self.say(
                        s,
                        format!("placing {p} (try {}/{PLACE_TRIES})", self.place_tries),
                    );
                    return;
                }
            }
        }
        let blocked = |g: &'static str| -> Option<String> {
            let pool = pool(g);
            if !offered(g) || pool.is_empty() {
                return Some(format!("{g} not offered"));
            }
            if pool
                .iter()
                .any(|p| info(p).is_some_and(|i| i.lives > 0 && i.built(p)))
            {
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
                Some(t) => tracing::info!("gg spinner: {} -> spinning {t}", why.join(", ")),
                None => tracing::info!("gg spinner: {} -> all blocked, waiting", why.join(", ")),
            }
        }
        self.target = Some(target);
        let Some(target) = target else {
            self.paused_until = now + IDLE;
            let why: Vec<String> = reasons.into_iter().filter_map(|(_, r)| r).collect();
            // One gate: its reason; several: "All priority gates blocked (…)".
            let status = match why.as_slice() {
                [one] => format!("{one}, waiting"),
                _ => format!("All priority gates blocked ({}), waiting", why.join(", ")),
            };
            self.say(s, status);
            return;
        };
        let pool = pool(target);
        let spin_gate = pool[0];
        if !due(self.spin_sent_at, SPIN_TIMEOUT, now) {
            self.say(s, format!("waiting for the spin answer on {spin_gate}"));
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
            self.paused_until = now + IDLE;
            self.say(s, why);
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
        self.say(
            s,
            format!("spun {spin_gate} x{n} ({:.0}%)", completion * 100.0),
        );
    }

    fn ask_info(&mut self, now: Ms, orders: &mut Orders) {
        if due(self.info_asked_at, INFO_GAP, now) {
            self.info_asked_at = Some(now);
            orders.gg = Some(GgOrder::Info);
        }
    }

    /// Logs what it does, when that changed and Log status is on.
    fn say(&mut self, s: &GgSpinnerSettings, status: String) {
        self.said.say_if(s.log_status, "gg spinner", &status);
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

/// Why `n` spins can't be paid now: free energy goes first, the rest is uridium at the spin
/// price, which mustn't be over the cap nor take uridium under the reserve.
fn too_dear(world: &World, s: &GgSpinnerSettings, n: i64) -> Option<String> {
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
                uridium: 100_000,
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

    #[test]
    fn spins_the_first_gate_not_2_of_2_in_batches_by_completion() {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.gg_spinner;
        (s.enabled, s.gate_2) = (true, Some(GgGateKind::Delta));
        let mut world = world();
        let mut spinner = GgSpinner::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            spinner.tick(world, &profile, now, &mut orders);
            orders.gg
        };
        let spin = |gate, amount| {
            Some(GgOrder::Spin {
                gate,
                amount,
                multiplier: false,
            })
        };
        // Alpha empty: x100.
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
        // Too little uridium for x100 over the reserve: x100 waits.
        world.gg.spins += 1;
        world.hero.as_mut().unwrap().uridium = 15_000;
        assert_eq!(tick(&world, 12_000), None);
    }

    #[test]
    fn every_priority_gate_blocked_it_says_so_and_waits() {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.gg_spinner;
        (s.enabled, s.gate_2) = (true, Some(GgGateKind::Delta));
        let mut world = world();
        for g in ["alpha", "beta", "gamma", "delta"] {
            let gate = world.gg.gates.get_mut(g).unwrap();
            (gate.lives, gate.parts) = (3, 1000);
        }
        let mut spinner = GgSpinner::default();
        let mut orders = Orders::default();
        spinner.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.gg, None);
        assert!(
            spinner
                .said
                .get()
                .unwrap()
                .starts_with("All priority gates blocked (")
                && spinner.said.get().unwrap().ends_with("), waiting"),
            "{:?}",
            spinner.said
        );
    }
}
