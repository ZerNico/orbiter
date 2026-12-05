//! Bonus Calendar: once the session has settled and the server says the day's reward can be
//! claimed, it's claimed, again every 30 s until it is. (The old daily login bonus messages go
//! unanswered by the Unity servers.)

use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::requests;
use crate::game::world::{Ms, World, due, secs};

const RETRY: Ms = 30_000;

#[derive(Default)]
pub struct BonusCalendar {
    claimed_at: Option<Ms>,
}

impl BonusCalendar {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.behaviours.bonus_calendar;
        let claimable = world.calendar.is_some_and(|(claimable, _)| claimable);
        if !settings.enabled
            || !claimable
            || now < secs(settings.startup_delay_s)
            || !due(self.claimed_at, RETRY, now)
        {
            return;
        }
        let days = world.calendar.map_or(0, |(_, days)| days);
        tracing::info!("bonus calendar: claiming day {}", days + 1);
        self.claimed_at = Some(now);
        orders.request(requests::claim_calendar());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::{Message, MiniClientRewardInfoCommand};

    #[test]
    fn claims_once_settled_and_again_after_30_s_until_done() {
        let mut world = World::default();
        world.apply(
            &Message::MiniClientRewardInfoCommand(MiniClientRewardInfoCommand {
                isClaimable: true,
                daysClaimed: 3,
                ..Default::default()
            }),
            0,
        );
        let profile = Profile::default();
        let mut calendar = BonusCalendar::default();
        let mut claims = |world: &World, now| {
            let mut orders = Orders::default();
            calendar.tick(world, &profile, now, &mut orders);
            orders.requests.contains(&requests::claim_calendar())
        };
        assert!(!claims(&world, 10_000));
        assert!(claims(&world, 30_000));
        assert!(!claims(&world, 40_000));
        assert!(claims(&world, 60_000));
        world.calendar = Some((false, 4));
        assert!(!claims(&world, 120_000));
    }
}
