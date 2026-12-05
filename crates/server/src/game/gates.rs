//! When each of an account's gates is
//! out (done for the day, no attempts left, its portal missing), kept across restarts by the
//! fleet in `gate_availability.json`; and what a gate module does about it. Times are the wall
//! clock's (Unix ms), not the bot's, as they outlive a connection.
//!
//! The bot never changes the store itself: a module or Auto Rotation sends a [`GateMark`] (as a
//! `FleetAsk::Gate`), the fleet keeps it, and the next tick reads it back.

use crate::api::{GateAvailability, GateOut, GateSource};
use crate::api::{ModuleKind, NoAttempts, NoAttemptsAction};
use crate::game::bot::FleetAsk;
use crate::game::world::DAY;

impl GateSource {
    /// What the rotation's status adds to "open HH:MM".
    pub fn note(self) -> &'static str {
        match self {
            Self::Completed => "run finished",
            Self::DailyDone => "done today",
            Self::NoAttempts => "recheck",
            Self::ServerCooldown => "server cooldown",
        }
    }
}

/// A change to an account's gates: `gate` out until then, or (none) open again.
#[derive(Clone, Debug, PartialEq)]
pub struct GateMark {
    pub gate: &'static str,
    pub out: Option<GateOut>,
}

impl GateAvailability {
    /// When `gate` opens; 0: it's open.
    pub fn available_at(&self, gate: &str, now: i64) -> i64 {
        self.out(gate, now).map_or(0, |o| o.until)
    }

    /// Why it's out, while it is.
    pub fn out(&self, gate: &str, now: i64) -> Option<GateOut> {
        self.gates.get(gate).filter(|o| o.until > now).copied()
    }

    pub fn is_known_unavailable(&self, gate: &str, now: i64) -> bool {
        self.out(gate, now).is_some()
    }

    /// Drops what's over by `now`.
    pub fn prune(&mut self, now: i64) {
        self.gates.retain(|_, o| o.until > now);
    }

    /// Keeps `mark`, dropping what's over by `now`; whether anything changed.
    pub fn apply(&mut self, mark: &GateMark, now: i64) -> bool {
        let before = self.gates.clone();
        self.prune(now);
        match mark.out {
            Some(out) => self.gates.insert(mark.gate.to_owned(), out),
            None => self.gates.remove(mark.gate),
        };
        self.gates != before
    }

    /// The next daily reset after `now`: its hour on the chosen clock, the
    /// next day if that's past. `local_offset`: this PC's clock ahead of UTC, in seconds;
    /// `server_hours`: the server's ahead of this one.
    pub fn next_daily_reset(&self, now: i64, local_offset: i32, server_hours: i32) -> i64 {
        let offset = i64::from(local_offset)
            + if self.daily_reset.server {
                i64::from(server_hours) * 3600
            } else {
                0
            };
        let offset = offset * 1000;
        let hour = i64::from(self.daily_reset.hour.min(23));
        // Midnight there, as UTC ms; then the hour.
        let midnight = (now + offset).div_euclid(DAY) * DAY - offset;
        let at = midnight + hour * 3600 * 1000;
        if at > now { at } else { at + DAY }
    }
}

/// `gate` out until `until`.
pub fn unavailable_until(gate: &'static str, until: i64, source: GateSource, now: i64) -> GateMark {
    GateMark {
        gate,
        out: Some(GateOut {
            until,
            source,
            at: now,
        }),
    }
}

/// `gate` done until the daily reset.
pub fn done_for_today(gate: &'static str, next_reset: i64, now: i64) -> GateMark {
    unavailable_until(gate, next_reset, GateSource::DailyDone, now)
}

/// `gate` open again (`clear`).
pub fn clear(gate: &'static str) -> GateMark {
    GateMark { gate, out: None }
}

/// `gate` is out: none left today means done until the daily reset;
/// otherwise (no portal, the event off) looked at again after the recheck.
pub fn record_unavailable(
    gate: &'static str,
    config: &NoAttempts,
    today: bool,
    next_reset: i64,
    now: i64,
) -> GateMark {
    if today {
        done_for_today(gate, next_reset, now)
    } else {
        let recheck = i64::from(config.recheck_s.max(60)) * 1000;
        unavailable_until(gate, now + recheck, GateSource::NoAttempts, now)
    }
}

/// A gate's "Switch module": `module` runs instead of `gave_up`, the gate's, while that is the
/// module configured and `gate` is out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instead {
    pub module: ModuleKind,
    pub gave_up: ModuleKind,
    pub gate: &'static str,
}

