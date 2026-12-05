//! Gate Dispatch: galaxy gates dispatched with GGEU, the
//! enabled ones by priority, one a second; finished ones collected. The gate list is asked for
//! until it comes, 10 s after each send or collect, and hourly while a gate runs.

use std::collections::BTreeSet;

use orbiter_protocol::{
    DispatchGateModuleStatusType as Status, DispatchMessageCommandMessageType as Msg,
};

use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::items::GGEU;
use crate::game::said::Said;
use crate::game::world::{Ms, World};

/// Between two actions.
const GAP: Ms = 1000;
/// The list asked again this long after a send or collect…
const LIST_AFTER: Ms = 10_000;
/// …and when this old with a gate running.
const LIST_STALE: Ms = 3_600_000;
/// Until a list ever came: asked after 2 s, then twice as long each time, up to a minute.
const RETRY_FIRST: Ms = 2000;
const RETRY_MAX: Ms = 60_000;
/// After the server's refusal: no GGEU, a gate missing or incomplete, a send failed.
const NO_RESOURCE_WAIT: Ms = 300_000;
const NO_GATE_WAIT: Ms = 120_000;
const SEND_FAILED_WAIT: Ms = 60_000;

/// The gates by their dispatch gate id (not the galaxy gate builder's): the settings' key and
/// name.
pub const GATES: [(i16, &str, &str); 10] = [
    (1, "dispatch_gate_g01", "Alpha"),
    (2, "dispatch_gate_g02", "Beta"),
    (3, "dispatch_gate_g03", "Gamma"),
    (5, "dispatch_gate_g04", "Delta"),
    (8, "dispatch_gate_g05", "Epsilon"),
    (10, "dispatch_gate_g06", "Kappa"),
    (12, "dispatch_gate_g07", "Kronos"),
    (11, "dispatch_gate_g08", "Lambda"),
    (9, "dispatch_gate_g09", "Zeta"),
    (19, "dispatch_gate_g10", "Hades"),
];

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum GateOrder {
    List,
    Send(i16),
    Collect(i16),
}

#[derive(Default)]
pub struct GateDispatch {
    seen_list: Option<Ms>,
    seen_message: u32,
    list_due: Option<Ms>,
    retry: Ms,
    asked_at: Ms,
    next_action: Ms,
    /// Gates sent or collected since the last list.
    awaiting: BTreeSet<i16>,
    said: Said,
}

