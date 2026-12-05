//! Stuck Detector: a ship that hasn't moved 200 in 5 minutes
//! while it has somewhere to go, or a server that keeps ignoring a config, formation or ammo
//! change, is joined again: reconnected, or logged out and back in (for ignored changes a
//! reconnect first, the relog only if they're ignored again within 3 minutes). In a galaxy gate
//! the gate run is asked to leave at its next exit portal first; a frozen ship waits for that
//! 30 s at most.

use crate::api::{Profile, Recovery, StuckSettings};
use crate::game::bot::Orders;
use crate::game::geometry::distance;
use crate::game::modules::gate::GateExit;
use crate::game::world::{Ms, World, due, secs};

/// Moved less than this…
const MOVED: f64 = 200.0;
/// …this long, with somewhere farther to go: stuck.
const FROZEN: Ms = 300_000;
/// Not watched again this soon after it fired, nor this soon after a map change.
const AFTER_FIRING: Ms = 90_000;
const AFTER_MAP_CHANGE: Ms = 30_000;
/// A change counts as ignored only with a request in this window…
const FRESH: Ms = 15_000;
/// …and the next relog for one waits this long.
const AFTER_RELOG: Ms = 120_000;
/// Ignored changes set to relog reconnect first, and relog only within this of that reconnect.
const ESCALATE_WINDOW: Ms = 180_000;
/// A frozen ship in a galaxy gate waits this long for the gate run to leave.
const GATE_WAIT: Ms = 30_000;
/// Who asks a galaxy gate run to be left.
const GATE_EXIT: &str = "Stuck Detector";

/// Requests for one value of a setting, unanswered.
#[derive(Default)]
struct Asked<T> {
    want: Option<T>,
    sends: u32,
    first: Ms,
    last: Ms,
}

impl<T: PartialEq> Asked<T> {
    fn sent(&mut self, want: T, now: Ms) {
        if self.want.as_ref() != Some(&want) {
            self.want = Some(want);
            self.sends = 0;
            self.first = now;
        }
        self.sends += 1;
        self.last = now;
    }

    fn seen(&mut self, now: Option<&T>) {
        if now.is_some() && now == self.want.as_ref() {
            *self = Self {
                want: None,
                sends: 0,
                first: 0,
                last: 0,
            };
        }
    }

    fn ignored(&self, sends: u32, window: Ms, now: Ms) -> bool {
        self.want.is_some()
            && now.saturating_sub(self.last) <= FRESH
            && (self.sends >= sends || now.saturating_sub(self.first) >= window)
    }
}

#[derive(Default)]
pub struct StuckDetector {
    /// Where the hero last got to, and when.
    moved: Option<((i32, i32), Ms)>,
    map: Option<u32>,
    map_since: Ms,
    fired_at: Option<Ms>,
    relogged_at: Option<Ms>,
    /// The reconnect made for ignored changes set to relog.
    reconnected_at: Option<Ms>,
    config: Asked<u8>,
    formation: Asked<String>,
    ammo: Asked<String>,
    /// A recovery due, held while in a galaxy gate: which, for a frozen ship or not, since when.
    pending: Option<(Recovery, bool, Ms)>,
}

