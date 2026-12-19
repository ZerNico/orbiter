//! The In-Game Windows: the game's windows as pages of sections, items and
//! actions; and the Events window's pages.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{SkylabModule, UpgradeFill};

/// A page of the Events window: an event's stats, its tables (stacked,
/// or as tabs) and the buttons that ask the game for more.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventPage {
    pub id: String,
    pub title: String,
    /// The game says it's on: its item on the game's bar, or its own state.
    pub available: bool,
    /// The game's own window for it (`None`: it has none).
    pub panel: PanelState,
    /// Said instead of the stats and fields when there's nothing (`Not running right now…`).
    pub empty: Option<String>,
    pub stats: Vec<EventStats>,
    pub tables: Vec<EventTable>,
    pub tabbed: bool,
    pub actions: Vec<EventAction>,
    /// The list's badge: time left or `running` while on, or what waits to be claimed.
    pub badge: Option<Badge>,
}

/// A small mark on a list row: what needs attention there (`2 ready`, `1d 4h 3m`); `ready`:
/// something can be collected or claimed now.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Badge {
    pub text: String,
    pub ready: bool,
}

/// A box of labelled values, titled or not.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct EventStats {
    pub title: Option<String>,
    pub cells: Vec<(String, String)>,
}

/// A table; `empty` is its one row when it has none. `cards`: each row is a card, its first
/// cell the title, its first `have / need` cell a bar, its last cell the state. `icons`: each
/// row's item, a path under `/api/icons/` (`item/<loot id>`); empty when it lists no items.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct EventTable {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub empty: String,
    pub cards: bool,
    pub icons: Vec<Option<String>>,
}

/// A page's button: what [`Call::EventAction`] names, and its label.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct EventAction {
    pub id: String,
    pub label: String,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub struct ClanOutcome {
    pub account: String,
    pub outcome: String,
}

/// Redeem voucher on the Fleet: how the code went on one account.
#[derive(Serialize, TS, Debug, PartialEq)]
#[ts(export)]
pub struct VoucherOutcome {
    pub account: String,
    pub redeemed: bool,
    /// `redeemed`, the website's verdict (`ALREADY_USED`…) or `failed`, then `: ` and its words.
    pub answer: String,
}

/// One of the In-Game Windows: the game's windows, read and worked from Orbiter.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GameWindow {
    Assembly,
    AssemblyUpgrade,
    Auction,
    BattleStation,
    Boosters,
    /// The clan's General Info.
    Clan,
    ClanMembers,
    ClanApplications,
    ClanDiplomacy,
    ClanBases,
    ClanBasesLogs,
    ClanFind,
    Dispatch,
    Equipment,
    GalaxyGates,
    GateDispatch,
    Hangar,
    HeroItems,
    Inventory,
    Logout,
    Nova,
    Pet,
    Quests,
    Shop,
    DarkShop,
    Skylab,
    Starmap,
    UrgentQuest,
    Vouchers,
    Warp,
    /// The client's feature bars and window frames.
    Windows,
    /// The game's own options for the account: quality, gameplay, display, audio.
    UserSettings,
    /// The game's own keyboard shortcuts for the account.
    KeyBindings,
    /// The game's chat, through Orbiter's own chat client: the account's side panel's Chat tab.
    Chat,
}

/// The window's panel in the game client: shown (opened by Orbiter, as the server sends no
/// echo), on the feature bar but closed, not on the bar, or none to show.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PanelState {
    Open,
    Closed,
    Unlisted,
    None,
}

/// A window as the game last said it: on a map (actions go out) or not, docked, its panel,
/// the page, and every window's badge.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WindowView {
    pub on_map: bool,
    /// At a base: what the hangar, the fit and a ship switch need.
    pub docked: bool,
    /// The map the hero is on (`4-4`).
    pub map: Option<String>,
    pub panel: PanelState,
    pub page: WindowPage,
    /// Every window's badge in the list, where something needs attention.
    pub badges: Vec<(GameWindow, Badge)>,
}

