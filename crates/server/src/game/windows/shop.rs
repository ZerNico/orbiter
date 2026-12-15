//! The Shop, Dark Shop, Boosters and Auction pages.

use orbiter_protocol::Message;

use super::parts::{
    age, cards, chip, coin, credits, empty, loading, menu, number, primary, table, uridium,
};
use crate::api::Look;
use crate::api::{
    Cell, Coin, Fill, InputKind, Item, Kpi, Line, Money, Section, ShopAction, Tab, Timer, Tone,
    WindowPage,
};
use crate::game::behaviours::auction::AuctionOrder;
use crate::game::bot::Orders;
use crate::game::fmt::{ago, capital, item_name, left, thousands};
use crate::game::shop::ShopOrder;
use crate::game::world::{Ms, World, secs_left};

pub(super) fn auction(page: &mut WindowPage, world: &World, now: Ms) {
    page.wallet.push(credits(world));
    if world.auction.at.is_none() && world.auction.lots.is_empty() {
        page.state = loading("Reading the auction…", 3, Look::Table);
        return;
    }
    let at = world.auction.at.unwrap_or(now);
    page.age = age("list", at, now);
    if let Some((_, false, why)) = &world.auction.answer {
        page.notice = Some(format!("Last bid refused: {why:?}"));
    }
    let wallet = world.credits();
    let mut leading = 0;
    let mut outbid = 0;
    let lots = (world.auction.lots.iter())
        .map(|l| {
            let lead = l.mine > 0 && l.mine >= l.highest;
            let mut it = Item::new(format!("{}|{}", l.loot, l.kind), item_name(&l.loot))
                .of(&l.loot)
                .sub(capital(&l.group))
                .group(l.kind.clone());
            it.meta.push(("Highest".into(), thousands(l.highest)));
            it.meta.push((
                "Mine".into(),
                if l.mine > 0 {
                    thousands(l.mine)
                } else {
                    "–".into()
                },
            ));
            if lead {
                leading += 1;
                it = it.tone(Tone::Ok).chip("Leading", Tone::Ok);
            } else {
                if l.mine > 0 {
                    outbid += 1;
                    it = it.tone(Tone::Warn).chip("Outbid", Tone::Warn);
                }
                let next = l.highest + (l.highest / 50).max(10_000);
                let mut bid = number(
                    "price",
                    None,
                    next,
                    l.highest + 1,
                    Some(i64::from(i32::MAX)),
                );
                if let InputKind::Number { each, have, .. } = &mut bid.kind {
                    *each = Some(Money {
                        coin: Coin::Credits,
                        amount: 1.0,
                    });
                    *have = Some(wallet);
                }
                it = it.act(
                    primary(
                        "Bid",
                        ShopAction::AuctionBid {
                            loot: l.loot.clone(),
                            kind: l.kind.clone(),
                            price: 0,
                        },
                    )
                    .with(bid),
                );
            }
            if let Some(price) = l.buy_now {
                it = it.act(menu(
                    &format!("Quick buy · {}", thousands(price)),
                    ShopAction::AuctionQuickBuy {
                        loot: l.loot.clone(),
                        kind: l.kind.clone(),
                    },
                ));
            }
            it
        })
        .collect();
    let mut section = Section::new("Lots", cards(3), lots, "No lots in this auction");
    section.count = Some(format!("Leading {leading} · Outbid {outbid}"));
    section.tabs = (["hour", "day", "week"].iter().zip(world.auction.left))
        .enumerate()
        .map(|(i, (kind, s))| Tab {
            id: (*kind).into(),
            label: format!("{} · {}", capital(kind), left(secs_left(s, at, now))),
            on: i == 0,
            act: None,
            switch: false,
        })
        .collect();
    page.sections.push(section);
    page.sections.push(results(world));
}

/// The last rounds' results, a tab per slot: the item, the winner and the price; ours marked.
fn results(world: &World) -> Section {
    let me = world.hero_id().filter(|&id| id != 0);
    let mut won = 0;
    let rows = (world.auction.results.iter())
        .map(|r| {
            let mine = me == Some(r.winner_id);
            let winner = if r.winner.is_empty() {
                Cell::text("–")
            } else if mine {
                won += 1;
                Cell::text(&r.winner).tone(Tone::Ok)
            } else {
                Cell::text(&r.winner)
            };
            let mut it = Item::new(format!("{}|{}", r.loot, r.kind), item_name(&r.loot))
                .cells(vec![
                    Cell::text(item_name(&r.loot)).of(&r.loot),
                    winner,
                    Cell::text(thousands(r.price)).mono(),
                ])
                .group(r.kind.clone());
            if mine {
                it = it.tone(Tone::Ok).chip("Won", Tone::Ok);
            }
            it
        })
        .collect();
    let mut section = Section::new(
        "Last results",
        table(&[("Item", false), ("Winner", false), ("Price", true)]),
        rows,
        "No results in this list",
    )
    .count(format!("Won {won}"));
    section.tabs = (["hour", "day", "week"].iter().enumerate())
        .map(|(i, kind)| Tab {
            id: (*kind).into(),
            label: format!("Last {kind}"),
            on: i == 0,
            act: None,
            switch: false,
        })
        .collect();
    section
}

