//! What the UI shows of an account in the game: its stats, the hero and the map, and death
//! replays.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{SafetyPlace, SkylabModule};

/// What an account made of its session (see `game::stats`).
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StatsView {
    /// Seconds the bot ran.
    #[ts(type = "number")]
    pub runtime: u64,
    pub credits: StatGain,
    pub uridium: StatGain,
    pub experience: StatGain,
    pub honor: StatGain,
    pub deaths: u32,
    /// NPCs destroyed, boxes taken, ore through the cargo, items from boxes (by loot id); most
    /// first.
    pub kills: Vec<StatCount>,
    pub boxes: Vec<StatCount>,
    pub ores: StatOres,
    pub loot: Vec<StatCount>,
    /// The inventory's resources (keys, permits, blueprint parts, ore in storage): the Backpage
    /// tab.
    pub resources: Vec<StatResource>,
    /// Every death this session, newest first.
    pub death_list: Vec<DeathRow>,
    /// The galaxy gate runs this session and what each gave, newest first.
    pub gate_runs: Vec<GateRunView>,
    /// The event rewards the server confirmed while connected, newest first; Reset keeps them.
    pub event_rewards: Vec<EventRewardView>,
}

/// Ore through the cargo this session, by name and most first: collected (the ship's and the
/// P.E.T.'s pickups), received (a Skylab transport), put into the lab, sold, and out of it
/// otherwise.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct StatOres {
    pub collected: Vec<StatCount>,
    pub received: Vec<StatCount>,
    pub lab: Vec<StatCount>,
    pub sold: Vec<StatCount>,
    pub other: Vec<StatCount>,
}

/// An inventory item this session: when first seen and now.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct StatResource {
    pub name: String,
    #[ts(type = "number")]
    pub init: i64,
    #[ts(type = "number")]
    pub now: i64,
}

/// A death.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct DeathRow {
    /// Unix milliseconds.
    #[ts(type = "number")]
    pub at: i64,
    pub map: String,
    pub killer: String,
    /// The killer's clan tag, if it was in sight.
    pub clan: String,
    /// The wave of the gate it was run in, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub wave: Option<i16>,
}

/// A galaxy gate run.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct GateRunView {
    pub gate: String,
    /// Trinity's Hellfire or Genome, ABG's Alpha, Beta or Gamma.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub part: Option<String>,
    /// Unix milliseconds; `ended` once the hero left.
    #[ts(type = "number")]
    pub started: i64,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ended: Option<i64>,
    pub completed: bool,
    pub rewards: Vec<StatCount>,
}

/// An event's ranking reward (`EventRewardConfirmationCommand`).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct EventRewardView {
    #[ts(type = "number")]
    pub at: i64,
    pub event: String,
    /// 0: unranked.
    pub rank: i32,
    pub items: Vec<EventRewardItem>,
}

/// What an event reward gives: an item (its amount and icon, `item/<loot id>` under
/// `/api/icons/`), `Title: …`, or `Achievement: …` (its level).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct EventRewardItem {
    pub name: String,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub amount: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
}

/// A currency this session, and per hour the bot ran.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StatGain {
    #[ts(type = "number")]
    pub earned: i64,
    #[ts(type = "number")]
    pub spent: i64,
    /// Earned per hour.
    #[ts(type = "number")]
    pub per_hour: i64,
    /// The account's total, once the game said.
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub total: Option<i64>,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct StatCount {
    pub name: String,
    #[ts(type = "number")]
    pub count: i64,
}

/// Where a connected account is in the game.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionView {
    /// The server it landed on, like `de2`; may be one Orbiter doesn't list.
    pub server: String,
    pub user_id: String,
    pub map_id: u32,
    /// The account's hangars, as at the login.
    pub hangars: Vec<HangarView>,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HangarView {
    pub id: i32,
    pub slot: i32,
    pub ship: String,
    pub name: String,
    pub active: bool,
}

