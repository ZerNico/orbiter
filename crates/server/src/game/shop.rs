//! The shop: buying an item by its loot id over the game's socket, as
//! the client's shop window does. The server lists a tab's items (`ShopItemListRequest` →
//! `ShopItemListCommand`), which also opens that tab; a buy (`ShopItemBuyRequest`, action
//! `purchase`) goes for an item of the tab open, and its answer (`ShopItemBuyCommand`) says
//! whether it went (`resultId` 1).
//!
//! The [`Catalog`] is what the server said (the world's, per connection); the [`Shop`] asks it
//! (the bot's, for its whole run). A module asks through [`Orders::buy`], a behaviour with the
//! shop at hand through [`Shop::buy`]: one buy per ask, one buy unanswered at a time, an item that
//! failed backed off a while, and at most [`ITEM_HOUR_CAP`] purchases of an item and [`HOUR_CAP`] in
//! all in any hour (a guard against a runaway buyer, not a budget). The caller watches
//! [`Catalog::last`] for how it went.

use std::collections::{BTreeMap, VecDeque};

use orbiter_protocol::{
    Message, ShopItemBuyCommand, ShopItemBuyRequest, ShopItemCommand, ShopItemListCommand,
    ShopItemListRequest,
};

use super::bot::Orders;
use super::world::{Ms, due};

/// The shop's tabs.
pub const TABS: [&str; 11] = [
    "ship",
    "shipdesign",
    "laser",
    "ammunition",
    "generator",
    "extras",
    "booster",
    "drone",
    "petgear",
    "protocol",
    "customization",
];
/// A tab's list asked again at most this often…
const LIST_SPACING: Ms = 30_000;
/// …and any list (which opens its tab) at most this often.
const SWITCH_SPACING: Ms = 2000;
/// A list older than this is stale.
pub const LIST_STALE: Ms = 300_000;
/// A buy unanswered this long counts as failed.
const ANSWER_TIMEOUT: Ms = 10_000;
/// After a failed buy the item waits this long, doubled for each failure in a row, up to the
/// most.
const BACK_OFF: Ms = 30_000;
const BACK_OFF_MOST: Ms = 30 * 60_000;
/// At most this many purchases of one item in any hour, whoever asks, and this many in all: a
/// fuse against a buyer gone wild, never a limit on real use. The buyers space their buys
/// themselves (Auto Buy Items each 15 s at most: 240 an hour), so these sit above anything
/// they ask for; a daily cap once ran a busy ship's ammo dry within hours. An item whose daily
/// limit the server says is more may be bought up to it.
pub const ITEM_HOUR_CAP: usize = 300;
pub const HOUR_CAP: usize = 1000;
const HOUR: Ms = 3600 * 1000;

/// An item as a tab lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShopItem {
    pub loot: String,
    /// Its buy category (the buy's `buyCategory`).
    pub category: String,
    /// The amount can be picked (the buy's level is then the amount).
    pub amounts: bool,
    /// The most bought at once (0: no limit).
    pub max_amount: i32,
    /// Its limit (`limitMax`) and the purchases left on it (none: no limit).
    pub limit_max: Option<i32>,
    pub limit_left: Option<i32>,
    /// Seconds it runs on (a booster's), as of the list.
    pub seconds_left: i64,
    pub subscribed: bool,
    /// A subscription to it can be started (`canBeSubscribedTo`).
    pub subscribable: bool,
    /// Its price and currency, for the log.
    pub cost: String,
    /// Its price as a number, and its currency (`credits`, `uridium`…), when the cost is one.
    pub price: Option<f64>,
    pub currency: String,
    /// Paid with real money (the DarkShop's).
    pub payment: bool,
}

impl ShopItem {
    fn of(item: &ShopItemCommand) -> Self {
        Self {
            loot: item.lootId.clone(),
            category: item.category.clone(),
            amounts: !item.amountsSelectable.is_empty(),
            max_amount: item.maxAmount,
            limit_max: (item.limitMax > 0).then_some(item.limitMax),
            limit_left: (item.limitMax > 0).then_some(item.limitAmount.max(0)),
            seconds_left: item.secondsLeft,
            subscribed: item.isSubscriptionRunning,
            subscribable: item.canBeSubscribedTo,
            cost: format!("{} {}", item.cost, item.currency).trim().to_owned(),
            price: item.cost.trim().replace(',', "").parse().ok(),
            currency: item.currency.to_lowercase(),
            payment: item.isPaymentItem != 0,
        }
    }
}