pub(super) fn boosters(page: &mut WindowPage, world: &World, now: Ms) {
    let mut running: Vec<(&String, i64)> = (world.boosters.keys())
        .filter_map(|loot| Some((loot, world.booster_left(loot, now)?)))
        .collect();
    running.sort_by_key(|(_, s)| *s);
    for (kind, v) in world.boosted.iter().filter(|(_, v)| **v != 0.0) {
        page.kpis
            .push(Kpi::new(&capital(kind), format!("+{}%", (*v * 100.0).round())).tone(Tone::Ok));
    }
    if let Some((_, s)) = running.first() {
        page.kpis
            .push(Kpi::new("Ends first", left(*s)).tone(if *s < 900 {
                Tone::Warn
            } else {
                Tone::None
            }));
    }
    let cards_ = (running.iter())
        .map(|(loot, s)| {
            let mut it = Item::new(loot, item_name(loot)).of(loot);
            if let Some((c, f)) = crate::game::behaviours::assembly::booster_boost(loot) {
                it.subtitle = Some(format!("{} · +{f}%", capital(&c.to_lowercase())));
            }
            it.timer = Some(Timer {
                left_s: *s,
                total_s: None,
            });
            it
        })
        .collect();
    page.sections
        .push(Section::new("Running", cards(3), cards_, "No booster running").count(running.len()));
}

pub(super) fn shop(page: &mut WindowPage, world: &World, now: Ms) {
    let shop = &world.shop;
    page.wallet.push(credits(world));
    page.wallet.push(uridium(world));
    if let Some(t) = shop.tabs.get(&shop.open) {
        page.age = age("list", t.at, now);
    }
    if let Some(a) = shop.last.as_ref().filter(|a| !a.ok) {
        page.notice = Some(format!("{} refused: {}", item_name(&a.loot), a.why));
    }
    let wallet = |c: Coin| {
        world.hero.as_ref().map_or(0, |h| match c {
            Coin::Credits => h.credits,
            Coin::Uridium => h.uridium,
        })
    };
    let mut items = Vec::new();
    for (tab, t) in &shop.tabs {
        for i in t.items.iter().filter(|i| !i.payment) {
            let price = (i.price)
                .zip(coin(&i.currency))
                .map(|(amount, coin)| Money { coin, amount });
            let mut it = Item::new(format!("{tab}|{}", i.loot), item_name(&i.loot))
                .of(&i.loot)
                .group(tab.clone());
            it.price = price;
            if price.is_none() && !i.cost.is_empty() {
                it.subtitle = Some(i.cost.clone());
            }
            let mut most = (i.max_amount > 0).then_some(i64::from(i.max_amount));
            if let (Some(left), Some(max)) = (i.limit_left, i.limit_max) {
                it.lines.push(Line {
                    label: "Left".into(),
                    fill: Some(Fill {
                        have: left.into(),
                        need: max.into(),
                        tone: Tone::Warn,
                    }),
                    ..Line::default()
                });
                most = Some(most.map_or(left.into(), |m: i64| m.min(left.into())));
            }
            let mut amount = number("amount", None, 1, 1, most.filter(|m| *m > 0));
            if let (InputKind::Number { each, have, .. }, Some(p)) = (&mut amount.kind, price) {
                *each = Some(p);
                *have = Some(wallet(p.coin));
            }
            let limit = (i.limit_left == Some(0)).then_some("Limit reached");
            if limit.is_some() {
                it.tone = Tone::Mute;
            }
            let buy = primary(
                "Buy",
                ShopAction::ShopBuy {
                    loot: i.loot.clone(),
                    tab: tab.clone(),
                    amount: 1,
                },
            );
            it = it.act(match limit {
                Some(why) => buy.off(Some(why)),
                None if i.amounts || i.max_amount != 1 => buy.with(amount),
                None => buy,
            });
            if i.subscribed || i.subscribable {
                it = it.act(menu(
                    if i.subscribed {
                        "Unsubscribe"
                    } else {
                        "Subscribe"
                    },
                    ShopAction::ShopSubscription {
                        loot: i.loot.clone(),
                        tab: tab.clone(),
                    },
                ));
            }
            items.push(it);
        }
    }
    let mut s = Section::new("", cards(3), items, "No list for this tab yet");
    s.tabs = (crate::game::shop::TABS.iter())
        .map(|tab| Tab {
            id: (*tab).into(),
            label: capital(tab),
            on: if shop.open.is_empty() {
                *tab == "ammunition"
            } else {
                shop.open == *tab
            },
            act: Some(primary(
                "Load list",
                ShopAction::ShopList { tab: (*tab).into() },
            )),
            switch: false,
        })
        .collect();
    page.sections.push(s);
    if let Some(a) = shop.last.as_ref().filter(|a| a.ok) {
        page.foot = Some(format!(
            "Last purchase {}: {} {}",
            ago(a.at, now),
            thousands(a.amount.into()),
            item_name(&a.loot)
        ));
    }
}