/// The hero and its surroundings, for the account view.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameView {
    pub map_id: u32,
    /// Like `2-3`; `map 91` for a map without one we know.
    pub map_name: String,
    /// The map's size in map units.
    pub map_width: i32,
    pub map_height: i32,
    pub x: i32,
    pub y: i32,
    /// Where the hero is flying, while it flies.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<MapPoint>,
    /// Milliseconds until it gets there, flying straight at a steady speed: the UI animates the
    /// way.
    pub arrives_in: u32,
    /// The waypoints after the target on the way around obstacles, the last where it ends.
    pub route: Vec<MapPoint>,
    // Hull points fit in a JS number, so no BigInt.
    #[ts(type = "number")]
    pub hitpoints: i64,
    #[ts(type = "number")]
    pub hitpoints_max: i64,
    pub shield: i32,
    pub shield_max: i32,
    /// The cargo, in use and room.
    pub cargo: i32,
    pub cargo_max: i32,
    /// The ship fired at, else the one selected: its hull and shield, once known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub focus: Option<FocusView>,
    /// Chat lines heard so far (room lines and whispers in), for the chat's unread count.
    pub chat_heard: u32,
    /// Other ships around, by id: a patch then carries the ships that moved, not all.
    pub ships: BTreeMap<i32, MapShip>,
    /// Boxes, ore, mines and so on around, by id.
    pub entities: BTreeMap<String, MapEntity>,
    pub portals: Vec<MapPortal>,
    pub stations: Vec<MapStation>,
    pub zones: Vec<MapZone>,
    /// Safe places, with their defaults.
    pub places: Vec<MapPlace>,
    /// Milliseconds since the login, as of this update (the map's jumps wait 15 s).
    #[ts(type = "number")]
    pub online_ms: u64,
    /// What has the ship as the bot last ran: the module, or what took over from it, like
    /// `Ore Seller` or `Repairing`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub doing: Option<String>,
    /// What keeps Auto Loadout's template off the ship, while it waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub loadout_waiting: Option<String>,
    /// The quests running, then those of the quest list.
    pub quests: Vec<QuestView>,
    /// The server's urgent quest on offer or running, and the seconds left on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub urgent: Option<QuestView>,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub urgent_left_s: Option<i64>,
    /// In a quest giver's range (quests can be taken); how many more can be taken, once said.
    pub at_quest_giver: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub quest_slots: Option<i32>,
    /// The hero's group, if it's in one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub group: Option<GroupView>,
    /// The boosters' seconds left, the shop's or the live count's, whichever is more (Auto Buy
    /// Booster's Remaining).
    pub boosters: Vec<BoosterLeft>,
    /// The hero's ship, by its type (`ship_aegis`).
    pub ship: String,
    /// The effects on the hero (its `VisualModifier`s), like `SPEED_BOOST`.
    pub effects: Vec<String>,
    /// The item bar's timers that run: abilities on, or cooling down.
    pub timers: Vec<ItemTimerView>,
    /// Where the P.E.T. locator last pinged, for a while after.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pet_locator: Option<MapPoint>,
    /// The game's event log of the last seconds (rewards, targets, deaths), newest last.
    pub log: Vec<LogLineView>,
    /// NPCs the fleet's other accounts on this server and map see that this one doesn't.
    /// Filled by the fleet.
    pub fleet_npcs: BTreeMap<i32, FleetNpc>,
    /// The fleet's other accounts on this server and map that this one doesn't see. Filled by the
    /// fleet.
    pub fleet_ships: Vec<FleetShip>,
    /// The hero's name, and its clan's tag (empty without a clan).
    pub hero_name: String,
    pub clan_tag: String,
    /// The ship config in use, 1 or 2, once the server said.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub config: Option<u8>,
    /// The drone formation in use, by its item (`drone_formation_f-01-tu`), once known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub formation: Option<String>,
    /// The fight's state the server last said on this map, as the hero panel shows it
    /// (`Out of range`, `Escaped`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub combat_state: Option<String>,
    /// The nano hull now and at most (0 at most: none).
    pub nano_hull: i32,
    pub nano_hull_max: i32,
    /// Where the hero is, as the HUD tags it, in its order: `PEACE`, `STATION`, `GATE`,
    /// `RADIATION`, `REPAIR` (the repair robot at work).
    pub ship_state: Vec<String>,
    /// On a hangar facility: the equipment can be changed.
    pub equip_ready: bool,
    /// The P.E.T. while it's out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pet: Option<PetView>,
    /// The laser ammo on hand (the one in use selected), then the rockets and the launcher's
    /// ammo in use, with how many of each.
    pub ammo: Vec<AmmoView>,
    /// The server's wall clock as of this update (Central European time, in milliseconds since
    /// 1970 read as UTC); none before the starmap said it.
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_clock: Option<i64>,
}