/// A page: how its data stands, how old it is, its Refresh and page-wide actions, a refusal
/// from the game, its key numbers, its sections, and a muted line at its foot.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WindowPage {
    pub state: PageState,
    /// How the page's last Refresh stands, its data shown meanwhile.
    pub update: Update,
    /// How old the data is: `list`, seconds ago.
    pub age: Option<Age>,
    /// The page's Refresh: one place on every page.
    pub refresh: Option<Act>,
    /// A chip beside the title (`read only`, `Ready`).
    pub chip: Option<Chip>,
    /// The coins the page spends, in its header.
    pub wallet: Vec<Money>,
    pub actions: Vec<Act>,
    /// The game's last refusal, or an ask with no answer.
    pub notice: Option<String>,
    /// Tabs in the header over every section's items, by their `group` (Config 1 / 2).
    pub tabs: Vec<Tab>,
    /// A select in the header beside the tabs (the Equipment page's ship): the one `on` shown,
    /// each one's `act` run on picking it.
    pub pick: Vec<Tab>,
    pub kpis: Vec<Kpi>,
    pub sections: Vec<Section>,
    pub foot: Option<String>,
}

/// How a page's data stands: shown, being read for the first time (a skeleton in the page's
/// shape), asked with no answer, or there's nothing to show.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum PageState {
    #[default]
    Ready,
    Loading {
        text: String,
        /// Key numbers the skeleton shows, and the look of its rows.
        kpis: u8,
        look: Look,
    },
    Failed {
        text: String,
    },
    Empty {
        text: String,
    },
}

/// A shown page's Refresh: none waiting, asked with no answer yet, or asked with none in time.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Update {
    #[default]
    Idle,
    Asking,
    NoAnswer,
}

/// A loading page's rows: a table, cards or tiles.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Look {
    #[default]
    Table,
    Cards,
    Tiles,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Age {
    pub what: String,
    #[ts(type = "number")]
    pub secs: i64,
}

/// How a chip, a bar or a card stands out: ready (green), running (blue), short (amber),
/// refused or low (red), done with (muted), or not at all.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Tone {
    #[default]
    None,
    Ok,
    Run,
    Warn,
    Bad,
    Mute,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Chip {
    pub text: String,
    pub tone: Tone,
}

/// What a price is paid in: a coin before the number.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Coin {
    Credits,
    Uridium,
}

/// An amount of a coin.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq)]
#[ts(export)]
pub struct Money {
    pub coin: Coin,
    pub amount: f64,
}

/// Something that fills: `have` of `need`.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq)]
#[ts(export)]
pub struct Fill {
    #[ts(type = "number")]
    pub have: i64,
    #[ts(type = "number")]
    pub need: i64,
    pub tone: Tone,
}

/// A countdown: seconds left, of how many in all when known.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Timer {
    #[ts(type = "number")]
    pub left_s: i64,
    #[ts(type = "number | null")]
    pub total_s: Option<i64>,
}

/// A key number: its label, a hint at the label's end (`15 / 15`), the value (or a coin and
/// amount, a bar, chips, or an action with its inputs), and a muted word after it.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[ts(export)]
pub struct Kpi {
    pub label: String,
    pub hint: Option<String>,
    pub value: Option<String>,
    pub sub: Option<String>,
    pub tone: Tone,
    pub icon: Option<String>,
    pub money: Option<Money>,
    pub bar: Option<Fill>,
    pub chips: Vec<Chip>,
    pub act: Option<Act>,
    /// Twice as wide as the others.
    pub wide: bool,
}

/// How a section lays its items out.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum Layout {
    /// Cards, `columns` to a row (0: as many as fit).
    Cards { columns: u8 },
    /// Icon tiles, 64 pixels or (`small`) 40.
    Tiles { small: bool },
    /// Rows of small tiles behind a label: a ship's fit, a slot to an item.
    Strips,
    /// A table: its columns, each `numeric` or not.
    Table { columns: Vec<Column> },
    /// One large card with a ring counting down.
    Hero,
    /// Each item's title as a paragraph.
    Text,
    /// The client's stage with each window's frame where it sits.
    Placement,
    /// Fields to edit, `columns` to a row: what a `Run::Form` button sends.
    Form { columns: u8, fields: Vec<Input> },
    /// A chat: the section's tabs a room each, the picked one's lines (cells: time, sender,
    /// text) kept scrolled to the newest, and a line to type that `send` sends with the tab
    /// as its `room` and the line as its `text`; `retry` when the chat is down.
    Chat {
        send: Box<Act>,
        retry: Option<Box<Act>>,
    },
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Column {
    pub label: String,
    pub numeric: bool,
}

