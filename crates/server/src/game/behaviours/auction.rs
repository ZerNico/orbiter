//! Auto Auction: inside a slot's last minutes
//! (as set), the lots set to bid on get a bid, one at a time: the max at once, or the smallest
//! raise over the highest bid up to it. A lot we lead is left alone; outbid, it's bid on again.
//! A refused lot waits until it changes; one refused for being under its minimum (an opening
//! bid's is above the smallest bid now and then) is bid on again at twice that, up to the max.
//! The list comes every 5 minutes, every 15 s near a window or once a round is over (for its
//! results), every 3 s in a slot's last minute and every second in its last 15 s, so the
//! countdown stays right and an outbid shows at once, in time to bid again. With several lots in
//! a slot, its window opens a second earlier per extra lot (a bid is answered in a fraction of
//! that), so a short one still fits a bid on each.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::BaseKey;

use crate::api::{AuctionSettings, AuctionSlot, Profile};
use crate::game::bot::Orders;
use crate::game::said::Said;
use crate::game::world::{Lot, Ms, World, due, secs_left};

/// A list or bid unanswered this long counts as lost.
const ANSWER_TIMEOUT: Ms = 10_000;
/// The list asked again this often in a slot's last seconds, its last minute, near a window,
/// and otherwise.
const FINAL_REFRESH: Ms = 1000;
const CLOSE_REFRESH: Ms = 3000;
const FAST_REFRESH: Ms = 15_000;
const SLOW_REFRESH: Ms = 300_000;
/// "Near" a window: this many seconds before it opens.
const NEAR: i64 = 60;
/// A slot's last this many seconds: the list asked every [`CLOSE_REFRESH`]; and in its last
/// [`FINAL`], every [`FINAL_REFRESH`].
const CLOSE: i64 = 60;
const FINAL: i64 = 15;
/// A slot's window opens this many seconds earlier per lot to bid on past the first.
const PER_EXTRA_LOT: i64 = 1;
/// The smallest bid.
const MIN_BID: i64 = 10_000;
/// After a too-fast refusal, no bid for this long…
const TOO_FAST_WAIT: Ms = 5000;
/// …and after a refusal that gives no reason, this long before that lot is tried once more.
const NO_REASON_WAIT: Ms = 1000;

#[derive(Debug, PartialEq, Clone)]
pub enum AuctionOrder {
    List,
    Bid {
        loot: String,
        kind: String,
        price: i64,
    },
}

#[derive(Default)]
pub struct AutoAuction {
    list_asked: Option<(Ms, u32)>,
    /// The bid waiting for its answer: the answers counted then, when, its lot, its price.
    bid: Option<(u32, Ms, String, i64)>,
    /// Lots whose bid was under their minimum: the least the next bid on them is.
    floor: BTreeMap<String, i64>,
    hold_for_list_after: Option<u32>,
    refresh_now: bool,
    /// No bid before then (a too-fast refusal, or one with no reason to try again).
    hold_until: Option<Ms>,
    /// Lots refused once with no reason: tried once more, then skipped like any refusal.
    no_reason: BTreeSet<String>,
    /// Lots refused, as they were then (highest bid, by whom, ours); lots we lead.
    refused: BTreeMap<String, (i64, i32, i64)>,
    leading: BTreeSet<String>,
    said: BTreeMap<String, Said>,
}

/// The slots: their settings, wire name and label.
fn slots(s: &AuctionSettings) -> [(&AuctionSlot, &'static str, &'static str); 3] {
    [
        (&s.hourly, "hour", "hourly"),
        (&s.daily, "day", "daily"),
        (&s.weekly, "week", "weekly"),
    ]
}

/// A slot's window in seconds before its end, as set, plus [`PER_EXTRA_LOT`] per lot of `kind`
/// to bid on past the first.
fn window(slot: &AuctionSlot, world: &World, kind: &str) -> i64 {
    let lots = (world.auction.lots.iter())
        .filter(|l| l.kind == kind && slot.items.get(&l.loot).is_some_and(|e| e.bid))
        .count() as i64;
    i64::from(slot.before_min) * 60 + i64::from(slot.before_s) + PER_EXTRA_LOT * (lots - 1).max(0)
}