impl Instead {
    /// Still in effect, `configured` running otherwise.
    pub fn live(&self, configured: ModuleKind, gates: &GateAvailability, now: i64) -> bool {
        configured == self.gave_up && gates.is_known_unavailable(self.gate, now)
    }
}

/// What a gate module does when its gate is out.
#[derive(Clone, Debug, PartialEq)]
pub enum Fallback {
    /// Auto Rotation's plan has a rule for the gate: nothing; the rotation moves on.
    Routed,
    /// The bot stopped.
    Stopped,
    /// The module waits until then.
    Paused(i64),
    /// This profile for now (as the Event Config Changer's).
    Profile(String),
    /// This module instead of the profile's, until the module configured changes or the gate
    /// opens.
    Module(ModuleKind),
    /// The working map farmed while the gate's out.
    Farming,
}

/// What `fallback` asks of the fleet for the gate `gate`, saying `status`: a stop, another
/// profile, or another module instead of `gave_up`; nothing for the rest, which the module does
/// itself.
pub fn ask(
    fallback: &Fallback,
    status: &str,
    gate: &'static str,
    gave_up: ModuleKind,
    asks: &mut Vec<FleetAsk>,
) {
    match fallback {
        Fallback::Stopped => asks.push(FleetAsk::Pause(status.to_owned())),
        Fallback::Profile(p) => asks.push(FleetAsk::Profile(p.clone())),
        &Fallback::Module(module) => asks.push(FleetAsk::Module(Instead {
            module,
            gave_up,
            gate,
        })),
        Fallback::Routed | Fallback::Paused(_) | Fallback::Farming => {}
    }
}