/// A tab's items, and when its list came.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tab {
    pub items: Vec<ShopItem>,
    pub at: Ms,
}

/// A buy's answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Answer {
    pub loot: String,
    pub ok: bool,
    /// How many were bought.
    pub amount: i32,
    /// The server's message (a key), when it refused.
    pub why: String,
    pub at: Ms,
}

/// What the server said of the shop, this connection.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalog {
    pub tabs: BTreeMap<String, Tab>,
    /// The tab open (the last listed).
    pub open: String,
    /// The buys answered, counted, and the last answer.
    pub answers: u32,
    pub last: Option<Answer>,
    /// The last answer by item, and when each was last bought.
    pub by_item: BTreeMap<String, Answer>,
    pub bought: BTreeMap<String, Ms>,
    /// The item of the last buy sent: a refusal's answer leaves its id out (seen live:
    /// `err_no_pearls` with an empty `lootId`).
    pub asked: Option<String>,
}

impl Catalog {
    pub fn listed(&mut self, list: &ShopItemListCommand, now: Ms) {
        let items = (list.itemList.iter().flatten())
            .map(|i| ShopItem::of(i))
            .filter(|i| !i.loot.is_empty())
            .collect();
        tracing::debug!("shop: the {} tab listed", list.category);
        (self.tabs).insert(list.category.clone(), Tab { items, at: now });
        self.open = list.category.clone();
    }

    pub fn answered(&mut self, buy: &ShopItemBuyCommand, now: Ms) {
        let why = (buy.errorMessage.as_deref())
            .map(|m| {
                if m.stringBasekey.is_empty() {
                    format!("{:?}", m.enumBaseKey)
                } else {
                    m.stringBasekey.clone()
                }
            })
            .unwrap_or_default();
        let asked = self.asked.take();
        let loot = if buy.lootId.is_empty() {
            asked.unwrap_or_default()
        } else {
            buy.lootId.clone()
        };
        let answer = Answer {
            loot,
            ok: buy.resultId == 1,
            amount: buy.realBuyAmount,
            why,
            at: now,
        };
        if answer.ok {
            tracing::info!("shop: bought {} x{}", answer.loot, answer.amount);
        } else {
            let (loot, result, why) = (&answer.loot, buy.resultId, &answer.why);
            tracing::warn!("shop: buying {loot} refused (result {result}) {why}");
        }
        self.answers += 1;
        if answer.ok {
            self.bought.insert(answer.loot.clone(), now);
        }
        (self.by_item).insert(answer.loot.clone(), answer.clone());
        self.last = Some(answer);
    }

    /// An item and its tab, from the lists come.
    pub fn find(&self, loot: &str) -> Option<(&str, &ShopItem)> {
        self.tabs.iter().find_map(|(tab, t)| {
            let item = t.items.iter().find(|i| i.loot == loot)?;
            Some((tab.as_str(), item))
        })
    }

    /// The last answer for `loot`, if it came after `since`.
    pub fn answer(&self, loot: &str, since: Ms) -> Option<&Answer> {
        self.by_item.get(loot).filter(|a| a.at >= since)
    }

    /// When `loot` was last bought, this connection.
    pub fn bought_at(&self, loot: &str) -> Option<Ms> {
        self.bought.get(loot).copied()
    }

    /// When the tab listing `loot` was listed, with the item.
    pub fn listed_at(&self, loot: &str) -> Option<(&ShopItem, Ms)> {
        let (tab, item) = self.find(loot)?;
        Some((item, self.tabs.get(tab)?.at))
    }
}

/// What to send the shop: a tab's list, a buy, or a subscription started or stopped (no
/// amount, the action `toggleSubscription`).
#[derive(Debug, Clone, PartialEq)]
pub enum ShopOrder {
    List(String),
    Buy {
        loot: String,
        amount: i32,
        level: String,
        tab: String,
        category: String,
        /// A P.E.T. bought is named (the client asks for one); empty for anything else.
        pet_name: String,
    },
    Subscription {
        loot: String,
        tab: String,
        category: String,
    },
}

