//! Auto Buy Booster: every Check every minutes the shop's
//! booster tab is listed (if stale) and each booster ticked with less than Buy when below
//! minutes left, by the shop's count or the live one (`AttributeBoosterUpdateCommand`), whichever
//! is more, is bought, one at a time. Not one the shop doesn't sell, nor one on a subscription,
//! nor one bought in the last 5 minutes (its new time may not show yet), nor one bought since
//! the booster tab was last listed (that list doesn't show the new time; it's listed again).

use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::said::Said;
use crate::game::shop::{NotYet, Shop};
use crate::game::world::{Ms, World, secs_left};

use super::{Interval, bought_within, dhm};

const TASK: &str = "auto buy booster";
/// A booster bought isn't bought again this soon (`BUY_COOLDOWN_MS`).
const COOLDOWN: Ms = 300_000;

#[derive(Default)]
pub struct AutoBuyBooster {
    interval: Interval,
    said: Said,
}

/// A booster's seconds left: the shop's (counted down from its list) or the live count's,
/// whichever is more; 0 when none runs.
pub fn left(world: &World, loot: &str, now: Ms) -> i64 {
    let shop = (world.shop.listed_at(loot))
        .filter(|(item, _)| item.seconds_left > 0)
        .map_or(0, |(item, at)| secs_left(item.seconds_left, at, now));
    shop.max(world.booster_left(loot, now).unwrap_or(0)).max(0)
}