/// What only the settings show of an account's game: its recipes, items, upgrades, the
/// auction, the captains, the Skylab, the clan, the stock and so on.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameDetails {
    /// The N.O.V.A. captains, as the bot last asked for them.
    pub captains: Vec<CaptainView>,
    /// The auction's lots, as the last list had them.
    pub auctions: Vec<AuctionLotView>,
    /// The last rounds' results, as the last list had them.
    pub auction_results: Vec<AuctionResultView>,
    /// The galaxy gates being built: parts built of how many, lives on the map; and the free
    /// spins (extra energy).
    pub gg_gates: Vec<GgGateView>,
    pub gg_free: i32,
    /// The items on the item bar the ship has, by id (`ability_…`, `tech_…`…).
    pub items: Vec<String>,
    /// The assembly's recipes the account can build, by loot id.
    pub recipes: Vec<String>,
    /// The items owned that can be upgraded: the copies' levels, the cap, how many upgrading.
    pub upgradeable: Vec<UpgradeableView>,
    /// The invites to the hero's group, by who sent them.
    pub invites: Vec<InviteView>,
    /// The fleet's group board, as this account sees it: the accounts on its game server going
    /// for a group gate.
    pub board: Vec<BoardEntry>,
    /// The dispatch's galaxy gates (by dispatch gate id), and what each is doing: `Available`,
    /// the time left, `Completing…`, or `Collect`.
    pub dispatch_gates: Vec<DispatchGateView>,
    /// The Skylab's modules, as it last said; none before it was looked at.
    pub skylab: Vec<SkylabModuleView>,
    /// The clan record, as the server last sent it; none before it was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub clan: Option<ClanView>,
    /// The day each member was last paid by the Clan Credit Sender (`yyyy-mm-dd`).
    pub clan_paid: Vec<ClanPaid>,
    /// How many of each Auto Buy Items row's item the account has (none: not known yet).
    pub stock: Vec<Stock>,
    /// The lasers' reach the Auto Range Detector learnt, once confident; by NPC, the most
    /// hits (both ways) first, then by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub learned_range: Option<i32>,
    pub learned_ranges: Vec<LearnedRangeView>,
}

/// The hero's P.E.T.: its name, level, hull, shield and fuel (0 at most: not said).
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PetView {
    pub name: String,
    pub level: i32,
    pub hull: i32,
    pub hull_max: i32,
    pub shield: i32,
    pub shield_max: i32,
    #[ts(type = "number")]
    pub fuel: i64,
    #[ts(type = "number")]
    pub fuel_max: i64,
}

/// Ammo: its item (`ammunition_laser_ucb-100`), how many, and whether it's in use.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AmmoView {
    pub item: String,
    #[ts(type = "number")]
    pub count: i64,
    pub selected: bool,
}

/// An item bar timer: the item, on (else cooling down), what's left of how long.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ItemTimerView {
    pub item: String,
    pub active: bool,
    pub left_ms: u32,
    pub max_ms: u32,
}

/// An event log line and how long ago it came.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogLineView {
    pub text: String,
    pub age_ms: u32,
}

/// An NPC another account of the fleet sees on the same map: its id, name, where, and who saw
/// it.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FleetNpc {
    pub id: i32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    /// Where it is flying, while it flies, and in how many milliseconds it gets there.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<MapPoint>,
    pub arrives_in: u32,
    pub by: String,
}

/// Another account of the fleet on the same map: its hero's name, where, and where it flies.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FleetShip {
    pub name: String,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<MapPoint>,
    pub arrives_in: u32,
}

/// What the Auto Range Detector learnt of an NPC: the
/// hero's hits on it, their average distance and furthest (Our Range, Our Max); its hits on the
/// hero, the same (NPC Range, NPC Max). Shown only: nothing flies by it.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LearnedRangeView {
    pub npc: String,
    pub hits: u32,
    pub reach: i32,
    pub max: i32,
    pub npc_hits: u32,
    pub npc_reach: i32,
    pub npc_max: i32,
}

/// A Skylab module as its table shows it: its level of how many; `Available`,
/// `Upgrading` or `Max level`, and the seconds the upgrade has left; a collector's robots
/// active of how many.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkylabModuleView {
    pub module: SkylabModule,
    pub level: i32,
    pub max_level: i32,
    pub status: String,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub upgrade_left_s: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub robots: Option<(i32, i32)>,
}