pub(super) fn dark_shop(page: &mut WindowPage, world: &World) {
    page.chip = Some(chip("read only", Tone::None));
    for (tab, t) in &world.shop.tabs {
        let rows: Vec<Item> = (t.items.iter())
            .filter(|i| i.payment)
            .map(|i| {
                Item::new(&i.loot, item_name(&i.loot)).cells(vec![
                    Cell::text(item_name(&i.loot)).of(&i.loot),
                    Cell::text(i.loot.clone()).mono().tone(Tone::Mute),
                    Cell::text(i.cost.clone()),
                ])
            })
            .collect();
        if !rows.is_empty() {
            let count = rows.len();
            page.sections.push(
                Section::new(
                    &capital(tab),
                    table(&[("Item", false), ("Loot id", false), ("Price", true)]),
                    rows,
                    "",
                )
                .count(count),
            );
        }
    }
    if page.sections.is_empty() {
        let listed = (crate::game::shop::TABS.iter()).all(|t| world.shop.tabs.contains_key(*t));
        page.state = if listed {
            empty("No real-money items")
        } else {
            loading("Reading the shop lists…", 0, Look::Table)
        };
    }
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: ShopAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    use ShopAction as A;
    match action {
        A::AuctionList => orders.auction.push(AuctionOrder::List),
        A::AuctionQuickBuy { loot, kind } => {
            let lot = (world.auction.lots.iter())
                .find(|l| l.loot == loot && l.kind == kind)
                .ok_or("No longer listed: Refresh")?;
            if lot.buy_now.is_none() {
                return Err("No instant buy on this lot".into());
            }
            orders.requests.push(Message::AuctionQuickBuyRequest(
                orbiter_protocol::AuctionQuickBuyRequest {
                    r#type: kind,
                    lootId: loot,
                },
            ));
        }
        A::AuctionBid { loot, kind, price } => {
            if price <= 0 {
                return Err("Bid more than nothing".into());
            }
            orders.auction.push(AuctionOrder::Bid {
                loot,
                kind,
                price: i64::from(price),
            });
        }
        A::ShopList { tab } => orders.shop.push(ShopOrder::List(tab)),
        A::ShopBuy { loot, tab, amount } => {
            let item = (world.shop.tabs.get(&tab))
                .and_then(|t| t.items.iter().find(|i| i.loot == loot))
                .ok_or("Not in the tab's list: Load list first")?;
            let mut amount = amount.max(1);
            if item.max_amount > 0 {
                amount = amount.min(item.max_amount);
            }
            if let Some(left) = item.limit_left {
                if left == 0 {
                    return Err("Its limit is reached".into());
                }
                amount = amount.min(left);
            }
            let level = if item.amounts {
                amount.to_string()
            } else {
                "1".into()
            };
            let category = item.category.clone();
            let pet_name = if loot.starts_with("pet_pet") {
                pet_name(world.hero.as_ref().map_or("", |h| h.name.as_str()))
            } else {
                String::new()
            };
            // A buy goes for the tab open: opened first if another is.
            if world.shop.open != tab {
                orders.shop.push(ShopOrder::List(tab.clone()));
            }
            world.shop.asked = Some(loot.clone());
            orders.shop.push(ShopOrder::Buy {
                loot,
                amount,
                level,
                tab,
                category,
                pet_name,
            });
        }
        A::ShopSubscription { loot, tab } => {
            let item = (world.shop.tabs.get(&tab))
                .and_then(|t| t.items.iter().find(|i| i.loot == loot))
                .ok_or("Not in the tab's list: Load list first")?;
            if !item.subscribable {
                return Err("The server offers no subscription for it".into());
            }
            let category = item.category.clone();
            // The toggle goes for the tab open: opened first if another is.
            if world.shop.open != tab {
                orders.shop.push(ShopOrder::List(tab.clone()));
            }
            world.shop.asked = Some(loot.clone());
            orders.shop.push(ShopOrder::Subscription {
                loot,
                tab,
                category,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::windows::act;

    #[test]
    fn a_subscription_is_toggled_on_its_tab() {
        use crate::game::shop::{ShopItem, Tab};
        let mut world = World::default();
        let toggle = || ShopAction::ShopSubscription {
            loot: "booster_x".into(),
            tab: "booster".into(),
        };
        assert!(act(toggle(), &mut world).is_err());
        world.shop.tabs.insert(
            "booster".into(),
            Tab {
                items: vec![ShopItem {
                    loot: "booster_x".into(),
                    category: "boosters".into(),
                    ..Default::default()
                }],
                at: 0,
            },
        );
        assert_eq!(
            act(toggle(), &mut world).unwrap_err(),
            "The server offers no subscription for it"
        );
        world.shop.tabs.get_mut("booster").unwrap().items[0].subscribable = true;
        // Another tab open: this one's listed first.
        world.shop.open = "extras".into();
        let orders = act(toggle(), &mut world).unwrap();
        assert_eq!(orders.shop[0], ShopOrder::List("booster".into()));
        assert_eq!(
            orders.shop[1].clone().message(),
            Message::ShopItemBuyRequest(orbiter_protocol::ShopItemBuyRequest {
                lootId: "booster_x".into(),
                amount: 0,
                level: String::new(),
                category: "booster".into(),
                petName: String::new(),
                buyCategory: "boosters".into(),
                action: "toggleSubscription".into(),
            })
        );
        world.shop.open = "booster".into();
        let orders = act(toggle(), &mut world).unwrap();
        assert_eq!(orders.shop.len(), 1);
    }

    #[test]
    fn the_last_results_show_per_slot_with_ours_marked() {
        use crate::api::{AuctionResultView, GameWindow};
        use crate::game::testing::with_hero;
        use crate::game::windows::{load, testing::*, view};
        use orbiter_protocol::{AuctionHistoryCommand, AuctionListCommand};
        let mut world = with_hero(orbiter_protocol::ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        // No list yet: the page asks for one, then not again right away.
        let list = |w: &mut World, now| load(GameWindow::Auction, w, now).map(|o| o.auction);
        assert_eq!(list(&mut world, 0), Some(vec![AuctionOrder::List]));
        assert_eq!(list(&mut world, 1000), None);
        let result = |loot: &str, kind: &str, price, by, name: &str| {
            Some(Box::new(AuctionHistoryCommand {
                lootId: loot.into(),
                r#type: kind.into(),
                group: "ships".into(),
                currendBid: price,
                winnerId: by,
                winnerName: name.into(),
                ..Default::default()
            }))
        };
        world.apply(
            &Message::AuctionListCommand(AuctionListCommand {
                historyList: vec![
                    result("ship_goliath", "hour", 1_250_000, 7, "pilot"),
                    result("ship_vengeance", "day", 9_000_000, 3, "rival"),
                ],
                hourSubSec: 100,
                daySubSec: 5000,
                weekSubSec: 50_000,
                ..Default::default()
            }),
            2000,
        );
        let v = view(GameWindow::Auction, &world, None, &context(), 3000);
        let won = item(&v, "ship_goliath|hour");
        assert_eq!(won.chip.as_ref().map(|c| c.text.as_str()), Some("Won"));
        let cells =
            |i: &crate::api::Item| i.cells.iter().map(|c| c.text.clone()).collect::<Vec<_>>();
        assert_eq!(cells(won), ["GOLIATH", "pilot", "1,250,000"]);
        let lost = item(&v, "ship_vengeance|day");
        assert_eq!(
            (lost.chip.is_none(), lost.group.as_deref()),
            (true, Some("day"))
        );
        let section = v
            .page
            .sections
            .iter()
            .find(|s| s.title == "Last results")
            .unwrap();
        assert_eq!(section.count.as_deref(), Some("Won 1"));
        assert_eq!(
            world.details(3000).auction_results[0],
            AuctionResultView {
                loot: "ship_goliath".into(),
                kind: "hour".into(),
                group: "ships".into(),
                winner: "pilot".into(),
                price: 1_250_000,
                mine: true,
            }
        );
        // Mid-round: no list; the hour over: the list, for its results.
        assert_eq!(list(&mut world, 60_000), None);
        assert_eq!(list(&mut world, 102_000), Some(vec![AuctionOrder::List]));
    }
}

/// A P.E.T.'s name from the pilot's: its letters and digits, at most 12, "Buddy" with none.
fn pet_name(pilot: &str) -> String {
    let name: String = (pilot.chars())
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    if name.len() < 3 { "Buddy".into() } else { name }
}

#[cfg(test)]
mod pet_name_tests {
    use super::pet_name;

    #[test]
    fn a_pet_is_named_after_the_pilot_in_letters_and_digits() {
        assert_eq!(pet_name("Lichtbogen77"), "Lichtbogen77");
        assert_eq!(pet_name("-=Spannungsabfall77=-"), "Spannungsabf");
        assert_eq!(pet_name("×Ɗι×"), "Buddy");
    }
}