impl StuckDetector {
    /// One tick, after the bot's orders are made: what they ask for is counted, what the world
    /// shows answers it. Gives back a recovery to make, if one is due.
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        orders: &Orders,
        gate_exit: &mut GateExit,
        now: Ms,
    ) -> Option<Recovery> {
        let Some(recovery) = self.detect(world, profile, orders, now) else {
            if self.pending.is_none() {
                gate_exit.release(GATE_EXIT);
            }
            return None;
        };
        let (action, frozen, since) = recovery;
        let in_gate = world.in_galaxy_gate();
        // Out of the gate and the changes applied after all: nothing to do.
        if !frozen && !in_gate && !self.ignored(&profile.behaviours.stuck, now) {
            self.pending = None;
            gate_exit.release(GATE_EXIT);
            return None;
        }
        if in_gate && !(frozen && now >= since + GATE_WAIT) {
            if self.pending.is_none() {
                tracing::info!("stuck: waiting for the gate run to reach the next exit portal");
            }
            self.pending = Some(recovery);
            gate_exit.request(GATE_EXIT);
            return None;
        }
        self.pending = None;
        gate_exit.release(GATE_EXIT);
        if frozen {
            return Some(action);
        }
        self.relogged_at = Some(now);
        self.config = Asked::default();
        self.formation = Asked::default();
        self.ammo = Asked::default();
        // A relog only if a reconnect didn't help.
        let escalate = self
            .reconnected_at
            .is_some_and(|at| now.saturating_sub(at) <= ESCALATE_WINDOW);
        if action == Recovery::Relog && !escalate {
            self.reconnected_at = Some(now);
            return Some(Recovery::Reconnect);
        }
        Some(action)
    }

    /// Changes the server keeps ignoring (ammo only by time).
    fn ignored(&self, settings: &StuckSettings, now: Ms) -> bool {
        let (sends, window) = (settings.ignored_sends, secs(settings.ignored_s));
        self.config.ignored(sends, window, now)
            || self.formation.ignored(sends, window, now)
            || self.ammo.ignored(u32::MAX, window, now)
    }

    /// A recovery due, held or new: which, for a frozen ship or not, since when.
    fn detect(
        &mut self,
        world: &World,
        profile: &Profile,
        orders: &Orders,
        now: Ms,
    ) -> Option<(Recovery, bool, Ms)> {
        let settings = &profile.behaviours.stuck;
        let hero = world.hero.as_ref()?;
        // What's asked and what the server shows.
        if let Some(config) = orders.config {
            self.config.sent(config, now);
        }
        for item in &orders.use_items {
            if item.starts_with("drone_formation_") {
                self.formation.sent(item.clone(), now);
            } else if item.starts_with("ammunition_laser_") {
                self.ammo.sent(item.clone(), now);
            }
        }
        self.config.seen(world.config.as_ref());
        self.formation.seen(world.formation.as_ref());
        let laser = (world.menu.iter())
            .find(|(id, item)| id.starts_with("ammunition_laser_") && item.selected)
            .map(|(id, _)| id.clone());
        self.ammo.seen(laser.as_ref());
        if !settings.enabled {
            self.pending = None;
            return None;
        }
        if self.pending.is_some() {
            return self.pending;
        }

        // Changes the server keeps ignoring.
        if settings.ignored_changes
            && self.ignored(settings, now)
            && due(self.relogged_at, AFTER_RELOG, now)
        {
            tracing::warn!("stuck: config changes not applied by the server");
            return Some((settings.ignored_action, false, now));
        }

        // A ship that doesn't get anywhere.
        if !due(self.fired_at, AFTER_FIRING, now) {
            return None;
        }
        // Where the server had the hero, while it says so; else our flight, which its word
        // corrects. It speaks only when something changes near the
        // ship: watched alone, a ship roaming open space looked frozen.
        let since = self.moved.map_or(now, |(_, since)| since);
        let at = match hero.server_at {
            Some(at) if hero.server_said >= since => at,
            _ => hero.motion.at(now),
        };
        if hero.in_station || hero.in_peace_area || hero.near_gate {
            self.moved = None;
            return None;
        }
        if world.map_id != self.map {
            self.map = world.map_id;
            self.map_since = now;
            self.moved = None;
            return None;
        }
        if now < self.map_since + AFTER_MAP_CHANGE {
            return None;
        }
        // Somewhere to go: where the bot asks to go, else where
        // the flight goes. Not the flight alone: a beacon saying the ship stands still stops
        // it, and a ship the server holds was watched afresh after every beacon.
        let to = (orders.out_of_map.or(orders.move_to)).unwrap_or(hero.motion.to);
        let wants = distance(to, at) > MOVED;
        if !wants {
            self.moved = None;
            return None;
        }
        let (from, since) = *self.moved.get_or_insert((at, now));
        if distance(from, at) > MOVED {
            self.moved = Some((at, now));
            return None;
        }
        if now.saturating_sub(since) <= FROZEN {
            return None;
        }
        tracing::warn!(
            "stuck: no progress for {} s at {at:?}",
            now.saturating_sub(since) / 1000
        );
        self.fired_at = Some(now);
        self.moved = None;
        Some((settings.frozen, true, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{BeaconCommand, Message, ShipInitializationCommand};

    fn world() -> World {
        with_hero(ShipInitializationCommand {
            mapId: 5,
            x: 1000,
            y: 1000,
            speed: 300,
            ..Default::default()
        })
    }

    fn beacon(world: &mut World, x: i32, now: Ms) {
        world.apply(
            &Message::BeaconCommand(BeaconCommand {
                positionX: x,
                positionY: 1000,
                positionAheadX: x,
                positionAheadY: 1000,
                ..Default::default()
            }),
            now,
        );
    }

    #[test]
    fn a_ship_going_nowhere_for_five_minutes_is_joined_again() {
        let mut world = world();
        let profile = Profile::default();
        let mut stuck = StuckDetector::default();
        let orders = Orders::default();
        beacon(&mut world, 1000, 0);
        assert_eq!(
            stuck.tick(&world, &profile, &orders, &mut GateExit::default(), 0),
            None
        );
        // Somewhere to go, never getting there.
        for second in 31..=332 {
            beacon(&mut world, 1000, second * 1000);
            world.hero.as_mut().unwrap().motion.to = (9000, 1000);
            let got = stuck.tick(
                &world,
                &profile,
                &orders,
                &mut GateExit::default(),
                second * 1000,
            );
            if second < 332 {
                assert_eq!(got, None, "at {second} s");
            } else {
                assert_eq!(got, Some(Recovery::Reconnect));
            }
        }
    }

    /// Seen against OpenOrbit (and so in live recordings): the server sends no beacon while
    /// nothing changes near the ship, and one roaming open space for 5 min was joined again.
    #[test]
    fn a_ship_roaming_with_the_server_quiet_isnt_stuck() {
        let mut world = world();
        let profile = Profile::default();
        let mut stuck = StuckDetector::default();
        let orders = Orders::default();
        beacon(&mut world, 1000, 0);
        stuck.tick(&world, &profile, &orders, &mut GateExit::default(), 0);
        for second in 31..=700 {
            // Back and forth between two places far from the last beacon.
            if second % 20 == 0 {
                let x = if second % 40 == 0 { 5000 } else { 9000 };
                world.move_hero(x, 1000, second * 1000);
            }
            let got = stuck.tick(
                &world,
                &profile,
                &orders,
                &mut GateExit::default(),
                second * 1000,
            );
            assert_eq!(got, None, "at {second} s");
        }
    }

    /// Ticks with `orders` every 5 s from `from` until a recovery's given.
    fn until_recovery(stuck: &mut StuckDetector, orders: &Orders, from: Ms) -> (Recovery, Ms) {
        let (world, profile) = (world(), Profile::default());
        (0..100)
            .map(|i| from + i * 5000)
            .find_map(|now| {
                let got = stuck.tick(&world, &profile, orders, &mut GateExit::default(), now);
                got.map(|r| (r, now))
            })
            .expect("a recovery")
    }

    #[test]
    fn config_changes_ignored_six_times_reconnect_then_relog() {
        let mut stuck = StuckDetector::default();
        let orders = Orders {
            config: Some(2),
            ..Orders::default()
        };
        // Set to relog: a reconnect first, the relog when they're ignored again within 3 min.
        let (got, at) = until_recovery(&mut stuck, &orders, 5000);
        assert_eq!((got, at), (Recovery::Reconnect, 30_000));
        let (got, at) = until_recovery(&mut stuck, &orders, at + 5000);
        assert_eq!((got, at), (Recovery::Relog, 150_000));
        // Long after: a reconnect again.
        let (got, _) = until_recovery(&mut stuck, &orders, at + 400_000);
        assert_eq!(got, Recovery::Reconnect);
    }

    #[test]
    fn in_a_galaxy_gate_the_run_is_asked_to_leave_first() {
        // Config changes ignored in a gate: held until out of it.
        let mut world = world();
        world.map_id = Some(51);
        let profile = Profile::default();
        let mut stuck = StuckDetector::default();
        let mut exit = GateExit::default();
        let orders = Orders {
            config: Some(2),
            ..Orders::default()
        };
        for i in 1..=8 {
            assert_eq!(
                stuck.tick(&world, &profile, &orders, &mut exit, i * 5000),
                None
            );
        }
        assert_eq!(exit.owners(), ["Stuck Detector"]);
        world.map_id = Some(1);
        let got = stuck.tick(&world, &profile, &orders, &mut exit, 45_000);
        assert_eq!(got, Some(Recovery::Reconnect));
        assert!(!exit.wants_exit());
        // A frozen ship in a gate waits 30 s at most.
        let mut world = super::tests::world();
        world.map_id = Some(51);
        let mut stuck = StuckDetector::default();
        let orders = Orders::default();
        beacon(&mut world, 1000, 0);
        stuck.tick(&world, &profile, &orders, &mut exit, 0);
        let mut fired = None;
        for second in 31..=370 {
            beacon(&mut world, 1000, second * 1000);
            world.hero.as_mut().unwrap().motion.to = (9000, 1000);
            if stuck
                .tick(&world, &profile, &orders, &mut exit, second * 1000)
                .is_some()
            {
                fired = Some(second);
                break;
            }
        }
        assert_eq!(fired, Some(362));
        assert!(!exit.wants_exit());
    }

    /// The server holds the ship and says so (a beacon standing still) while the bot keeps
    /// asking to go: still stuck, watched from the first beacon on.
    #[test]
    fn a_ship_the_server_holds_still_is_joined_again() {
        let mut world = world();
        let profile = Profile::default();
        let mut stuck = StuckDetector::default();
        let orders = Orders {
            move_to: Some((9000, 1000)),
            ..Orders::default()
        };
        beacon(&mut world, 1000, 0);
        stuck.tick(&world, &profile, &orders, &mut GateExit::default(), 0);
        let mut fired = None;
        for second in 31..=400 {
            beacon(&mut world, 1000, second * 1000);
            let got = stuck.tick(
                &world,
                &profile,
                &orders,
                &mut GateExit::default(),
                second * 1000,
            );
            if got.is_some() {
                fired = Some(second);
                break;
            }
        }
        assert_eq!(fired, Some(332));
    }
}