impl GateDispatch {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.behaviours.gate_dispatch;
        if !settings.enabled {
            return;
        }
        if world.dispatch.gates_at != self.seen_list {
            self.seen_list = world.dispatch.gates_at;
            (self.list_due, self.retry) = (None, 0);
            self.awaiting.clear();
        }
        if let Some((seq, kind)) = world.dispatch.message
            && seq != self.seen_message
        {
            self.seen_message = seq;
            let backoff = match kind {
                Msg::DISPATCH_SUCCESS_SEND_GATE => {
                    if !self.awaiting.is_empty() {
                        self.list_due.get_or_insert(now + LIST_AFTER);
                    }
                    None
                }
                Msg::DISPATCH_ERROR_NO_RESOURCE => Some(NO_RESOURCE_WAIT),
                Msg::DISPATCH_ERROR_NO_GATE | Msg::DISPATCH_ERROR_INCOMPLETE_GATE => {
                    Some(NO_GATE_WAIT)
                }
                Msg::DISPATCH_ERROR_SEND_GATE => Some(SEND_FAILED_WAIT),
                _ => None,
            };
            if let Some(backoff) = backoff {
                self.next_action = self.next_action.max(now + backoff);
                self.say(profile, format!("{kind:?}: waiting {} s", backoff / 1000));
            }
        }
        if now < self.next_action {
            return;
        }
        let running = (world.dispatch.gates.iter()).any(|&(_, s, _)| s == Status::IN_PROGRESS);
        let stale = self
            .seen_list
            .is_some_and(|at| running && now > at + LIST_STALE && now > self.asked_at + LIST_STALE);
        let due = self.list_due.is_some_and(|at| now >= at);
        let Some(list_at) = self.seen_list.filter(|_| !due && !stale) else {
            if self.seen_list.is_none() {
                self.say(profile, "waiting for the gate list".into());
                if self.retry != 0 && now < self.asked_at + self.retry {
                    return;
                }
                self.retry = if self.retry == 0 {
                    RETRY_FIRST
                } else {
                    (self.retry * 2).min(RETRY_MAX)
                };
            }
            self.list_due = None;
            self.asked_at = now;
            orders.gate_dispatch.push(GateOrder::List);
            self.next_action = now + GAP;
            return;
        };
        let elapsed = (now.saturating_sub(list_at) / 1000) as i64;
        let gates = || (world.dispatch.gates.iter()).filter(|(id, ..)| !self.awaiting.contains(id));
        let done = gates()
            .find(|&&(_, s, left)| s == Status::IN_PROGRESS && left - elapsed <= 0)
            .or_else(|| gates().find(|&&(_, s, _)| s == Status::READY_TO_COLLECT));
        if let Some(&(id, ..)) = done {
            orders.gate_dispatch.push(GateOrder::Collect(id));
            self.awaiting.insert(id);
            self.list_due.get_or_insert(now + LIST_AFTER);
            self.next_action = now + GAP;
            self.say(profile, format!("collecting {}", name(id)));
            return;
        }
        let ggeu = world.amount(GGEU);
        if ggeu <= 0 {
            self.say(profile, "no GGEU".into());
            return;
        }
        let entry = |id: i16| {
            let (_, key, _) = gate(id)?;
            settings.gates.get(*key).filter(|e| e.enabled)
        };
        let best = gates()
            .filter(|&&(id, s, _)| s == Status::AVAILABLE && entry(id).is_some())
            .min_by_key(|&&(id, ..)| entry(id).map_or(i32::MAX, |e| e.priority));
        let Some(&(id, ..)) = best else {
            self.say(profile, "no enabled gates available".into());
            return;
        };
        orders.gate_dispatch.push(GateOrder::Send(id));
        self.awaiting.insert(id);
        self.next_action = now + GAP;
        self.say(
            profile,
            format!("dispatching {} (GGEU: {})", name(id), ggeu - 1),
        );
    }

    /// Logs what it does, when that changed and Log status is on.
    fn say(&mut self, profile: &Profile, status: String) {
        let log = profile.behaviours.gate_dispatch.log_status;
        self.said.say_if(log, "gate dispatch", &status);
    }
}

/// A gate in [`GATES`] by its dispatch gate id.
fn gate(id: i16) -> Option<&'static (i16, &'static str, &'static str)> {
    GATES.iter().find(|(g, ..)| *g == id)
}

fn name(id: i16) -> &'static str {
    gate(id).map_or("a gate", |(_, _, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GateDispatchEntry;

    #[test]
    fn asks_for_the_list_then_collects_and_sends_the_enabled_gates() {
        let mut profile = Profile::default();
        let g = &mut profile.behaviours.gate_dispatch;
        g.enabled = true;
        for (key, priority) in [("dispatch_gate_g02", 1), ("dispatch_gate_g05", 0)] {
            let entry = GateDispatchEntry {
                enabled: true,
                priority,
            };
            g.gates.insert(key.into(), entry);
        }
        let mut world = World::default();
        world.inventory.insert(
            1,
            crate::game::world::Item {
                loot: GGEU.into(),
                amount: 2,
                ..Default::default()
            },
        );
        let mut dispatch = GateDispatch::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            dispatch.tick(world, &profile, now, &mut orders);
            orders.gate_dispatch
        };
        assert_eq!(tick(&world, 0), vec![GateOrder::List]);
        assert_eq!(tick(&world, 1500), vec![]);
        assert_eq!(tick(&world, 2000), vec![GateOrder::List]);
        // Alpha done, Beta and Epsilon free: Alpha collected, then Epsilon (priority 0) sent.
        world.dispatch.gates = vec![
            (1, Status::READY_TO_COLLECT, 0),
            (2, Status::AVAILABLE, 0),
            (8, Status::AVAILABLE, 0),
        ];
        world.dispatch.gates_at = Some(2500);
        assert_eq!(tick(&world, 3000), vec![GateOrder::Collect(1)]);
        assert_eq!(tick(&world, 4000), vec![GateOrder::Send(8)]);
        assert_eq!(tick(&world, 5000), vec![GateOrder::Send(2)]);
        // The list again 10 s after the collect.
        assert_eq!(tick(&world, 6000), vec![]);
        assert_eq!(tick(&world, 13_000), vec![GateOrder::List]);
    }
}
