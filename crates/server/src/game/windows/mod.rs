//! The In-Game Windows: each game window read from the world as a stats header and tables, and
//! the window's buttons as one-shot orders, sent as the bot sends its own. A window's panel shows
//! open once Orbiter opened it (the server sends no echo), closed while its button is on the
//! feature bar, unlisted otherwise. Pure: the world in, a view or orders out.

mod assembly;
mod clan;
mod client;
mod equipment;
mod game_settings;
mod gates;
mod hangar;
mod items;
mod load;
mod nova;
mod parts;
mod pet;
mod quests;
mod shop;
mod skylab;
mod starmap;
mod vouchers;

pub use client::{Bar, Frame};
pub use hangar::{WarpOffer, WarpShip};
pub use load::load;
pub use vouchers::{Redeem, RedeemStatus, Voucher, redeem_page, redeem_unity, reload_token};

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::Message;

use super::behaviours::auto_loadout::EquipOrder;
use super::bot::Orders;
use super::fmt::left;
use super::world::{Ms, Recipe, World, due, map_name, secs_left};
use crate::api::{
    Act, Badge, GameView, GameWindow, PageState, PanelState, Update, WindowAction, WindowPage,
    WindowView,
};

use assembly::{assembly, assembly_upgrade};
use clan::{
    clan, clan_applications, clan_bases, clan_bases_log, clan_diplomacy, clan_find, clan_members,
};
use client::{chat, logout, windows};
use equipment::equipment;
use gates::{dispatch, galaxy_gates, gate_dispatch};
use hangar::{hangar, warp};
use items::{hero_items, inventory};
use nova::nova;
use pet::pet;
use quests::{quests, urgent};
use shop::{auction, boosters, dark_shop, shop};
use skylab::skylab;
use starmap::{battle_station, starmap};
use vouchers::vouchers;

/// What the game said of the windows only these pages read: the panels Orbiter opened, the
/// client's feature bars and window frames, the vouchers redeemed (and the codes redeemed from
/// here, newest first) and the warp's offer.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Seen {
    pub open: BTreeSet<&'static str>,
    pub bars: BTreeMap<i16, Bar>,
    pub frames: BTreeMap<String, Frame>,
    pub redeems: Vec<Redeem>,
    pub vouchers: Option<(Vec<Voucher>, Ms)>,
    pub warp: Option<WarpOffer>,
    /// The last warp's outcome, and when.
    pub warped: Option<(String, Ms)>,
    /// When each page was last read, and when each page's data was last asked for (by
    /// [`load`]'s name for it).
    pub viewed: BTreeMap<GameWindow, Ms>,
    pub loads: BTreeMap<String, Ms>,
    /// When the Equipment page last asked for the ship's fit, last showed, and last changed it.
    pub fit_asked: Option<Ms>,
    pub fit_viewed: Option<Ms>,
    pub fit_changed: Option<Ms>,
    /// The ship the Equipment page shows, picked there; none: the flown one.
    pub fit_ship: Option<i64>,
    /// The game's own settings and keymap for the account.
    pub settings: game_settings::GameSettings,
    /// What the last connections' pages showed (see [`Kept`]).
    pub kept: Kept,
}

/// What the pages showed of the data the bot reads too (the roster and fits, the gates,
/// recipes, retrievers, Skylab, captains, shop and auction), kept from one connection to the
/// next for the pages only: a page that has none yet shows it, marked as being read again. The
/// bot's own world starts without it, as the game sends it anew on each map's server.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Kept(Option<Box<World>>);

impl Kept {
    /// What `world`'s pages show now, over what was kept before.
    pub fn of(world: &World) -> Self {
        let mut kept = world.seen.kept.0.as_deref().cloned().unwrap_or_default();
        keep(&mut kept, world, false);
        Self(Some(Box::new(kept)))
    }

    /// A new connection's world keeps it for its pages.
    pub fn carry_on(self, world: &mut World) {
        world.seen.kept = self;
    }

    /// `world` with what it lacks of the kept data, if anything was kept.
    fn over(&self, world: &World) -> Option<World> {
        let kept = self.0.as_deref()?;
        let mut shown = world.clone();
        keep(&mut shown, kept, true);
        Some(shown)
    }
}