impl ShopOrder {
    pub fn message(self) -> Message {
        match self {
            Self::List(category) => Message::ShopItemListRequest(ShopItemListRequest { category }),
            Self::Buy {
                loot,
                amount,
                level,
                tab,
                category,
                pet_name,
            } => Message::ShopItemBuyRequest(ShopItemBuyRequest {
                action: "purchase".into(),
                category: tab,
                petName: pet_name,
                amount,
                level,
                lootId: loot,
                buyCategory: category,
            }),
            Self::Subscription {
                loot,
                tab,
                category,
            } => Message::ShopItemBuyRequest(ShopItemBuyRequest {
                action: "toggleSubscription".into(),
                category: tab,
                petName: String::new(),
                amount: 0,
                level: String::new(),
                lootId: loot,
                buyCategory: category,
            }),
        }
    }
}

/// Why a buy didn't go out (yet).
#[derive(Debug, Clone, PartialEq)]
pub enum NotYet {
    /// Another buy waits for its answer.
    Busy,
    /// The item failed lately; until then.
    BackingOff(Ms),
    /// The hour's purchases (of it, or in all) are spent.
    Capped,
    /// Its tab's list was asked for (or is being).
    Listing,
    /// No tab lists it.
    NotSold,
    /// Its purchase limit is spent.
    LimitSpent,
}

impl std::fmt::Display for NotYet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "another buy is waiting for its answer",
            Self::BackingOff(_) => "it failed lately",
            Self::Capped => "the hour's purchases are spent",
            Self::Listing => "listing the shop",
            Self::NotSold => "not in the shop",
            Self::LimitSpent => "its purchase limit is spent",
        })
    }
}

/// The buyer, for the bot's run.
#[derive(Default)]
pub struct Shop {
    /// When each tab's list was asked, and the last list asked (its tab, when).
    asked: BTreeMap<String, Ms>,
    switched: Option<(String, Ms)>,
    /// The buy waiting for its answer: the item, when, the answers counted then.
    pending: Option<(String, Ms, u32)>,
    /// Failures in a row by item, and when the last was.
    failed: BTreeMap<String, (u32, Ms)>,
    /// The purchases of the last hour (the item, when), oldest first; and all this run.
    recent: VecDeque<(String, Ms)>,
    bought: u32,
}

impl Shop {
    /// A new connection: nothing asked of it is answered now. A buy waiting may have gone
    /// through: it counts toward the day's caps.
    pub fn joined(&mut self) {
        self.asked.clear();
        self.switched = None;
        if let Some((loot, at, _)) = self.pending.take() {
            self.recent.push_back((loot, at));
        }
    }

    /// Settles the buy waiting, from the answers come; each tick.
    pub fn tick(&mut self, catalog: &Catalog, now: Ms) {
        let Some((loot, at, answers)) = self.pending.clone() else {
            return;
        };
        let answer = (catalog.answers > answers)
            .then_some(catalog.last.as_ref())
            .flatten();
        let (ok, when) = match answer {
            Some(a) => (a.ok && a.loot == loot, a.at),
            None if now >= at + ANSWER_TIMEOUT => {
                tracing::warn!("shop: no answer for {loot} after {ANSWER_TIMEOUT} ms");
                (false, now)
            }
            None => return,
        };
        self.pending = None;
        if ok {
            self.bought += 1;
            self.recent.push_back((loot.clone(), when));
            self.failed.remove(&loot);
        } else {
            let failures = self.failed.get(&loot).map_or(0, |f| f.0) + 1;
            self.failed.insert(loot, (failures, when));
        }
    }

    /// Purchases made this run.
    pub fn bought(&self) -> u32 {
        self.bought
    }

