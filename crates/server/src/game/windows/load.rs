//! Pages that read their data themselves, on each read of the page: the order its Refresh
//! sends, when it opens without its data or with data over a minute old, then while it shows
//! only when the data went stale. Missing data that got no answer isn't asked again while the
//! page shows: the page says so, and its Refresh or a new opening asks again. The actions keep
//! their own throttles (the clan's record, stations and log); the shop's lists keep its spacing.

use super::{act_at, due};
use crate::api::{
    AssemblyAction, ClanAction, GameWindow, GatesAction, HangarAction, NovaAction, ShopAction,
    SkylabAction, VoucherAction, WindowAction,
};
use crate::game::bot::Orders;
use crate::game::world::{Ms, World};

/// Reads of a page this close together are one opening of it.
const SAME_OPENING: Ms = 5_000;
/// On opening, data older than this is read again…
const OLD_ON_OPEN: Ms = 60_000;
/// …and while it shows, older than this.
const STALE: Ms = 300_000;
/// Data asked for and not come: asked again on a new opening after this.
const REOPEN: Ms = 10_000;
/// A DarkShop tab asked and not listed: the next one is asked, this one again after this.
const TAB_RETRY: Ms = 60_000;
/// Any shop list (it opens its tab) at most this often.
const SHOP_GAP: Ms = 2_500;

/// A page's read answered this long after asking, or it's taken as unanswered…
pub const NO_ANSWER: Ms = 30_000;
/// …the clan record's this long. The game server holds it: measured live (2026-12), asks
/// sent at once got their answers 59 to 128 s later, several asks answered in the same
/// millisecond, and now and then one not at all; the bases, asked the same way, came in 0.4 s.
const CLAN_NO_ANSWER: Ms = 120_000;
/// Data with no time counts as being read this long after asking.
const HELD_ASKING: Ms = 3_000;

/// What a page has of its data: none, as of a time (below zero: read before the clock started,
/// restored after a restart), or some with no time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Data {
    Missing,
    At(i64),
    Held,
}

/// How a page reads its data: the ask's name (pages that read the same data share it), the
/// order (the page's Refresh), and what the page has.
pub struct Load {
    pub key: String,
    pub action: WindowAction,
    pub data: Data,
}

/// How a page's read stands: being asked (no answer yet), unanswered, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    No,
    Waiting,
    Unanswered,
}

impl Load {
    /// How long its read may take before it counts as unanswered.
    fn no_answer(&self) -> Ms {
        if self.key == "clan" {
            CLAN_NO_ANSWER
        } else {
            NO_ANSWER
        }
    }

    /// Whether the last ask (`asked`) still waits for its answer at `now`.
    pub fn asked(&self, asked: Option<Ms>, now: Ms) -> Asked {
        let Some(asked) = asked else {
            return Asked::No;
        };
        let after = match self.data {
            Data::Missing => true,
            Data::At(at) => asked as i64 > at,
            Data::Held => now < asked + HELD_ASKING,
        };
        if !after {
            Asked::No
        } else if now < asked + self.no_answer() {
            Asked::Waiting
        } else {
            Asked::Unanswered
        }
    }
}

/// The name a Refresh's read goes by (see [`source`]), so a Refresh by hand counts as one.
pub fn key_of(action: &WindowAction) -> Option<String> {
    use WindowAction as A;
    Some(match action {
        A::Hangar(HangarAction::HangarList) => "hangar".into(),
        A::Hangar(HangarAction::WarpRefresh) => "warp".into(),
        A::Gates(GatesAction::GgInfo) => "gg".into(),
        A::Gates(GatesAction::DispatchList) => "dispatch".into(),
        A::Gates(GatesAction::GateList) => "gateDispatch".into(),
        A::Assembly(AssemblyAction::AssemblyRefresh) => "assembly".into(),
        A::Skylab(SkylabAction::Refresh) => "skylab".into(),
        A::Nova(NovaAction::Refresh) => "nova".into(),
        A::Shop(ShopAction::ShopList { tab }) => format!("shop:{tab}"),
        A::Shop(ShopAction::AuctionList) => "auction".into(),
        A::Vouchers(VoucherAction::VouchersRefresh) => "vouchers".into(),
        A::Clan(ClanAction::Refresh) => "clan".into(),
        A::Clan(ClanAction::Stations) => "clanStations".into(),
        A::Clan(ClanAction::Log { more: false }) => "clanLog".into(),
        _ => return None,
    })
}