/// A titled run of items, with what it says without any; `filter`: a box finds items by name;
/// `folded`: shown as one line until opened (locked recipes).
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Section {
    pub title: String,
    pub count: Option<String>,
    pub layout: Layout,
    pub items: Vec<Item>,
    pub empty: String,
    pub filter: bool,
    pub folded: bool,
    /// In the side panel, beside the others.
    pub side: bool,
    /// Tabs over the items, by their `group`: the section shows one at a time.
    pub tabs: Vec<Tab>,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Tab {
    pub id: String,
    pub label: String,
    /// Picked first.
    pub on: bool,
    /// Its button: run on picking it (`switch`, a hangar), else shown on it (a shop tab's
    /// Load list); none: it only filters.
    pub act: Option<Act>,
    pub switch: bool,
}

/// A card, a tile or a row. What's set is shown: its icon (or initials), title and subtitle,
/// a chip, a big number, a tile's level and amount, a bar, a countdown, lines that fill, label
/// and value pairs, table cells, small tiles inside it, a note, its actions, and details shown
/// when opened.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[ts(export)]
pub struct Item {
    pub key: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<String>,
    pub initials: Option<String>,
    pub tone: Tone,
    pub chip: Option<Chip>,
    pub price: Option<Money>,
    pub big: Option<String>,
    pub level: Option<String>,
    #[ts(type = "number | null")]
    pub amount: Option<i64>,
    pub equipped: bool,
    pub selected: bool,
    pub faded: bool,
    /// A slot with nothing in it.
    pub empty: bool,
    pub bar: Option<Fill>,
    pub timer: Option<Timer>,
    pub lines: Vec<Line>,
    pub meta: Vec<(String, String)>,
    pub cells: Vec<Cell>,
    pub tiles: Vec<Item>,
    pub note: Option<Chip>,
    pub actions: Vec<Act>,
    pub details: Vec<(String, String)>,
    /// The tab it's under (a hangar, a shop tab, an auction's hour/day/week).
    pub group: Option<String>,
    /// A window's frame on the client's stage: x, y, width, height.
    pub frame: Option<[i32; 4]>,
}

/// A line inside a card: a label, and how far it filled, or a text, or done.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[ts(export)]
pub struct Line {
    pub label: String,
    pub fill: Option<Fill>,
    pub text: Option<String>,
    pub done: bool,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[ts(export)]
pub struct Cell {
    pub text: String,
    pub tone: Tone,
    pub chip: bool,
    pub mono: bool,
    pub icon: Option<String>,
}

/// A button: what it does, how it looks, why it can't now, the inputs that go in it, and the
/// question asked before it runs (a kick, a payout).
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Act {
    pub label: String,
    pub run: Run,
    pub style: ActStyle,
    pub disabled: Option<String>,
    pub inputs: Vec<Input>,
    pub confirm: Option<String>,
}

/// The one to do now (blue), a collect (green), a plain button, or in the item's ⋯ menu.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ActStyle {
    Primary,
    Go,
    Plain,
    Menu,
}

/// What a button calls: a window action, or one of the account's own calls.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum Run {
    Window {
        action: WindowAction,
    },
    SwitchHangar {
        hangar: i32,
    },
    AcceptQuest {
        quest: i32,
        urgent: bool,
    },
    VisitQuestGiver,
    /// Gives up a running quest.
    CancelQuest {
        quest: i32,
    },
    LogOut,
    /// The action with every form field of the page (as edited, else as shown) in its `values`.
    Form {
        action: WindowAction,
    },
    /// Puts these in the page's form fields, sending nothing; none: back to what's shown.
    SetForm {
        values: BTreeMap<String, FieldValue>,
    },
}

/// A form field's value.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(untagged)]
#[ts(export)]
pub enum FieldValue {
    Toggle(bool),
    Number(i32),
}

/// An input of a button: the action's field it sets, and how it's picked.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct Input {
    pub field: String,
    pub label: Option<String>,
    pub kind: InputKind,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum InputKind {
    /// A number; `each`: its price per one, the total said beside it (and what's short).
    Number {
        #[ts(type = "number")]
        value: i64,
        #[ts(type = "number")]
        min: i64,
        #[ts(type = "number | null")]
        max: Option<i64>,
        #[ts(type = "number")]
        step: i64,
        each: Option<Money>,
        #[ts(type = "number | null")]
        have: Option<i64>,
    },
    /// One of a few, as a segmented control.
    Choice {
        value: String,
        options: Vec<(String, String)>,
    },
    Toggle {
        value: bool,
    },
    /// A text; the button waits for one unless `optional`.
    Text {
        placeholder: String,
        optional: bool,
    },
    /// A key, picked by pressing it: its key code, -1 for none.
    Key {
        value: i32,
    },
}

