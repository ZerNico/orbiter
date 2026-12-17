//! Auto Buy Items: every Check every minutes each row ticked whose item
//! the account has less of than its Min Stock is bought, Buy Amount at once (no more than its
//! limit has left), one at a time. The Galaxy Coupon row is ticked by "Galaxy Coupon (Fiesta):
//! buy daily limit" alone. With "Luminaflux: buy full daily limit" an item with a daily
//! limit left is bought whatever the account has, each 2 s, until the limit's spent; otherwise
//! an item bought isn't bought again for 15 s. Its tab is listed again when stale, or older than
//! its last purchase, for the limit left.
//!
//! What the account has: the P.E.T.'s fuel, the Echo keys held, the Galaxy Coupons Fiesta's
//! window shows, else the item bar's count or the inventory's; not known until the server said. An item whose count stays the same
//! through [`STUCK_BUYS`] buys in a row isn't bought again until it changes: its count isn't
//! read, and buying on would spend credits in a loop.

use crate::api::{AutoBuyItem, AutoBuySettings, GALAXY_COUPON, Profile};
use crate::game::bot::Orders;
use crate::game::modules::dse::GRADES;
use crate::game::said::Said;
use crate::game::shop::{NotYet, Shop, likely_tab};
use crate::game::world::{Ms, World};

use super::{Interval, bought_within};

const TASK: &str = "auto buy items";
/// An item bought isn't bought again this soon; while draining a daily limit, this soon.
const COOLDOWN: Ms = 15_000;
const DRAIN_COOLDOWN: Ms = 2000;
/// With fewer items on the item bar, it hasn't come yet.
const BAR_ITEMS: usize = 10;
/// Buys in a row that left an item's count as it was before it's taken as not read.
const STUCK_BUYS: u32 = 5;

#[derive(Default)]
pub struct AutoBuy {
    interval: Interval,
    said: Said,
    /// Each item's count at its last buy, and how many buys in a row saw that count.
    seen: std::collections::BTreeMap<String, (i64, u32)>,
}

/// The default rows' items, which the view tells the stock of.
pub static ROW_ITEMS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    AutoBuyItem::defaults()
        .into_iter()
        .map(|r| r.loot)
        .collect()
});

/// How many of `loot` the account has, if known.
pub fn have(world: &World, loot: &str) -> Option<i64> {
    if loot == "resource_pet-fuel" {
        return world.pet.fuel;
    }
    if let Some(grade) = GRADES.iter().find(|g| g.shop == Some(loot)) {
        // Not known until the server's said a key count (one it left out then is none).
        let held = world.booty_keys.get(grade.token).copied();
        return held
            .or((!world.booty_keys.is_empty()).then_some(0))
            .map(i64::from);
    }
    if loot == GALAXY_COUPON
        && let Some(window) = &world.fiesta
    {
        return Some(window.coupons.into());
    }
    if let Some(item) = world.menu.get(loot) {
        return Some(item.count);
    }
    (!world.inventory.is_empty()).then(|| world.amount(loot))
}

/// A row on: ticked, the coupon row by its own checkbox.
pub fn ticked(s: &AutoBuySettings, row: &AutoBuyItem) -> bool {
    if row.loot == GALAXY_COUPON {
        s.buy_galaxy_coupons
    } else {
        row.enabled
    }
}