impl AutoBuyBooster {
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        shop: &mut Shop,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.tasks.auto_buy_booster;
        if !s.enabled || !self.interval.due(s.check_every_min, now) {
            return;
        }
        // A list from before a ticked booster's last buy doesn't show it: listed again.
        let bought = (s.boosters.iter())
            .filter(|b| b.auto_buy)
            .filter_map(|b| world.shop.bought_at(&b.loot))
            .max();
        shop.refresh_since("booster", bought, &world.shop, now, orders);
        let Some(tab) = world.shop.tabs.get("booster") else {
            self.interval.pending = true;
            let line = "No booster list received yet - nothing to check against";
            return self.said.say(TASK, line);
        };
        let threshold = i64::from(s.buy_below_min) * 60;
        let mut notes = Vec::new();
        let mut ticked = false;
        for loot in (s.boosters.iter()).filter(|b| b.auto_buy).map(|b| &b.loot) {
            ticked = true;
            let Some(item) = tab.items.iter().find(|i| &i.loot == loot) else {
                notes.push(format!("{loot}: not in the shop catalog"));
                continue;
            };
            if item.subscribed {
                notes.push(format!("{loot}: subscription running"));
                continue;
            }
            let left = left(world, loot, now);
            if left > threshold {
                notes.push(format!("{loot}: {} left > {}m", dhm(left), s.buy_below_min));
                continue;
            }
            if let Some(at) = bought_within(world, loot, COOLDOWN, now) {
                let ago = now.saturating_sub(at) / 1000;
                notes.push(format!(
                    "{loot}: bought {ago}s ago, awaiting a fresh listing"
                ));
                continue;
            }
            if (world.shop.bought_at(loot)).is_some_and(|at| tab.at <= at) {
                notes.push(format!(
                    "{loot}: bought since the last listing, awaiting a fresh one"
                ));
                self.interval.pending = true;
                continue;
            }
            match shop.buy(loot, &world.shop, now, orders) {
                Ok(()) => {
                    tracing::info!("{TASK}: buying booster {loot} (remaining: {})", dhm(left));
                    self.said.forget();
                    self.interval.pending = true;
                    return;
                }
                // The shop's busy or listing: back soon.
                Err(NotYet::Busy | NotYet::Listing) => {
                    self.interval.pending = true;
                    return;
                }
                Err(why) => notes.push(format!("{loot}: {why}")),
            }
        }
        let line = if ticked {
            format!("Nothing to buy - {}", notes.join("; "))
        } else {
            "No booster has auto-buy ticked".into()
        };
        self.said.say(TASK, &line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::shop::ShopOrder;
    use orbiter_protocol::{Message, ShopItemBuyCommand, ShopItemCommand, ShopItemListCommand};

    const EP: &str = "booster_ep-b01";
    const HON: &str = "booster_hon-b01";

    fn profile(ticked: &[&str]) -> Profile {
        let mut profile = Profile::default();
        let s = &mut profile.tasks.auto_buy_booster;
        s.enabled = true;
        for row in &mut s.boosters {
            row.auto_buy = ticked.contains(&row.loot.as_str());
        }
        profile
    }

    fn list(world: &mut World, items: &[(&str, i64, bool)], now: Ms) {
        let item_list = (items.iter())
            .map(|&(loot, seconds, subscribed)| {
                Some(Box::new(ShopItemCommand {
                    lootId: loot.into(),
                    category: "booster".into(),
                    secondsLeft: seconds,
                    isSubscriptionRunning: subscribed,
                    ..Default::default()
                }))
            })
            .collect();
        let command = ShopItemListCommand {
            category: "booster".into(),
            itemList: item_list,
            ..Default::default()
        };
        world.apply(&Message::ShopItemListCommand(command), now);
    }

    fn tick(
        task: &mut AutoBuyBooster,
        world: &World,
        profile: &Profile,
        shop: &mut Shop,
        now: Ms,
    ) -> Vec<ShopOrder> {
        let mut orders = Orders::default();
        task.tick(world, profile, shop, now, &mut orders);
        orders.shop
    }

    fn buy(loot: &str) -> ShopOrder {
        ShopOrder::Buy {
            loot: loot.into(),
            amount: 1,
            level: "1".into(),
            tab: "booster".into(),
            category: "booster".into(),
            pet_name: String::new(),
        }
    }

    #[test]
    fn lists_the_tab_then_buys_a_ticked_booster_running_low() {
        let (mut task, mut world, mut shop) =
            (AutoBuyBooster::default(), World::default(), Shop::default());
        let profile = profile(&[EP, HON]);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 0),
            vec![ShopOrder::List("booster".into())]
        );
        // EP has 10 min left, honour 2 h: EP is bought, 3 s after.
        list(&mut world, &[(EP, 600, false), (HON, 7200, false)], 1000);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 2000), vec![]);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 3000),
            vec![buy(EP)]
        );
        // Bought: not again for 5 min, nor the honour booster.
        let answer = ShopItemBuyCommand {
            lootId: EP.into(),
            resultId: 1,
            realBuyAmount: 1,
            ..Default::default()
        };
        world.apply(&Message::ShopItemBuyCommand(answer), 3500);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 6000), vec![]);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 60_000), vec![]);
    }

    #[test]
    fn after_the_cooldown_it_waits_for_a_list_newer_than_the_buy() {
        let (mut task, mut world, mut shop) =
            (AutoBuyBooster::default(), World::default(), Shop::default());
        let profile = profile(&[EP]);
        list(&mut world, &[(EP, 600, false)], 0);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 1000),
            vec![buy(EP)]
        );
        let answer = ShopItemBuyCommand {
            lootId: EP.into(),
            resultId: 1,
            realBuyAmount: 1,
            ..Default::default()
        };
        world.apply(&Message::ShopItemBuyCommand(answer), 1500);
        // No live count; the list (from before the buy) still says 10 min. Past the cooldown
        // the tab is listed again, not the booster bought.
        let later = 1500 + COOLDOWN + 1000;
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, later),
            vec![ShopOrder::List("booster".into())]
        );
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, later + 3000),
            vec![]
        );
        // The new list shows the time bought: nothing to buy.
        list(&mut world, &[(EP, 4200, false)], later + 4000);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, later + 6000),
            vec![]
        );
        // Run down again by a newer list: bought.
        list(&mut world, &[(EP, 60, false)], later + 7000);
        let mut orders = Orders::default();
        task.interval.pending = true;
        task.tick(&world, &profile, &mut shop, later + 9000, &mut orders);
        assert_eq!(orders.shop, vec![buy(EP)]);
    }

    #[test]
    fn the_live_count_or_a_subscription_keeps_it_from_buying() {
        let (mut task, mut world, mut shop) =
            (AutoBuyBooster::default(), World::default(), Shop::default());
        let profile = profile(&[EP, HON]);
        // The shop says 0 left, the live count 2 h; honour is on a subscription.
        list(&mut world, &[(EP, 0, false), (HON, 0, true)], 0);
        world.boosters.insert(EP.into(), (7200, 0));
        assert_eq!(left(&world, EP, 60_000), 7140);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 1000), vec![]);
        // Nothing ticked: nothing bought.
        let mut none = AutoBuyBooster::default();
        list(&mut world, &[(EP, 0, false)], 2000);
        let profile = self::profile(&[]);
        assert_eq!(tick(&mut none, &world, &profile, &mut shop, 3000), vec![]);
    }

    #[test]
    fn off_it_does_nothing() {
        let (mut task, world, mut shop) =
            (AutoBuyBooster::default(), World::default(), Shop::default());
        let mut profile = profile(&[EP]);
        profile.tasks.auto_buy_booster.enabled = false;
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 0), vec![]);
    }
}
