//! What the CPU gates (Quarantine, Eternal Blacklight) do out of their CPUs: at most "Minimum CPUs
//! to enter" for "Confirm out-of-CPUs after", the item bar loaded, "When CPUs run low" decides:
//! stop, pause (for the module's pause after a run), another profile or module (the gate marked out
//! meanwhile), or the working map farmed until there are CPUs.

use super::KillCollect;
use super::gate::Floor;
use crate::api::{GateSource, LowCpu, NoAttemptsAction, Profile};
use crate::game::bot::{FleetAsk, Module, Orders};
use crate::game::gates::{self, Fallback};
use crate::game::world::{Ms, World, secs};

/// "Switch module" lasts this long before it's looked at again (a guess: the config has no
/// recheck).
const SWITCH_RECHECK: i64 = 3_600_000;

/// Out of CPUs: since when, and what's been done about it.
pub struct LowCpuFallback {
    /// Since when the CPUs read low, and the item bar's size then.
    low_since: Option<(Ms, usize)>,
    /// What's been asked of the fleet (stop, profile, module), or farming.
    acted: bool,
    pub farming: bool,
    farm: KillCollect,
}

/// What it says, and how long the module pauses for it.
pub struct Step {
    pub status: String,
    pub pause: Option<Ms>,
}

impl LowCpuFallback {
    pub fn new(seed: u64) -> Self {
        Self {
            low_since: None,
            acted: false,
            farming: false,
            farm: KillCollect::new(seed.rotate_left(11)),
        }
    }

    /// Out of CPUs a while: at most the minimum, the item bar loaded and the same size, for the
    /// confirm time. CPUs again: whatever was done for them is over.
    pub fn low(&mut self, world: &World, cpus: i64, low: &LowCpu, now: Ms) -> bool {
        let size = world.menu.len();
        let low = if cpus > i64::from(low.min_cpu_to_enter) || size == 0 {
            self.low_since = None;
            false
        } else {
            match self.low_since {
                Some((since, was)) if was == size => {
                    now.saturating_sub(since) >= secs(low.confirm_s)
                }
                _ => {
                    self.low_since = Some((now, size));
                    false
                }
            }
        };
        if !low {
            (self.acted, self.farming) = (false, false);
        }
        low
    }

    /// "When CPUs run low", for the gate `key` with its pause after a run; none once it's been
    /// asked of the fleet.
    pub fn act(
        &mut self,
        world: &World,
        profile: &Profile,
        (low, pause_s, key): (&LowCpu, u32, &'static str),
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Option<Step> {
        let say = |status: String| {
            Some(Step {
                status,
                pause: None,
            })
        };
        let stop = |why: Option<String>| {
            let why = why.map_or(String::new(), |w| format!("{w}, "));
            format!("out of CPUs, {why}stopped")
        };
        if low.fallback.action == NoAttemptsAction::FarmWorkingMap && (self.farming || !self.acted)
        {
            self.farming = true;
            self.farm.tick(world, profile, now, orders);
            return say("out of CPUs, farming the working map".into());
        }
        // Another action chosen meanwhile, or this one's been taken.
        self.farming = false;
        if self.acted {
            return None;
        }
        let ask = &mut orders.ask;
        let (fallback, status) = match low.fallback.action {
            NoAttemptsAction::Pause if pause_s > 0 => {
                return Some(Step {
                    status: "out of CPUs, paused".into(),
                    pause: Some(secs(pause_s)),
                });
            }
            NoAttemptsAction::Pause | NoAttemptsAction::FarmWorkingMap => {
                return say("out of CPUs".into());
            }
            NoAttemptsAction::StopBot => (Fallback::Stopped, stop(None)),
            NoAttemptsAction::SwitchProfile => {
                let p = (low.fallback.profile.clone()).filter(|p| !p.trim().is_empty());
                match p {
                    Some(p) if floor.profiles.contains(&p) => {
                        let status = format!("out of CPUs, switched profile to {p}");
                        (Fallback::Profile(p), status)
                    }
                    Some(p) => {
                        let why = format!("fallback profile '{p}' not found");
                        (Fallback::Stopped, stop(Some(why)))
                    }
                    None => (Fallback::Stopped, stop(Some("no fallback profile".into()))),
                }
            }
            NoAttemptsAction::SwitchModule => {
                match low.fallback.module.filter(|&m| m != profile.module) {
                    Some(module) => {
                        // Marked out a while, so the module's let go then and CPUs looked at.
                        let until = floor.wall + SWITCH_RECHECK;
                        let source = GateSource::NoAttempts;
                        let mark = gates::unavailable_until(key, until, source, floor.wall);
                        ask.push(FleetAsk::Gate(mark));
                        let status = format!("out of CPUs, switched module to {}", module.name());
                        (Fallback::Module(module), status)
                    }
                    None => (Fallback::Stopped, stop(Some("no fallback module".into()))),
                }
            }
        };
        gates::ask(&fallback, &status, key, profile.module, ask);
        self.acted = true;
        say(status)
    }
}
