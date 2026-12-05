//! Tasks (the Tasks page): background chores beside the module and the behaviours, each on its
//! own interval, set on the profile's `tasks`. Those that talk over the game's socket tick with
//! the behaviours, each tick, and do their work when it's due; the Clan Credit Sender also while
//! the bot is paused, stopped or destroyed.
//!
//! A folder of their own, not `behaviours/`: they are another feature kind, with their own page.

pub mod auto_buy;
pub mod auto_buy_booster;
pub mod clan_credits;
pub mod skylab;

use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::shop::Shop;
use crate::game::world::{Ms, World, due, mins};

pub use auto_buy::AutoBuy;
pub use auto_buy_booster::AutoBuyBooster;
pub use clan_credits::ClanCredits;
pub use skylab::SkylabBuilder;

/// A task's work asked again this soon while a step waits (a list, another buy) (`RETRY_MS`).
const RETRY: Ms = 3000;

/// The tasks, for the bot's run.
#[derive(Default)]
pub struct Tasks {
    pub booster: AutoBuyBooster,
    pub items: AutoBuy,
    pub clan_credits: ClanCredits,
    pub skylab: SkylabBuilder,
}

impl Tasks {
    /// A new connection: what's learnt of the Skylab goes, and a payout unanswered on the last
    /// one no longer stops the payouts.
    pub fn joined(&mut self) {
        self.skylab = SkylabBuilder::default();
        self.clan_credits = ClanCredits::default();
    }

    /// The tasks that tick with the behaviours (the Clan Credit Sender ticks on its own).
    pub fn tick(
        &mut self,
        world: &mut World,
        profile: &Profile,
        shop: &mut Shop,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.skylab.tick(world, profile, now, orders);
        self.booster.tick(world, profile, shop, now, orders);
        self.items.tick(world, profile, shop, now, orders);
    }
}

/// When a task last did its work, and whether a step waits, which
/// has it come back in [`RETRY`] rather than its interval. The first tick works.
#[derive(Default)]
struct Interval {
    last: Option<Ms>,
    pending: bool,
}

impl Interval {
    /// Whether the work is due, every `minutes` otherwise; if so, from now.
    fn due(&mut self, minutes: u32, now: Ms) -> bool {
        let every = if self.pending {
            RETRY
        } else {
            mins(minutes.max(1))
        };
        if !due(self.last, every, now) {
            return false;
        }
        self.last = Some(now);
        self.pending = false;
        true
    }
}

/// When `loot` was bought, if within `cooldown`.
fn bought_within(world: &World, loot: &str, cooldown: Ms, now: Ms) -> Option<Ms> {
    (world.shop.bought_at(loot)).filter(|&at| now < at + cooldown)
}

/// Seconds in words: `1d 2h 3m`, `2h 3m`, `3m`.
fn dhm(seconds: i64) -> String {
    let (d, h, m) = (
        seconds / 86_400,
        seconds % 86_400 / 3600,
        seconds % 3600 / 60,
    );
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_is_its_minutes_or_a_retry_while_pending() {
        let mut interval = Interval::default();
        assert!(interval.due(5, 1000));
        assert!(!interval.due(5, 60_000));
        interval.pending = true;
        assert!(!interval.due(5, 3999));
        assert!(interval.due(5, 4000));
        assert!(!interval.due(5, 7000));
        assert!(interval.due(5, 304_000));
    }

    #[test]
    fn durations_read_as_days_hours_minutes() {
        assert_eq!(dhm(59), "0m");
        assert_eq!(dhm(3 * 3600 + 120), "3h 2m");
        assert_eq!(dhm(86_400 + 3600 + 60), "1d 1h 1m");
    }
}