/// Copies each page's data `from` has into `to`; with `missing`, only where `to` has none.
fn keep(to: &mut World, from: &World, missing: bool) {
    let take = |from_has: bool, to_has: bool| from_has && !(missing && to_has);
    let roster = |w: &World| w.hangar_ships_at.is_some();
    if take(roster(from), roster(to)) {
        to.hangar_ships.clone_from(&from.hangar_ships);
        to.hangar_ships_at = from.hangar_ships_at;
    }
    if take(from.equipment.is_some(), to.equipment.is_some()) {
        to.equipment.clone_from(&from.equipment);
    }
    if take(from.other_fit.is_some(), to.other_fit.is_some()) {
        to.other_fit.clone_from(&from.other_fit);
    }
    let gg = |w: &World| w.gg.info_at.is_some() || !w.gg.gates.is_empty();
    if take(gg(from), gg(to)) {
        to.gg.clone_from(&from.gg);
    }
    let recipes = |w: &World| !w.recipes.is_empty();
    if take(recipes(from), recipes(to)) {
        to.recipes.clone_from(&from.recipes);
        to.upgrades.clone_from(&from.upgrades);
    }
    let dispatch = |w: &World| w.dispatch.list_at.is_some() || w.dispatch.gates_at.is_some();
    if take(dispatch(from), dispatch(to)) {
        to.dispatch.clone_from(&from.dispatch);
    }
    if take(from.skylab.main_at.is_some(), to.skylab.main_at.is_some()) {
        to.skylab.clone_from(&from.skylab);
    }
    if take(from.nova.roster_at.is_some(), to.nova.roster_at.is_some()) {
        to.nova.clone_from(&from.nova);
    }
    let shop = |w: &World| !w.shop.tabs.is_empty();
    if take(shop(from), shop(to)) {
        to.shop.clone_from(&from.shop);
    }
    if take(from.auction.at.is_some(), to.auction.at.is_some()) {
        to.auction.clone_from(&from.auction);
    }
}

impl Seen {
    pub fn apply(&mut self, message: &Message, now: Ms) {
        self.settings.apply(message);
        self.apply_vouchers(message, now);
        self.apply_warp(message, now);
        self.apply_client(message);
    }

    /// A window open: its frame says so, or Orbiter opened its panel.
    pub fn is_open(&self, item: &str) -> bool {
        self.frames
            .get(item)
            .map_or(self.open.contains(item), |f| f.open)
    }
}

/// The client's window (its feature bar item) a page goes with, as the pages name them.
pub fn panel_of(window: GameWindow) -> Option<&'static str> {
    use GameWindow as W;
    Some(match window {
        W::Assembly | W::AssemblyUpgrade => "assembly",
        W::Auction => "auction",
        W::Clan
        | W::ClanMembers
        | W::ClanApplications
        | W::ClanDiplomacy
        | W::ClanBases
        | W::ClanBasesLogs
        | W::ClanFind => "clan",
        W::Dispatch | W::GateDispatch => "dispatch",
        W::GalaxyGates => "ggBuilder",
        W::Hangar => "hangar",
        W::Logout => "logout",
        W::Nova => "nova",
        W::Pet => "pet",
        W::Starmap => "spacemap",
        W::UrgentQuest => "diminish_quests",
        W::Vouchers => "vouchers",
        W::Warp => "ship_warp",
        W::Windows
        | W::Chat
        | W::UserSettings
        | W::KeyBindings
        | W::BattleStation
        | W::Boosters
        | W::Equipment
        | W::HeroItems
        | W::Inventory
        | W::Quests
        | W::Shop
        | W::DarkShop
        | W::Skylab => return None,
    })
}

fn panel(world: &World, window: GameWindow) -> PanelState {
    panel_of(window).map_or(PanelState::None, |id| panel_state(world, id))
}

/// How the client's window `id` stands: open (by its frame, or Orbiter opened it), closed on
/// the feature bar, or not on the bar.
pub fn panel_state(world: &World, id: &str) -> PanelState {
    if world.seen.is_open(id) {
        PanelState::Open
    } else if world.features.get(id) == Some(&true) {
        PanelState::Closed
    } else {
        PanelState::Unlisted
    }
}

/// What the fleet knows that the world doesn't: whether the account is logging out, and how
/// its connection stands.
pub struct Context<'a> {
    pub connection: &'a str,
    pub logging_out: bool,
    /// The bot runs.
    pub running: bool,
    /// Auto Loadout is on for the profile flown.
    pub auto_loadout: bool,
}