impl AutoAuction {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.behaviours.auction;
        if !s.enabled {
            self.refresh_now = true;
            return;
        }
        // Seconds left in slot `i` (of [`slots`]), counted down from the last list.
        let left = |i: usize| -> Option<i64> {
            let at = world.auction.at?;
            let left = world.auction.left[i];
            (left >= 0).then(|| secs_left(left, at, now).max(0))
        };
        if self
            .list_asked
            .is_some_and(|(at, lists)| world.auction.lists > lists || now >= at + ANSWER_TIMEOUT)
        {
            self.list_asked = None;
        }
        if let Some((answers, sent, lot, price)) = self.bid.take() {
            match world.auction.answer.filter(|&(seq, ..)| seq > answers) {
                Some((_, true, _)) => {
                    self.leading.insert(lot);
                }
                Some((_, false, key)) => {
                    if is_too_fast(key) {
                        self.hold_until = Some(now + TOO_FAST_WAIT);
                    } else if key == BaseKey::empty && self.no_reason.insert(lot.clone()) {
                        // The game refused without saying why (seen live with the lot open and our
                        // bid over the highest): once more, a second later.
                        tracing::info!(
                            "auction: bid on {lot} refused with no reason; trying it once more"
                        );
                        self.hold_until = Some(now + NO_REASON_WAIT);
                    } else if key == BaseKey::auction_bid_minBid_not_reached {
                        let next = price.saturating_mul(2);
                        tracing::info!(
                            "auction: bid {price} on {lot} is under its minimum; trying {next}"
                        );
                        self.floor.insert(lot, next);
                    } else {
                        let state = (world.auction.lots.iter())
                            .find(|l| key_of(l) == lot)
                            .map_or((-1, -1, -1), state);
                        self.refused.insert(lot.clone(), state);
                        tracing::info!(
                            "auction: bid on {lot} refused ({key:?}); skipping it until it changes"
                        );
                    }
                }
                None if now >= sent + ANSWER_TIMEOUT => {
                    tracing::info!("auction: no answer to the bid on {lot}, asking for the list");
                    self.refresh_now = true;
                    self.hold_for_list_after = Some(world.auction.lists);
                }
                None => {
                    self.bid = Some((answers, sent, lot, price));
                    return;
                }
            }
        }
        // A new round: a lot refused with no reason gets its one more try again.
        if world.auction.round_ended(now) {
            self.no_reason.clear();
        }
        // Near a window, or a round over (its results come with the next list).
        let near = world.auction.round_ended(now)
            || slots(s).iter().enumerate().any(|(i, (slot, kind, _))| {
                slot.enabled && left(i).is_some_and(|l| l <= window(slot, world, kind) + NEAR)
            });
        // A slot's last minute: the countdown kept right, an outbid seen at once.
        let within = |secs: &dyn Fn(&AuctionSlot, &str) -> i64| {
            slots(s).iter().enumerate().any(|(i, (slot, kind, _))| {
                slot.enabled && left(i).is_some_and(|l| l > 0 && l <= secs(slot, kind))
            })
        };
        let close = within(&|slot, kind| CLOSE.max(window(slot, world, kind)));
        let last = within(&|_, _| FINAL);
        let interval = if last {
            FINAL_REFRESH
        } else if close {
            CLOSE_REFRESH
        } else if near {
            FAST_REFRESH
        } else {
            SLOW_REFRESH
        };
        let refresh = self.refresh_now || due(world.auction.at, interval, now);
        if self.list_asked.is_none() && refresh {
            orders.auction.push(AuctionOrder::List);
            self.list_asked = Some((now, world.auction.lists));
            self.refresh_now = false;
        }
        if self.hold_until.is_some_and(|until| now < until) || world.auction.at.is_none() {
            return;
        }
        if let Some(after) = self.hold_for_list_after {
            if world.auction.lists <= after {
                return;
            }
            self.hold_for_list_after = None;
        }
        for (i, (slot, kind, label)) in slots(s).into_iter().enumerate() {
            let Some(secs) = left(i).filter(|&l| l > 0 && l <= window(slot, world, kind)) else {
                continue;
            };
            if !slot.enabled {
                continue;
            }
            if let Some((order, lot)) = self.pick(world, s, slot, (kind, label), secs) {
                let price = match &order {
                    AuctionOrder::Bid { price, .. } => *price,
                    AuctionOrder::List => 0,
                };
                orders.auction.push(order);
                let answers = world.auction.answer.map_or(0, |(seq, ..)| seq);
                self.bid = Some((answers, now, lot, price));
                return;
            }
        }
    }

    /// The first lot of the slot to bid on, and how much; with its key.
    fn pick(
        &mut self,
        world: &World,
        s: &AuctionSettings,
        slot: &AuctionSlot,
        (kind, label): (&str, &str),
        left: i64,
    ) -> Option<(AuctionOrder, String)> {
        let me = world.hero_id().unwrap_or(0);
        let credits = world.hero.as_ref().map_or(-1, |h| h.credits);
        for lot in world.auction.lots.iter().filter(|l| l.kind == kind) {
            let Some(entry) = slot.items.get(&lot.loot).filter(|e| e.bid) else {
                continue;
            };
            let key = key_of(lot);
            let name = format!("{} ({label})", lot.loot);
            let leads = (me != 0 && lot.highest > 0 && lot.highest_by == me)
                || (lot.mine > 0 && lot.mine == lot.highest);
            if leads {
                self.leading.insert(key.clone());
                self.say(&key, format!("skip {name}: you lead"));
                continue;
            }
            if self.leading.remove(&key) {
                tracing::info!("auction: outbid on {name}, bidding again");
            }
            if let Some(was) = self.refused.get(&key) {
                if *was == state(lot) {
                    continue;
                }
                self.refused.remove(&key);
            }
            let max = i64::from(entry.max_bid);
            let floor = self.floor.get(&key).copied().unwrap_or(MIN_BID);
            let price = if s.bid_max {
                max
            } else {
                let step = i64::from(s.raise_step).max(MIN_BID);
                max.min((lot.highest.max(0) + step).max(floor))
            };
            if floor > MIN_BID && price < floor && floor / 2 >= max {
                self.say(
                    &key,
                    format!("skip {name}: its minimum bid is above your max {max}"),
                );
                continue;
            }
            if price < MIN_BID {
                self.say(
                    &key,
                    format!("skip {name}: max {max} is below the {MIN_BID} minimum"),
                );
                continue;
            }
            if price <= lot.highest {
                self.say(
                    &key,
                    format!(
                        "skip {name}: the highest bid {} reached your max {max}",
                        lot.highest
                    ),
                );
                continue;
            }
            // Only the raise over our own bid is charged.
            let need = price - lot.mine.max(0);
            if credits >= 0 && need > credits {
                self.say(
                    &key,
                    format!("skip {name}: not enough credits (needs {need}, have {credits})"),
                );
                continue;
            }
            self.said.remove(&key);
            tracing::info!("auction: bidding {price} on {name}, {left} s left");
            let order = AuctionOrder::Bid {
                loot: lot.loot.clone(),
                kind: lot.kind.clone(),
                price,
            };
            return Some((order, key));
        }
        None
    }

    /// Logs `what` about `key`, when that changed.
    fn say(&mut self, key: &str, what: String) {
        self.said
            .entry(key.to_owned())
            .or_default()
            .say("auction", &what);
    }
}

