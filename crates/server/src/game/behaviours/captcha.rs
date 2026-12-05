//! Captcha: when the server sets a captcha it has the ship before
//! anything else. Into the zone, then one collect a box every 600 ms; the server then says it's
//! solved (or blew up). After 120 s it gives the ship back regardless.

use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::geometry::distance;
use crate::game::requests;
use crate::game::world::{Ms, World};

/// Within the zone's radius plus this, collects count.
const ZONE_SLACK: f64 = 100.0;
const BOX_GAP: Ms = 600;
const GIVE_UP: Ms = 120_000;

#[derive(Default)]
pub struct CaptchaSolver {
    /// The captcha it works on (by when it came), the boxes asked so far, when it last asked.
    on: Option<Ms>,
    asked: usize,
    asked_at: Ms,
}

impl CaptchaSolver {
    /// `true` while it has the ship.
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let Some(captcha) = &world.captcha else {
            self.on = None;
            return false;
        };
        if !profile.behaviours.captcha {
            return false;
        }
        if self.on != Some(captcha.at) {
            self.on = Some(captcha.at);
            (self.asked, self.asked_at) = (0, 0);
        }
        if now.saturating_sub(captcha.at) > GIVE_UP {
            return false;
        }
        // Nothing else fires meanwhile.
        orders.stop_firing = world.attacking.is_some();
        let Some(hero) = &world.hero else { return true };
        let centre = (captcha.x, captcha.y);
        if distance(hero.motion.at(now), centre) > f64::from(captcha.radius) + ZONE_SLACK {
            orders.move_to = Some(centre);
            return true;
        }
        // All asked for: waiting for the server's word.
        if let Some(&index) = captcha.boxes.get(self.asked)
            && now >= self.asked_at + BOX_GAP
        {
            orders.request(requests::captcha(index));
            self.asked += 1;
            self.asked_at = now;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{
        CaptchaTriggerCommand, Message, ShipInitializationCommand, eCaptchaType,
    };

    #[test]
    fn flies_into_the_zone_and_collects_the_red_boxes_asked() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::CaptchaTriggerCommand(CaptchaTriggerCommand {
                posX: 5000,
                posY: 1000,
                Radius: 300,
                r#type: eCaptchaType::SOME_RED,
                blackBox: 4,
                redBox: 3,
                captchaParam: 2,
                ..Default::default()
            }),
            0,
        );
        let profile = Profile::default();
        let mut solver = CaptchaSolver::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            let busy = solver.tick(world, &profile, now, &mut orders);
            (busy, orders.move_to, orders.requests)
        };
        assert_eq!(tick(&world, 0), (true, Some((5000, 1000)), vec![]));
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(5000, 1000);
        // Red boxes come after the 4 black ones; 2 of them, 600 ms apart.
        assert_eq!(tick(&world, 1000), (true, None, vec![requests::captcha(4)]));
        assert_eq!(tick(&world, 1300), (true, None, vec![]));
        assert_eq!(tick(&world, 1600), (true, None, vec![requests::captcha(5)]));
        assert_eq!(tick(&world, 2400), (true, None, vec![]));
        // Solved: the ship goes back.
        world.apply(
            &Message::CaptchaResolvedCommand(orbiter_protocol::CaptchaResolvedCommand {}),
            3000,
        );
        assert_eq!(tick(&world, 3000), (false, None, vec![]));
    }
}