/// A window as the world has it; `game` is the account's last view (its quests named).
pub fn view(
    window: GameWindow,
    world: &World,
    game: Option<&GameView>,
    context: &Context,
    now: Ms,
) -> WindowView {
    let mut page = page(window, world, game, context, now);
    // Read the first time on this connection: what the last one showed, while it's read again.
    if matches!(page.state, PageState::Loading { .. })
        && let Some(shown) = world.seen.kept.over(world)
    {
        let kept = self::page(window, &shown, game, context, now);
        if kept.state == PageState::Ready {
            page = kept;
        }
    }
    settle(&mut page, window, world, now);
    if world.hero.is_none() {
        page.wallet.clear();
    }
    WindowView {
        on_map: world.hero.is_some() && world.map_id.is_some() && !context.logging_out,
        docked: world.equip_ready,
        map: world.map_id.map(map_name),
        panel: panel(world, window),
        page,
        badges: badges(world, game, now),
    }
}

/// The page as `world` has it.
fn page(
    window: GameWindow,
    world: &World,
    game: Option<&GameView>,
    context: &Context,
    now: Ms,
) -> WindowPage {
    let mut page = WindowPage::default();
    let p = &mut page;
    use GameWindow as W;
    match window {
        W::Assembly => assembly(p, world),
        W::AssemblyUpgrade => assembly_upgrade(p, world, now),
        W::Auction => auction(p, world, now),
        W::BattleStation => battle_station(p, world, now),
        W::Boosters => boosters(p, world, now),
        W::Clan => clan(p, world, now),
        W::ClanMembers => clan_members(p, world, now),
        W::ClanApplications => clan_applications(p, world, now),
        W::ClanDiplomacy => clan_diplomacy(p, world, now),
        W::ClanBases => clan_bases(p, world, now),
        W::ClanBasesLogs => clan_bases_log(p, world, now),
        W::ClanFind => clan_find(p, world, now),
        W::Dispatch => dispatch(p, world, now),
        W::Equipment => equipment(p, world, context, now),
        W::GalaxyGates => galaxy_gates(p, world, now),
        W::GateDispatch => gate_dispatch(p, world, now),
        W::Hangar => hangar(p, world, context, now),
        W::HeroItems => hero_items(p, world),
        W::Inventory => inventory(p, world),
        W::Logout => logout(p, world, context),
        W::Nova => nova(p, world),
        W::Pet => pet(p, world, now),
        W::Quests => quests(p, world, game),
        W::Shop => shop(p, world, now),
        W::DarkShop => dark_shop(p, world),
        W::Skylab => skylab(p, world, now),
        W::Starmap => starmap(p, world, now),
        W::UrgentQuest => urgent(p, game),
        W::Vouchers => vouchers(p, world, now),
        W::Warp => warp(p, world, now),
        W::Windows => windows(p, world),
        W::UserSettings => game_settings::user_settings(p, &world.seen.settings),
        W::KeyBindings => game_settings::key_bindings(p, &world.seen.settings),
        W::Chat => chat(p, world),
    }
    page
}

/// Every page alike: its Refresh (the read it does itself), and how that read stands: being
/// read the first time, unanswered (a Refresh to try again), or the data shown while a newer
/// read is asked.
fn settle(page: &mut WindowPage, window: GameWindow, world: &World, now: Ms) {
    let (read, asked) = if window == GameWindow::Equipment {
        (equipment::read(world), world.seen.fit_asked)
    } else {
        let read = load::source(window, world, now);
        let asked = (read.as_ref()).and_then(|r| world.seen.loads.get(&r.key).copied());
        (read, asked)
    };
    let Some(read) = read else {
        return;
    };
    let asked = read.asked(asked, now);
    page.refresh = Some(Act::new(
        "Refresh",
        parts::w(read.action),
        crate::api::ActStyle::Plain,
    ));
    page.update = match (&page.state, asked) {
        (PageState::Loading { .. }, load::Asked::Unanswered) => {
            page.state = PageState::Failed {
                text: "No answer from the game".into(),
            };
            Update::Idle
        }
        (PageState::Ready, load::Asked::Waiting) => Update::Asking,
        (PageState::Ready, load::Asked::Unanswered) => Update::NoAnswer,
        _ => Update::Idle,
    };
}

fn badge(text: impl Into<String>, ready: bool) -> Badge {
    Badge {
        text: text.into(),
        ready,
    }
}