/// The orders that read `window`'s data now, if it needs reading (see the module).
pub fn load(window: GameWindow, world: &mut World, now: Ms) -> Option<Orders> {
    // The Equipment page reads its fit on its own terms: on opening, and again after a change.
    if window == GameWindow::Equipment {
        return super::fetch_fit(world, now);
    }
    // An opening the read couldn't go out on (the shop busy, an ask throttled) is the next
    // read's opening still.
    if matches!(window, GameWindow::Shop | GameWindow::DarkShop) && shop_busy(world, now) {
        return None;
    }
    let last = world.seen.viewed.get(&window).copied();
    let opened = last.is_none_or(|at| now > at + SAME_OPENING);
    let Some(Load { key, action, data }) = source(window, world, now) else {
        world.seen.viewed.insert(window, now);
        return None;
    };
    let free = |gap| due(world.seen.loads.get(&key).copied(), gap, now);
    let old = if opened { OLD_ON_OPEN } else { STALE };
    let want = match data {
        // The DarkShop reads its tabs one after another while it shows.
        Data::Missing => (opened || window == GameWindow::DarkShop) && free(REOPEN),
        Data::At(at) => now as i64 >= at + old as i64 && free(old),
        Data::Held => free(old),
    };
    if !want {
        world.seen.viewed.insert(window, now);
        return None;
    }
    tracing::debug!("in-game window {window:?}: reading {key}");
    let orders = act_at(action, world, now)
        .inspect_err(|why| tracing::debug!("in-game window {window:?}: {why}"))
        .ok()?;
    world.seen.viewed.insert(window, now);
    Some(orders)
}