/// Something done in a window by hand, once, as the game client would: one enum per page, each
/// tagged by `type` (`{ "type": "clanKick", "user": 1 }`), so the pages' types stay distinct.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(untagged)]
#[ts(export)]
pub enum WindowAction {
    Client(ClientAction),
    Assembly(AssemblyAction),
    Shop(ShopAction),
    Gates(GatesAction),
    Hangar(HangarAction),
    Equipment(EquipmentAction),
    Nova(NovaAction),
    Pet(PetAction),
    Skylab(SkylabAction),
    Clan(ClanAction),
    Vouchers(VoucherAction),
    GameSettings(GameSettingsAction),
}

macro_rules! window_actions {
    ($($variant:ident($action:ident)),* $(,)?) => {
        $(impl From<$action> for WindowAction {
            fn from(action: $action) -> Self {
                Self::$variant(action)
            }
        })*
    };
}

window_actions!(
    Client(ClientAction),
    Assembly(AssemblyAction),
    Shop(ShopAction),
    Gates(GatesAction),
    Hangar(HangarAction),
    Equipment(EquipmentAction),
    Nova(NovaAction),
    Pet(PetAction),
    Skylab(SkylabAction),
    Clan(ClanAction),
    Vouchers(VoucherAction),
    GameSettings(GameSettingsAction),
);

/// The game client's own: its panels, the item bar, the logout, the star map's jump, its
/// windows and the chat.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ClientAction {
    /// Shows the window's panel in the game client.
    OpenPanel {
        window: GameWindow,
    },
    UseItem {
        item: String,
    },
    CancelLogout,
    StarmapJump {
        map: u32,
    },
    /// Shows or hides a window of the client (its feature bar item id).
    WindowShow {
        item: String,
        open: bool,
    },
    /// A chat line, or one of the chat client's `/` commands, typed in a room's tab (its path)
    /// or the whispers'.
    ChatSend {
        room: String,
        text: String,
    },
    /// Drops the chat link and dials again.
    ChatReconnect,
}

/// The assembly and the upgrades.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum AssemblyAction {
    AssemblyRefresh,
    AssemblyBuild {
        recipe: String,
        amount: i32,
    },
    AssemblyCollect {
        recipe: String,
    },
    AssemblyCollectAll,
    /// Raises copies of an item toward a level, as Auto Upgrade plans it.
    Upgrade {
        item: String,
        level: i32,
        copies: i32,
        fill: UpgradeFill,
        skip_equipped: bool,
    },
    /// Raises one copy (its item id) to a level.
    UpgradeCopy {
        id: i64,
        level: i32,
    },
    UpgradeCollect,
}

/// The auction and the shop.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ShopAction {
    AuctionList,
    AuctionBid {
        loot: String,
        kind: String,
        price: i32,
    },
    /// Buys a lot at its instant price (`AuctionQuickBuyRequest`).
    AuctionQuickBuy {
        loot: String,
        kind: String,
    },
    ShopList {
        tab: String,
    },
    ShopBuy {
        loot: String,
        tab: String,
        amount: i32,
    },
    /// Starts or stops an item's subscription.
    ShopSubscription {
        loot: String,
        tab: String,
    },
}

/// The galaxy gate builder, the dispatch and the gate dispatch.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum GatesAction {
    GgInfo,
    GgSpin {
        gate: String,
        amount: i32,
        multiplier: bool,
    },
    GgPlace {
        gate: String,
    },
    GgBuyLife {
        gate: String,
    },
    GgParts {
        gate: String,
    },
    DispatchList,
    DispatchSend {
        retriever: i16,
    },
    DispatchCollect {
        slot: i16,
    },
    DispatchInstant {
        slot: i16,
    },
    /// Buys another dispatch slot (`DispatchBuySlotRequest`).
    DispatchBuySlot,
    GateList,
    GateSend {
        gate: i16,
    },
    GateCollect {
        gate: i16,
    },
}

/// The hangar and the ship warp.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum HangarAction {
    HangarList,
    /// Flies another ship, docked.
    HangarActivate {
        ship: i32,
    },
    /// Flies to the dock and switches to the ship there (the bot running); asked again for the
    /// same ship, called off.
    HangarDockSwitch {
        ship: i32,
    },
    WarpRefresh,
    Warp {
        ship: i32,
    },
}