/// The clan record: the treasury, whether this account may pay out (`Payout right: …`), its
/// members.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClanView {
    #[ts(type = "number")]
    pub credits: i64,
    pub rights: String,
    pub members: Vec<ClanMemberView>,
    /// Seconds since it came.
    pub age_s: u32,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClanMemberView {
    pub user_id: i32,
    pub name: String,
    pub rank: String,
    pub max_payout: i32,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClanPaid {
    pub user_id: i32,
    pub day: String,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoosterLeft {
    pub loot: String,
    #[ts(type = "number")]
    pub left_s: i64,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Stock {
    pub loot: String,
    #[ts(type = "number")]
    pub have: i64,
}

/// A quest: its type (`Mission`…), its title (as the game's language file has it), the level
/// it needs; `running`,
/// `available`, `locked`, `completed` or `disabled`; selected in the HUD; its conditions, if
/// known (running, or asked about).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QuestView {
    pub id: i32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    pub min_level: i32,
    pub status: String,
    pub selected: bool,
    /// The Quest module can work it (kills and collecting in space).
    #[serde(default)]
    pub workable: bool,
    pub conditions: Vec<QuestConditionView>,
}

/// A quest condition: what of what (`Kill NPC: Saimon`), how far along.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QuestConditionView {
    pub what: String,
    #[ts(type = "number")]
    pub progress: i64,
    #[ts(type = "number")]
    pub goal: i64,
    pub done: bool,
}

/// The ship the hero fights or has selected.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FocusView {
    pub name: String,
    pub npc: bool,
    /// Fired at, not just selected.
    pub attacking: bool,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hull: Option<i64>,
    #[ts(type = "number")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hull_max: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shield: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shield_max: Option<i32>,
}

/// An item that can be upgraded, and its highest level.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpgradeTarget {
    pub item: String,
    pub max_level: i32,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpgradeableView {
    pub item: String,
    /// Levels as the game shows them (1 for a new item).
    pub levels: Vec<i32>,
    pub max_level: i32,
    pub upgrading: i32,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DispatchGateView {
    pub id: i16,
    pub status: String,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GgGateView {
    /// Like `alpha`.
    pub name: String,
    pub parts: i32,
    pub total: i32,
    pub lives: i32,
}

/// The live map's menu: use the repair bot; stop firing; fly to a gate and jump,
/// in the module's place (the bot stopped too) until the gate is gone.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum MapAction {
    Repair,
    StopAttack,
    Jump { portal: i32 },
}

/// What to do about the group: leave it; kick a member or make it the leader (leading); invite
/// a player by name or user id; take or turn down an invite.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum GroupAction {
    Leave,
    Kick { member: i32 },
    Lead { member: i32 },
    Invite { name: String },
    InviteId { player: i32 },
    Accept { inviter: i32 },
    Decline { inviter: i32 },
}

/// The hero's group: who leads (and whether that's us), how many fit, members may invite or
/// not, and the other members.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GroupView {
    pub leader: i32,
    pub leading: bool,
    pub max_size: i32,
    pub open: bool,
    pub members: Vec<MemberView>,
}

/// A group the fleet forms from the account that leads it: these players invited by user id, the
/// fleet's own accounts among them taking the invite by themselves. `keep`: formed again whenever
/// one drops out (a reconnect, a kick); else once, until all are in or it lapses.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Pact {
    pub members: Vec<PactMember>,
    pub keep: bool,
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PactMember {
    pub id: i32,
    pub name: String,
}

/// A group member: its map's name (empty: not known), and logged out or not.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemberView {
    pub id: i32,
    pub name: String,
    pub map: String,
    pub logged_out: bool,
}

/// The group gates on the fleet's group board.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BoardGate {
    Hades,
    Quarantine,
    Low,
}

/// An account on the fleet's group board: the group
/// gate it's going for and its stage there (0: not in yet), its map (0: not known), the group
/// it's in (its leader's user id, 0: none), and whether it's the board's leader for the gate.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoardEntry {
    pub account: String,
    pub user_id: i32,
    pub gate: BoardGate,
    pub stage: i32,
    pub map: u32,
    pub group_leader: i32,
    pub leader: bool,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InviteView {
    pub from: i32,
    pub name: String,
}

/// An auction lot: its item (`lootId`), slot (`hour`, `day`, `week`) and category.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AuctionLotView {
    pub loot: String,
    pub kind: String,
    pub group: String,
}

/// A lot won in a past round: its item, slot (`hour`, `day`, `week`), category, winner, the
/// winning bid, and whether the account won it.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AuctionResultView {
    pub loot: String,
    pub kind: String,
    pub group: String,
    pub winner: String,
    #[ts(type = "number")]
    pub price: i64,
    pub mine: bool,
}

/// A N.O.V.A. captain: its perks labelled, like `HP +5.0%`; its energy; equipped or not.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CaptainView {
    pub id: i32,
    pub name: String,
    pub perks: Vec<String>,
    pub energy: i32,
    pub max_energy: i32,
    pub active: bool,
}