/// How `window` reads its data, if it reads any itself.
pub fn source(window: GameWindow, world: &World, now: Ms) -> Option<Load> {
    use GameWindow as W;
    let at = |t: Option<Ms>| t.map_or(Data::Missing, |t| Data::At(t as i64));
    let read = |t: Option<crate::game::clan::Read>| t.map_or(Data::Missing, Data::At);
    let act = |key: &str, action: WindowAction, data| {
        Some(Load {
            key: key.into(),
            action,
            data,
        })
    };
    let in_clan = world.hero.as_ref().is_some_and(|h| h.clan_id != 0) && !world.clan.clanless;
    let clan = &world.clan;
    match window {
        // The roster first, then the flown ship's fit, as Auto Loadout's look reads them.
        W::Equipment => None,
        W::Hangar => act(
            "hangar",
            HangarAction::HangarList.into(),
            at(world.hangar_ships_at),
        ),
        W::Warp => act(
            "warp",
            HangarAction::WarpRefresh.into(),
            at(world.seen.warp.as_ref().map(|o| o.at)),
        ),
        W::GalaxyGates => act("gg", GatesAction::GgInfo.into(), at(world.gg.info_at)),
        // The upgrades come with the recipes.
        W::Assembly | W::AssemblyUpgrade => act(
            "assembly",
            AssemblyAction::AssemblyRefresh.into(),
            if world.recipes.is_empty() {
                Data::Missing
            } else {
                Data::Held
            },
        ),
        W::Skylab => act(
            "skylab",
            SkylabAction::Refresh.into(),
            at(world.skylab.main_at),
        ),
        W::Nova => act("nova", NovaAction::Refresh.into(), at(world.nova.roster_at)),
        W::Dispatch => act(
            "dispatch",
            GatesAction::DispatchList.into(),
            at(world.dispatch.list_at),
        ),
        W::GateDispatch => act(
            "gateDispatch",
            GatesAction::GateList.into(),
            at(world.dispatch.gates_at),
        ),
        // The tab open (the last listed); the page's other tabs ask for theirs when picked.
        W::Shop => {
            let shop = &world.shop;
            let tab = if shop.open.is_empty() {
                "ammunition"
            } else {
                &shop.open
            };
            let data = at(shop.tabs.get(tab).map(|t| t.at));
            let action = ShopAction::ShopList { tab: tab.into() };
            act(&format!("shop:{tab}"), action.into(), data)
        }
        // Every tab, one at a time: the first not listed, then the oldest.
        W::DarkShop => {
            let shop = &world.shop;
            let tabs = crate::game::shop::TABS;
            let asked = |tab: &str| world.seen.loads.get(&format!("shop:{tab}")).copied();
            let (tab, data) = if tabs.iter().all(|t| shop.tabs.contains_key(*t)) {
                let (tab, t) = (shop.tabs.iter()).min_by_key(|(_, t)| t.at)?;
                (tab.as_str(), Data::At(t.at as i64))
            } else {
                let tab = (tabs.iter())
                    .find(|t| !shop.tabs.contains_key(**t) && due(asked(t), TAB_RETRY, now))?;
                (*tab, Data::Missing)
            };
            let action = ShopAction::ShopList { tab: tab.into() };
            act(&format!("shop:{tab}"), action.into(), data)
        }
        // A round over: its results come with the next list.
        W::Auction => act(
            "auction",
            ShopAction::AuctionList.into(),
            if world.auction.round_ended(now) {
                Data::Missing
            } else {
                at(world.auction.at)
            },
        ),
        W::Vouchers => act(
            "vouchers",
            VoucherAction::VouchersRefresh.into(),
            at(world.seen.vouchers.as_ref().map(|(_, at)| *at)),
        ),
        W::Clan | W::ClanMembers | W::ClanApplications | W::ClanDiplomacy if in_clan => act(
            "clan",
            ClanAction::Refresh.into(),
            read(clan.record.as_ref().map(|c| c.at)),
        ),
        W::ClanBases if in_clan => act(
            "clanStations",
            ClanAction::Stations.into(),
            read(clan.bases.as_ref().map(|b| b.at)),
        ),
        W::ClanBasesLogs if in_clan => act(
            "clanLog",
            ClanAction::Log { more: false }.into(),
            read(clan.log.as_ref().map(|l| l.at)),
        ),
        W::Starmap => act(
            "clanStations",
            ClanAction::Stations.into(),
            at(world.cbs.starmap_at),
        ),
        // Sent by the game by itself (the item bar, inventory, boosters, P.E.T., quests, the
        // client's bars and settings), seen on the map (a station), or asked by hand (a clan
        // search).
        _ => None,
    }
}