/// The list's badges: where something waits (ready to collect, a gate to place, a quest to
/// take), as the windows' own views count it.
pub fn badges(world: &World, game: Option<&GameView>, now: Ms) -> Vec<(GameWindow, Badge)> {
    use GameWindow as W;
    let mut out = Vec::new();
    let mut ready = |window, count: usize, word: &str| {
        if count > 0 {
            out.push((window, badge(format!("{count} {word}"), true)));
        }
    };
    let gates = (world.gg.gates.iter())
        .filter(|(name, g)| g.built(name))
        .count();
    ready(W::GalaxyGates, gates, "ready");
    let recipes = (world.recipes.values())
        .filter(|r| **r == Recipe::Ready)
        .count();
    ready(W::Assembly, recipes, "ready");
    let upgrades = (world.upgrades.values())
        .filter(|r| **r == Recipe::Ready)
        .count();
    ready(W::AssemblyUpgrade, upgrades, "done");
    let at = world.dispatch.list_at.unwrap_or(now);
    let retrievers = (world.dispatch.running.iter())
        .filter(|r| secs_left(r.left_s, at, now) <= 0)
        .count();
    ready(W::Dispatch, retrievers, "ready");
    let collect = (world.dispatch.gates.iter())
        .filter(|(_, s, _)| *s == orbiter_protocol::DispatchGateModuleStatusType::READY_TO_COLLECT)
        .count();
    ready(W::GateDispatch, collect, "ready");
    let applications = (world.clan.record.as_ref()).map_or(0, |c| c.applications.len());
    if applications > 0 {
        out.push((W::ClanApplications, badge(applications.to_string(), false)));
    }
    let quests = game.map_or(0, |g| {
        g.quests.iter().filter(|q| q.status == "available").count()
    });
    if quests > 0 {
        out.push((W::Quests, badge(quests.to_string(), false)));
    }
    if let Some(q) = game.and_then(|g| g.urgent.as_ref()) {
        if q.status == "available" {
            out.push((W::UrgentQuest, badge("new", true)));
        } else if let Some(s) = game.and_then(|g| g.urgent_left_s) {
            out.push((W::UrgentQuest, badge(left(s), false)));
        }
    }
    if world.pet.has_pet && !world.pet.repaired {
        out.push((W::Pet, badge("destroyed", false)));
    }
    out
}

/// The orders that read the ship's fit for the Equipment page as it shows (`now`), as Auto
/// Loadout's look sends them, wherever the ship is: the roster and the shown ship's fit when the
/// page opens (not shown for 5 s), and while none came at most every 10 s; the fit again after
/// a change, from 700 ms after it every 2 s until a newer one came.
pub fn fetch_fit(world: &mut World, now: Ms) -> Option<Orders> {
    let opened = due(world.seen.fit_viewed.replace(now), 5000, now);
    let fit = equipment::shown(world).map(|e| e.at);
    let seen = &world.seen;
    let changed =
        (seen.fit_changed).is_some_and(|c| fit.is_some_and(|at| at < c) && now >= c + 700);
    let mut orders = Orders::default();
    if opened || fit.is_none() && due(seen.fit_asked, 10_000, now) {
        equipment::ask_fit(world, now, &mut orders);
    } else if changed && due(seen.fit_asked, 2000, now) {
        world.seen.fit_asked = Some(now);
        orders
            .equip
            .extend(equipment::shown_ship(world).map(EquipOrder::Fetch));
    } else {
        return None;
    }
    Some(orders)
}

/// [`act_at`] at time 0.
#[cfg(test)]
pub fn act(action: impl Into<WindowAction>, world: &mut World) -> Result<Orders, String> {
    act_at(action, world, 0)
}