/// A safe place on the map, with its default modes, and what to call it.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct MapPlace {
    #[serde(flatten)]
    pub place: SafetyPlace,
    pub name: String,
}

/// A jump gate.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct MapPortal {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    /// The map it leads to, if it's a known gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to: Option<String>,
}

/// A battle station, one of its modules, or another asset on the map.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct MapStation {
    pub id: i32,
    /// Its asset type, lower case: `battlestation`, `satellite`, `healing_pod`…
    pub kind: String,
    pub name: String,
    /// Of our faction.
    pub ours: bool,
    pub x: i32,
    pub y: i32,
}

/// An area of the map.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct MapZone {
    pub id: String,
    /// Its type, lower case: `no_access`, `radiation`, `mine_field`, `enter_leave`…
    pub kind: String,
    pub shape: ZoneShape,
}

/// A zone's outline, in map units.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ZoneShape {
    Circle { x: i32, y: i32, radius: i32 },
    Polygon { points: Vec<MapPoint> },
}

/// Who another ship is to us.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum ShipKind {
    Npc,
    /// A player of our faction, or of a clan allied with ours or in a pact with it.
    Ally,
    Enemy,
    /// The hero's own P.E.T.
    Pet,
}

/// A place on the map, in map units.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct MapPoint {
    pub x: i32,
    pub y: i32,
}

/// A death replay, read for the replay window: the map each second,
/// the timeline's events, the packets and the account's log lines, each at its milliseconds of
/// the connection's clock. `/api/recordings/<name>/replay`.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayView {
    /// Unix milliseconds at the clock's 0.
    #[ts(type = "number")]
    pub wall_start: u64,
    /// What the timeline spans: the saved window, up to the end of the file.
    pub start: u32,
    pub end: u32,
    pub frames: Vec<ReplayFrame>,
    /// What's on the map besides the ships, each frame naming its own: it changes seldom.
    pub scenes: Vec<ReplayScene>,
    pub events: Vec<ReplayEvent>,
    /// The packets' names, which `packets` point into.
    pub names: Vec<String>,
    /// Each packet from `start`: when, and its name in `names`.
    pub packets: Vec<(u32, u32)>,
    /// The number in the file of `packets[0]`, for `/api/recordings/<name>/packets/<n>`.
    pub first_packet: u32,
    pub log: Vec<ReplayLogLine>,
}

/// The map at `at`, named as [`GameView`]'s so the map draws either.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayFrame {
    pub at: u32,
    /// Its [`ReplayScene`], by index.
    pub scene: u32,
    pub map_id: u32,
    pub map_name: String,
    pub map_width: i32,
    pub map_height: i32,
    pub x: i32,
    pub y: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<MapPoint>,
    pub arrives_in: u32,
    #[ts(type = "number")]
    pub hitpoints: i64,
    #[ts(type = "number")]
    pub hitpoints_max: i64,
    pub shield: i32,
    pub shield_max: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub focus: Option<FocusView>,
    pub ships: BTreeMap<i32, MapShip>,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayScene {
    pub entities: BTreeMap<String, MapEntity>,
    pub portals: Vec<MapPortal>,
    pub stations: Vec<MapStation>,
    pub zones: Vec<MapZone>,
}

/// A mark on the timeline: the hero died, killed, was attacked, changed maps, met
/// a captcha.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayEvent {
    pub at: u32,
    pub kind: ReplayEventKind,
    pub text: String,
}

#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReplayEventKind {
    Death,
    Kill,
    Attacked,
    Map,
    Captcha,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayLogLine {
    pub at: u32,
    pub text: String,
}

/// Another ship on the map, by its user id.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MapShip {
    pub id: i32,
    pub name: String,
    pub kind: ShipKind,
    pub x: i32,
    pub y: i32,
    /// Where it is flying, while it flies, and in how many milliseconds it gets there.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<MapPoint>,
    pub arrives_in: u32,
}

/// A thing on the map that isn't a ship: `box`, `ore`, `mine`, `beacon` or `firework`.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapEntity {
    /// The game's hash for it.
    pub id: String,
    pub kind: String,
    /// What sort of it: a box's type, like `BONUS_BOX`; empty if the game doesn't say.
    pub detail: String,
    /// Shown by the server now; otherwise remembered from before.
    pub in_sight: bool,
    pub x: i32,
    pub y: i32,
}