/// A shop list asked a moment ago, by any page.
fn shop_busy(world: &World, now: Ms) -> bool {
    (world.seen.loads.iter()).any(|(key, at)| key.starts_with("shop:") && now < at + SHOP_GAP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::shop::{TABS, Tab};

    fn on_map() -> World {
        let mut world = World::default();
        world.apply(
            &orbiter_protocol::Message::ShipInitializationCommand(
                orbiter_protocol::ShipInitializationCommand {
                    userId: 7,
                    mapId: 1,
                    ..Default::default()
                },
            ),
            0,
        );
        world
    }

    fn asks(window: GameWindow, world: &mut World, now: Ms) -> bool {
        load(window, world, now).is_some()
    }

    #[test]
    fn a_page_reads_its_missing_data_on_opening_then_again_only_if_none_came() {
        let mut world = on_map();
        // Opened: asked.
        let orders = load(GameWindow::Dispatch, &mut world, 0).unwrap();
        assert!(!orders.dispatch.is_empty());
        // Read each second while it shows: not again (no answer is said, its Refresh at hand).
        for t in (1..90).map(|s| s * 1000) {
            assert!(!asks(GameWindow::Dispatch, &mut world, t), "{t}");
        }
        // Closed, then opened 12 s later: asked again at once.
        assert!(asks(GameWindow::Dispatch, &mut world, 101_000));
    }

    #[test]
    fn data_come_is_read_again_on_opening_after_a_minute_and_while_shown_after_five() {
        let mut world = on_map();
        world.dispatch.list_at = Some(0);
        // Fresh: not asked on opening.
        assert!(!asks(GameWindow::Dispatch, &mut world, 10_000));
        // Shown on: not at a minute old, at five.
        for t in (11..300).map(|s| s * 1000) {
            assert!(!asks(GameWindow::Dispatch, &mut world, t), "{t}");
        }
        assert!(asks(GameWindow::Dispatch, &mut world, 300_000));
        // The answer comes; closed, and opened over a minute after it: read again.
        world.dispatch.list_at = Some(301_000);
        assert!(!asks(GameWindow::Dispatch, &mut world, 302_000));
        assert!(asks(GameWindow::Dispatch, &mut world, 370_000));
    }

    #[test]
    fn data_with_no_time_is_read_once_on_opening() {
        let mut world = on_map();
        world
            .recipes
            .insert("x".into(), crate::game::world::Recipe::Available);
        assert!(asks(GameWindow::Assembly, &mut world, 0));
        assert!(!asks(GameWindow::Assembly, &mut world, 1_000));
        // The Upgrade page reads the same: not again.
        assert!(!asks(GameWindow::AssemblyUpgrade, &mut world, 2_000));
        assert!(asks(GameWindow::Assembly, &mut world, 70_000));
    }

    #[test]
    fn the_clan_pages_read_only_in_a_clan_and_keep_the_records_throttle() {
        let mut world = on_map();
        assert!(!asks(GameWindow::Clan, &mut world, 0));
        world.hero.as_mut().unwrap().clan_id = 77;
        assert!(asks(GameWindow::ClanMembers, &mut world, 10_000));
        // The members page shares the record: no second ask on another page.
        assert!(!asks(GameWindow::Clan, &mut world, 11_000));
        // A clan search is asked by hand.
        assert!(!asks(GameWindow::ClanFind, &mut world, 0));
    }

    #[test]
    fn the_dark_shop_lists_every_tab_one_at_a_time() {
        let mut world = on_map();
        let list = |o: Orders| o.shop;
        use crate::game::shop::ShopOrder;
        assert_eq!(
            list(load(GameWindow::DarkShop, &mut world, 0).unwrap()),
            vec![ShopOrder::List(TABS[0].into())]
        );
        // Not within the shop's spacing, then the next tab, the first one's answer not come.
        assert!(!asks(GameWindow::DarkShop, &mut world, 1_000));
        assert_eq!(
            list(load(GameWindow::DarkShop, &mut world, 3_000).unwrap()),
            vec![ShopOrder::List(TABS[1].into())]
        );
        // All listed and fresh: nothing.
        for (i, tab) in TABS.iter().enumerate() {
            world.shop.tabs.insert(
                (*tab).into(),
                Tab {
                    items: vec![],
                    at: 4_000 + i as Ms,
                },
            );
        }
        assert!(!asks(GameWindow::DarkShop, &mut world, 6_000));
        // Stale: the oldest first.
        assert_eq!(
            list(load(GameWindow::DarkShop, &mut world, 400_000).unwrap()),
            vec![ShopOrder::List(TABS[0].into())]
        );
    }

    #[test]
    fn pages_the_game_fills_by_itself_ask_nothing() {
        let mut world = on_map();
        for w in [
            GameWindow::Inventory,
            GameWindow::HeroItems,
            GameWindow::Boosters,
            GameWindow::Pet,
            GameWindow::Quests,
            GameWindow::UrgentQuest,
            GameWindow::BattleStation,
            GameWindow::Windows,
            GameWindow::Logout,
        ] {
            assert!(!asks(w, &mut world, 0), "{w:?}");
        }
    }
}