/// The gate's out for `why`: what's done, and the status. `owned`:
/// a running plan has a rule for it; `available_at`: when it opens; `profiles`: the profiles
/// there are; `module`: the gate's module, which is no fallback for itself.
pub fn fallback(
    config: &NoAttempts,
    why: &str,
    module: ModuleKind,
    owned: bool,
    available_at: i64,
    profiles: &[String],
    now: i64,
) -> (Fallback, String) {
    let set = |p: &Option<String>| p.clone().filter(|p| !p.trim().is_empty());
    if owned {
        return (
            Fallback::Routed,
            format!("{why}; Auto Rotation picks what is next"),
        );
    }
    match config.fallback.action {
        NoAttemptsAction::StopBot => (Fallback::Stopped, format!("{why}; stopped")),
        NoAttemptsAction::Pause => {
            let until = (now + i64::from(config.pause_s.max(60)) * 1000).max(available_at);
            (Fallback::Paused(until), format!("{why}; paused"))
        }
        NoAttemptsAction::SwitchProfile => match set(&config.fallback.profile) {
            None => (
                Fallback::Stopped,
                format!("{why}; no fallback profile, stopped"),
            ),
            Some(p) if !profiles.contains(&p) => (
                Fallback::Stopped,
                format!("{why}; fallback profile '{p}' not found, stopped"),
            ),
            Some(p) => {
                let status = format!("{why}; switched profile to {p}");
                (Fallback::Profile(p), status)
            }
        },
        NoAttemptsAction::SwitchModule => match config.fallback.module.filter(|&m| m != module) {
            None => (
                Fallback::Stopped,
                format!("{why}; no fallback module, stopped"),
            ),
            Some(m) => (
                Fallback::Module(m),
                format!("{why}; switched module to {}", m.name()),
            ),
        },
        NoAttemptsAction::FarmWorkingMap => (
            Fallback::Farming,
            format!("{why}; farming the working map until it opens"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DailyReset;

    const H: i64 = 3600 * 1000;

    #[test]
    fn a_gate_is_out_until_its_time_and_open_after() {
        let mut gates = GateAvailability::default();
        assert_eq!(gates.available_at("vot", 0), 0);
        let mark = unavailable_until("vot", 10 * H, GateSource::Completed, 0);
        assert!(gates.apply(&mark, 0));
        assert!(!gates.apply(&mark, 0));
        assert!(gates.is_known_unavailable("vot", 9 * H));
        assert_eq!(gates.available_at("vot", 9 * H), 10 * H);
        assert!(!gates.is_known_unavailable("vot", 10 * H));
        // Another mark drops what's over.
        assert!(gates.apply(&clear("other"), 11 * H));
        assert!(gates.gates.is_empty());
        // Cleared.
        gates.apply(&mark, 0);
        gates.apply(&clear("vot"), H);
        assert_eq!(gates.available_at("vot", H), 0);
    }

    #[test]
    fn the_daily_reset_is_its_hour_on_the_clock_chosen() {
        let mut gates = GateAvailability::default();
        // 1970-01-02 10:00 UTC.
        let now = 34 * H;
        // Midnight on the server's clock, this PC on UTC: the next midnight UTC.
        assert_eq!(gates.next_daily_reset(now, 0, 0), 48 * H);
        // The server two hours ahead: its midnight is 22:00 UTC.
        assert_eq!(gates.next_daily_reset(now, 0, 2), 46 * H);
        // 11:00 on this PC (UTC+1), the server ignored: 10:00 UTC, which is now: tomorrow's.
        gates.daily_reset = DailyReset {
            hour: 11,
            server: false,
        };
        assert_eq!(gates.next_daily_reset(now, 3600, 5), 58 * H);
        assert_eq!(gates.next_daily_reset(now - 1, 3600, 5), 34 * H);
    }

    #[test]
    fn none_left_today_is_done_until_the_reset_else_a_recheck() {
        let config = NoAttempts::default();
        let mark = record_unavailable("va", &config, true, 48 * H, 34 * H);
        assert_eq!(
            mark.out.map(|o| (o.until, o.source)),
            Some((48 * H, GateSource::DailyDone))
        );
        let mark = record_unavailable("va", &config, false, 48 * H, 34 * H);
        assert_eq!(
            mark.out.map(|o| (o.until, o.source)),
            Some((35 * H, GateSource::NoAttempts))
        );
    }

    #[test]
    fn a_module_instead_lasts_while_the_gate_is_out_and_its_module_configured() {
        let instead = Instead {
            module: ModuleKind::KillCollect,
            gave_up: ModuleKind::GalaxyGate,
            gate: "vot",
        };
        let mut gates = GateAvailability::default();
        gates.apply(
            &unavailable_until("vot", 10 * H, GateSource::NoAttempts, 0),
            0,
        );
        assert!(instead.live(ModuleKind::GalaxyGate, &gates, H));
        // Another hour's or profile's module.
        assert!(!instead.live(ModuleKind::Patrol, &gates, H));
        // The gate open again.
        assert!(!instead.live(ModuleKind::GalaxyGate, &gates, 10 * H));
    }

    #[test]
    fn the_action_unless_auto_rotation_owns_the_gate() {
        let profiles = vec!["farm".to_owned()];
        let mut config = NoAttempts::default();
        let apply = |config: &NoAttempts, owned| {
            fallback(
                config,
                "No attempts",
                ModuleKind::GalaxyGate,
                owned,
                3 * H,
                &profiles,
                H,
            )
        };
        assert_eq!(
            apply(&config, true),
            (
                Fallback::Routed,
                "No attempts; Auto Rotation picks what is next".into()
            )
        );
        // Paused an hour, or until the gate opens if later.
        assert_eq!(apply(&config, false).0, Fallback::Paused(3 * H));
        config.pause_s = 4 * 3600;
        assert_eq!(apply(&config, false).0, Fallback::Paused(5 * H));
        config.fallback.action = NoAttemptsAction::SwitchProfile;
        assert_eq!(
            apply(&config, false).1,
            "No attempts; no fallback profile, stopped"
        );
        config.fallback.profile = Some("gone".into());
        assert_eq!(apply(&config, false).0, Fallback::Stopped);
        config.fallback.profile = Some("farm".into());
        assert_eq!(apply(&config, false).0, Fallback::Profile("farm".into()));
        config.fallback.action = NoAttemptsAction::SwitchModule;
        assert_eq!(apply(&config, false).0, Fallback::Stopped);
        // The gate's own module is none.
        config.fallback.module = Some(ModuleKind::GalaxyGate);
        assert_eq!(
            apply(&config, false).1,
            "No attempts; no fallback module, stopped"
        );
        config.fallback.module = Some(ModuleKind::KillCollect);
        assert_eq!(
            apply(&config, false),
            (
                Fallback::Module(ModuleKind::KillCollect),
                "No attempts; switched module to Kill & Collect".into()
            )
        );
        config.fallback.action = NoAttemptsAction::FarmWorkingMap;
        assert_eq!(apply(&config, false).0, Fallback::Farming);
        config.fallback.action = NoAttemptsAction::StopBot;
        assert_eq!(
            apply(&config, false),
            (Fallback::Stopped, "No attempts; stopped".into())
        );
    }
}