/// What an action comes to at `now`: orders, as the bot's.
pub fn act_at(
    action: impl Into<WindowAction>,
    world: &mut World,
    now: Ms,
) -> Result<Orders, String> {
    use WindowAction as A;
    let mut orders = Orders::default();
    let action = action.into();
    // A page's read, by hand or by the page: when it was asked.
    let read = load::key_of(&action);
    match action {
        A::Client(a) => client::act(a, world, now, &mut orders)?,
        A::Assembly(a) => assembly::act(a, world, &mut orders)?,
        A::Shop(a) => shop::act(a, world, &mut orders)?,
        A::Gates(a) => gates::act(a, world, &mut orders)?,
        A::Hangar(a) => hangar::act(a, world, now, &mut orders)?,
        A::Equipment(a) => equipment::act(a, world, now, &mut orders)?,
        A::Nova(a) => nova::act(a, world, &mut orders)?,
        A::Pet(a) => pet::act(a, &mut orders),
        A::Skylab(a) => skylab::act(a, world, &mut orders)?,
        A::Clan(a) => clan::act(a, world, now, &mut orders)?,
        A::Vouchers(a) => vouchers::act(a, &mut orders)?,
        A::GameSettings(a) => game_settings::act(a, world, &mut orders)?,
    }
    // Asked again within its own spacing, nothing went: the last ask still counts.
    if let Some(key) = read.filter(|_| orders != Orders::default()) {
        world.seen.loads.insert(key, now);
    }
    for id in &orders.windows {
        world.seen.open.insert(id);
        if let Some(frame) = world.seen.frames.get_mut(*id) {
            frame.open = true;
            frame.local = true;
        }
    }
    Ok(orders)
}

/// Fixtures the pages' tests share.
#[cfg(test)]
mod testing {
    use super::*;
    use crate::api::{Act, Item};
    use crate::game::clan::ClanRecord;