    /// Whether `loot` could be asked for now (nothing waiting, not backing off, not capped:
    /// [`ITEM_HOUR_CAP`] of it, or `limit` if more).
    fn free(&self, loot: &str, limit: Option<i32>, now: Ms) -> Result<(), NotYet> {
        if self.pending.is_some() {
            return Err(NotYet::Busy);
        }
        let item_cap = ITEM_HOUR_CAP.max(limit.and_then(|l| usize::try_from(l).ok()).unwrap_or(0));
        let hour = || (self.recent.iter()).filter(|(_, at)| now < at + HOUR);
        if hour().count() >= HOUR_CAP || hour().filter(|(l, _)| l == loot).count() >= item_cap {
            return Err(NotYet::Capped);
        }
        if let Some(&(failures, at)) = self.failed.get(loot) {
            let wait = (BACK_OFF << (failures - 1).min(10)).min(BACK_OFF_MOST);
            if now < at + wait {
                return Err(NotYet::BackingOff(at + wait));
            }
        }
        Ok(())
    }

    /// Asks for `tab`'s list unless it came lately or was just asked.
    pub fn refresh(&mut self, tab: &str, catalog: &Catalog, now: Ms, orders: &mut Orders) {
        self.refresh_since(tab, None, catalog, now, orders);
    }

    /// [`Self::refresh`], a list from before `since` (a buy it doesn't show yet) stale too.
    pub fn refresh_since(
        &mut self,
        tab: &str,
        since: Option<Ms>,
        catalog: &Catalog,
        now: Ms,
        orders: &mut Orders,
    ) {
        let fresh = (catalog.tabs.get(tab))
            .is_some_and(|t| since.is_none_or(|since| t.at > since) && now < t.at + LIST_STALE);
        if !fresh {
            self.list(tab, LIST_SPACING, now, orders);
        }
    }

    /// Asks for `tab`'s list, unless it was asked within `spacing` or any list just was.
    fn list(&mut self, tab: &str, spacing: Ms, now: Ms, orders: &mut Orders) -> bool {
        let recent = |at: Option<&Ms>, gap| !due(at.copied(), gap, now);
        let switched_at = self.switched.as_ref().map(|(_, at)| at);
        if recent(self.asked.get(tab), spacing) || recent(switched_at, SWITCH_SPACING) {
            return false;
        }
        self.asked.insert(tab.to_owned(), now);
        self.switched = Some((tab.to_owned(), now));
        orders.shop.push(ShopOrder::List(tab.to_owned()));
        true
    }

    /// One of `loot`: sent now, or why not. Not listed yet, its tab is (the
    /// likely one first); listed in a tab not open, that tab is opened; the buy goes on a later
    /// ask.
    pub fn buy(
        &mut self,
        loot: &str,
        catalog: &Catalog,
        now: Ms,
        orders: &mut Orders,
    ) -> Result<(), NotYet> {
        self.buy_some(loot, 1, catalog, now, orders).map(|_| ())
    }

    /// [`Self::buy`], `amount` of it at once (`ShopManager.buy(loot, n)`): no more than the item
    /// is sold at once, nor than its limit has left. Gives back how many were asked for.
    pub fn buy_some(
        &mut self,
        loot: &str,
        amount: i32,
        catalog: &Catalog,
        now: Ms,
        orders: &mut Orders,
    ) -> Result<i32, NotYet> {
        self.tick(catalog, now);
        // Drop the expired purchases, so the day's count stays short.
        while (self.recent.front()).is_some_and(|(_, at)| now >= at + HOUR) {
            self.recent.pop_front();
        }
        let limit = catalog.find(loot).and_then(|(_, item)| item.limit_max);
        self.free(loot, limit, now)?;
        let Some((tab, item)) = catalog.find(loot) else {
            let unlisted =
                (likely_tab(loot).into_iter().chain(TABS)).find(|t| !catalog.tabs.contains_key(*t));
            return match unlisted {
                Some(tab) => {
                    self.list(tab, LIST_SPACING, now, orders);
                    Err(NotYet::Listing)
                }
                None => Err(NotYet::NotSold),
            };
        };
        if item.limit_left == Some(0) {
            return Err(NotYet::LimitSpent);
        }
        // Another tab's list asked lately (this tick, maybe) and not come: the tab open is
        // about to change.
        if let Some((asked, at)) = &self.switched {
            let come = catalog.tabs.get(asked).is_some_and(|t| t.at >= *at);
            if asked != tab && (now < at + SWITCH_SPACING || !come && now < at + ANSWER_TIMEOUT) {
                return Err(NotYet::Listing);
            }
        }
        if catalog.open != tab {
            self.list(tab, SWITCH_SPACING, now, orders);
            return Err(NotYet::Listing);
        }
        let mut amount = amount.max(1);
        if item.max_amount > 0 {
            amount = amount.min(item.max_amount);
        }
        if let Some(left) = item.limit_left {
            amount = amount.min(left);
        }
        tracing::info!(
            "shop: buying {loot} x{amount} ({}) from the {tab} tab",
            item.cost
        );
        orders.shop.push(ShopOrder::Buy {
            loot: loot.to_owned(),
            amount,
            // An amount picked goes as the level too.
            level: if item.amounts {
                amount.to_string()
            } else {
                "1".into()
            },
            tab: tab.to_owned(),
            category: item.category.clone(),
            pet_name: String::new(),
        });
        self.pending = Some((loot.to_owned(), now, catalog.answers));
        Ok(amount)
    }
}

