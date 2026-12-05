//! Trinity Trials Level Upgrade: while the event runs
//! (its feature bar item shows), every few minutes it asks for the Orbital Sweeper Module's drop
//! level and upgrades it, or skips a timed build with more than so many minutes left (the same
//! request); skipping at 0 minutes, it keeps upgrading and skipping every second until there's
//! not enough to pay. It also claims the Trinity Pass rewards.

use orbiter_protocol::OptionalType;

use crate::api::{Profile, TrinitySettings};
use crate::game::bot::{Orders, TrinityOrder};
use crate::game::world::{Ms, World, due, mins};

/// The event's feature bar item.
const FEATURE: &str = "trinityTrials";
/// An answer to the periodic ask is waited for this long.
const ANSWER_TIMEOUT: Ms = 10_000;
/// Rushing, the next upgrade or skip after this long.
const RUSH_GAP: Ms = 1000;

#[derive(Default)]
pub struct TrinityUpgrade {
    last_check: Option<Ms>,
    last_rush: Option<Ms>,
    /// The drop levels counted when last asked: an answer is one more.
    rush_base: Option<u32>,
    poll_base: Option<u32>,
    /// The "not enough" news acted on until then.
    cleared_at: Option<Ms>,
    level: Option<i32>,
}

impl TrinityUpgrade {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.behaviours.trinity;
        if !s.enabled || !(s.upgrade || s.redeem_pass) {
            return;
        }
        if let Some(drop) = &world.trinity {
            if self.level.is_some_and(|l| l > 0 && drop.current > l) {
                tracing::info!(
                    "trinity: Orbital Sweeper Module leveled up: {} -> {}",
                    self.level.unwrap_or(0),
                    drop.current
                );
            }
            self.level = Some(drop.current);
        }
        let open = world.features.get(FEATURE) == Some(&true);
        let ask = |orders: &mut Orders, kind| {
            if open {
                orders.trinity.push(TrinityOrder::Info(kind));
            }
        };
        let interval = mins(s.check_interval_min.max(1));
        let max = world.trinity.as_ref().is_some_and(|d| d.max);
        let rushing = s.upgrade && s.skip && s.skip_above_min == 0 && !max;
        if rushing {
            let short = (world.not_enough_at)
                .is_some_and(|at| self.cleared_at.is_none_or(|cleared| at > cleared));
            let gap = if short { interval } else { RUSH_GAP };
            if due(self.last_rush, gap, now) {
                if self
                    .rush_base
                    .is_some_and(|base| world.trinity_drops > base)
                {
                    if short {
                        self.cleared_at = Some(now);
                    }
                    upgrade(world, orders);
                }
                self.last_rush = Some(now);
                ask(orders, OptionalType::DROP_LEVEL);
                self.rush_base = Some(world.trinity_drops);
            }
        } else {
            self.rush_base = None;
        }
        if let Some(base) = self.poll_base {
            if rushing || !s.upgrade {
                self.poll_base = None;
            } else if world.trinity_drops > base {
                self.poll_base = None;
                decide(world, s, orders);
            } else if self.last_check.is_some_and(|at| now > at + ANSWER_TIMEOUT) {
                self.poll_base = None;
            }
        }
        if !due(self.last_check, interval, now) {
            return;
        }
        self.last_check = Some(now);
        let (free, vip) = world.trinity_pass;
        if s.redeem_pass && (free || vip) {
            for (claimable, vip) in [(free, false), (vip, true)] {
                if claimable {
                    orders.trinity.push(TrinityOrder::Claim { vip });
                }
            }
            tracing::info!("trinity: collected Trinity Pass rewards");
        }
        ask(orders, OptionalType::PASS);
        if !rushing {
            ask(orders, OptionalType::DROP_LEVEL);
            self.poll_base = s.upgrade.then_some(world.trinity_drops);
        }
    }
}

/// Upgrades the drop level, or skips its build: one request, paid as the last drop level said.
fn upgrade(world: &World, orders: &mut Orders) -> bool {
    let Some(drop) = world
        .trinity
        .as_ref()
        .filter(|d| !d.max && !d.cost.is_empty())
    else {
        return false;
    };
    orders.trinity.push(TrinityOrder::Upgrade {
        cost: drop.cost.clone(),
        amount: drop.cost_amount,
    });
    true
}