    pub(super) fn context() -> Context<'static> {
        Context {
            connection: "CONNECTED",
            logging_out: false,
            running: true,
            auto_loadout: false,
        }
    }

    pub(super) fn kpi(view: &WindowView, label: &str) -> Option<String> {
        (view.page.kpis.iter().find(|k| k.label == label)).and_then(|k| k.value.clone())
    }

    pub(super) fn waiting(view: &WindowView) -> Option<String> {
        match &view.page.state {
            PageState::Ready => None,
            PageState::Loading { text, .. }
            | PageState::Failed { text }
            | PageState::Empty { text } => Some(text.clone()),
        }
    }

    pub(super) fn items(view: &WindowView) -> impl Iterator<Item = &Item> {
        view.page.sections.iter().flat_map(|s| &s.items)
    }

    pub(super) fn item<'a>(view: &'a WindowView, key: &str) -> &'a Item {
        items(view).find(|i| i.key == key).unwrap()
    }

    pub(super) fn field(item: &Item, name: &str) -> Option<String> {
        (item.details.iter())
            .find(|(f, _)| f == name)
            .map(|(_, v)| v.clone())
    }

    pub(super) fn texts(item: &Item) -> Vec<String> {
        item.cells.iter().map(|c| c.text.clone()).collect()
    }

    pub(super) fn labels(item: &Item) -> Vec<(String, Option<String>)> {
        (item.actions.iter())
            .map(|a| (a.label.clone(), a.disabled.clone()))
            .collect()
    }

    /// This account (7) in a clan led by 1, with Bob (8) and an applicant; its rank `rights`.
    pub(super) fn in_clan(rights: &[&str]) -> World {
        use crate::game::clan::{Application, ClanMember, ClanRank};
        let mut world = World::default();
        world.apply(
            &Message::ShipInitializationCommand(orbiter_protocol::ShipInitializationCommand {
                userId: 7,
                clanId: 77,
                mapId: 1,
                ..Default::default()
            }),
            0,
        );
        let member = |user_id, name: &str, rank_id| ClanMember {
            user_id,
            name: name.into(),
            rank_id,
            max_payout: 50_000,
            ..ClanMember::default()
        };
        world.clan.record = Some(ClanRecord {
            at: 0,
            leader_id: 1,
            credits: 30_000,
            members: vec![member(1, "Ann", 1), member(7, "me", 2), member(8, "Bob", 1)],
            ranks: vec![ClanRank {
                id: 2,
                name: "Officer".into(),
                rights: rights.iter().map(|r| (*r).into()).collect(),
            }],
            applications: vec![Application {
                id: 900,
                name: "Dee".into(),
                ..Application::default()
            }],
            ..ClanRecord::default()
        });
        world
    }

    pub(super) fn badge_of(
        badges: &[(GameWindow, Badge)],
        window: GameWindow,
    ) -> Option<(&str, bool)> {
        (badges.iter())
            .find(|(w, _)| *w == window)
            .map(|(_, b)| (b.text.as_str(), b.ready))
    }

    pub(super) fn act_of<'a>(item: &'a Item, label: &str) -> &'a Act {
        item.actions.iter().find(|a| a.label == label).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::api::{ClanAction, ClientAction, Layout};
    use load::load;

    #[test]
    fn an_action_reads_and_writes_as_one_flat_object_tagged_by_its_type() {
        let kick: WindowAction = ClanAction::Kick { user: 7 }.into();
        let wire = r#"{"type":"clanKick","user":7}"#;
        assert_eq!(serde_json::to_string(&kick).unwrap(), wire);
        assert_eq!(serde_json::from_str::<WindowAction>(wire).unwrap(), kick);
        let open = r#"{"type":"openPanel","window":"pet"}"#;
        assert!(matches!(
            serde_json::from_str(open),
            Ok(WindowAction::Client(ClientAction::OpenPanel { .. }))
        ));
    }

    #[test]
    fn a_window_off_a_map_disables_its_actions_and_its_panel_follows_the_bar() {
        let mut world = World::default();
        let view = view(GameWindow::Auction, &world, None, &context(), 0);
        assert!(!view.on_map);
        assert_eq!(view.panel, PanelState::Unlisted);
        world.features.insert("auction".into(), true);
        assert_eq!(panel(&world, GameWindow::Auction), PanelState::Closed);
        let orders = act(
            ClientAction::OpenPanel {
                window: GameWindow::Auction,
            },
            &mut world,
        )
        .unwrap();
        assert_eq!(orders.windows, vec!["auction"]);
        assert_eq!(panel(&world, GameWindow::Auction), PanelState::Open);
        assert_eq!(panel(&world, GameWindow::Inventory), PanelState::None);
        // The logout's button logs out.
        assert!(
            act(
                ClientAction::OpenPanel {
                    window: GameWindow::Logout
                },
                &mut world
            )
            .is_err()
        );
    }

    #[test]
    fn every_window_has_a_view() {
        let world = World::default();
        use GameWindow as W;
        for w in [
            W::Assembly,
            W::AssemblyUpgrade,
            W::Auction,
            W::BattleStation,
            W::Boosters,
            W::Clan,
            W::Dispatch,
            W::Equipment,
            W::GalaxyGates,
            W::GateDispatch,
            W::Hangar,
            W::HeroItems,
            W::Inventory,
            W::Logout,
            W::Nova,
            W::Pet,
            W::Quests,
            W::Shop,
            W::DarkShop,
            W::Skylab,
            W::Starmap,
            W::UrgentQuest,
            W::Vouchers,
            W::Warp,
        ] {
            let v = view(w, &world, None, &context(), 0);
            let p = &v.page;
            assert!(
                p.state != PageState::Ready || !p.kpis.is_empty() || !p.sections.is_empty(),
                "{w:?} shows nothing"
            );
            for s in &p.sections {
                if let Layout::Table { columns } = &s.layout {
                    for i in &s.items {
                        assert_eq!(i.cells.len(), columns.len(), "{w:?} {}", s.title);
                    }
                }
            }
        }
    }

    #[test]
    fn every_page_s_refresh_is_called_refresh_and_sits_apart_from_its_buttons() {
        use GameWindow as W;
        let mut world = in_clan(&[]);
        world.recipes.insert("x".into(), Recipe::Available);
        for w in [
            W::Assembly,
            W::Auction,
            W::Clan,
            W::ClanBases,
            W::ClanBasesLogs,
            W::Dispatch,
            W::Equipment,
            W::GalaxyGates,
            W::GateDispatch,
            W::Hangar,
            W::Nova,
            W::Shop,
            W::Skylab,
            W::Starmap,
            W::Vouchers,
            W::Warp,
        ] {
            let v = view(w, &world, None, &context(), 0);
            let refresh = v.page.refresh.as_ref().map(|a| a.label.as_str());
            assert_eq!(refresh, Some("Refresh"), "{w:?}");
            for a in &v.page.actions {
                assert!(
                    !["Refresh", "Refresh roster", "Get info", "Query list"]
                        .contains(&a.label.as_str()),
                    "{w:?} {}",
                    a.label
                );
            }
        }
    }

    #[test]
    fn a_page_read_and_unanswered_says_so_and_data_shown_says_it_s_read_again() {
        let mut world = in_clan(&[]);
        world.clan.record = None;
        // Asked (as the page does on opening): a skeleton while the answer is awaited…
        assert!(load(GameWindow::Clan, &mut world, 1_000).is_some());
        let v = view(GameWindow::Clan, &world, None, &context(), 2_000);
        assert!(matches!(v.page.state, PageState::Loading { kpis: 4, .. }));
        // …still awaited after the usual 30 s (the clan record can take over a minute)…
        let v = view(GameWindow::Clan, &world, None, &context(), 31_000);
        assert!(matches!(v.page.state, PageState::Loading { .. }));
        // …then no answer in time: said, its Refresh to try again.
        let v = view(GameWindow::Clan, &world, None, &context(), 121_001);
        assert_eq!(waiting(&v).as_deref(), Some("No answer from the game"));
        assert!(matches!(v.page.state, PageState::Failed { .. }));
        // The record came; a Refresh by hand: the record shown, being read again.
        world.clan.record = in_clan(&[]).clan.record;
        world.clan.record.as_mut().unwrap().at = 40_000;
        act_at(crate::api::ClanAction::Refresh, &mut world, 50_000).unwrap();
        let v = view(GameWindow::Clan, &world, None, &context(), 51_000);
        assert_eq!(
            (v.page.state.clone(), v.page.update),
            (PageState::Ready, Update::Asking)
        );
        let v = view(GameWindow::Clan, &world, None, &context(), 171_000);
        assert_eq!(v.page.update, Update::NoAnswer);
        // Restored after a restart, read an hour before the clock started: shown at once with
        // its age, and read again on opening.
        let mut restored = in_clan(&[]);
        restored.clan.record.as_mut().unwrap().at = -3_600_000;
        let v = view(GameWindow::Clan, &restored, None, &context(), 2_000);
        assert_eq!(v.page.state, PageState::Ready);
        assert_eq!(v.page.age.as_ref().map(|a| a.secs), Some(3_602));
        assert!(load(GameWindow::Clan, &mut restored, 2_000).is_some());
        let v = view(GameWindow::Clan, &restored, None, &context(), 3_000);
        assert_eq!(
            (v.page.state.clone(), v.page.update),
            (PageState::Ready, Update::Asking)
        );
        // Out of a clan: nothing to read.
        world.clan.clanless = true;
        let v = view(GameWindow::ClanMembers, &world, None, &context(), 172_000);
        assert_eq!(
            v.page.state,
            PageState::Empty {
                text: "Not in a clan".into()
            }
        );
    }

    #[test]
    fn after_a_map_change_the_pages_show_what_the_last_server_s_showed_while_read_again() {
        let mut old = in_clan(&[]);
        old.hangar_ships = vec![(5, "ship_x".into(), true)];
        old.hangar_ships_at = Some(1_000);
        old.recipes.insert("x".into(), Recipe::Available);
        let mut new = in_clan(&[]);
        new.clan.record = None;
        new.carry_on(old.carried());
        // The bot's world starts without what the bot reads too…
        assert!(new.hangar_ships_at.is_none() && new.recipes.is_empty());
        // …but the page shows the last roster at once, read again behind it.
        assert!(load(GameWindow::Hangar, &mut new, 60_000).is_some());
        let v = view(GameWindow::Hangar, &new, None, &context(), 60_500);
        assert_eq!(
            (v.page.state.clone(), v.page.update),
            (PageState::Ready, Update::Asking)
        );
        assert_eq!(v.page.age.as_ref().map(|a| a.secs), Some(59));
        // The clan record itself goes on, and is read again in the background.
        let v = view(GameWindow::Clan, &new, None, &context(), 60_500);
        assert_eq!(v.page.state, PageState::Ready);
        assert!(load(GameWindow::Clan, &mut new, 61_000).is_some());
        // Kept over two changes: what the second connection didn't read yet stays.
        let mut third = World::default();
        third.carry_on(new.carried());
        let shown = third.seen.kept.over(&third).unwrap();
        assert_eq!(shown.hangar_ships_at, Some(1_000));
    }

    #[test]
    fn the_list_badges_what_waits() {
        use super::super::world::{GgGate, Retriever};
        let mut world = World::default();
        assert!(badges(&world, None, 0).is_empty());
        for (gate, parts, finished) in
            [("alpha", 34, false), ("beta", 3, false), ("gamma", 0, true)]
        {
            world.gg.gates.insert(
                gate.into(),
                GgGate {
                    parts,
                    total: 34,
                    finished,
                    ..Default::default()
                },
            );
        }
        world.recipes.insert("recipe_a".into(), Recipe::Ready);
        world.recipes.insert("recipe_b".into(), Recipe::Building);
        world.upgrades.insert(("lf".into(), 1), Recipe::Ready);
        // Listed at 10 s: slot 1 was done at 30 s, slot 2 is at 70 s.
        world.dispatch.list_at = Some(10_000);
        world.dispatch.running = vec![
            Retriever {
                id: 1,
                slot: 1,
                left_s: 20,
            },
            Retriever {
                id: 1,
                slot: 2,
                left_s: 60,
            },
        ];
        use orbiter_protocol::DispatchGateModuleStatusType as S;
        world.dispatch.gates = vec![(1, S::READY_TO_COLLECT, 0), (2, S::IN_PROGRESS, 99)];
        world.pet.has_pet = true;
        let b = badges(&world, None, 40_000);
        assert_eq!(
            badge_of(&b, GameWindow::GalaxyGates),
            Some(("2 ready", true))
        );
        assert_eq!(badge_of(&b, GameWindow::Assembly), Some(("1 ready", true)));
        assert_eq!(
            badge_of(&b, GameWindow::AssemblyUpgrade),
            Some(("1 done", true))
        );
        assert_eq!(badge_of(&b, GameWindow::Dispatch), Some(("1 ready", true)));
        assert_eq!(
            badge_of(&b, GameWindow::GateDispatch),
            Some(("1 ready", true))
        );
        assert_eq!(badge_of(&b, GameWindow::Pet), Some(("destroyed", false)));
        assert_eq!(badge_of(&b, GameWindow::Quests), None);

        // Quests to take, and an urgent quest on offer, then running.
        world.apply(
            &Message::ShipInitializationCommand(orbiter_protocol::ShipInitializationCommand {
                userId: 1,
                typeId: "ship".into(),
                mapId: 1,
                ..Default::default()
            }),
            0,
        );
        let mut game = world.view(0).unwrap();
        let quest = |status: &str| crate::api::QuestView {
            id: 1,
            kind: "Daily".into(),
            name: String::new(),
            min_level: 1,
            status: status.into(),
            selected: false,
            workable: true,
            conditions: vec![],
        };
        game.quests = vec![quest("available"), quest("available"), quest("running")];
        game.urgent = Some(quest("available"));
        let b = badges(&world, Some(&game), 40_000);
        assert_eq!(badge_of(&b, GameWindow::Quests), Some(("2", false)));
        assert_eq!(badge_of(&b, GameWindow::UrgentQuest), Some(("new", true)));
        game.urgent = Some(quest("running"));
        game.urgent_left_s = Some(125);
        let b = badges(&world, Some(&game), 40_000);
        assert_eq!(
            badge_of(&b, GameWindow::UrgentQuest),
            Some(("2m 5s", false))
        );
        // The page's view carries them.
        let v = view(
            GameWindow::Inventory,
            &world,
            Some(&game),
            &context(),
            40_000,
        );
        assert_eq!(v.badges, b);
        // A running quest can be given up, after a question.
        let v = view(GameWindow::Quests, &world, Some(&game), &context(), 40_000);
        let running = &v.page.sections[0].items[0];
        let cancel = &running.actions[0];
        assert_eq!(cancel.run, crate::api::Run::CancelQuest { quest: 1 });
        assert!(cancel.confirm.is_some());
    }

    #[test]
    fn the_equipment_page_reads_the_fit_anywhere_on_opening_and_every_10_s_until_it_came() {
        let mut world = World::default();
        let v = view(GameWindow::Equipment, &world, None, &context(), 0);
        assert_eq!(waiting(&v).as_deref(), Some("Reading the fit…"));
        // Undocked too: the roster first, then the flown ship's fit with it.
        let orders = fetch_fit(&mut world, 0).unwrap();
        assert_eq!(orders.equip, vec![EquipOrder::List]);
        assert_eq!(fetch_fit(&mut world, 4_000), None);
        world.hangar_ships = vec![(7, "ship_x".into(), false), (8, "ship_y".into(), true)];
        assert_eq!(fetch_fit(&mut world, 8_000), None);
        let orders = fetch_fit(&mut world, 10_000).unwrap();
        assert_eq!(orders.equip, vec![EquipOrder::List, EquipOrder::Fetch(8)]);
        // Read, not again while it shows; opened again later, read again.
        world.equipment = Some(super::super::world::Equipment::default());
        assert_eq!(fetch_fit(&mut world, 14_000), None);
        assert_eq!(fetch_fit(&mut world, 18_000), None);
        assert!(fetch_fit(&mut world, 30_000).is_some());
    }
}