/// The Equipment page: the fit read, an item put in a row or taken off, the stay at the dock.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum EquipmentAction {
    /// The roster and the shown ship's fit asked for, anywhere.
    EquipmentRefresh,
    /// Another ship of the account shown (and changed), read from the roster.
    EquipmentShip {
        #[ts(type = "number")]
        ship: i64,
    },
    /// An item onto (`equip`) or off a row of config 1 or 2: the ship's, the P.E.T.'s, or a
    /// drone's (`drone`, else 0). Docked only.
    EquipmentMove {
        config: i32,
        on: EquipPlace,
        drone: i32,
        row: String,
        #[ts(type = "number")]
        item: i64,
        equip: bool,
    },
    /// The ammo an ammo- or rocket-buy CPU (`item`) buys by itself, by its loot id. Docked only.
    EquipmentCpuAmmo {
        #[ts(type = "number")]
        item: i64,
        ammo: String,
    },
    /// A drone sold for credits (`drone`, its id as the Drones rows have it). Docked only, and
    /// only with nothing on it in either config: what's on it would go with it.
    EquipmentSellDrone { drone: i32 },
    /// Off to the dock, staying there while the fit's changed.
    EquipmentDock,
    /// The stay at the dock over.
    EquipmentUndock,
}

/// Where a row of the fit is.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EquipPlace {
    Ship,
    Pet,
    Drone,
}

/// The N.O.V.A. captains.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum NovaAction {
    #[serde(rename = "novaRefresh")]
    Refresh,
    #[serde(rename = "novaToggle")]
    Toggle { captain: i32 },
    #[serde(rename = "novaDismiss")]
    Dismiss { captain: i32 },
    /// Raises a captain's perk (its index, 0 or 1) a level.
    #[serde(rename = "novaUpgradePerk")]
    UpgradePerk { captain: i32, perk: i32 },
}

/// The P.E.T.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum PetAction {
    #[serde(rename = "petLaunch")]
    Launch,
    #[serde(rename = "petRecall")]
    Recall,
    #[serde(rename = "petRepair")]
    Repair,
    #[serde(rename = "petBuyFuel")]
    BuyFuel,
    #[serde(rename = "petGear")]
    Gear { gear: i16 },
}

/// The Skylab.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum SkylabAction {
    #[serde(rename = "skylabRefresh")]
    Refresh,
    #[serde(rename = "skylabDetails")]
    Details { module: SkylabModule },
    #[serde(rename = "skylabUpgrade")]
    Upgrade { module: SkylabModule },
    /// Turns a module off when it's active, else on (`setActive`/`setInactive`).
    #[serde(rename = "skylabToggle")]
    Toggle { module: SkylabModule },
    /// Sends Promerium and Seprom from the Skylab to the ship.
    #[serde(rename = "skylabTransport")]
    Transport { promerium: i32, seprom: i32 },
}

/// The clan.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum ClanAction {
    /// Asks for the clan's stations (`ClanBattleStationInfoRequest`).
    #[serde(rename = "clanStations")]
    Stations,
    /// Asks for the clan record (`LoginInitClanRequest`).
    #[serde(rename = "clanRefresh")]
    Refresh,
    /// Asks for the bases log's newest page, or (`more`) the next older one.
    #[serde(rename = "clanLog")]
    Log { more: bool },
    /// Removes a member (`DeleteClanMemberRequest`).
    #[serde(rename = "clanKick")]
    Kick { user: i32 },
    /// This account leaves its clan (`LeaveClanRequest`).
    #[serde(rename = "clanLeave")]
    Leave,
    /// Pays a member out of the clan treasury, `reason` in the tax log.
    #[serde(rename = "clanPayout")]
    Payout {
        user: i32,
        amount: i32,
        reason: String,
    },
    /// Lets an applicant in (`ApplyAcceptRequest`).
    #[serde(rename = "clanAccept")]
    Accept { apply: i32 },
    /// Removes an application (`ApplyDeclineRequest`).
    #[serde(rename = "clanDecline")]
    Decline { apply: i32 },
    /// Finds clans by name or tag (`ClanFilterSearchRequest`).
    #[serde(rename = "clanSearch")]
    Search { lookup: String },
    /// Applies to a clan (`ApplyClanRequest`).
    #[serde(rename = "clanApply")]
    Apply { clan: i32 },
}

/// The vouchers.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum VoucherAction {
    VouchersRefresh,
    /// Redeems a voucher code on the website.
    VoucherRedeem {
        code: String,
    },
}

/// The game's settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum GameSettingsAction {
    /// Sends the quality, gameplay, display and audio settings that differ from the game's.
    SaveUserSettings {
        values: BTreeMap<String, FieldValue>,
    },
    /// Sends the whole keymap.
    SaveKeyBindings {
        values: BTreeMap<String, FieldValue>,
    },
}
