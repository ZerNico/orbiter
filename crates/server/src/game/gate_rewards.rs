//! What each gate run gave this session (the galaxy gates, Trinity, Voyagers, Fiesta and the
//! Eternal Blacklight). A run opens when
//! the hero lands on a gate's map, takes the rewards the log tells of while it's there (and
//! for a while after it leaves, for those the exit brings), and is completed by the log's
//! `log_msg_gg_completed_*`.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::world::{Unix, push_capped, tally};

/// Runs kept.
const MAX_RUNS: usize = 200;
/// A run left takes rewards this long still.
const AFTER_EXIT: Unix = 15_000;

/// A gate's title and the part of it a map is (`Gate.ofMap`, `Gate.partOf`).
pub fn gate_of(map: u32) -> Option<(&'static str, Option<&'static str>)> {
    Some(match map {
        499..=503 => ("Trinity", Some("Hellfire")),
        504..=508 => ("Trinity", Some("Genome")),
        509 => ("Voyagers", None),
        51 | 520 | 521 => ("ABG", Some("Alpha")),
        52 | 522 | 523 => ("ABG", Some("Beta")),
        53 | 524 | 525 => ("ABG", Some("Gamma")),
        494 => ("Fiesta Gate", Some("Tranquil")),
        495 => ("Fiesta Gate", Some("Standard")),
        496 => ("Fiesta Gate", Some("Fierce")),
        497 => ("Fiesta Gate", Some("Savage")),
        498 => ("Fiesta Gate", Some("Mythic")),
        460..=465 => ("EBG", None),
        55 => ("Delta", None),
        70 => ("Epsilon", None),
        71..=73 => ("Zeta", None),
        74 => ("Kappa", None),
        75 => ("Lambda", None),
        76 => ("Kronos", None),
        203 => ("Hades", None),
        300..=304 => ("Kuiper", None),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub gate: String,
    pub part: Option<String>,
    pub started: Unix,
    /// When the hero left its maps.
    pub ended: Option<Unix>,
    pub completed: bool,
    /// What it gave, by name, in the order it came.
    pub rewards: Vec<(String, i64)>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateRewards {
    /// Oldest first; the last is the one going on, if `open`.
    pub runs: VecDeque<Run>,
    /// Not saved: a run doesn't go on over a restart.
    #[serde(skip)]
    open: bool,
}

impl GateRewards {
    /// The run that takes rewards now: open, or left less than [`AFTER_EXIT`] ago.
    fn current(&mut self, now: Unix) -> Option<&mut Run> {
        if !self.open {
            return None;
        }
        let run = self.runs.back_mut()?;
        if run.ended.is_some_and(|ended| now - ended > AFTER_EXIT) {
            self.open = false;
            return None;
        }
        Some(run)
    }

    /// The hero landed on `map`.
    pub fn map_loaded(&mut self, map: u32, now: Unix) {
        let current = (self.current(now)).map(|r| (r.gate.clone(), r.part.clone(), r.completed));
        let Some((gate, part)) = gate_of(map) else {
            // Out of the gate: the run ends, and takes what the exit brings a while still.
            if current.is_some()
                && let Some(run) = self.runs.back_mut()
                && run.ended.is_none()
            {
                run.ended = Some(now);
            }
            return;
        };
        // Back in (a revive, a reconnect) on the same part: the same run.
        if current == Some((gate.to_owned(), part.map(Into::into), false)) {
            if let Some(run) = self.runs.back_mut() {
                run.ended = None;
            }
            return;
        }
        if current.is_some()
            && let Some(run) = self.runs.back_mut()
        {
            run.ended.get_or_insert(now);
        }
        let run = Run {
            gate: gate.into(),
            part: part.map(Into::into),
            started: now,
            ended: None,
            completed: false,
            rewards: Vec::new(),
        };
        push_capped(&mut self.runs, run, MAX_RUNS);
        self.open = true;
    }

    /// The log says the hero received `amount` of `name`.
    pub fn received(&mut self, name: &str, amount: i64, now: Unix) {
        let Some(run) = self.current(now) else { return };
        tally(&mut run.rewards, name, amount);
    }

    /// The log says a gate was completed.
    pub fn completed(&mut self, now: Unix) {
        if let Some(run) = self.current(now) {
            run.completed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_takes_what_comes_until_shortly_after_it_is_left() {
        let mut log = GateRewards::default();
        // Not in a gate: nothing.
        log.received("Credits", 5, 0);
        log.map_loaded(1, 0);
        log.map_loaded(51, 1000);
        log.received("Uridium", 100, 2000);
        log.received("Uridium", 50, 3000);
        log.received("LCB-10", 1000, 3000);
        // A revive on the same map: the same run.
        log.map_loaded(51, 4000);
        log.completed(5000);
        log.map_loaded(1, 6000);
        log.received("Credits", 10_000, 8000);
        log.received("Credits", 1, 6000 + AFTER_EXIT + 1);
        assert_eq!(log.runs.len(), 1);
        let run = &log.runs[0];
        assert_eq!(
            (
                run.gate.as_str(),
                run.part.as_deref(),
                run.started,
                run.ended,
                run.completed
            ),
            ("ABG", Some("Alpha"), 1000, Some(6000), true)
        );
        assert_eq!(
            run.rewards,
            [
                ("Uridium".into(), 150),
                ("LCB-10".into(), 1000),
                ("Credits".into(), 10_000)
            ]
        );
    }

    #[test]
    fn fiesta_and_the_eternal_blacklight_are_gates_too() {
        let mut log = GateRewards::default();
        log.map_loaded(496, 0);
        log.received("Uridium", 500, 100);
        log.map_loaded(1, 200);
        // On from one of its maps to another: the same run.
        log.map_loaded(460, 300);
        log.map_loaded(463, 400);
        log.received("Uridium", 20, 500);
        let runs: Vec<_> = (log.runs.iter())
            .map(|r| (r.gate.as_str(), r.part.as_deref(), r.rewards.clone()))
            .collect();
        assert_eq!(
            runs,
            [
                ("Fiesta Gate", Some("Fierce"), vec![("Uridium".into(), 500)]),
                ("EBG", None, vec![("Uridium".into(), 20)]),
            ]
        );
    }

    #[test]
    fn the_next_part_or_a_completed_gate_is_a_new_run() {
        let mut log = GateRewards::default();
        log.map_loaded(51, 0);
        log.map_loaded(52, 100);
        log.completed(200);
        log.map_loaded(52, 300);
        log.map_loaded(503, 400);
        log.map_loaded(504, 500);
        log.map_loaded(496, 600);
        let runs: Vec<_> = (log.runs.iter())
            .map(|r| (r.gate.as_str(), r.part.as_deref(), r.ended, r.completed))
            .collect();
        assert_eq!(
            runs,
            [
                ("ABG", Some("Alpha"), Some(100), false),
                ("ABG", Some("Beta"), Some(300), true),
                ("ABG", Some("Beta"), Some(400), false),
                ("Trinity", Some("Hellfire"), Some(500), false),
                ("Trinity", Some("Genome"), Some(600), false),
                ("Fiesta Gate", Some("Fierce"), None, false),
            ]
        );
    }
}
