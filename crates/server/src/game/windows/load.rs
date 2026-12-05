//! Pages that read their data themselves, on each read of the page: the order its Refresh
//! sends, when it opens without its data or with data over a minute old, then while it shows
//! only when no answer came in a minute or the data went stale. The actions keep their own throttles (the
//! clan's record, stations and log); the shop's lists keep its spacing.

use super::{act_at, due};
use crate::api::{
    AssemblyAction, ClanAction, GameWindow, GatesAction, HangarAction, NovaAction, ShopAction,
    SkylabAction, VoucherAction, WindowAction,
};
use crate::game::behaviours::auto_loadout::EquipOrder;
use crate::game::bot::Orders;
use crate::game::world::{Ms, World};

/// Reads of a page this close together are one opening of it.
const SAME_OPENING: Ms = 5_000;
/// On opening, data older than this is read again…
const OLD_ON_OPEN: Ms = 60_000;
/// …and while it shows, older than this.
const STALE: Ms = 300_000;
/// Data asked for and not come: asked again after this, or on a new opening after this.
const RETRY: Ms = 60_000;
const REOPEN: Ms = 10_000;
/// Any shop list (it opens its tab) at most this often.
const SHOP_GAP: Ms = 2_500;

/// What a page has of its data: none, as of a time, or some with no time.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Data {
    Missing,
    At(Ms),
    Held,
}

enum How {
    Act(WindowAction),
    Equip(EquipOrder),
}

/// How a page reads its data: the ask's name (pages that read the same data share it), the
/// order, and what the page has.
struct Load {
    key: String,
    how: How,
    data: Data,
}

/// The orders that read `window`'s data now, if it needs reading (see the module).
pub fn load(window: GameWindow, world: &mut World, now: Ms) -> Option<Orders> {
    let last = world.seen.viewed.insert(window, now);
    let opened = last.is_none_or(|at| now > at + SAME_OPENING);
    let Load { key, how, data } = source(window, world, now)?;
    let free = |gap| due(world.seen.loads.get(&key).copied(), gap, now);
    let old = if opened { OLD_ON_OPEN } else { STALE };
    let want = match data {
        Data::Missing => free(if opened { REOPEN } else { RETRY }),
        Data::At(at) => now >= at + old && free(old),
        Data::Held => free(old),
    };
    if !want {
        return None;
    }
    tracing::debug!("in-game window {window:?}: reading {key}");
    world.seen.loads.insert(key, now);
    match how {
        How::Act(action) => act_at(action, world, now)
            .inspect_err(|why| tracing::debug!("in-game window {window:?}: {why}"))
            .ok(),
        How::Equip(order) => Some(Orders {
            equip: vec![order],
            ..Orders::default()
        }),
    }
}

fn source(window: GameWindow, world: &World, now: Ms) -> Option<Load> {
    use GameWindow as W;
    let at = |t: Option<Ms>| t.map_or(Data::Missing, Data::At);
    let act = |key: &str, action: WindowAction, data| {
        Some(Load {
            key: key.into(),
            how: How::Act(action),
            data,
        })
    };
    let in_clan = world.hero.as_ref().is_some_and(|h| h.clan_id != 0);
    let clan = &world.clan;
    match window {
        // The roster first, then the flown ship's fit, as Auto Loadout's look reads them.
        W::Equipment => {
            let data = at(world.equipment.as_ref().map(|e| e.at));
            let (key, order) = match world.flown_ship() {
                Some(ship) => ("equipment", EquipOrder::Fetch(ship)),
                None => ("hangar", EquipOrder::List),
            };
            Some(Load {
                key: key.into(),
                how: How::Equip(order),
                data,
            })
        }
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
        W::Shop | W::DarkShop if shop_busy(world, now) => None,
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
                (tab.as_str(), Data::At(t.at))
            } else {
                let tab = (tabs.iter())
                    .find(|t| !shop.tabs.contains_key(**t) && due(asked(t), RETRY, now))?;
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
            at(clan.record.as_ref().map(|c| c.at)),
        ),
        W::ClanBases if in_clan => act(
            "clanStations",
            ClanAction::Stations.into(),
            at(clan.bases.as_ref().map(|b| b.at)),
        ),
        W::ClanBasesLogs if in_clan => act(
            "clanLog",
            ClanAction::Log { more: false }.into(),
            at(clan.log.as_ref().map(|l| l.at)),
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
        // Read each second while it shows: not again until a minute.
        for t in (1..60).map(|s| s * 1000) {
            assert!(!asks(GameWindow::Dispatch, &mut world, t), "{t}");
        }
        assert!(asks(GameWindow::Dispatch, &mut world, 60_000));
        // Closed, then opened 12 s later: asked again at once.
        assert!(asks(GameWindow::Dispatch, &mut world, 72_000));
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
    fn the_equipment_page_reads_the_roster_then_the_flown_ships_fit_anywhere() {
        let mut world = on_map();
        assert!(!world.equip_ready);
        let orders = load(GameWindow::Equipment, &mut world, 0).unwrap();
        assert_eq!(orders.equip, vec![EquipOrder::List]);
        world.hangar_ships = vec![(7, "ship_x".into(), false), (8, "ship_y".into(), true)];
        let orders = load(GameWindow::Equipment, &mut world, 1_000).unwrap();
        assert_eq!(orders.equip, vec![EquipOrder::Fetch(8)]);
        assert!(!asks(GameWindow::Equipment, &mut world, 2_000));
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