/// The tab an item is likely in, by its loot id.
pub fn likely_tab(loot: &str) -> Option<&'static str> {
    [
        ("booster_", "booster"),
        ("equipment_extra_", "extras"),
        ("ammunition_", "ammunition"),
        ("drone_", "drone"),
    ]
    .into_iter()
    .find_map(|(prefix, tab)| loot.starts_with(prefix).then_some(tab))
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::BaseStackCommand;

    const JP: &str = "equipment_extra_cpu_jp-01";

    fn list(catalog: &mut Catalog, tab: &str, items: &[(&str, i32, i32)], now: Ms) {
        let item_list = (items.iter())
            .map(|&(loot, limit_max, limit_amount)| {
                Some(Box::new(ShopItemCommand {
                    lootId: loot.into(),
                    category: "extras_cpu".into(),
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
        catalog.listed(&command, now);
    }

    fn answer(catalog: &mut Catalog, loot: &str, result: i32, now: Ms) {
        let command = ShopItemBuyCommand {
            lootId: loot.into(),
            resultId: result,
            realBuyAmount: 1,
            errorMessage: (result != 1).then(|| {
                Box::new(BaseStackCommand {
                    stringBasekey: "msg_not_enough_uridium".into(),
                    ..Default::default()
                })
            }),
            ..Default::default()
        };
        catalog.answered(&command, now);
    }

    fn buy(shop: &mut Shop, catalog: &Catalog, now: Ms) -> (Result<(), NotYet>, Vec<ShopOrder>) {
        let mut orders = Orders::default();
        let result = shop.buy(JP, catalog, now, &mut orders);
        (result, orders.shop)
    }

    #[test]
    fn a_refusal_without_the_items_id_is_the_last_buys() {
        // Seen live: `err_no_pearls` came with an empty `lootId`.
        let mut catalog = Catalog {
            asked: Some(JP.into()),
            ..Default::default()
        };
        answer(&mut catalog, "", 0, 5);
        let refused = catalog
            .answer(JP, 0)
            .expect("the refusal filed under the item asked");
        assert!(!refused.ok);
        assert_eq!(catalog.asked, None);
        assert!(catalog.answer("", 0).is_none());
    }

    #[test]
    fn it_lists_the_likely_tab_then_buys_from_it_open() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        let (result, sent) = buy(&mut shop, &catalog, 0);
        assert_eq!(result, Err(NotYet::Listing));
        assert_eq!(sent, vec![ShopOrder::List("extras".into())]);
        // Asked again soon: nothing more.
        assert_eq!(buy(&mut shop, &catalog, 1000).1, vec![]);
        list(&mut catalog, "extras", &[(JP, 0, 0)], 1500);
        let (result, sent) = buy(&mut shop, &catalog, 2000);
        assert_eq!(result, Ok(()));
        assert_eq!(
            sent,
            vec![ShopOrder::Buy {
                loot: JP.into(),
                amount: 1,
                level: "1".into(),
                tab: "extras".into(),
                category: "extras_cpu".into(),
                pet_name: String::new(),
            }]
        );
        let Message::ShopItemBuyRequest(request) = sent[0].clone().message() else {
            unreachable!()
        };
        assert_eq!(request.action, "purchase");
        // One at a time: busy until the answer.
        assert_eq!(buy(&mut shop, &catalog, 3000).0, Err(NotYet::Busy));
        answer(&mut catalog, JP, 1, 3500);
        assert!(catalog.answer(JP, 2000).is_some_and(|a| a.ok));
        assert_eq!(buy(&mut shop, &catalog, 4000).0, Ok(()));
        assert_eq!(shop.bought(), 1);
    }

    #[test]
    fn another_tab_open_is_opened_first() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 0, 0)], 0);
        list(&mut catalog, "booster", &[], 100);
        let (result, sent) = buy(&mut shop, &catalog, 5000);
        assert_eq!(result, Err(NotYet::Listing));
        assert_eq!(sent, vec![ShopOrder::List("extras".into())]);
    }

    #[test]
    fn a_failure_backs_off_doubling_and_a_silence_counts_as_one() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 0, 0)], 0);
        assert_eq!(buy(&mut shop, &catalog, 0).0, Ok(()));
        answer(&mut catalog, JP, 2, 500);
        assert_eq!(
            buy(&mut shop, &catalog, 1000).0,
            Err(NotYet::BackingOff(30_500))
        );
        assert_eq!(buy(&mut shop, &catalog, 30_500).0, Ok(()));
        // No answer in 10 s: the second failure, a minute's wait.
        assert_eq!(
            buy(&mut shop, &catalog, 40_500).0,
            Err(NotYet::BackingOff(100_500))
        );
        assert_eq!(shop.bought(), 0);
    }

    #[test]
    fn a_spent_limit_and_an_unsold_item_refuse() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 5, 0)], 0);
        assert_eq!(buy(&mut shop, &catalog, 0).0, Err(NotYet::LimitSpent));
        let mut orders = Orders::default();
        for tab in TABS {
            list(&mut catalog, tab, &[], 0);
        }
        let result = shop.buy("booster_prc-b00", &catalog, 0, &mut orders);
        assert_eq!(result, Err(NotYet::NotSold));
    }

    #[test]
    fn the_cap_is_per_item_and_hour() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 0, 0)], 0);
        shop.recent = (0..ITEM_HOUR_CAP)
            .map(|i| (JP.to_owned(), i as Ms))
            .collect();
        assert_eq!(buy(&mut shop, &catalog, 1000).0, Err(NotYet::Capped));
        // Another item still goes.
        let mut orders = Orders::default();
        let other = "booster_prc-b00";
        list(&mut catalog, "extras", &[(JP, 0, 0), (other, 0, 0)], 1000);
        assert_eq!(shop.buy(other, &catalog, 1000, &mut orders), Ok(()));
        shop.pending = None;
        // An hour after the first, one more of it goes.
        assert_eq!(buy(&mut shop, &catalog, HOUR).0, Ok(()));
        // All items together are capped too.
        shop.pending = None;
        shop.recent = (0..HOUR_CAP)
            .map(|i| (format!("x{i}"), HOUR + i as Ms))
            .collect();
        assert_eq!(buy(&mut shop, &catalog, HOUR + 1000).0, Err(NotYet::Capped));
    }

    #[test]
    fn a_daily_limit_above_the_cap_raises_it_for_its_item() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 400, 20)], 0);
        shop.recent = (0..ITEM_HOUR_CAP)
            .map(|i| (JP.to_owned(), i as Ms))
            .collect();
        assert_eq!(buy(&mut shop, &catalog, 1000).0, Ok(()));
        shop.pending = None;
        shop.recent = (0..400).map(|i| (JP.to_owned(), i as Ms)).collect();
        assert_eq!(buy(&mut shop, &catalog, 1000).0, Err(NotYet::Capped));
    }

    #[test]
    fn a_buy_waiting_at_a_new_connection_counts_toward_the_caps() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 0, 0)], 0);
        shop.recent = (1..ITEM_HOUR_CAP)
            .map(|i| (JP.to_owned(), i as Ms))
            .collect();
        assert_eq!(buy(&mut shop, &catalog, 1000).0, Ok(()));
        shop.joined();
        assert_eq!(shop.recent.len(), ITEM_HOUR_CAP);
        assert_eq!(buy(&mut shop, &catalog, 2000).0, Err(NotYet::Capped));
    }

    #[test]
    fn some_at_once_go_as_the_amount_and_level_within_the_limits() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        let lcb = "ammunition_laser_lcb-10";
        let command = ShopItemListCommand {
            category: "ammunition".into(),
            itemList: vec![Some(Box::new(ShopItemCommand {
                lootId: lcb.into(),
                category: "ammunition_laser".into(),
                amountsSelectable: "100,1000,10000".into(),
                maxAmount: 5000,
                ..Default::default()
            }))],
            ..Default::default()
        };
        catalog.listed(&command, 0);
        let mut orders = Orders::default();
        assert_eq!(
            shop.buy_some(lcb, 10_000, &catalog, 0, &mut orders),
            Ok(5000)
        );
        let ShopOrder::Buy { amount, level, .. } = &orders.shop[0] else {
            unreachable!()
        };
        assert_eq!((*amount, level.as_str()), (5000, "5000"));
        // A limit with 3 left: 3.
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 10, 3)], 0);
        let mut orders = Orders::default();
        assert_eq!(shop.buy_some(JP, 200, &catalog, 0, &mut orders), Ok(3));
    }

    #[test]
    fn no_buy_from_a_tab_while_another_is_being_listed() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        list(&mut catalog, "extras", &[(JP, 0, 0)], 0);
        // The booster tab asked this tick (Custom Events, say): extras won't stay open.
        let mut orders = Orders::default();
        shop.refresh("booster", &catalog, 10_000, &mut orders);
        assert_eq!(orders.shop, vec![ShopOrder::List("booster".into())]);
        assert_eq!(
            buy(&mut shop, &catalog, 10_000),
            (Err(NotYet::Listing), vec![])
        );
        // Its list not come after the spacing: still not.
        assert_eq!(buy(&mut shop, &catalog, 13_000).0, Err(NotYet::Listing));
        // Come: extras is opened again, then bought from.
        list(&mut catalog, "booster", &[], 13_500);
        let (result, sent) = buy(&mut shop, &catalog, 14_000);
        assert_eq!(result, Err(NotYet::Listing));
        assert_eq!(sent, vec![ShopOrder::List("extras".into())]);
        list(&mut catalog, "extras", &[(JP, 0, 0)], 14_500);
        assert_eq!(buy(&mut shop, &catalog, 15_000).0, Ok(()));
    }

    #[test]
    fn answers_and_purchases_are_kept_by_item() {
        let mut catalog = Catalog::default();
        answer(&mut catalog, JP, 1, 100);
        answer(&mut catalog, "booster_prc-b00", 2, 200);
        assert!(catalog.answer(JP, 0).is_some_and(|a| a.ok));
        assert_eq!(catalog.bought_at(JP), Some(100));
        assert_eq!(catalog.bought_at("booster_prc-b00"), None);
        answer(&mut catalog, JP, 2, 300);
        assert_eq!(catalog.bought_at(JP), Some(100));
    }

    #[test]
    fn a_stale_tab_is_listed_again() {
        let (mut shop, mut catalog) = (Shop::default(), Catalog::default());
        let mut orders = Orders::default();
        shop.refresh("booster", &catalog, 0, &mut orders);
        list(&mut catalog, "booster", &[], 100);
        shop.refresh("booster", &catalog, 60_000, &mut orders);
        shop.refresh("booster", &catalog, LIST_STALE + 100, &mut orders);
        assert_eq!(
            orders.shop,
            vec![
                ShopOrder::List("booster".into()),
                ShopOrder::List("booster".into())
            ]
        );
        // A list from before a buy is stale for it.
        let mut orders = Orders::default();
        list(&mut catalog, "booster", &[], LIST_STALE + 200);
        shop.refresh_since(
            "booster",
            Some(LIST_STALE + 300),
            &catalog,
            LIST_STALE + 40_000,
            &mut orders,
        );
        assert_eq!(orders.shop, vec![ShopOrder::List("booster".into())]);
    }
}