fn key_of(lot: &Lot) -> String {
    format!("{}|{}", lot.kind, lot.loot)
}

fn state(lot: &Lot) -> (i64, i32, i64) {
    (lot.highest, lot.highest_by, lot.mine)
}

fn is_too_fast(key: BaseKey) -> bool {
    matches!(
        key,
        BaseKey::too_fast | BaseKey::auction_bid_toofast | BaseKey::auction_buy_toofast
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::AuctionLot;
    use crate::game::testing::with_hero;
    use orbiter_protocol::ShipInitializationCommand;

    fn lot(loot: &str, highest: i64, by: i32, mine: i64) -> Lot {
        Lot {
            loot: loot.into(),
            kind: "hour".into(),
            group: "ships".into(),
            highest,
            highest_by: by,
            mine,
            buy_now: None,
        }
    }

    #[test]
    fn raises_inside_the_window_and_leaves_a_lot_it_leads() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            credits: 1_000_000,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.auction;
        (a.enabled, a.hourly.enabled) = (true, true);
        let entry = AuctionLot {
            bid: true,
            max_bid: 100_000,
            group: String::new(),
        };
        a.hourly.items.insert("ship_goliath".into(), entry);
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        assert_eq!(tick(&world, 0), vec![AuctionOrder::List]);
        // 90 s left: not in the last minute yet.
        world.auction.lots = vec![lot("ship_goliath", 50_000, 3, 0)];
        world.auction.left = [90, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(1000), 1);
        assert_eq!(tick(&world, 2000), vec![]);
        // 40 s later, inside: 50,000 + 10,000 (and the list again, as near a window).
        let bid = |price| AuctionOrder::Bid {
            loot: "ship_goliath".into(),
            kind: "hour".into(),
            price,
        };
        assert_eq!(tick(&world, 41_000), vec![AuctionOrder::List, bid(60_000)]);
        // Accepted, and we lead: nothing more.
        world.auction.answer = Some((1, true, BaseKey::default()));
        world.auction.lots = vec![lot("ship_goliath", 60_000, 7, 60_000)];
        assert_eq!(tick(&world, 42_000), vec![]);
        // Outbid: again, over the new highest.
        world.auction.lots = vec![lot("ship_goliath", 80_000, 3, 60_000)];
        assert_eq!(tick(&world, 43_000), vec![bid(90_000)]);
    }

    #[test]
    fn a_bid_under_the_minimum_is_doubled_up_to_the_max() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            credits: 1_000_000,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.auction;
        (a.enabled, a.hourly.enabled) = (true, true);
        let entry = AuctionLot {
            bid: true,
            max_bid: 30_000,
            group: String::new(),
        };
        a.hourly.items.insert("ship_goliath".into(), entry);
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        let bid = |price| AuctionOrder::Bid {
            loot: "ship_goliath".into(),
            kind: "hour".into(),
            price,
        };
        // No bid yet: the smallest, under this lot's minimum.
        world.auction.lots = vec![lot("ship_goliath", 0, 0, 0)];
        world.auction.left = [40, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(0), 1);
        assert_eq!(tick(&world, 1000), vec![bid(10_000)]);
        let minimum = BaseKey::auction_bid_minBid_not_reached;
        world.auction.answer = Some((1, false, minimum));
        assert_eq!(tick(&world, 2000), vec![bid(20_000)]);
        // Twice that is over the max: the max, once (and the list, every 3 s in the last
        // minute).
        world.auction.answer = Some((2, false, minimum));
        assert_eq!(tick(&world, 3000), vec![AuctionOrder::List, bid(30_000)]);
        world.auction.answer = Some((3, false, minimum));
        assert_eq!(tick(&world, 4000), vec![]);
    }

    #[test]
    fn the_last_minute_lists_every_3_s_and_more_lots_open_the_window_earlier() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            credits: 10_000_000,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.auction;
        (a.enabled, a.hourly.enabled) = (true, true);
        (a.hourly.before_min, a.hourly.before_s) = (0, 10);
        for loot in ["ship_goliath", "ship_vengeance", "ship_piranha"] {
            let entry = AuctionLot {
                bid: true,
                max_bid: 100_000,
                group: String::new(),
            };
            a.hourly.items.insert(loot.into(), entry);
        }
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        world.auction.lots = ["ship_goliath", "ship_vengeance", "ship_piranha"]
            .map(|l| lot(l, 0, 0, 0))
            .to_vec();
        world.auction.left = [70, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(0), 1);
        // 70 s left: near (15 s), not the last minute.
        assert_eq!(tick(&world, 3000), vec![]);
        // 55 s left: the list every 3 s.
        assert_eq!(tick(&world, 15_000), vec![AuctionOrder::List]);
        world.auction.at = Some(15_000);
        world.auction.left = [55, 5000, 50_000];
        world.auction.lists = 2;
        assert_eq!(tick(&world, 17_000), vec![]);
        assert_eq!(tick(&world, 18_000), vec![AuctionOrder::List]);
        // 10 s set, 3 lots: the window opens at 12 s left, a second earlier per extra lot.
        world.auction.lists = 3;
        let bids = |orders: &[AuctionOrder]| {
            (orders.iter())
                .filter(|o| matches!(o, AuctionOrder::Bid { .. }))
                .count()
        };
        assert_eq!(bids(&tick(&world, 15_000 + 42_500)), 0);
        assert_eq!(bids(&tick(&world, 15_000 + 43_000)), 1);
    }

    #[test]
    fn the_last_15_s_list_every_second() {
        let mut world = World::default();
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.auction;
        (a.enabled, a.hourly.enabled) = (true, true);
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        // 20 s left: every 3 s.
        world.auction.left = [20, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(0), 1);
        assert_eq!(tick(&world, 1000), vec![]);
        assert_eq!(tick(&world, 3000), vec![AuctionOrder::List]);
        // 14 s left: every second.
        world.auction.left = [14, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(10_000), 2);
        assert_eq!(tick(&world, 10_900), vec![]);
        assert_eq!(tick(&world, 11_000), vec![AuctionOrder::List]);
    }

    #[test]
    fn a_refusal_with_no_reason_is_tried_once_more_a_second_later() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            credits: 1_000_000,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.auction;
        (a.enabled, a.hourly.enabled) = (true, true);
        let entry = AuctionLot {
            bid: true,
            max_bid: 30_000,
            group: String::new(),
        };
        a.hourly.items.insert("ship_goliath".into(), entry);
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        let bids = |orders: &[AuctionOrder]| {
            (orders.iter())
                .filter(|o| matches!(o, AuctionOrder::Bid { .. }))
                .count()
        };
        world.auction.lots = vec![lot("ship_goliath", 10_000, 3, 0)];
        world.auction.left = [40, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(0), 1);
        assert_eq!(bids(&tick(&world, 1000)), 1);
        // Refused, no reason given: not at once, but a second later.
        world.auction.answer = Some((1, false, BaseKey::empty));
        assert_eq!(bids(&tick(&world, 1100)), 0);
        assert_eq!(bids(&tick(&world, 1500)), 0);
        assert_eq!(bids(&tick(&world, 2200)), 1);
        // Refused again: skipped until the lot changes, as any refusal.
        world.auction.answer = Some((2, false, BaseKey::empty));
        assert_eq!(bids(&tick(&world, 2300)), 0);
        assert_eq!(bids(&tick(&world, 4000)), 0);
    }

    #[test]
    fn lists_again_once_a_round_is_over_for_its_results() {
        let mut world = World::default();
        let mut profile = Profile::default();
        // On, but no slot to bid on.
        profile.behaviours.auction.enabled = true;
        let mut auction = AutoAuction::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auction.tick(world, &profile, now, &mut orders);
            orders.auction
        };
        world.auction.left = [100, 5000, 50_000];
        (world.auction.at, world.auction.lists) = (Some(0), 1);
        // Mid-round: the 5-minute list only.
        assert_eq!(tick(&world, 60_000), vec![]);
        // The hour ran out: the list, once; its answer resets the countdown.
        assert_eq!(tick(&world, 101_000), vec![AuctionOrder::List]);
        assert_eq!(tick(&world, 102_000), vec![]);
        world.auction.left = [3600, 4900, 49_900];
        (world.auction.at, world.auction.lists) = (Some(103_000), 2);
        assert_eq!(tick(&world, 120_000), vec![]);
    }
}