/// What the drop level the periodic ask brought calls for.
fn decide(world: &World, s: &TrinitySettings, orders: &mut Orders) {
    let Some(drop) = &world.trinity else { return };
    let (now, next) = (drop.current, drop.next);
    let failed = |sent: bool| if sent { "" } else { " (couldn't send)" };
    if drop.max {
        tracing::info!("trinity: Orbital Sweeper Module: level {now} (max)");
    } else if drop.building {
        let minutes = drop.build_s / 60;
        if s.skip && minutes > i32::try_from(s.skip_above_min).unwrap_or(i32::MAX) {
            let sent = upgrade(world, orders);
            tracing::info!(
                "trinity: Orbital Sweeper Module: level {now} -> {next}, skipping the build (~{minutes}m left){}",
                failed(sent)
            );
        } else {
            tracing::info!(
                "trinity: Orbital Sweeper Module: level {now} -> {next}, building (~{minutes}m left)"
            );
        }
    } else {
        let sent = upgrade(world, orders);
        tracing::info!(
            "trinity: Orbital Sweeper Module: level {now} -> {next}, upgrading{}",
            failed(sent)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::world::TrinityDrop;

    fn drop(building: bool, build_s: i32) -> TrinityDrop {
        TrinityDrop {
            current: 3,
            next: 4,
            build_s,
            building,
            max: false,
            cost: "resource_trinity".into(),
            cost_amount: 10,
        }
    }

    #[test]
    fn asks_while_the_event_runs_then_upgrades_and_skips_long_builds() {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.trinity;
        (s.enabled, s.skip, s.redeem_pass) = (true, true, true);
        let mut world = World::default();
        let mut trinity = TrinityUpgrade::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            trinity.tick(world, &profile, now, &mut orders);
            orders.trinity
        };
        // The event off: nothing asked.
        assert_eq!(tick(&world, 0), vec![]);
        world.features.insert(FEATURE.into(), true);
        let asks = vec![
            TrinityOrder::Info(OptionalType::PASS),
            TrinityOrder::Info(OptionalType::DROP_LEVEL),
        ];
        assert_eq!(tick(&world, 300_000), asks);
        // The answer: upgraded.
        world.trinity = Some(drop(false, 0));
        world.trinity_drops = 1;
        let upgrade = TrinityOrder::Upgrade {
            cost: "resource_trinity".into(),
            amount: 10,
        };
        assert_eq!(tick(&world, 301_000), vec![upgrade.clone()]);
        // Building with 20 minutes left: left alone; with 40, skipped. A reward claimed.
        assert_eq!(tick(&world, 600_000), asks);
        world.trinity = Some(drop(true, 20 * 60));
        world.trinity_drops = 2;
        assert_eq!(tick(&world, 601_000), vec![]);
        world.trinity_pass = (true, false);
        let mut claim = vec![TrinityOrder::Claim { vip: false }];
        claim.extend(asks.clone());
        assert_eq!(tick(&world, 900_000), claim);
        world.trinity = Some(drop(true, 40 * 60));
        world.trinity_drops = 3;
        assert_eq!(tick(&world, 901_000), vec![upgrade]);
    }

    #[test]
    fn skipping_at_0_minutes_rushes_every_second_until_short() {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.trinity;
        (s.enabled, s.skip, s.skip_above_min) = (true, true, 0);
        let mut world = World::default();
        world.features.insert(FEATURE.into(), true);
        world.trinity = Some(drop(true, 3600));
        let mut trinity = TrinityUpgrade::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            trinity.tick(world, &profile, now, &mut orders);
            orders.trinity
        };
        let ask = TrinityOrder::Info(OptionalType::DROP_LEVEL);
        let upgrade = TrinityOrder::Upgrade {
            cost: "resource_trinity".into(),
            amount: 10,
        };
        assert_eq!(
            tick(&world, 0),
            vec![ask.clone(), TrinityOrder::Info(OptionalType::PASS)]
        );
        world.trinity_drops = 1;
        assert_eq!(tick(&world, 1000), vec![upgrade.clone(), ask.clone()]);
        // Not enough to pay: next try after the check interval.
        world.trinity_drops = 2;
        world.not_enough_at = Some(1500);
        assert_eq!(tick(&world, 2000), vec![]);
        assert_eq!(
            tick(&world, 301_000),
            vec![upgrade, ask.clone(), TrinityOrder::Info(OptionalType::PASS)]
        );
    }
}
