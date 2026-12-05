//! The game event log, always on: the rewards the server's log
//! tells of, gathered while they come close together; the hero's new target; its destruction.
//!
//! Pure, like the stats: each message is read against the world as it was before it.

use orbiter_protocol::Message;

use super::fmt::item_name;
use super::fmt::thousands;
use super::stats::{event_reward, event_reward_line};
use super::world::{Ms, World, cause_name, tally};

/// Rewards this close together make one line.
const BURST: Ms = 250;

#[derive(Default)]
pub struct EventLog {
    /// Rewards not written yet, by label in the order they came, and when the last came.
    pending: Vec<(String, i64)>,
    last: Ms,
}

impl EventLog {
    /// The lines `message` makes, `world` as it was before it.
    pub fn apply(&mut self, world: &World, message: &Message, now: Ms) -> Vec<String> {
        let mut lines = Vec::new();
        match message {
            Message::LegacyModule(legacy) => {
                if let Some((label, amount)) = item_received(&legacy.message) {
                    if now > self.last + BURST {
                        lines.extend(self.flush());
                    }
                    tally(&mut self.pending, &label, amount);
                    self.last = now;
                }
            }
            // The hero locks another ship.
            Message::ShipSelectionCommand(selected) if world.selected != Some(selected.userId) => {
                lines.extend(self.flush());
                let name = (world.ships.get(&selected.userId))
                    .map(|s| s.name.trim())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("npc");
                lines.push(format!("Target -> {name}"));
            }
            // The kill screen, once a death.
            Message::KillScreenPostCommand(kill)
                if world.death.as_ref().is_none_or(|d| d.options.is_empty()) =>
            {
                lines.extend(self.flush());
                let killer = match kill.killerName.trim() {
                    "" => "(unknown)",
                    name => name,
                };
                let cause = cause_name(kill);
                lines.push(format!("Hero destroyed by {killer} (cause {cause})"));
            }
            // An event's ranking reward.
            Message::EventRewardConfirmationCommand(confirmed) => {
                lines.extend(self.flush());
                lines.push(event_reward_line(&event_reward(confirmed, 0)));
            }
            _ => {}
        }
        lines
    }

    /// The rewards gathered, once none came for a while.
    pub fn tick(&mut self, now: Ms) -> Option<String> {
        (now > self.last + BURST).then(|| self.flush()).flatten()
    }

    /// `Reward: +1,000 Credits, +25 MCB-50`.
    fn flush(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        let rewards: Vec<String> = (self.pending.drain(..))
            .map(|(label, amount)| {
                let sign = if amount < 0 { "" } else { "+" };
                format!("{sign}{} {label}", thousands(amount))
            })
            .collect();
        Some(format!("Reward: {}", rewards.join(", ")))
    }
}

/// What the server's log says the hero received, and how many (`LegacyModule`):
/// `0|LM|ST|CRE|<change>|<total>`, `0|LM|ST|BAT|<item>|<amount>` and the like.
pub(super) fn item_received(message: &str) -> Option<(String, i64)> {
    let parts: Vec<&str> = message.split('|').collect();
    let [_, "LM", "ST", kind, rest @ ..] = parts.as_slice() else {
        return None;
    };
    let number = |i: usize| rest.get(i).and_then(|n| n.parse::<i64>().ok());
    let item = |i: usize| rest.get(i).map(|id| item_name(id));
    Some(match *kind {
        "CRE" => ("Credits".into(), number(0)?),
        "URI" => ("Uridium".into(), number(0)?),
        "HON" => ("Honor".into(), number(0)?),
        "EP" => ("Experience".into(), number(0)?),
        "XEN" => ("Xenomit".into(), number(0)?),
        // Ammo, rockets and the like: one unless it says.
        "BAT" | "ROK" | "RL" | "AMI" => (item(0)?, if rest.len() >= 2 { number(1)? } else { 1 }),
        "LOT" => (item(0)?, number(1)?),
        "FW" => (item(0)?, 1),
        "PFL" => ("Pet Fuel".into(), number(0)?),
        "LOG" => ("Logfile".into(), number(0)?),
        "JV" => ("Jump Voucher".into(), 1),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::spawn;
    use orbiter_protocol::*;

    fn legacy(text: &str) -> Message {
        Message::LegacyModule(LegacyModule {
            message: text.into(),
        })
    }

    #[test]
    fn rewards_close_together_make_one_line() {
        let (mut log, world) = (EventLog::default(), World::default());
        assert!(
            log.apply(&world, &legacy("0|LM|ST|CRE|1200|431459"), 1000)
                .is_empty()
        );
        let line = "0|LM|ST|BAT|ammunition_laser_mcb-50|25";
        assert!(log.apply(&world, &legacy(line), 1100).is_empty());
        assert!(log.apply(&world, &legacy(line), 1200).is_empty());
        assert!(log.apply(&world, &legacy("0|LM|ST|JV|x"), 1300).is_empty());
        // Not a reward: nothing.
        assert!(log.apply(&world, &legacy("0|LM|ST|BAH"), 1400).is_empty());
        assert_eq!(log.tick(1500), None);
        assert_eq!(
            log.tick(1600).as_deref(),
            Some("Reward: +1,200 Credits, +50 MCB-50, +1 Jump Voucher")
        );
        assert_eq!(log.tick(5000), None);
        // A reward after a pause writes what came before.
        log.apply(&world, &legacy("0|LM|ST|URI|-500|0"), 6000);
        assert_eq!(
            log.apply(&world, &legacy("0|LM|ST|EP|10|0"), 7000),
            ["Reward: -500 Uridium"]
        );
    }

    #[test]
    fn a_new_target_and_a_death_are_told() {
        let (mut log, mut world) = (EventLog::default(), World::default());
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 5,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                ..Default::default()
            },
        );
        let select = |id| {
            Message::ShipSelectionCommand(ShipSelectionCommand {
                userId: id,
                ..Default::default()
            })
        };
        assert_eq!(
            log.apply(&world, &select(5), 0),
            ["Target -> -=[ Streuner ]=-"]
        );
        world.apply(&select(5), 0);
        // The same one again: nothing.
        assert!(log.apply(&world, &select(5), 10).is_empty());
        assert_eq!(log.apply(&world, &select(9), 20), ["Target -> npc"]);
        let kill = Message::KillScreenPostCommand(KillScreenPostCommand {
            killerName: "Saimon".into(),
            ..Default::default()
        });
        assert_eq!(
            log.apply(&world, &kill, 30),
            ["Hero destroyed by Saimon (cause MISC)"]
        );
    }
}