impl AutoBuy {
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        shop: &mut Shop,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.tasks.auto_buy;
        if !s.enabled || !self.interval.due(s.check_every_min, now) {
            return;
        }
        if world.menu.len() < BAR_ITEMS {
            return self.said.say(TASK, "No hero items available");
        }
        let rows: Vec<&AutoBuyItem> = s.items.iter().filter(|r| ticked(s, r)).collect();
        // Each row's tab listed fresh, for its limit left.
        for row in &rows {
            let tab = (world.shop.find(&row.loot).map(|(tab, _)| tab)).or(likely_tab(&row.loot));
            if let Some(tab) = tab {
                let since = world.shop.bought_at(&row.loot);
                shop.refresh_since(tab, since, &world.shop, now, orders);
            }
        }
        let mut notes = Vec::new();
        for row in rows {
            let (loot, name) = (&row.loot, &row.name);
            let Some(have) = have(world, loot) else {
                notes.push(format!("{name}: stock not known yet"));
                continue;
            };
            let left = (world.shop.find(loot)).and_then(|(_, item)| item.limit_left);
            let drain = s.buy_full_daily_limit && left.is_some_and(|l| l > 0);
            if have >= row.min_stock && !drain {
                continue;
            }
            if left == Some(0) {
                notes.push(format!("{name}: daily limit reached"));
                continue;
            }
            let cooldown = if drain { DRAIN_COOLDOWN } else { COOLDOWN };
            if let Some(at) = bought_within(world, loot, cooldown, now) {
                let ago = now.saturating_sub(at) / 1000;
                notes.push(format!("{name}: bought {ago}s ago"));
                continue;
            }
            let same = (self.seen.get(loot.as_str()))
                .filter(|(was, _)| *was == have)
                .map_or(0, |(_, n)| *n);
            if same >= STUCK_BUYS {
                notes.push(format!(
                    "{name}: still {have} after {same} buys, waiting for the count to change"
                ));
                continue;
            }
            match shop.buy_some(loot, row.buy_amount, &world.shop, now, orders) {
                Ok(n) => {
                    let min = row.min_stock;
                    tracing::info!("{TASK}: buying {n}x {loot} (have {have}, min {min})");
                    self.seen.insert(loot.clone(), (have, same + 1));
                    self.said.forget();
                    self.interval.pending = true;
                    return;
                }
                Err(NotYet::Busy | NotYet::Listing) => {
                    self.interval.pending = true;
                    return;
                }
                Err(NotYet::NotSold) => notes.push(format!("{name}: not in the shop catalog")),
                Err(why) => notes.push(format!("{name}: {why}")),
            }
        }
        if !notes.is_empty() {
            let line = format!("Nothing to buy - {}", notes.join("; "));
            self.said.say(TASK, &line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::items::LCB;
    use crate::game::shop::ShopOrder;
    use crate::game::world::MenuItem;
    use orbiter_protocol::{Message, ShopItemBuyCommand, ShopItemCommand, ShopItemListCommand};

    const LUMI: &str = "resource_collectable_luminaflux-alloy";

    fn profile(ticked: &[&str], drain: bool) -> Profile {
        let mut profile = Profile::default();
        let s = &mut profile.tasks.auto_buy;
        s.enabled = true;
        s.buy_full_daily_limit = drain;
        for row in &mut s.items {
            row.enabled = ticked.contains(&row.loot.as_str());
        }
        profile
    }

    /// A world with an item bar of 10, `lcb` of LCB-10 on it.
    fn world(lcb: i64) -> World {
        let mut world = World::default();
        for i in 0..9 {
            world.menu.insert(format!("tech_{i}"), MenuItem::default());
        }
        let lcb = MenuItem {
            count: lcb,
            ..Default::default()
        };
        world.menu.insert(LCB.into(), lcb);
        world
    }

    fn list(world: &mut World, tab: &str, items: &[(&str, i32, i32)], now: Ms) {
        let item_list = (items.iter())
            .map(|&(loot, limit_max, limit_amount)| {
                Some(Box::new(ShopItemCommand {
                    lootId: loot.into(),
                    category: tab.into(),
                    amountsSelectable: "100,1000".into(),
                    limitMax: limit_max,
                    limitAmount: limit_amount,
                    ..Default::default()
                }))
            })
            .collect();
        let command = ShopItemListCommand {
            category: tab.into(),
            itemList: item_list,
            ..Default::default()
        };
        world.apply(&Message::ShopItemListCommand(command), now);
    }

    fn tick(
        task: &mut AutoBuy,
        world: &World,
        profile: &Profile,
        shop: &mut Shop,
        now: Ms,
    ) -> Vec<ShopOrder> {
        let mut orders = Orders::default();
        task.tick(world, profile, shop, now, &mut orders);
        orders.shop
    }

    fn bought(world: &mut World, loot: &str, now: Ms) {
        let answer = ShopItemBuyCommand {
            lootId: loot.into(),
            resultId: 1,
            realBuyAmount: 1,
            ..Default::default()
        };
        world.apply(&Message::ShopItemBuyCommand(answer), now);
    }

    fn buy(loot: &str, tab: &str, amount: i32) -> ShopOrder {
        ShopOrder::Buy {
            loot: loot.into(),
            amount,
            level: amount.to_string(),
            tab: tab.into(),
            category: tab.into(),
            pet_name: String::new(),
        }
    }

    #[test]
    fn below_its_minimum_an_item_is_bought_its_amount_at_once() {
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let profile = profile(&[LCB], false);
        let mut world = world(4000);
        // Its tab listed first.
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 0),
            vec![ShopOrder::List("ammunition".into())]
        );
        list(&mut world, "ammunition", &[(LCB, 0, 0)], 500);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 3000),
            vec![buy(LCB, "ammunition", 10_000)]
        );
        // Bought, and now enough: nothing more.
        bought(&mut world, LCB, 3500);
        world.menu.get_mut(LCB).expect("lcb").count = 14_000;
        list(&mut world, "ammunition", &[(LCB, 0, 0)], 4000);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 6000), vec![]);
        // Enough from the start: nothing either.
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let mut world = self::world(6000);
        list(&mut world, "ammunition", &[(LCB, 0, 0)], 0);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 1000), vec![]);
    }

    #[test]
    fn buys_that_leave_the_count_as_it_was_stop_until_it_changes() {
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let mut profile = profile(&[LCB], false);
        profile.tasks.auto_buy.check_every_min = 1;
        let mut world = world(500);
        list(&mut world, "ammunition", &[(LCB, 0, 0)], 0);
        let mut now = 1000;
        let mut round = |world: &mut World, now: &mut Ms| {
            let orders = tick(&mut task, world, &profile, &mut shop, *now);
            if !orders.is_empty() {
                bought(world, LCB, *now + 500);
                list(world, "ammunition", &[(LCB, 0, 0)], *now + 600);
            }
            *now += 20_000;
            orders
        };
        // The count never moves: a bug, not ammo burnt.
        for _ in 0..STUCK_BUYS {
            assert_eq!(
                round(&mut world, &mut now),
                vec![buy(LCB, "ammunition", 10_000)]
            );
        }
        assert_eq!(round(&mut world, &mut now), vec![]);
        assert_eq!(round(&mut world, &mut now), vec![]);
        // Read again: bought on at the next check.
        world.menu.get_mut(LCB).expect("lcb").count = 300;
        now += 60_000;
        assert_eq!(
            round(&mut world, &mut now),
            vec![buy(LCB, "ammunition", 10_000)]
        );
    }

    #[test]
    fn a_daily_limit_is_drained_and_then_reached() {
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let profile = profile(&[LUMI], true);
        let mut world = world(0);
        world.inventory.insert(
            1,
            crate::game::world::Item {
                loot: LUMI.into(),
                amount: 5000,
                ..Default::default()
            },
        );
        // 150 left of the limit: 150 bought, not 200.
        list(&mut world, "extras", &[(LUMI, 1000, 150)], 0);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 1000),
            vec![buy(LUMI, "extras", 150)]
        );
        bought(&mut world, LUMI, 1500);
        list(&mut world, "extras", &[(LUMI, 1000, 0)], 2000);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 4000), vec![]);
        // Without draining, 5000 against a minimum of a million: bought as ever, 200.
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let profile = self::profile(&[LUMI], false);
        list(&mut world, "extras", &[(LUMI, 1000, 900)], 3000);
        assert_eq!(
            tick(&mut task, &world, &profile, &mut shop, 20_000),
            vec![buy(LUMI, "extras", 200)]
        );
    }

    #[test]
    fn stock_comes_from_pet_fuel_echo_keys_the_bar_or_the_inventory() {
        let mut world = World::default();
        assert_eq!(have(&world, "resource_pet-fuel"), None);
        assert_eq!(have(&world, LCB), None);
        assert_eq!(have(&world, "resource_echo-key-blue"), None);
        world.pet.fuel = Some(321);
        world.booty_keys.insert("BKEB".into(), 4);
        assert_eq!(have(&world, "resource_pet-fuel"), Some(321));
        assert_eq!(have(&world, "resource_echo-key-blue"), Some(4));
        // A key the counts left out: none held.
        assert_eq!(have(&world, "resource_echo-key-purple"), Some(0));
        let world = self::world(77);
        assert_eq!(have(&world, LCB), Some(77));
    }

    #[test]
    fn without_the_item_bar_nothing_is_bought() {
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        let profile = profile(&[LCB], false);
        assert_eq!(
            tick(&mut task, &World::default(), &profile, &mut shop, 0),
            vec![]
        );
    }

    #[test]
    fn the_day_s_galaxy_coupons_by_their_own_checkbox() {
        let (mut task, mut shop) = (AutoBuy::default(), Shop::default());
        // Ticking the row does nothing; the checkbox does.
        let mut profile = profile(&[GALAXY_COUPON], true);
        let mut world = world(0);
        world.fiesta = Some(crate::game::world::FiestaWindow {
            coupons: 3,
            ..Default::default()
        });
        assert_eq!(have(&world, GALAXY_COUPON), Some(3));
        list(&mut world, "extras", &[(GALAXY_COUPON, 5, 5)], 0);
        assert_eq!(tick(&mut task, &world, &profile, &mut shop, 1000), vec![]);
        profile.tasks.auto_buy.buy_galaxy_coupons = true;
        let orders = tick(&mut task, &world, &profile, &mut shop, 400_000);
        assert!(
            orders.contains(&buy(GALAXY_COUPON, "extras", 5)),
            "{orders:?}"
        );
    }

    #[test]
    fn a_saved_table_gets_the_rows_added_since() {
        let row = serde_json::json!({
            "loot": LCB, "name": "L: LCB_10", "enabled": true, "minStock": 1, "buyAmount": 2
        });
        let json = serde_json::json!({ "items": [row] });
        let s: AutoBuySettings = serde_json::from_value(json).unwrap();
        assert_eq!(s.items.len(), AutoBuyItem::defaults().len());
        assert!(s.items[0].enabled && s.items[0].min_stock == 1);
        assert!(s.items.iter().any(|r| r.loot == "ammunition_slug_aus-d01"));
        assert!(s.items.iter().any(|r| r.loot == GALAXY_COUPON));
        assert!(!s.buy_galaxy_coupons);
    }

    #[test]
    fn the_default_rows() {
        let rows = AutoBuyItem::defaults();
        assert_eq!(rows.len(), 52);
        assert!(rows.iter().all(|r| !r.enabled));
        assert_eq!(rows[0].name, "L: LCB_10");
        assert_eq!(rows.last().map(|r| r.name.as_str()), Some("C: CL04K"));
        let loots: std::collections::BTreeSet<_> = rows.iter().map(|r| &r.loot).collect();
        assert_eq!(loots.len(), rows.len());
    }
}
