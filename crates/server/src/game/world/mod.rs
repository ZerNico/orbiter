//! The game as we know it, folded out of the messages the server sends.
//!
//! Pure: messages in, state out, no I/O, so a recording can be replayed as a test. The hero is
//! ourselves (position, hull and shield, map); around it are other ships by user id, map
//! entities (boxes, ore, mines and so on) by their hash, and the map's portals, stations and
//! zones. A new map starts empty.
//!
//! Time is milliseconds since the connection started ([`Ms`]), given with every message. Ships
//! move in straight lines: a `MoveCommand` names the target and the time to get there, and a
//! ship's position in between is worked out from that. The server doesn't echo the hero's own
//! moves, so [`World::move_hero`] plans them from the hero's speed, as the client does, and gives
//! back the `MoveRequest` that tells the server. Every second or two its `BeaconCommand` says
//! where it has the hero; that is always a little behind our prediction (the move reached it
//! later, the beacon reaches us later), so the prediction stays unless it is more than
//! [`DESYNC`] off.

mod events;
mod hangar;
mod hero;
mod labyrinth;
mod map;
mod pet;
mod quests;
mod social;
mod trade;

pub use events::{
    Apotheosis, ApotheosisPhase, DseShip, Ebg, Escort, Expedition, ExpeditionInfo, FiestaPoints,
    FiestaWindow, Plutus, PlutusStatus, Schedule, TrekMission, TrinityDrop, TrinityWindow, VogInfo,
    VogMap, VoyagersWindow, WorldBoss,
};
pub use hangar::{
    Captain, Carried, DockSwitch, Equipment, Fit, HangarModule, Item, Nova, Perk, Recipe,
    UNITY_ONLY, rolls,
};
pub use hero::{Captcha, Death, MenuItem, ReviveOption};
pub use labyrinth::{Labyrinth, SkollNews, Synk};
pub use map::{ORE_NAMES, OUT_OF_RANGE, OWNERSHIP, Portal, Station, Zone, ore_name};
pub use pet::Pet;
pub use quests::{Quest, QuestCondition, QuestSlim, Urgent};
pub use social::{Clan, Group, Invites, Member};
pub use trade::{
    Auction, AuctionResult, Dispatch, Gg, GgGate, GgProgress, Lot, Retriever, Skylab,
    SkylabDetails, SkylabModuleState, SkylabOre, SkylabReceipt, TransportAnswer, gg_gate,
    progress_gate,
};

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use orbiter_protocol::{
    AnyItemCommand, AttackTypeModuleAttackType, CombatStateType, DispatchGateModuleStatusType,
    KillScreenPostCommand, Message, MoveRequest, VisualModifier, VisualModifierCommand, WindowType,
};

use super::atlas::{self, GG_MAPS, Gate, NORMAL_MAP};
use super::geometry::{Nearest, bearing, distance};
use crate::api::{
    AuctionLotView, AuctionResultView, CaptainView, DispatchGateView, GameDetails, GameView,
    GgGateView, GroupView, InviteView, MapEntity, MapPoint, MapPortal, MapShip, MapStation,
    MapZone, MemberView, ShipKind,
};
use crate::clock::central_european;
use crate::game::company::BL_MAPS;

/// Milliseconds since the connection started.
pub type Ms = u64;

/// Unix milliseconds: the wall clock, for what outlives a connection.
pub type Unix = i64;

/// A day in milliseconds.
pub const DAY: Unix = 86_400_000;

/// Seconds left of a countdown of `secs` said at `at` (below 0 once it's run out).
pub fn secs_left(secs: i64, at: Ms, now: Ms) -> i64 {
    secs - (now.saturating_sub(at) / 1000) as i64
}

/// A loot id's last part, as the logs name it: `equipment_weapon_laser_lf-4` is `lf-4`.
pub fn short_loot(loot: &str) -> &str {
    loot.rsplit('_').next().unwrap_or(loot)
}

/// `s` seconds.
pub fn secs(s: impl Into<Ms>) -> Ms {
    s.into() * 1000
}

/// `m` minutes.
pub fn mins(m: impl Into<Ms>) -> Ms {
    m.into() * 60_000
}

/// `item` pushed last, the first ones dropped past `cap`.
pub fn push_capped<T>(list: &mut std::collections::VecDeque<T>, item: T, cap: usize) {
    while list.len() >= cap {
        list.pop_front();
    }
    list.push_back(item);
}

/// `n` more of `name` in `list`, a new entry at its end the first time.
pub fn tally(list: &mut Vec<(String, i64)>, name: &str, n: i64) {
    match list.iter_mut().find(|(l, _)| l == name) {
        Some((_, sum)) => *sum += n,
        None => list.push((name.to_owned(), n)),
    }
}

/// Never done (`at` is `None`), or at least `gap` ago: done again now.
pub fn due(at: Option<Ms>, gap: Ms, now: Ms) -> bool {
    at.is_none_or(|at| now >= at + gap)
}

/// Since when `slot` holds `key`; another key (or none) starts it now.
pub fn since_for<K: PartialEq>(slot: &mut Option<(K, Ms)>, key: K, now: Ms) -> Ms {
    match slot {
        Some((k, since)) if *k == key => *since,
        _ => {
            *slot = Some((key, now));
            now
        }
    }
}

/// The visual modifiers ([`World::effects`]) more than one feature reads, by their ordinal.
pub mod effect {
    use orbiter_protocol::VisualModifier;

    /// An NPC's invincibility (effect 16), and the hero's Insta-shield.
    pub const INVINCIBILITY: i16 = VisualModifier::INVINCIBILITY as i16;
    /// The energy leech (effect 11).
    pub const ENERGY_LEECH: i16 = VisualModifier::ENERGY_LEECH_ARRAY as i16;
    /// The P.E.T.'s HP-Link (effect 326), and what holds it back: Orcus' assimilate, Prismatic
    /// Endurance.
    pub const HP_LINK: i16 = VisualModifier::HP_LINK as i16;
    pub const ASSIMILATE: i16 = VisualModifier::ASSIMILATE as i16;
    pub const PRISMATIC_ENDURANCE: i16 = VisualModifier::PRISMATIC_ENDURANCE as i16;
    /// A Citadel's draw fire on this ship: lured already.
    pub const DRAW_FIRE_TARGET: i16 = VisualModifier::DRAW_FIRE_TARGET as i16;
    /// PvP protection (effect 290) and Berserker's revenge (effect 325).
    pub const PVP_PROTECTION: i16 = VisualModifier::PVP_PROTECTION as i16;
    pub const REVENGE: i16 = VisualModifier::REVENGE as i16;
}

/// How far our hero may be from where the server has it before the server's position wins.
const DESYNC: f64 = 500.0;
/// So many jumps refused with no gate near within so long: the server has the hero elsewhere.
/// One alone isn't: the server may not have the ship at the gate yet, just arrived.
const NO_GATE_REFUSALS: usize = 3;
const NO_GATE_WITHIN: Ms = 30_000;
/// A ship's laser counts as firing this long after its last run or hit.
pub const FIRING: Ms = 5000;
/// A Citadel's draw fire, the ability (102 casts effect 36).
const DRAW_FIRE: i32 = 102;

/// A hit the hero took or dealt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeroHit {
    pub seq: u64,
    pub at: Ms,
    pub attacker: i32,
    pub victim: i32,
    pub damage: i32,
    /// By lasers (else rockets, mines and the like).
    pub laser: bool,
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct World {
    pub hero: Option<Hero>,
    /// The map the hero is on, once the server said.
    pub map_id: Option<u32>,
    pub ships: BTreeMap<i32, Ship>,
    /// How far docked escorts sit from their mothership, as a share of the measured ring
    /// (Hitac's Dock ring size; `None` until Hitac ran: the full ring).
    pub dock_ring_scale: Option<f64>,
    pub entities: BTreeMap<String, Entity>,
    /// Jump gates by their id.
    pub portals: BTreeMap<i32, Portal>,
    /// The company whose own a pirate gate is (design 51, its one decoration): on 5-X only
    /// that company jumps through it. By gate id.
    pub portal_company: BTreeMap<i32, i32>,
    /// Battle stations, their modules and other assets, by their id.
    pub stations: BTreeMap<i32, Station>,
    /// What the game said about clan battle stations: the starmap, windows, hitpoints.
    pub cbs: super::cbs::Cbs,
    /// Areas of the map (`MapAddPOICommand`) by their id.
    pub zones: BTreeMap<String, Zone>,
    /// The way the hero flies around obstacles (see [`super::pathfinder::steer`]).
    pub route: Option<super::pathfinder::Route>,
    /// The last box asked for and when, so a legacy reply about "the box" can be put down to
    /// it.
    pub last_collect: Option<(String, Ms)>,
    /// A jump under way: the map it left, and when it started.
    pub jumping_from: Option<(u32, Ms)>,
    /// Just arrived through a gate: where the ship appeared and the map it came from, until the
    /// gate it came out of shows.
    pub arrived: Option<((i32, i32), u32)>,
    /// Gates learned from jumps, for the fleet to keep (see [`super::atlas`]).
    pub learned: Vec<Gate>,
    /// When the map last changed, so travel waits for the new map's gates.
    pub map_since: Ms,
    /// No jump before then: the server said the gate is cooling down (legacy `0|A|STM|jump15`).
    pub jump_blocked_until: Ms,
    /// When the server last broke a logout off (`LogoutCommand` cancelled, legacy `0|t`).
    pub logout_broken_at: Option<Ms>,
    /// How often the server broke a logout off on this connection.
    pub logout_broken: u32,
    /// What had the ship at the bot's last tick, for the UI (see [`GameView::doing`]).
    pub doing: Option<&'static str>,
    /// The wave of the gate the module ran, at the bot's last tick: the deaths take it.
    pub gate_wave: Option<i16>,
    /// The module's word on it (the quest worked, say).
    pub detail: Option<String>,
    /// What keeps Auto Loadout's template off the ship, at the bot's last tick, for the map.
    pub loadout_waiting: Option<String>,
    /// Why the module may not be switched away from now, at the bot's last tick (a gate run
    /// mid-way, Palladium's sell ship): the scheduler waits for it.
    pub holds_switch: Option<String>,
    /// Auto Lab applying the lab ore in a cargo at the sell level, at the bot's tick: selling
    /// (Palladium's switch, the Ore Seller) waits for it.
    pub lab_busy: bool,
    /// Space stations (`SpaceStationCommand`) by their id: where each is, the middle of a peace
    /// area that counts as a base.
    pub space_stations: BTreeMap<i32, (i32, i32)>,
    /// The visual modifiers (`VisualModifier` ordinals) on each ship, the hero's too, that
    /// count as effects: an ability under way, a buff, a mark.
    pub effects: BTreeMap<i32, BTreeSet<i16>>,
    /// The protection zone round a ship (`PAYLOAD_PROTECTION_ZONE`): its radius, half the
    /// modifier's attribute.
    pub protection: BTreeMap<i32, i32>,
    /// Players blacklisted until then (Anti Push's offender): PvP
    /// targeting passes them over, the safety runs from them as from an attacker, crowd
    /// avoidance counts them as enemies. Kept up to date by Anti Push.
    pub blacklisted: BTreeMap<i32, Ms>,
    /// Ships casting a Citadel's draw fire (ability 102, effect 36), from
    /// its activation or start to its deactivation or stop.
    pub drawing_fire: BTreeSet<i32>,
    /// The ores in the cargo by their `OreType` (`AttributeOreCountUpdateCommand`).
    pub ores: BTreeMap<i32, i64>,
    /// The server said what ores there are.
    pub ores_known: bool,
    /// The lab's upgrade slots (laser, rockets, speed, shield): the ore in each (its `OreType`)
    /// and its value out of 1,000,000, as the last `LabUpdateItemCommand` said; and how many of
    /// those came.
    pub lab: [Option<(i32, i64)>; 4],
    pub lab_reports: u32,
    /// The N.O.V.A. captains.
    pub nova: Nova,
    /// The items in the inventory by their item id (`UserInventoryModule`,
    /// `InventoryItemUpdatedCommand`, `InventoryItemRemovedCommand`).
    pub inventory: BTreeMap<i64, Item>,
    /// Each item's rolls (its modifiers: `DAMAGE` 20, `HONOUR` 2…) by item id, as the hangar's
    /// item list says them (`HangarShipsCommand`'s `modifiers`, `DAMAGE,20;HONOUR,2`); an item
    /// not in it: not known.
    pub rolls: BTreeMap<i64, Vec<(String, i32)>>,
    /// The uridium discounts the server states, in percent: premium, rebate, upgrade bonus
    /// hour (`UserInventoryModule`).
    pub discounts: Option<(i32, i32, i32)>,
    /// The dispatch: its retrievers and galaxy gates.
    pub dispatch: Dispatch,
    /// The assembly's recipes by their loot id (templates only, not upgrades of one item): what
    /// each is doing (`AssemblyRecipeContentModule` and its updates).
    pub recipes: BTreeMap<String, Recipe>,
    /// Of those: how many are in the making (building or finished), and how often each was built
    /// (its costs may rise with that).
    pub recipe_builds: BTreeMap<String, (i64, i32)>,
    /// The boosters running (`AttributeBoosterUpdateCommand`): seconds left, as of when.
    pub boosters: BTreeMap<String, (i64, Ms)>,
    /// How much each attribute is boosted, by its type (`AttributeBoosterUpdateCommand`'s
    /// `boostedAttributes`, the whole list each time).
    pub boosted: BTreeMap<String, f32>,
    /// Upgrades of one item: by recipe and the item's id, what each is doing.
    pub upgrades: BTreeMap<(String, i64), Recipe>,
    /// How many whole lists of upgrades came (`upgrades` is what the last one said, since).
    pub upgrade_lists: u32,
    /// The NPC and Agatus events: their window, and the seconds to the end of their spawn as
    /// the server last said (not counted down).
    pub npc_event: Option<(WindowType, i64)>,
    pub agatus_event: Option<(WindowType, i64)>,
    /// The NPC event's text key, naming which one it is.
    pub npc_event_key: Option<String>,
    /// The server's event schedule (`EventUpdateCommand`), when it came (see [`Schedule`]).
    pub schedule: Option<Schedule>,
    /// The account log's lines about the schedule, for the connection to write.
    pub schedule_log: Vec<String>,
    /// The world boss, as the server last said.
    pub boss: WorldBoss,
    /// The auction (`AuctionListCommand`).
    pub auction: Auction,
    /// The quests running (`QuestInitializationCommand`), by id; the one selected in the HUD.
    pub quests: BTreeMap<i32, Quest>,
    pub quest_privileged: Option<i32>,
    /// The quest list (`QuestListCommand` and its updates): by id, what can be taken; the
    /// details of those asked about (`QuestInfoCommand`).
    pub quest_list: BTreeMap<i32, QuestSlim>,
    /// When the last whole list came (`QuestListCommand`): at a giver, its offers.
    pub quest_list_at: Option<Ms>,
    pub quest_infos: BTreeMap<i32, Quest>,
    /// The quest givers in range (`QuestGiversAvailableCommand`), by asset id; visits to one
    /// asked for by hand.
    pub quest_givers: BTreeSet<i32>,
    pub giver_asks: u32,
    /// The ship to fly to the dock and switch to there, asked for by hand (Hangar's Dock &
    /// switch), and how the last such switch ended, when.
    pub dock_switch: Option<DockSwitch>,
    pub dock_switch_end: Option<(String, Ms)>,
    /// What was asked for on the map by hand and isn't done yet (see [`super::manual`]).
    pub by_hand: Option<super::manual::ByHand>,
    /// How many more quests can be taken (`maxQuests`: live, it went from 2 to 1 on taking
    /// one), once said.
    pub quest_slots: Option<i32>,
    /// Condition states for quests not known yet, by condition id: progress, active, done.
    pub condition_states: BTreeMap<i32, (i64, bool, bool)>,
    /// The urgent quest on offer (`DiminishingQuest…`): running, it's among `quests` too.
    pub urgent: Option<Urgent>,
    /// The minimap's marks (`CreateMinimapMark`, gone with `RemoveMinimapMark` or the map), by
    /// uid: where, and until when (its pings: `count` × `interval` s).
    pub minimap_marks: BTreeMap<String, (i32, i32, Ms)>,
    /// The clans a name or tag search found (`ClanSearchNameTagCommand`): what was looked up,
    /// and each clan's id, tag and name.
    pub clan_search: Option<(String, Vec<Clan>)>,
    /// The last clan application's answer (`ApplyClanCommand`): the clan, accepted or refused.
    pub clan_applied: Option<(i32, bool)>,
    /// The shop's lists and buy answers.
    pub shop: super::shop::Catalog,
    /// The galaxy gate builder (`GalaxyGateBuilderInfoCommand` and the like).
    pub gg: Gg,
    /// The server's "galaxy gate on cooldown" (`msg_galaxy_gate_cooldown_active`): when it came,
    /// and the hours and minutes it said.
    pub gate_cooldown: Option<(Ms, u32, u32)>,
    /// The hero's raid gate (`RaidGateGameStageModule` in `PlayerUpdateCommand`): in one, and
    /// the stage it's on (Hades: 1 to 3).
    pub raid_gate: Option<(bool, i32)>,
    /// The last Hades gate message the log said (`msg_hadesgate_already_completed`,
    /// `msg_hadesgate_wrong_gate_stage`), numbered on from the connection's first, and when.
    pub hadesgate: Option<(u32, &'static str, Ms)>,
    /// The last time the server refused a gate's entry while a run of it is going on
    /// (`msg_quarantine_zone_wrong_gate_stage`): its key, and when.
    pub gate_refused: Option<(&'static str, Ms)>,
    /// The last NPCs the server announced on a map (`msg_npc_spawned_map`), oldest first,
    /// numbered on from the connection's first.
    pub npc_spawns: Vec<NpcSpawn>,
    /// The client's feature bar items by id, and whether each shows (`UILayoutCommand`,
    /// `UIFeatureBarCommand`): an event's item shows while it runs.
    pub features: BTreeMap<String, bool>,
    /// The Trinity Trials' drop level (`TrinityTrialsDropLevelCommand`), and how many of those
    /// came.
    pub trinity: Option<TrinityDrop>,
    pub trinity_drops: u32,
    /// Trinity Pass rewards to claim, free and VIP (`TrinityTrialsPassCommand`).
    pub trinity_pass: (bool, bool),
    /// The Voyager's Ascent gate window (`VoyagersGateWindowCommand`), and whether its pass has
    /// come (`VoyagersPassCommand`).
    pub voyagers: Option<VoyagersWindow>,
    pub voyagers_pass: bool,
    /// The Trinity Trials gate window (`TrinityTrialsGateWindowCommand`).
    pub trinity_window: Option<TrinityWindow>,
    /// The Gauntlet of Plutus's status (`PlutusStatusCommand`, alone or in `PlutusInfoCommand`).
    pub plutus: Option<Plutus>,
    /// The Mimesis Mutiny's escort, as the server last said (`PayloadEscortInfoCommand`, its key
    /// and time parts).
    pub escort: Escort,
    /// The Fiesta Gate's window (`Birthday2025GateWindowCommand`) and its activity rewards
    /// (`Birthday2025PointRewardCommand`).
    pub fiesta: Option<FiestaWindow>,
    pub fiesta_points: Option<FiestaPoints>,
    /// The Kristallon Apotheosis's progress (`ApotheosisProgressCommand`).
    pub apotheosis: Option<Apotheosis>,
    /// The Eternal Blacklight, as the server last said (`EternalBlacklight*Command`).
    pub ebg: Ebg,
    /// The Galaxy Trek's daily missions (`SpaceSearchMissionListCommand`), and when they came.
    pub trek: Option<(Vec<TrekMission>, Ms)>,
    /// The Vortex of Greed's info (`StrikeAndExitInfoCommand`).
    pub vog: Option<VogInfo>,
    /// Inside it, its map info (`StrikeAndExitMapInfoCommand`), and the coins the hero carries
    /// (`StrikeAndExitScoreCommand` for the hero, 0 after `StrikeAndExitRemoveScoreCommand`).
    pub vog_map: Option<VogMap>,
    pub vog_coins: Option<i32>,
    /// The Frozen Labyrinth's news (keys, times, the Synk, the Skolls announced).
    pub labyrinth: Labyrinth,
    /// The hull of the map's assets that said it (`AssetInfoCommand`), now and at most: the LoW's
    /// relays, charged at full.
    pub asset_hulls: BTreeMap<i32, (i64, i64)>,
    /// The quests the server said were completed on this connection (`QuestCompletedCommand`).
    pub completed_quests: BTreeSet<i32>,
    /// The quests the server said were failed on this connection (`QuestFailedCommand`).
    pub failed_quests: BTreeSet<i32>,
    /// The Deep Space Echoes (`Expedition*Command`).
    pub expedition: Expedition,
    /// The Skylab, as it last said (`Skylab*Command`).
    pub skylab: Skylab,
    /// The clan: its record, bases, log, searches and the answers to what was asked of it.
    pub clan: super::clan::Clan,
    /// What the Clan Credit Sender paid, by member (from the data directory).
    pub clan_paid: super::tasks::clan_credits::Ledger,
    /// The booty keys held, by their token (`0|A|BKEG|<n>`: the Echo keys' `BKEG`…`BKER`).
    pub booty_keys: BTreeMap<String, i32>,
    /// When the server last said there wasn't enough to pay for something
    /// (`0|A|STM|ttip_not_enough_resources`): for the Trinity drop level, and any.
    pub not_enough_at: Option<Ms>,
    pub short_at: Option<Ms>,
    /// The bonus calendar's reward can be claimed, and the days claimed so far
    /// (`MiniClientRewardInfoCommand`, `MiniClientRewardDayInfoCommand`).
    pub calendar: Option<(bool, i16)>,
    /// A captcha the server set (`CaptchaTriggerCommand`), until solved or blown up.
    pub captcha: Option<Captcha>,
    /// The group the hero is in (`GroupInitializationCommand` and updates), if any.
    pub group: Option<Group>,
    /// The group carried over from the last connection, the server having said nothing of it
    /// yet.
    pub group_kept: bool,
    /// The hub as this account saw it at this tick (see [`crate::game::hub`]).
    pub hub: crate::game::hub::View,
    /// The fleet's group board, from that (see [`crate::game::behaviours::group::Board`]).
    pub board: crate::game::behaviours::group::Board,
    /// The fleet's group the hero is in, as the fleet last gave it.
    pub pact: Option<crate::game::behaviours::group::PactRole>,
    /// The group invites to and from the hero.
    pub invites: Invites,
    /// The item bar's items (CPUs, ammo, abilities…) by their id, as the server keeps them
    /// (`MenuInitializationCommand`, then `MenuItemStatusCommand`).
    pub menu: BTreeMap<String, MenuItem>,
    /// The P.E.T. locator's last ping (`PetGearLocatorUpdate`): where, and when.
    pub locator: Option<(i32, i32, Ms)>,
    /// The game's event log, newest last, with when each line came: the map shows the recent.
    pub log: std::collections::VecDeque<(Ms, String)>,
    /// The hero was destroyed and isn't back yet (`KillScreenPostCommand`, or its own
    /// `ShipDestroyedCommand`).
    pub death: Option<Death>,
    /// The last connection left the hero dead, since then (see [`Death::at`]): a kill screen
    /// sent again on this one is the same death.
    pub died_at: Option<Ms>,
    /// On a hangar facility: the equipment can be changed (`EquipReadyCommand`).
    pub equip_ready: bool,
    /// The ships' ids by loot id, and the one flown (`HangarShipsCommand`), since when.
    pub hangar_ships: Vec<(i64, String, bool)>,
    pub hangar_ships_at: Option<Ms>,
    /// The last ship activated docked (`HangarShipActivateShipCommand`): whether it was, the
    /// ship flown now (its loot id), and when.
    pub ship_activated: Option<(bool, String, Ms)>,
    /// The drones' ids by position (`HangarShipEquipmentCommand`).
    pub drones: Vec<i32>,
    /// The drones' types (`drone_iris`), by id (`HangarShipsCommand`).
    pub drone_kinds: BTreeMap<i32, String>,
    /// The P.E.T.'s slots per row (`lasers`…), as many as it has (`HangarShipPetView`).
    pub pet_slots: BTreeMap<&'static str, usize>,
    /// The last fit read (`HangarShipEquipmentCommand`): the flown ship's, or another's Auto
    /// Loadout reads to take its items.
    pub equipment: Option<Equipment>,
    /// The fit of the ship picked on the Equipment page while it isn't the flown one (see
    /// [`World::picked_ship`]): kept apart, so a run of Auto Loadout plans on the flown ship's.
    pub other_fit: Option<Equipment>,
    /// The clan battle station modules in the hangar, by item id (`HangarShipsCommand`'s items
    /// of the station module type), and when that list came.
    pub station_modules: BTreeMap<i64, HangarModule>,
    pub station_modules_at: Option<Ms>,
    /// The last answer to a move, a clear or a load: when, done, and why not.
    pub equip_answer: Option<(Ms, bool, String)>,
    /// The server's last error popup (`PopupErrorMessageCommand`): when, and its code.
    pub refused: Option<(Ms, String)>,
    /// The active hangar and all of the account's with their ship's loot id, as the login said
    /// (the fleet's), the active one moved by a ship activated docked; no switch asked for
    /// before then (one failed).
    pub hangar: Option<i64>,
    pub hangars: Vec<(i64, String)>,
    pub hangar_blocked_until: Option<Ms>,
    /// Ships destroyed (not the hero) since the connection began.
    pub destroyed: u32,
    /// The hero's deaths since the connection began.
    pub hero_deaths: u32,
    /// The ship config in use, 1 or 2, once the server said (legacy `0|A|CC|n`, `0|S|CFG|n`).
    pub config: Option<u8>,
    /// The drone formation in use: its item, once the item bar said.
    pub formation: Option<String>,
    /// The fight's state as the server last said (`CombatStateCommand`), on this map.
    pub combat_state: Option<CombatStateType>,
    /// The last jump the server refused for the hero's level: when, and the level it wants
    /// (legacy `0|k|<level>`).
    pub jump_refused: Option<(Ms, u32)>,
    /// When a gate last refused the jump to a PvP map (`0|A|STM|jumpgate_failed_pvp_map`).
    pub pvp_gate_refused: Option<Ms>,
    /// When jumps were refused with no gate near the ship, lately (on this map).
    pub no_gate: Vec<Ms>,
    /// The server announced a restart in this many seconds (legacy
    /// `0|A|STM|server_restart_n_seconds|<n>`).
    pub restart_in: Option<u64>,
    /// The jump CPU's last news and when (legacy `0|A|JCPU|…` past its `JCPU`, or one of its
    /// `0|A|STM|…` messages).
    pub jump_cpu: Option<(Ms, Vec<String>)>,
    /// The ship the hero has selected, and the one it fires at (`ShipSelectionCommand`, its
    /// own `AttackLaserRunCommand`), and when it last fired.
    pub selected: Option<i32>,
    pub attacking: Option<i32>,
    pub fired_at: Option<Ms>,
    /// The target is out of the lasers' range until then (`AttackRangeExceededCommand`).
    pub out_of_range_until: Ms,
    /// When the server last refused a laser attack for want of lasers (`no_lasers_on_board`).
    pub no_lasers_at: Option<Ms>,
    /// The hero's P.E.T., as the server tells of it.
    pub pet: Pet,
    /// Hits between the hero and NPCs since the bot's last tick, and the reach learnt from them
    /// (the Auto Range Detector's).
    pub hits: Vec<super::behaviours::auto_range::Hit>,
    pub ranges: super::behaviours::auto_range::Ranges,
    /// The hero's latest hits taken and dealt (repairs left out), numbered from 1, for PvP
    /// Defense's damage race.
    pub hero_hits: VecDeque<HeroHit>,
    /// The Black Light times kept for the account, as read at the connection.
    pub bl_times: super::modules::blacklight::BlTimes,
    /// Daily Quests' Season Pass rerolls paid for today, kept for the account.
    pub paid_rerolls: super::modules::daily_quests::PaidRerolls,
    /// What only the In-Game Windows read (see [`super::windows::Seen`]).
    pub seen: super::windows::Seen,
    /// What the Events window reads (see [`super::events`]).
    pub event_pages: super::events::Kept,
    /// The game's chat, through Orbiter's own client (see [`super::chat`]).
    pub chat: super::chat::Chat,
}

/// The laser ammo on the item bar that's left (and the one selected, even out of it), then the
/// rockets and the launcher's ammo selected, and how many of each.
fn ammo_in_use(menu: &BTreeMap<String, MenuItem>) -> Vec<crate::api::AmmoView> {
    let view = |(id, item): (&String, &MenuItem)| crate::api::AmmoView {
        item: id.clone(),
        count: item.count,
        selected: item.selected,
    };
    let lasers = (menu.iter())
        .filter(|(id, item)| {
            id.starts_with("ammunition_laser_") && (item.count > 0 || item.selected)
        })
        .map(view);
    let others = ["ammunition_rocket_", "ammunition_rocketlauncher_"]
        .into_iter()
        .filter_map(|kind| {
            menu.iter()
                .find(|(id, item)| item.selected && id.starts_with(kind))
                .map(view)
        });
    lasers.chain(others).collect()
}

/// How long the map shows the P.E.T. locator's ping and the event log's lines.
const LOCATOR_SHOWN: Ms = 30_000;
pub const LOG_SHOWN: Ms = 12_000;
/// How many event log lines the world keeps.
const LOG_KEPT: usize = 8;

/// How long a jump cooldown from the server (`jump15`) blocks jumping.
const JUMP_COOLDOWN: Ms = 5000;

/// The ship comes out of a gate this near to it.
const ARRIVAL: f64 = 1500.0;
/// A jump ends this soon or not at all: a ship arriving later came some other way (a revive, a
/// relogin) and teaches nothing about gates.
const JUMP_TAKES: Ms = 20_000;
/// The gate a ship came out of shows this soon after it arrives, with the map's other gates.
const GATES_SHOW: Ms = 10_000;

/// How long after asking for a box a legacy reply is still about it.
const COLLECT_REPLY: Ms = 2000;
/// How long a box asked for isn't asked for again.
pub const COLLECT_LOCK: Ms = 1500;

/// The visual modifier of a protection zone round a ship (`PAYLOAD_PROTECTION_ZONE`).
const PAYLOAD_PROTECTION_ZONE: i16 = 117;

/// Seconds left as of `at`, counted down to `now`: some.
fn counting(end: Option<(i64, Ms)>, now: Ms) -> bool {
    end.is_some_and(|(s, at)| s > 0 && secs_left(s, at, now) > 0)
}

/// A map's name, as the client's: `1-1` to `4-4` are 1 to 16, `1-5` to `4-5` 17 to 29;
/// `map <id>` for one it doesn't name.
pub fn map_name(id: u32) -> String {
    (MAP_NAMES.get(&id)).map_or_else(|| format!("map {id}"), Clone::clone)
}

/// The maps' names by id, from the client's `maps-config.xml` (`pnpm proto:update` writes
/// them): `1-1`, `GG α`. Bundled, as the client ships it in its install.
static MAP_NAMES: std::sync::LazyLock<std::collections::HashMap<u32, String>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../data/map_names.json")).expect("the bundled map names")
    });

/// Every map the client names, by id.
pub fn map_names() -> impl Iterator<Item = (u32, &'static str)> {
    MAP_NAMES.iter().map(|(id, name)| (*id, name.as_str()))
}

/// The map with this usual name (`2-3`), as [`map_name`] names it.
pub fn map_named(name: &str) -> Option<u32> {
    let name = name.trim();
    (1..=29)
        .chain(91..=94)
        .chain(BL_MAPS)
        .find(|&id| map_name(id) == name)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hero {
    pub user_id: i32,
    pub name: String,
    pub ship_type: String,
    pub motion: Motion,
    /// Map units per second.
    pub speed: i32,
    /// 1 MMO, 2 EIC, 3 VRU.
    pub faction: i32,
    /// 0 without a clan.
    pub clan_id: i32,
    pub clan_tag: String,
    pub hitpoints: i64,
    pub hitpoints_max: i64,
    pub shield: i32,
    pub shield_max: i32,
    /// The nano hull now and at most (`ShipInitializationCommand`, `HitpointInfoCommand`).
    pub nano_hull: i32,
    pub nano_hull_max: i32,
    /// Cargo used and its room: `ShipInitializationCommand`, then `AttributeSpaceUpdateCommand`
    /// (cargo) and `UpdateCargoSpaceCommand`; and the ores coming
    /// and going, which the server doesn't follow with a space update (a sale, say).
    pub cargo: i32,
    pub cargo_max: i32,
    /// Where repairing is safe, by the server's `BeaconCommand` (`inPeaceArea`).
    pub in_peace_area: bool,
    /// Docked at a station, by the `BeaconCommand` (`inStation`).
    pub in_station: bool,
    /// Where the server last said the hero is (`BeaconCommand`), and when. It says so only
    /// when something changes (a gate, a station, a safe zone near), live as on OpenOrbit.
    pub server_at: Option<(i32, i32)>,
    pub server_said: Ms,
    pub near_gate: bool,
    pub in_radiation: bool,
    /// Cloaked: invisible to others (`ShipInitializationCommand`, `MapEventCloakStateCommand`).
    pub cloaked: bool,
    /// The repair robot repairs, by the `BeaconCommand` (`repairRobotActive`).
    pub repair_bot: bool,
    /// A premium account logs out sooner.
    pub premium: bool,
    /// Its level (0 before the server said).
    pub level: u32,
    /// Its honor points.
    pub honor: i64,
    pub credits: i64,
    pub uridium: i64,
}

impl Hero {
    /// The hull's share left, 0 to 1 (1 before the server said).
    pub fn hull_share(&self) -> f64 {
        share(self.hitpoints as f64, self.hitpoints_max as f64)
    }

    /// The shield's share left, 0 to 1.
    pub fn shield_share(&self) -> f64 {
        share(f64::from(self.shield), f64::from(self.shield_max))
    }
}

/// A log line part's text key: what's before its first `:`.
fn key(part: &str) -> &str {
    part.split(':').next().unwrap_or(part)
}

/// The hero's killer for a line: `(not named, cause X)` without a name, `X (NPC)` for an NPC;
/// with `every_cause` also `X (player)` and `X (MINE)`, else the bare name (the death log
/// names every cause, the session stats only NPCs).
pub fn killer_label(name: &str, cause: &str, every_cause: bool) -> String {
    match (name, cause) {
        ("", cause) => format!("(not named, cause {cause})"),
        (name, "NPC") => format!("{name} (NPC)"),
        (name, "PLAYER") if every_cause => format!("{name} (player)"),
        (name, cause) if every_cause => format!("{name} ({cause})"),
        (name, _) => name.to_owned(),
    }
}

/// What the kill screen says killed the hero (`MISC` if nothing), its typo mended.
pub fn cause_name(kill: &KillScreenPostCommand) -> String {
    kill.cause.as_ref().map_or("MISC".into(), |c| {
        format!("{:?}", c.cause).replace("RADITATION", "RADIATION")
    })
}

fn share(now: f64, max: f64) -> f64 {
    if max > 0.0 {
        (now / max).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ship {
    pub user_id: i32,
    pub name: String,
    pub ship_type: String,
    pub motion: Motion,
    pub npc: bool,
    pub faction: i32,
    /// Its clan and ours are allied or have a pact (`Some(true)`), are at war (`Some(false)`).
    pub clan_friend: Option<bool>,
    /// Its clan and ours have a non-aggression pact.
    pub pact: bool,
    /// Whom it fires lasers at, and when it last did (a laser run, or a hit on them).
    pub laser_target: Option<i32>,
    pub laser_at: Option<Ms>,
    /// Its hull and shield, now and at most, once the server said (selected, or hit).
    pub hull: Option<(i64, i64)>,
    pub shield: Option<(i32, i32)>,
    /// When its hull or shield last fell, and when its shield last rose.
    pub hurt_at: Option<Ms>,
    pub shield_rose_at: Option<Ms>,
    /// Who holds it and when anyone last fired at it (its lock owner: the first to fire
    /// at it from `AttackLaserRunCommand`, until it's left alone for [`OWNERSHIP`]; and legacy
    /// `0|n|LSH|<ship>|<owner>`, whose owner doesn't expire).
    pub owner: Option<(i32, Option<Ms>)>,
    /// When it showed up.
    pub seen_at: Ms,
    /// The NPC it escorts (`motherShipId`), 0 for none.
    pub mother_ship: i32,
    /// Its slot on its mothership's dock ring (`positionIndex`, 1 to 6).
    pub dock_index: i32,
    /// Its clan (0: none) and the clan's tag.
    pub clan_id: i32,
    pub clan_tag: String,
    /// Cloaked (`ShipCreateCommand`, `MapEventCloakStateCommand`).
    pub cloaked: bool,
    /// The hero's hits on it that did damage (Hitac's tagging).
    pub hero_hits: u32,
    /// Its drone formation's id (`DroneFormationChangeCommand`), once the server said.
    pub formation: Option<i32>,
    /// Who the server last said holds it (`0|n|LSH|<ship>|<owner>`).
    pub lsh_owner: Option<i32>,
}

/// An NPC announced on a map: `0|n|s|…|msg_npc_spawned_map|{k:%NPC_NAME%,v:…}{k:%MAP%,v:…}`.
#[derive(Debug, Clone, PartialEq)]
pub struct NpcSpawn {
    pub seq: u64,
    pub at: Ms,
    pub npc: String,
    /// The map's name, `2-3`.
    pub map: String,
}

/// How many announced NPCs the world keeps.
const NPC_SPAWNS: usize = 16;

/// A replacement's value in a legacy message: after `<key>,v:`, up to the
/// next `}`, cut at a `,`.
fn replacement(text: &str, key: &str) -> Option<String> {
    let start = text.find(&format!("{key},v:"))? + key.len() + 3;
    let value = &text[start..start + text[start..].find('}')?];
    Some(value.split(',').next().unwrap_or("").trim().to_owned())
}

impl Ship {
    /// The hull's share left (1 before the server said).
    pub fn hull_share(&self) -> f64 {
        match self.hull {
            Some((hp, max)) if max > 0 => hp as f64 / max as f64,
            _ => 1.0,
        }
    }

    /// ` (N% hp)` for a status line, empty while its hull isn't known.
    pub fn hp_note(&self) -> String {
        match self.hull {
            Some((hp, max)) if max > 0 => {
                format!(" ({}% hp)", (hp as f64 / max as f64 * 100.0).round())
            }
            _ => String::new(),
        }
    }

    /// Its laser on ship `id`.
    pub fn fires_at(&self, id: i32) -> bool {
        self.laser_target == Some(id)
    }

    /// Its laser on ship `id` and fired within [`FIRING`]: one that ran off still locked on
    /// (no abort comes while it flees) isn't.
    pub fn firing_at(&self, id: i32, now: Ms) -> bool {
        self.fires_at(id) && self.laser_at.is_some_and(|at| now < at + FIRING)
    }

    /// What it is to a hero of `faction`: an NPC, on our side (our faction, or a friendly
    /// clan), or an enemy.
    pub fn kind(&self, faction: i32) -> ShipKind {
        if self.npc {
            ShipKind::Npc
        } else if self.clan_friend.unwrap_or(self.faction == faction) {
            ShipKind::Ally
        } else {
            ShipKind::Enemy
        }
    }
}

/// A thing on the map that isn't a ship: its kind is its message's class name.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub kind: &'static str,
    /// What sort of it: a box's type, like `BONUS_BOX`; empty if the game doesn't say.
    pub detail: String,
    pub hash: String,
    pub x: i32,
    pub y: i32,
    /// The server shows it now. It stops showing a box the hero has flown away from
    /// (`collected: false`), and the box is remembered until seen gone (see [`World::forget`]).
    pub in_sight: bool,
    /// Since when it's been out of sight (none: in sight).
    pub unseen_since: Option<Ms>,
    /// Since when the hero has been near it while it's out of sight.
    pub near_since: Option<Ms>,
    /// Collect requests sent for it.
    pub retries: u32,
    /// Not asked for again before then.
    pub collected_until: Ms,
    /// The server refused it as too big at this much cargo; 0 if it didn't.
    pub refused_at_cargo: i32,
}

/// An out-of-sight thing the hero is this near to would be in sight if it were still there.
const SIGHT: f64 = 600.0;
/// For this long, before it's forgotten.
const SEEN_GONE: Ms = 2000;

/// A straight flight from `from` to `to`, leaving at `start` and arriving `duration` later; a
/// ship standing still flies nowhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub from: (i32, i32),
    pub to: (i32, i32),
    pub start: Ms,
    pub duration: Ms,
}

impl Motion {
    /// Its speed in map units per second while it flies (0 standing).
    pub fn speed(&self) -> f64 {
        if self.duration == 0 {
            return 0.0;
        }
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        f64::from(dx).hypot(f64::from(dy)) / self.duration as f64 * 1000.0
    }

    pub fn still(x: i32, y: i32) -> Self {
        Self {
            from: (x, y),
            to: (x, y),
            start: 0,
            duration: 0,
        }
    }

    /// Where it is at `now`.
    pub fn at(&self, now: Ms) -> (i32, i32) {
        if !self.moving(now) {
            return self.to;
        }
        let done = now.saturating_sub(self.start) as f64 / self.duration as f64;
        let along = |a: i32, b: i32| a + ((b - a) as f64 * done).round() as i32;
        (along(self.from.0, self.to.0), along(self.from.1, self.to.1))
    }

    pub fn moving(&self, now: Ms) -> bool {
        now < self.start + self.duration
    }

    /// The way it flies, in radians from +x; 0 standing.
    pub fn angle(&self, now: Ms) -> f64 {
        if !self.moving(now) {
            return 0.0;
        }
        bearing(self.from, self.to)
    }

    /// Where it is flying and in how many milliseconds it gets there; `None` standing still.
    fn heading(&self, now: Ms) -> (Option<MapPoint>, u32) {
        if !self.moving(now) {
            return (None, 0);
        }
        let left = self.start + self.duration - now;
        let to = MapPoint {
            x: self.to.0,
            y: self.to.1,
        };
        (Some(to), u32::try_from(left).unwrap_or(u32::MAX))
    }

    /// From where it is at `now` to `to`, in `duration`.
    fn towards(&self, to: (i32, i32), now: Ms, duration: Ms) -> Self {
        Self {
            from: self.at(now),
            to,
            start: now,
            duration,
        }
    }
}

/// A ship the server put back on a wall's edge (or in it) is held there while the position it
/// gives is in the wall, every move refused, a relog changing nothing (seen live for hours on
/// 5-1's maze and 5-2's station). So the position given is the first one out of the wall on
/// the way, at most this far along.
const WALL_NUDGE: i32 = 150;

/// The `MoveRequest` from `from` to `to`, its position out of any wall (see [`WALL_NUDGE`]).
fn move_request_clear(
    from: (i32, i32),
    to: (i32, i32),
    in_wall: impl Fn((i32, i32)) -> bool,
) -> MoveRequest {
    let given = |p: (i32, i32)| {
        let r = client_move_request(p, to);
        (r.positionX, r.positionY)
    };
    let length = distance(from, to);
    if in_wall(given(from)) && length >= 1.0 {
        let (dx, dy) = (
            f64::from(to.0 - from.0) / length,
            f64::from(to.1 - from.1) / length,
        );
        let out = (1..=WALL_NUDGE.min(length as i32))
            .map(|s| {
                let s = f64::from(s);
                (
                    from.0 + (dx * s).round() as i32,
                    from.1 + (dy * s).round() as i32,
                )
            })
            .find(|&p| !in_wall(given(p)));
        if let Some(p) = out {
            return client_move_request(p, to);
        }
    }
    client_move_request(from, to)
}

/// The `MoveRequest` from `from` to `to` as the client's `MoveHelper.QueueMoveRequest` writes it:
/// it nudges the position so that `positionY + targetX` is never a multiple of 3 and
/// `positionX + targetY` always is. (It also ORs three statics into the coordinates' top bits,
/// but nothing sets them, so they are 0.)
fn client_move_request(from: (i32, i32), to: (i32, i32)) -> MoveRequest {
    let (mut x, mut y) = from;
    if (y + to.0) % 3 == 0 {
        y += 1;
    }
    // C#'s `%`, like Rust's, keeps the dividend's sign.
    x -= (x + to.1) % 3;
    MoveRequest {
        positionX: x,
        positionY: y,
        targetX: to.0,
        targetY: to.1,
    }
}

/// How long a flight from `from` to `to` takes at `speed` map units a second. A ship that can't
/// move is there at once; the server will say where it really is.
fn flight(from: (i32, i32), to: (i32, i32), speed: i32) -> Ms {
    if speed <= 0 {
        return 0;
    }
    let distance = distance(from, to);
    (distance / f64::from(speed) * 1000.0).round() as Ms
}

impl World {
    /// Folds one message in, as it arrived at `now`; messages we don't track are ignored.
    pub fn apply(&mut self, message: &Message, now: Ms) {
        self.cbs.apply(message, now);
        self.seen.apply(message, now);
        self.clan.apply(message, now);
        self.event_pages.apply(message, now);
        self.chat.apply(message, now);
        self.apply_hero(message, now);
        self.apply_map(message, now);
        self.apply_pet(message, now);
        self.apply_social(message, now);
        self.apply_hangar(message, now);
        self.apply_quests(message, now);
        self.apply_trade(message, now);
        self.apply_events(message, now);
        self.labyrinth.apply(message, now);
        self.forget(now);
    }

    /// The NPC or Agatus event runs: it has a window and its spawn hasn't ended, as the server
    /// last said.
    pub fn event_on(event: Option<(WindowType, i64)>) -> bool {
        event.is_some_and(|(kind, end)| kind != WindowType::NO_WINDOW && end > 0)
    }

    /// The world boss's event or raid runs, its feature showing: the times count down from when
    /// they came.
    pub fn boss_on(&self, now: Ms) -> bool {
        self.boss_event_on(now)
            || self.features.get("publicWorldBoss") == Some(&true)
                && counting(self.boss.raid_end, now)
    }

    /// The world boss's event runs, its feature showing (which the
    /// Treacherous Domain reads).
    pub fn boss_event_on(&self, now: Ms) -> bool {
        self.features.get("publicWorldBoss") == Some(&true)
            && (self.boss.ranking_active || counting(self.boss.event_end, now))
    }

    /// Seconds left of a running booster (none if it isn't).
    pub fn booster_left(&self, loot: &str, now: Ms) -> Option<i64> {
        let &(left, at) = self.boosters.get(loot)?;
        let left = secs_left(left, at, now);
        (left > 0).then_some(left)
    }

    /// How many of an item (its `lootId`) the inventory holds.
    pub fn amount(&self, loot: &str) -> i64 {
        (self.inventory.values())
            .filter(|i| i.loot == loot)
            .map(|i| i.amount)
            .sum()
    }

    fn feature_bar(&mut self, items: &[Option<Box<AnyItemCommand>>]) {
        for item in items.iter().flatten() {
            let (id, visible) = match item.as_ref() {
                AnyItemCommand::ItemCommand(i) => (&i.itemId, i.visible),
                AnyItemCommand::WindowItemCommand(i) => (&i.itemId, i.visible),
            };
            self.features.insert(id.clone(), visible);
        }
    }

    /// The legacy log messages about the box last asked for: `0|A|ST|BAH` ("box already collected",
    /// by someone else) and it's gone; `0|A|ST|BTB` ("box too big") and it's refused at the cargo
    /// there is now.
    fn legacy(&mut self, message: &str, now: Ms) {
        let parts: Vec<&str> = message.split('|').collect();
        // A credits or uridium change with the total after it (`0|LM|ST|CRE|<change>|<total>`,
        // or `0|A|URI|…`): the wallet as the server has it now.
        if let [_, "LM", "ST", kind, _, total, ..] | [_, "A", kind, _, total, ..] = parts.as_slice()
            && let (Some(hero), Ok(total)) = (self.hero.as_mut(), total.parse::<i64>())
        {
            match *kind {
                "CRE" => hero.credits = total,
                "URI" => hero.uridium = total,
                _ => {}
            }
        }
        if parts.iter().any(|p| key(p) == "no_lasers_on_board") {
            self.no_lasers_at = Some(now);
        }
        // Too late for the escort: its entry window's shut.
        if (parts.iter()).any(|p| key(p) == "msg_mutiny_escort_too_late") {
            self.escort.gate_close = 0;
        }
        // Hades: done already, or the wrong stage (the key anywhere in the line).
        let hades = [
            "msg_hadesgate_already_completed",
            "msg_hadesgate_wrong_gate_stage",
        ];
        if let Some(key) = (parts.iter()).find_map(|p| hades.into_iter().find(|&k| key(p) == k)) {
            let seq = self.hadesgate.map_or(1, |(n, ..)| n + 1);
            self.hadesgate = Some((seq, key, now));
        }
        // A gate's entry refused, a run of it going on (`LegacyModule`, the key anywhere).
        let refused = "msg_quarantine_zone_wrong_gate_stage";
        if parts.iter().any(|p| key(p) == refused) {
            self.gate_refused = Some((refused, now));
        }
        if let Some(key) = parts
            .iter()
            .find(|p| p.starts_with("log_msg_gg_completed_"))
        {
            self.gg.completed += 1;
            self.gg.completed_log = Some(((*key).to_owned(), self.map_id, now));
        }
        // The ship config in use, switched or as the session starts.
        if let [_, "A", "CC", config, ..] | [_, "S", "CFG", config, ..] = parts.as_slice() {
            self.config = config.parse().ok();
            return;
        }
        // A booty key count: `0|A|BKEG|<n>` (a token of `BK` and capitals or digits).
        if let [_, "A", token, count, ..] = parts.as_slice()
            && token.len() > 2
            && token.starts_with("BK")
            && token[2..]
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && let Ok(count) = count.parse()
        {
            self.booty_keys.insert((*token).to_owned(), count);
            return;
        }
        if let [_, "A", "JCPU", news @ ..] = parts.as_slice() {
            self.jump_cpu = Some((now, news.iter().map(|&p| p.to_owned()).collect()));
            return;
        }
        if let [
            _,
            "A",
            "STM",
            key @ ("msg_cpu_jump_sequence_complete"
            | "error_cpu_jump_cancelled_through_move"
            | "error_cpu_jump_cancelled_through_attack"
            | "ttip_block_cooldown"),
            ..,
        ] = parts.as_slice()
        {
            self.jump_cpu = Some((now, vec![(*key).to_owned()]));
            return;
        }
        // Only for the Trinity drop level (keyed on its cost item).
        if let [_, "A", "STM", "ttip_not_enough_resources", ..] = parts.as_slice() {
            self.short_at = Some(now);
            if self.trinity.as_ref().is_some_and(|d| !d.cost.is_empty()) {
                self.not_enough_at = Some(now);
            }
            return;
        }
        if let [_, "A", "STM", "server_restart_n_seconds", seconds, ..] = parts.as_slice() {
            self.restart_in = seconds.parse().ok();
            return;
        }
        // An NPC announced on a map (`s`).
        if let [_, "n", "s", _, _, key, rest @ ..] = parts.as_slice()
            && self::key(key) == "msg_npc_spawned_map"
        {
            let text = rest.first().copied().unwrap_or("");
            if let (Some(npc), Some(map)) =
                (replacement(text, "%NPC_NAME%"), replacement(text, "%MAP%"))
            {
                let seq = self.npc_spawns.last().map_or(1, |s| s.seq + 1);
                self.npc_spawns.push(NpcSpawn {
                    seq,
                    at: now,
                    npc,
                    map,
                });
                if self.npc_spawns.len() > NPC_SPAWNS {
                    self.npc_spawns.remove(0);
                }
            }
            return;
        }
        // A gate on cooldown: `0|n|s|…|msg_galaxy_gate_cooldown_active|{k:%HOURS%,v:…}…`
        // (hours not negative, minutes under 60).
        if let [_, "n", "s", _, _, key, rest @ ..] = parts.as_slice()
            && self::key(key) == "msg_galaxy_gate_cooldown_active"
        {
            let text = rest.first().copied().unwrap_or("");
            let number = |key| replacement(text, key).and_then(|v| v.parse::<u32>().ok());
            if let (Some(hours), Some(minutes)) = (number("%HOURS%"), number("%MINUTES%"))
                && minutes < 60
            {
                self.gate_cooldown = Some((now, hours, minutes));
            }
            return;
        }
        // Who holds an NPC: `0|n|LSH|<ship>|<owner>`.
        if let [_, "n", "LSH", ship, owner, ..] = parts.as_slice()
            && let (Ok(ship), Ok(owner)) = (ship.parse(), owner.parse())
        {
            if let Some(ship) = self.ships.get_mut(&ship) {
                ship.owner = Some((owner, None));
                ship.lsh_owner = Some(owner);
            }
            return;
        }
        // Honor gained or lost: `0|A|HON|<change>|<total>`.
        if let [_, "A", "HON", _, total, ..] = parts.as_slice()
            && let (Some(hero), Ok(total)) = (&mut self.hero, total.parse())
        {
            hero.honor = total;
            return;
        }
        // A level up, and a jump refused for the level.
        if let [_, "A", "LUP", level, ..] = parts.as_slice()
            && let (Some(hero), Ok(level)) = (&mut self.hero, level.parse())
        {
            hero.level = level;
            return;
        }
        if let [_, "k", level, ..] = parts.as_slice()
            && let Ok(level) = level.parse()
        {
            self.jump_refused = Some((now, level));
            return;
        }
        // The client's `NetConnectionHelper.OnData`: `t` is `logoutbreak`.
        if let [_, "t"] = parts.as_slice() {
            self.logout_broke(now);
            return;
        }
        // A heal: `0|A|HL|<healer>|<healed>|HPT or SHD|<now>|<amount>`.
        if let [_, "A", "HL", _, healed, what, value, ..] = parts.as_slice() {
            let hero = self.hero.as_mut();
            if let Some(hero) = hero.filter(|h| healed.parse() == Ok(h.user_id))
                && let Ok(value) = value.parse::<i64>()
            {
                match *what {
                    "HPT" => hero.hitpoints = value,
                    "SHD" => hero.shield = i32::try_from(value).unwrap_or(hero.shield),
                    _ => {}
                }
            }
            return;
        }
        if let [_, _, "STM", "jumpgate_failed_pvp_map", ..] = parts.as_slice() {
            self.pvp_gate_refused = Some(now);
            return;
        }
        if let [_, _, "STM", "jump15", ..] = parts.as_slice() {
            self.jump_blocked_until = now + JUMP_COOLDOWN;
            return;
        }
        // Jumps refused again and again with no gate near the ship, as the server has it: the
        // hero isn't where we think (a move the server never took, say). Where the server last
        // said it is wins, so the move there is asked again.
        if let [_, _, "STM", "jumpgate_failed_no_gate", ..] = parts.as_slice() {
            self.no_gate.retain(|&at| now < at + NO_GATE_WITHIN);
            self.no_gate.push(now);
            if self.no_gate.len() >= NO_GATE_REFUSALS
                && let Some(hero) = &mut self.hero
                && let Some(at) = hero.server_at
            {
                self.no_gate.clear();
                let ours = hero.motion.at(now);
                if distance(ours, at) > DESYNC {
                    tracing::warn!(
                        "jump refused, no gate here: the server has the ship at {at:?}, not \
                         {ours:?} - moving again from there"
                    );
                    hero.motion = Motion::still(at.0, at.1);
                }
            }
            return;
        }
        let taken = match parts.as_slice() {
            [_, _, "ST", "BAH", ..] => true,
            [_, _, "ST", "BTB"] => false,
            _ => return,
        };
        let Some((hash, at)) = self.last_collect.take() else {
            return;
        };
        if now > at + COLLECT_REPLY {
            return;
        }
        if taken {
            self.entities.remove(&hash);
        } else if let Some(entity) = self.entities.get_mut(&hash) {
            let cargo = self.hero.as_ref().map_or(0, |h| h.cargo);
            entity.refused_at_cargo = cargo.max(0);
        }
    }

    /// A P.E.T. out: the hero's, if `owner` is the hero.
    fn pet_out(&mut self, owner: i32, id: i32, (x, y): (i32, i32), name: &str) {
        if self.hero_is(owner) {
            self.pet.has_pet = true;
            self.pet.active = true;
            self.pet.repaired = true;
            self.pet.id = id;
            self.pet.motion = Some(Motion::still(x, y));
            if !name.is_empty() {
                self.pet.name = name.to_owned();
            }
        }
    }

    /// A hit the hero took or dealt, kept among the last 64 for PvP Defense.
    pub(crate) fn note_hero_hit(
        &mut self,
        attacker: i32,
        victim: i32,
        damage: i32,
        kind: Option<AttackTypeModuleAttackType>,
        now: Ms,
    ) {
        const KEPT: usize = 64;
        let hero = self.hero_id();
        if kind == Some(AttackTypeModuleAttackType::REPAIR)
            || hero.is_none_or(|hero| attacker != hero && victim != hero)
        {
            return;
        }
        let seq = self.hero_hits.back().map_or(1, |h| h.seq + 1);
        if self.hero_hits.len() == KEPT {
            self.hero_hits.pop_front();
        }
        self.hero_hits.push_back(HeroHit {
            seq,
            at: now,
            attacker,
            victim,
            damage: damage.max(0),
            laser: kind == Some(AttackTypeModuleAttackType::LASER),
        });
    }

    /// A hit between the hero and an NPC, for the Auto Range Detector: damage
    /// done, the NPC by its table name, and how far apart they were.
    fn note_hit(&mut self, attacker: i32, victim: i32, damage: i32, now: Ms) {
        /// Unread hits kept, for a bot that isn't ticking.
        const KEPT: usize = 64;
        let Some(hero) = self.hero.as_ref().filter(|_| damage > 0) else {
            return;
        };
        let outbound = attacker == hero.user_id;
        let npc = if outbound { victim } else { attacker };
        let Some(ship) =
            (self.ships.get(&npc)).filter(|s| s.npc && (outbound || victim == hero.user_id))
        else {
            return;
        };
        if self.hits.len() < KEPT {
            self.hits.push(super::behaviours::auto_range::Hit {
                npc: super::modules::npc_killer::npc_key(&ship.name),
                distance: distance(hero.motion.at(now), ship.motion.at(now)),
                outbound,
            });
        }
    }

    /// A ship hit: its hull and shield now (and at most, when said), and whether they fell.
    fn ship_hit(
        &mut self,
        id: i32,
        hull: i64,
        hull_max: Option<i64>,
        shield: i32,
        shield_max: Option<i32>,
        now: Ms,
    ) {
        let Some(ship) = self.ships.get_mut(&id) else {
            return;
        };
        let (old_hull, old_hull_max) = ship.hull.unwrap_or((hull, hull));
        let (old_shield, old_shield_max) = ship.shield.unwrap_or((shield, shield));
        if hull < old_hull || shield < old_shield {
            ship.hurt_at = Some(now);
        }
        if shield > old_shield {
            ship.shield_rose_at = Some(now);
        }
        ship.hull = Some((hull, hull_max.unwrap_or(old_hull_max.max(hull))));
        ship.shield = Some((shield, shield_max.unwrap_or(old_shield_max.max(shield))));
    }

    /// A drone formation's item selected: that's the formation now.
    fn note_formation(&mut self, status: &orbiter_protocol::MenuItemStatusCommand) {
        if status.selected && status.menuItemId.starts_with("drone_formation_") {
            self.formation = Some(status.menuItemId.clone());
        }
    }

    /// A collect request for `hash` went out at `now`: it
    /// isn't asked for again for a while, counts as a retry, and a reply about "the box" is
    /// about it.
    pub fn note_collect(&mut self, hash: &str, now: Ms) {
        if let Some(entity) = self.entities.get_mut(hash) {
            entity.collected_until = now + COLLECT_LOCK;
            entity.retries += 1;
        }
        self.last_collect = Some((hash.to_owned(), now));
    }

    /// Forgets what's out of sight though the hero has been near it for a while: someone else
    /// took it.
    fn forget(&mut self, now: Ms) {
        let Some((x, y)) = self.hero.as_ref().map(|h| h.motion.at(now)) else {
            return;
        };
        self.entities.retain(|_, e| {
            if e.in_sight {
                return true;
            }
            if distance((e.x, e.y), (x, y)) > SIGHT {
                e.near_since = None;
                return true;
            }
            now.saturating_sub(*e.near_since.get_or_insert(now)) < SEEN_GONE
        });
    }

    /// Sets the hero flying to `(x, y)` at its speed, from where it is at `now`; the request
    /// tells the server, as the client's does. `None` before the ship is there.
    pub fn move_hero(&mut self, x: i32, y: i32, now: Ms) -> Option<MoveRequest> {
        self.move_hero_out(x.max(0), y.max(0), now)
    }

    /// As [`Self::move_hero`], past the map's edge too.
    pub fn move_hero_out(&mut self, x: i32, y: i32, now: Ms) -> Option<MoveRequest> {
        let walls = crate::game::pathfinder::zones(self);
        let hero = self.hero.as_mut()?;
        let to = (x, y);
        let from = hero.motion.at(now);
        hero.motion = hero.motion.towards(to, now, flight(from, to, hero.speed));
        Some(move_request_clear(from, to, |p| {
            crate::game::pathfinder::in_wall(&walls, p)
        }))
    }

    /// The menu's `item` can be used now.
    pub fn usable(&self, item: &str) -> bool {
        self.menu.get(item).is_some_and(MenuItem::usable)
    }

    /// The menu's `item` can be used now, and some is left of one that's spent.
    pub fn ready(&self, item: &str) -> bool {
        self.menu.get(item).is_some_and(|i| i.ready(item))
    }

    /// On a galaxy gate's map.
    pub fn in_galaxy_gate(&self) -> bool {
        self.map_id.is_some_and(|m| GG_MAPS.contains(&m))
    }

    /// Where the hero is at `now`.
    pub fn hero_at(&self, now: Ms) -> Option<(i32, i32)> {
        self.hero.as_ref().map(|h| h.motion.at(now))
    }

    /// The server broke a logout off.
    fn logout_broke(&mut self, now: Ms) {
        self.logout_broken_at = Some(now);
        self.logout_broken += 1;
    }

    /// `id` is the hero's.
    pub fn hero_is(&self, id: i32) -> bool {
        self.hero.as_ref().is_some_and(|h| h.user_id == id)
    }

    /// Ship `id` (the hero's too) carries visual modifier `modifier`.
    pub fn has_modifier(&self, id: i32, modifier: i16) -> bool {
        self.effects
            .get(&id)
            .is_some_and(|on| on.contains(&modifier))
    }

    /// Ship `id` carries one of `effect`'s visual modifiers.
    pub fn has_effect(&self, id: i32, effect: crate::api::ShipEffect) -> bool {
        (self.effects.get(&id)).is_some_and(|on| effect.modifiers().iter().any(|m| on.contains(m)))
    }

    /// The hero carries visual modifier `modifier`.
    pub fn hero_has(&self, modifier: i16) -> bool {
        self.hero_id()
            .is_some_and(|id| self.has_modifier(id, modifier))
    }

    /// The hero's user id, once the server said.
    pub fn hero_id(&self) -> Option<i32> {
        self.hero.as_ref().map(|h| h.user_id)
    }

    /// The hero's faction (0 before the server said).
    pub fn faction(&self) -> i32 {
        self.hero.as_ref().map_or(0, |h| h.faction)
    }

    /// The hero's uridium and credits (0 before the server said).
    pub fn uridium(&self) -> i64 {
        self.hero.as_ref().map_or(0, |h| h.uridium)
    }

    pub fn credits(&self) -> i64 {
        self.hero.as_ref().map_or(0, |h| h.credits)
    }

    /// The hero's hull share, 0 to 1 (1 before the server said).
    pub fn hero_hull(&self) -> f64 {
        self.hero.as_ref().map_or(1.0, Hero::hull_share)
    }

    /// The hero leads its group.
    pub fn leading(&self) -> bool {
        (self.group.as_ref()).is_some_and(|g| self.hero_is(g.leader))
    }

    /// The group's members but the hero (none without a group).
    pub fn group_others(&self) -> impl Iterator<Item = (&i32, &Member)> {
        let me = self.hero_id().unwrap_or(0);
        (self.group.iter().flat_map(|g| g.members.iter())).filter(move |&(&id, _)| id != me)
    }

    /// The group's size, the hero in it (1 without one).
    pub fn group_size(&self) -> usize {
        let me = self.hero_id().unwrap_or(0);
        (self.group.as_ref()).map_or(1, |g| {
            g.members.len() + usize::from(!g.members.contains_key(&me))
        })
    }

    /// The hero, if `id` is its.
    fn hero_if(&mut self, id: i32) -> Option<&mut Hero> {
        self.hero.as_mut().filter(|h| h.user_id == id)
    }

    /// Anyone's laser on the hero.
    pub fn under_fire(&self) -> bool {
        (self.hero.as_ref()).is_some_and(|h| self.ships.values().any(|s| s.fires_at(h.user_id)))
    }

    /// The server's wall clock: the starmap's timestamp (UTC) on Central European time.
    pub fn server_clock(&self, now: Ms) -> Option<chrono::NaiveDateTime> {
        use chrono::TimeZone;
        let (stamp, at) = self.cbs.server_time?;
        let utc = chrono::Utc
            .timestamp_millis_opt(stamp + now.saturating_sub(at) as i64)
            .single()?;
        central_european(utc)
    }

    /// The server's local time, minutes into its day.
    pub fn server_minute(&self, now: Ms) -> Option<u32> {
        use chrono::Timelike;
        let local = self.server_clock(now)?;
        Some(local.hour() * 60 + local.minute())
    }

    /// The server's wall clock, from the starmap's timestamp when it came, else from this
    /// machine's clock in UTC (the servers keep Central European time).
    pub fn server_now(&self, now: Ms) -> Option<chrono::NaiveDateTime> {
        self.server_clock(now)
            .or_else(|| central_european(chrono::Utc::now()))
    }

    /// Where the jump gate nearest `here` is.
    pub fn nearest_portal(&self, here: (i32, i32)) -> Option<(i32, i32)> {
        (self.portals.values())
            .map(|p| (p.x, p.y))
            .nearest(here, |&p| p)
    }

    /// The middle of the map.
    pub fn middle(&self) -> (i32, i32) {
        let (w, h) = self.size();
        (w / 2, h / 2)
    }

    /// The map's width and height by its id ([`atlas::map_size`]); normal before any map.
    pub fn size(&self) -> (i32, i32) {
        self.map_id.map_or(NORMAL_MAP, atlas::map_size)
    }

    /// What `ship` is to the hero on the map: our clan and group on our side whatever their
    /// company, else [`Ship::kind`].
    pub fn side(&self, ship: &Ship) -> ShipKind {
        let Some(hero) = &self.hero else {
            return ship.kind(0);
        };
        let ours = (hero.clan_id != 0 && ship.clan_id == hero.clan_id)
            || (self.group.as_ref()).is_some_and(|g| g.members.contains_key(&ship.user_id));
        if !ship.npc && ours {
            ShipKind::Ally
        } else {
            ship.kind(hero.faction)
        }
    }

    /// A station on our side: our clan's, a friendly clan's, or (no clan relation) our faction's.
    pub fn station_ours(&self, station: &Station) -> bool {
        let Some(hero) = &self.hero else { return false };
        (station.clan_id != 0 && station.clan_id == hero.clan_id)
            || station
                .clan_friend
                .unwrap_or(station.faction == hero.faction)
    }

    /// An event log line at `now`, for the map.
    pub fn note_log(&mut self, line: String, now: Ms) {
        push_capped(&mut self.log, (now, line), LOG_KEPT);
    }

    /// Whether anything is on its way somewhere at `now`, so the view keeps changing.
    pub fn moving(&self, now: Ms) -> bool {
        self.hero.as_ref().is_some_and(|h| h.motion.moving(now))
            || self.ships.values().any(|s| s.motion.moving(now))
    }

    /// A modifier on a ship coming or going.
    fn modify(&mut self, m: &VisualModifierCommand) {
        let on = self.effects.entry(m.userId).or_default();
        if m.activated {
            on.insert(m.modifier as i16);
        } else {
            on.remove(&(m.modifier as i16));
        }
        if m.modifier as i16 == PAYLOAD_PROTECTION_ZONE {
            if m.activated && m.attribute > 0 {
                self.protection.insert(m.userId, m.attribute / 2);
            } else {
                self.protection.remove(&m.userId);
            }
        }
    }

    /// A new map: nothing from the old one is around any more.
    fn enter_map(&mut self, map_id: i32, now: Ms) {
        let map = u32::try_from(map_id).ok();
        if map != self.map_id {
            self.map_since = now;
            // Quest givers in range are this map's.
            self.quest_givers.clear();
        }
        self.map_id = map;
        self.ships.clear();
        self.entities.clear();
        self.portals.clear();
        self.portal_company.clear();
        self.no_gate.clear();
        self.stations.clear();
        self.cbs.enter_map();
        self.asset_hulls.clear();
        self.space_stations.clear();
        self.minimap_marks.clear();
        self.effects.clear();
        self.protection.clear();
        self.blacklisted.clear();
        self.drawing_fire.clear();
        self.zones.clear();
        self.locator = None;
        // The Enemy Locator lists the NPCs of the map it's on: sent again for the new one.
        self.pet.locator_targets.clear();
        self.route = None;
        // A flight there, or a jump through one of its gates, ends with the map; a stay at the
        // dock goes on to the home map.
        if !matches!(self.by_hand, Some(super::manual::ByHand::Dock { .. })) {
            self.by_hand = None;
        }
        self.combat_state = None;
    }

    /// A thing shown on the map. Shown again (it came back into sight), it keeps what the bot
    /// learned about it: its collect retries, lock and cargo refusal.
    fn add_entity(&mut self, kind: &'static str, detail: &str, hash: &str, x: i32, y: i32) {
        if let Some(known) = self.entities.get_mut(hash) {
            known.kind = kind;
            known.detail = detail.to_owned();
            known.x = x;
            known.y = y;
            known.in_sight = true;
            known.unseen_since = None;
            known.near_since = None;
            return;
        }
        self.entities.insert(
            hash.to_owned(),
            Entity {
                kind,
                detail: detail.to_owned(),
                hash: hash.to_owned(),
                x,
                y,
                in_sight: true,
                unseen_since: None,
                near_since: None,
                retries: 0,
                collected_until: 0,
                refused_at_cargo: 0,
            },
        );
    }

    /// The hero and what's around at `now`, as the UI shows it; `None` until the ship arrived.
    pub fn view(&self, now: Ms) -> Option<GameView> {
        let hero = self.hero.as_ref()?;
        let (x, y) = hero.motion.at(now);
        let (target, arrives_in) = hero.motion.heading(now);
        let map_id = self.map_id.unwrap_or_default();
        Some(GameView {
            map_id,
            map_name: map_name(map_id),
            map_width: self.size().0,
            map_height: self.size().1,
            x,
            y,
            target,
            route: (self.route.iter())
                .filter(|_| hero.motion.moving(now))
                .flat_map(|r| r.waypoints.iter().skip(1))
                .map(|&(x, y)| MapPoint { x, y })
                .collect(),
            arrives_in,
            hitpoints: hero.hitpoints,
            hitpoints_max: hero.hitpoints_max,
            shield: hero.shield,
            shield_max: hero.shield_max,
            cargo: hero.cargo,
            cargo_max: hero.cargo_max,
            focus: (self.attacking.or(self.selected))
                .and_then(|id| self.ships.get(&id))
                .map(|s| crate::api::FocusView {
                    name: s.name.clone(),
                    npc: s.npc,
                    attacking: self.attacking.is_some(),
                    hull: s.hull.map(|h| h.0),
                    hull_max: s.hull.map(|h| h.1),
                    shield: s.shield.map(|h| h.0),
                    shield_max: s.shield.map(|h| h.1),
                }),
            chat_heard: self.chat.heard,
            ships: self
                .ships
                .values()
                .map(|s| {
                    let (x, y) = s.motion.at(now);
                    let (target, arrives_in) = s.motion.heading(now);
                    let kind = self.side(s);
                    let ship = MapShip {
                        id: s.user_id,
                        name: s.name.clone(),
                        kind,
                        x,
                        y,
                        target,
                        arrives_in,
                    };
                    (s.user_id, ship)
                })
                .chain(
                    (self.pet.motion.as_ref())
                        .filter(|_| self.pet.active)
                        .map(|m| {
                            let (x, y) = m.at(now);
                            let (target, arrives_in) = m.heading(now);
                            let name = if self.pet.name.is_empty() {
                                "P.E.T.".to_owned()
                            } else {
                                self.pet.name.clone()
                            };
                            let pet = MapShip {
                                id: self.pet.id,
                                name,
                                kind: ShipKind::Pet,
                                x,
                                y,
                                target,
                                arrives_in,
                            };
                            (self.pet.id, pet)
                        }),
                )
                .collect(),
            entities: self
                .entities
                .values()
                .map(|e| {
                    let entity = MapEntity {
                        id: e.hash.clone(),
                        kind: e.kind.to_owned(),
                        detail: e.detail.clone(),
                        in_sight: e.in_sight,
                        x: e.x,
                        y: e.y,
                    };
                    (e.hash.clone(), entity)
                })
                .collect(),
            portals: (self.portals.iter())
                .map(|(&id, p)| MapPortal {
                    id,
                    x: p.x,
                    y: p.y,
                    to: super::atlas::known_leads_to(map_id, p.x, p.y).map(map_name),
                })
                .collect(),
            stations: (self.stations.iter())
                .map(|(&id, s)| MapStation {
                    id,
                    kind: s.kind.clone(),
                    name: s.name.clone(),
                    ours: self.station_ours(s),
                    x: s.x,
                    y: s.y,
                })
                .collect(),
            zones: (self.zones.iter())
                .map(|(id, z)| MapZone {
                    id: id.clone(),
                    kind: z.kind.clone(),
                    shape: z.shape.clone(),
                })
                .collect(),
            places: super::behaviours::safety::view(self),
            online_ms: now,
            doing: self.doing.map(|doing| match &self.detail {
                Some(detail) => format!("{doing}: {detail}"),
                None => doing.to_owned(),
            }),
            loadout_waiting: self.loadout_waiting.clone(),
            boosters: (crate::api::BOOSTER_IDS.iter())
                .filter_map(|&loot| {
                    let left_s = super::tasks::auto_buy_booster::left(self, loot, now);
                    (left_s > 0).then(|| crate::api::BoosterLeft {
                        loot: loot.into(),
                        left_s,
                    })
                })
                .collect(),
            quests: super::modules::quest::views(self),
            urgent: super::modules::quest::urgent_view(self, now),
            urgent_left_s: (self.urgent.as_ref())
                .and_then(|u| u.left(now))
                .map(|ms| (ms / 1000) as i64),
            at_quest_giver: !self.quest_givers.is_empty(),
            quest_slots: self.quest_slots,
            group: self.group.as_ref().map(|g| {
                let me = hero.user_id;
                GroupView {
                    leader: g.leader,
                    leading: g.leader == me,
                    max_size: g.max_size,
                    open: g.open,
                    members: (g.members.iter())
                        .filter(|&(&id, _)| id != me)
                        .map(|(&id, m)| MemberView {
                            id,
                            name: m.name.clone(),
                            map: Some(m.map)
                                .filter(|&map| map > 0)
                                .map_or_else(String::new, map_name),
                            logged_out: m.logged_out,
                        })
                        .collect(),
                }
            }),
            ship: hero.ship_type.clone(),
            effects: (self.effects.get(&hero.user_id).into_iter().flatten())
                .filter_map(|&e| VisualModifier::from_i16(e).ok())
                .map(|e| format!("{e:?}"))
                .collect(),
            timers: (self.menu.iter())
                .filter_map(|(id, item)| {
                    let (active, until, max) = item.timer?;
                    let left = until.checked_sub(now).filter(|&l| l > 0)?;
                    Some(crate::api::ItemTimerView {
                        item: id.clone(),
                        active,
                        left_ms: u32::try_from(left).unwrap_or(u32::MAX),
                        max_ms: u32::try_from(max).unwrap_or(u32::MAX),
                    })
                })
                .collect(),
            pet_locator: (self.locator)
                .filter(|&(_, _, at)| now.saturating_sub(at) < LOCATOR_SHOWN)
                .map(|(x, y, _)| MapPoint { x, y }),
            log: (self.log.iter())
                .filter(|(at, _)| now.saturating_sub(*at) < LOG_SHOWN)
                .map(|(at, text)| crate::api::LogLineView {
                    text: text.clone(),
                    age_ms: u32::try_from(now.saturating_sub(*at)).unwrap_or(u32::MAX),
                })
                .collect(),
            fleet_npcs: BTreeMap::new(),
            fleet_ships: Vec::new(),
            hero_name: hero.name.clone(),
            clan_tag: hero.clan_tag.clone(),
            config: self.config,
            formation: self.formation.clone(),
            combat_state: self.combat_state.map(|state| {
                match state {
                    CombatStateType::TARGET_OUT_OF_RANGE => "Out of range",
                    CombatStateType::TARGET_BACK_IN_RANGE => "In range",
                    CombatStateType::ESCAPED => "Escaped",
                    CombatStateType::FIGHT_IN_DMZ => "DMZ",
                    CombatStateType::ATTACK_STOPPED => "Stopped",
                    _ => "Training",
                }
                .to_owned()
            }),
            nano_hull: hero.nano_hull,
            nano_hull_max: hero.nano_hull_max,
            ship_state: [
                (hero.in_peace_area, "PEACE"),
                (hero.in_station, "STATION"),
                (hero.near_gate, "GATE"),
                (hero.in_radiation, "RADIATION"),
                (hero.repair_bot, "REPAIR"),
            ]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, tag)| tag.to_owned())
            .collect(),
            equip_ready: self.equip_ready,
            pet: self.pet.active.then(|| crate::api::PetView {
                name: self.pet.name.clone(),
                level: self.pet.level,
                hull: self.pet.hp.map_or(0, |h| h.0),
                hull_max: self.pet.hp.map_or(0, |h| h.1),
                shield: self.pet.shield.map_or(0, |s| s.0),
                shield_max: self.pet.shield.map_or(0, |s| s.1),
                fuel: self.pet.fuel.unwrap_or(0),
                fuel_max: self.pet.fuel_max,
            }),
            ammo: ammo_in_use(&self.menu),
            server_clock: self
                .server_clock(now)
                .map(|t| t.and_utc().timestamp_millis()),
        })
    }

    /// What only the settings show of the account's game at `now`.
    pub fn details(&self, now: Ms) -> GameDetails {
        GameDetails {
            dispatch_gates: (self.dispatch.gates.iter())
                .map(|&(id, status, left)| {
                    let elapsed = self
                        .dispatch
                        .gates_at
                        .map_or(0, |at| now.saturating_sub(at) / 1000);
                    let left = (left - elapsed as i64).max(0);
                    let status = match status {
                        DispatchGateModuleStatusType::AVAILABLE => "Available".to_owned(),
                        DispatchGateModuleStatusType::READY_TO_COLLECT => "Collect".to_owned(),
                        DispatchGateModuleStatusType::IN_PROGRESS if left == 0 => {
                            "Completing…".to_owned()
                        }
                        DispatchGateModuleStatusType::IN_PROGRESS if left >= 3600 => {
                            format!("{}h {}m", left / 3600, left % 3600 / 60)
                        }
                        DispatchGateModuleStatusType::IN_PROGRESS => format!("{}m", left / 60),
                    };
                    DispatchGateView { id, status }
                })
                .collect(),
            learned_range: self.ranges.learned(),
            learned_ranges: self.ranges.view(),
            stock: (super::tasks::auto_buy::ROW_ITEMS.iter())
                .filter_map(|loot| {
                    let have = super::tasks::auto_buy::have(self, loot)?;
                    Some(crate::api::Stock {
                        loot: loot.clone(),
                        have,
                    })
                })
                .collect(),
            gg_gates: (self.gg.gates.iter())
                .map(|(name, g)| {
                    let total = g.total(name);
                    GgGateView {
                        name: name.clone(),
                        parts: i32::try_from(g.parts).unwrap_or(i32::MAX),
                        total: i32::try_from(total).unwrap_or(i32::MAX),
                        lives: g.lives,
                    }
                })
                .collect(),
            gg_free: i32::try_from(self.gg.free).unwrap_or(i32::MAX),
            skylab: super::tasks::skylab::views(self, now),
            clan: super::tasks::clan_credits::view(self, now),
            clan_paid: self.clan_paid.paid(),
            recipes: (self.recipes.iter())
                .filter(|(_, r)| **r != Recipe::Unavailable)
                .map(|(id, _)| id.clone())
                .collect(),
            upgradeable: super::behaviours::upgrade::upgradeable(self),
            items: (self.menu.iter())
                .filter(|(_, item)| item.available)
                .map(|(id, _)| id.clone())
                .collect(),
            board: self.board.0.clone(),
            invites: (self.invites.received.iter())
                .map(|(from, name, _)| InviteView {
                    from: *from,
                    name: name.clone(),
                })
                .collect(),
            auctions: (self.auction.lots.iter())
                .map(|l| AuctionLotView {
                    loot: l.loot.clone(),
                    kind: l.kind.clone(),
                    group: l.group.clone(),
                })
                .collect(),
            auction_results: (self.auction.results.iter())
                .map(|r| AuctionResultView {
                    loot: r.loot.clone(),
                    kind: r.kind.clone(),
                    group: r.group.clone(),
                    winner: r.winner.clone(),
                    price: r.price,
                    mine: r.winner_id != 0 && self.hero_id() == Some(r.winner_id),
                })
                .collect(),
            captains: (self.nova.captains.iter())
                .map(|(&id, c)| CaptainView {
                    id,
                    name: c.name.clone(),
                    perks: c.perks.iter().map(|p| perk(&p.kind, p.bonus)).collect(),
                    energy: c.energy,
                    max_energy: c.max_energy,
                    active: id == self.nova.equipped,
                })
                .collect(),
        }
    }
}

/// A captain perk's label, like `HP +5.0%`.
fn perk(kind: &str, bonus: f32) -> String {
    let name = match kind {
        "perk_general_cargo" => "Cargo",
        "perk_general_hp" => "HP",
        "perk_general_shield" => "Shield",
        "perk_general_speed" => "Speed",
        "perk_general_damage" => "Damage",
        "perk_general_exp" | "perk_general_experience" => "EXP",
        "perk_general_honor" | "perk_general_honour" => "Honor",
        "perk_general_credits" => "Credits",
        "perk_general_uridium" => "Uridium",
        "perk_general_bonus-box-uridium" => "Box Uridium",
        "perk_gg_speed" => "GG Speed",
        "perk_gg_energy" => "GG Energy",
        "perk_gg_rocket-damage" => "GG Rocket",
        "perk_gg_laser-damage" => "GG Laser",
        "perk_gg_evasion" => "GG Evasion",
        "perk_gg_shield" => "GG Shield",
        "perk_gg_npc-uridium" => "GG Uridium",
        "perk_pet_hp" => "Pet HP",
        "perk_pet_fuel-consumption" => "Pet Fuel",
        "perk_pet_range-up" => "Pet Range",
        "perk_pet_heat-up" => "Pet Heat",
        "perk_sp_mission-points" => "Mission Pts",
        "perk_repair" => "Repair",
        "perk_repbot" => "RepBot",
        other => other.strip_prefix("perk_").unwrap_or(other),
    };
    format!("{name} {bonus:+.1}%")
}

#[cfg(test)]
mod tests {
    use crate::game::testing::{gate, spawn, with_hero};
    use orbiter_protocol::{ClanRelationModule, ClanRelationModuleType, ShapeType};

    use super::*;
    use crate::api::ZoneShape;
    use orbiter_protocol::*;

    /// Where a ship is, whatever its flight.
    fn ship(id: i32, x: i32, y: i32) -> (i32, i32, i32) {
        (id, x, y)
    }

    #[test]
    fn a_new_world_goes_on_with_the_dock_switch_and_stay_but_not_a_flight() {
        use crate::game::manual::ByHand;
        let mut old = World {
            dock_switch: Some(DockSwitch {
                ship: 7,
                loot: "ship_vengeance".into(),
                since: 1000,
            }),
            by_hand: Some(ByHand::Dock {
                asked: 1000,
                until: Some(61_000),
            }),
            ..Default::default()
        };
        let mut new = World::default();
        new.carry_on(old.carried());
        assert_eq!(new.dock_switch, old.dock_switch);
        assert_eq!(new.by_hand, old.by_hand);
        // A flight by hand ends with its map.
        old.by_hand = Some(ByHand::Move((10, 10)));
        old.dock_switch = None;
        let mut new = World::default();
        new.carry_on(old.carried());
        assert_eq!((new.dock_switch, new.by_hand), (None, None));
    }

    /// The new map's server sends the schedule a moment after the login: Auto Rotation goes by
    /// the last one meanwhile, and only what started or ended since is logged.
    #[test]
    fn the_event_schedule_goes_on_over_a_map_change() {
        let update = |left: i32| {
            Message::EventUpdateCommand(orbiter_protocol::EventUpdateCommand {
                activeCommands: vec![Some(Box::new(orbiter_protocol::EventModule {
                    r#type: "Birthday2025".into(),
                    timeLeft: left,
                    ..Default::default()
                }))],
                ..Default::default()
            })
        };
        let mut old = World::default();
        old.apply(&update(600), 1000);
        old.schedule_log.clear();
        let mut new = World::default();
        new.carry_on(old.carried());
        assert!(new.schedule.as_ref().unwrap().running("birthday2025", 2000));
        new.apply(&update(599), 2000);
        assert!(new.schedule_log.is_empty());
    }

    /// As zeni01's login sent the assembly: the list with nine finished upgrades, an empty part,
    /// then a part of two blueprints. The finished upgrades stay to be collected.
    #[test]
    fn finished_upgrades_outlive_the_parts_of_the_list_after_theirs() {
        fn part(recipes: &[(&str, i64, bool)]) -> Message {
            Message::AssemblyRecipeContentModule(AssemblyRecipeContentModule {
                recipes: (recipes.iter())
                    .map(|&(loot, item, ready)| {
                        let status = if ready {
                            AnyAssemblyRecipeStatusModule::AssemblyRecipeReadyToCollectStatusModule(
                                Box::new(AssemblyRecipeReadyToCollectStatusModule {
                                    buildAmount: 4,
                                    ..Default::default()
                                }),
                            )
                        } else {
                            AnyAssemblyRecipeStatusModule::AssemblyRecipeAvailableStatusModule(
                                Box::default(),
                            )
                        };
                        Some(Box::new(AssemblyRecipeModule {
                            status: Some(Box::new(status)),
                            recipeLootId: loot.into(),
                            targetItemId: item,
                            ..Default::default()
                        }))
                    })
                    .collect(),
            })
        }
        let class2 = "upgrade_upgrade-class2";
        let mut world = World::default();
        world.apply(&part(&[(class2, 0, false), (class2, 87072384, true)]), 0);
        world.apply(&part(&[]), 0);
        let spartan = "recipe_blueprint-spartan";
        world.apply(&part(&[(spartan, 0, false), (spartan, 0, false)]), 0);
        let key = (class2.to_owned(), 87072384);
        assert_eq!(world.upgrades.get(&key), Some(&Recipe::Ready));
        // A started upgrade comes in a list of its own: the others stay.
        world.apply(&part(&[(class2, 89558587, false)]), 0);
        assert_eq!(world.upgrades.len(), 2);
        assert_eq!(world.upgrades.get(&key), Some(&Recipe::Ready));
        // The next whole list without them: collected.
        world.apply(&part(&[(class2, 0, false)]), 0);
        assert!(world.upgrades.is_empty());
    }

    fn ships(view: GameView) -> Vec<(i32, i32, i32)> {
        view.ships.values().map(|s| (s.id, s.x, s.y)).collect()
    }

    fn init() -> Message {
        Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            userName: "pilot".into(),
            typeId: "ship".into(),
            x: 100,
            y: 200,
            mapId: 3,
            speed: 300,
            hitPoints: 1000,
            hitMax: 2000,
            shield: 500,
            shieldMax: 800,
            ..Default::default()
        })
    }

    /// What the map's hero panel and HUD show of the hero: its name and clan, the nano hull, the
    /// fight's state (until another map), where it is, and the ammo selected.
    #[test]
    fn the_server_clock_is_central_european() {
        let mut world = World::default();
        // 2026-07-01 16:30 UTC: 18:30 in summer.
        world.cbs.server_time = Some((1_782_923_400_000, 0));
        assert_eq!(world.server_minute(0), Some(18 * 60 + 30));
        // 2026-01-15 17:30 UTC: 18:30 in winter.
        world.cbs.server_time = Some((1_768_498_200_000, 0));
        assert_eq!(world.server_minute(60_000), Some(18 * 60 + 31));
    }

    #[test]
    fn shows_the_hero_as_the_map_hud_does() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            userName: "pilot".into(),
            clanTag: "ABC".into(),
            typeId: "ship".into(),
            mapId: 3,
            nanoHull: 40,
            maxNanoHull: 100,
            ..Default::default()
        });
        world.apply(
            &Message::CombatStateCommand(CombatStateCommand {
                combatState: CombatStateType::ESCAPED,
            }),
            0,
        );
        let selected = |count| MenuItem {
            selected: true,
            count,
            ..MenuItem::default()
        };
        world
            .menu
            .insert("ammunition_laser_ucb-100".into(), selected(5000));
        world
            .menu
            .insert("ammunition_laser_lcb-10".into(), MenuItem::default());
        world.menu.insert(
            "ammunition_laser_mcb-25".into(),
            MenuItem {
                count: 460,
                ..MenuItem::default()
            },
        );
        world
            .menu
            .insert("ammunition_rocketlauncher_hstrm-01".into(), selected(80));
        world
            .menu
            .insert("ammunition_rocket_plt-2026".into(), selected(300));
        world.hero.as_mut().unwrap().in_peace_area = true;
        world.hero.as_mut().unwrap().repair_bot = true;

        let view = world.view(0).unwrap();
        assert_eq!(
            (view.hero_name.as_str(), view.clan_tag.as_str()),
            ("pilot", "ABC")
        );
        assert_eq!((view.nano_hull, view.nano_hull_max), (40, 100));
        assert_eq!(view.combat_state.as_deref(), Some("Escaped"));
        assert_eq!(view.ship_state, ["PEACE", "REPAIR"]);
        let ammo: Vec<_> = (view.ammo.iter())
            .map(|a| (a.item.as_str(), a.count, a.selected))
            .collect();
        assert_eq!(
            ammo,
            [
                ("ammunition_laser_mcb-25", 460, false),
                ("ammunition_laser_ucb-100", 5000, true),
                ("ammunition_rocket_plt-2026", 300, true),
                ("ammunition_rocketlauncher_hstrm-01", 80, true),
            ]
        );
        assert_eq!(view.pet, None);
        assert_eq!(view.server_clock, None);

        world.apply(&init(), 0);
        assert_eq!(world.view(0).unwrap().combat_state, None);
    }

    #[test]
    fn follows_the_hero_and_what_is_around() {
        let mut world = World::default();
        world.apply(&init(), 0);
        assert_eq!(world.view(0).unwrap().hitpoints, 1000);

        world.apply(
            &Message::HeroMoveCommand(HeroMoveCommand { x: 150, y: 250 }),
            0,
        );
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: "other".into(),
                typeId: "ship".into(),
                x: 10,
                y: 20,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "abc".into(),
                x: 5,
                y: 6,
                ..Default::default()
            }),
            0,
        );

        let view = world.view(0).unwrap();
        assert_eq!((view.x, view.y), (150, 250));
        assert_eq!(ships(view.clone()), [ship(9, 10, 20)]);
        assert_eq!(view.entities.len(), 1);
        assert_eq!(view.map_id, 3);

        // A hit on the hero lowers its hull and shield; a hit on another ship doesn't.
        for victim in [9, 7] {
            world.apply(
                &Message::AttackHitCommand(AttackHitCommand {
                    victimId: victim,
                    victimHitpoints: 400,
                    victimShield: 100,
                    ..Default::default()
                }),
                0,
            );
        }
        let view = world.view(0).unwrap();
        assert_eq!((view.hitpoints, view.shield), (400, 100));

        // The box going away lowers the count.
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "abc".into(),
                collected: true,
            }),
            0,
        );
        assert!(world.view(0).unwrap().entities.is_empty());

        // Gone, it's no longer the target.
        (world.attacking, world.selected) = (Some(9), Some(9));
        world.apply(
            &Message::ShipRemoveCommand(ShipRemoveCommand { userId: 9 }),
            0,
        );
        assert!(world.view(0).unwrap().ships.is_empty());
        assert_eq!((world.attacking, world.selected), (None, None));
    }

    #[test]
    fn docked_escorts_follow_their_mothership_on_the_ring() {
        let mut world = World::default();
        world.apply(&init(), 0);
        let create = |id, mother, slot| {
            Message::ShipCreateCommand(ShipCreateCommand {
                userId: id,
                x: 3000,
                y: 3000,
                npc: true,
                motherShipId: mother,
                positionIndex: slot,
                ..Default::default()
            })
        };
        world.apply(&create(9, 0, 0), 0);
        world.apply(&create(10, 9, 1), 0);
        world.apply(&create(11, 9, 3), 0);
        // Flying along +x: slot 1 sits 195 out at 356.6°, slot 3 113 out at 103.4°.
        let fly = |x| {
            Message::MoveCommand(MoveCommand {
                userId: 9,
                x,
                y: 3000,
                timeToTarget: 1000,
            })
        };
        world.apply(&fly(4000), 0);
        let at = |w: &World, id| w.ships[&id].motion.to;
        assert_eq!(at(&world, 10), (4000 + 195, 3000 - 12));
        assert_eq!(at(&world, 11), (4000 - 26, 3000 + 110));
        // Dock ring size 0: on the mothership.
        world.dock_ring_scale = Some(0.0);
        world.apply(&fly(5000), 2000);
        assert_eq!(at(&world, 10), (5000, 3000));
        assert_eq!(map::dock_offset(7, 0.0, 1.0), (0.0, 0.0));
    }

    #[test]
    fn a_ship_removed_is_no_longer_the_target_nor_fired_at() {
        let mut world = World::default();
        world.apply(&init(), 0);
        for id in [9, 10] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    ..Default::default()
                },
            );
        }
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 7,
                targetId: 9,
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 10,
                targetId: 9,
                ..Default::default()
            }),
            0,
        );
        world.selected = Some(9);
        assert_eq!(world.attacking, Some(9));
        world.apply(
            &Message::ShipRemoveCommand(ShipRemoveCommand { userId: 9 }),
            0,
        );
        assert_eq!((world.attacking, world.selected), (None, None));
        assert_eq!(world.ships[&10].laser_target, None);
    }

    #[test]
    fn a_ship_firing_at_the_hero_stops_counting_5s_after_its_last_run_or_hit() {
        let mut world = World::default();
        world.apply(&init(), 0);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 10,
                npc: true,
                ..Default::default()
            },
        );
        let run = Message::AttackLaserRunCommand(AttackLaserRunCommand {
            attackerId: 10,
            targetId: 1,
            ..Default::default()
        });
        world.apply(&run, 1000);
        let ship = |w: &World| w.ships[&10].clone();
        assert!(ship(&world).firing_at(1, 5999) && !ship(&world).firing_at(1, 6000));
        // A hit on it keeps it firing; on another, not.
        let hit = |victim| {
            Message::AttackHitCommand(AttackHitCommand {
                attackerId: 10,
                victimId: victim,
                ..Default::default()
            })
        };
        world.apply(&hit(1), 4000);
        world.apply(&hit(2), 8000);
        assert!(ship(&world).firing_at(1, 8999) && !ship(&world).firing_at(1, 9000));
        // Locked on still (no abort), but quiet: it ran off.
        assert!(ship(&world).fires_at(1));
    }

    #[test]
    fn the_first_to_fire_at_an_npc_holds_it_until_it_is_left_alone_20s() {
        let mut world = World::default();
        world.apply(&init(), 0);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                ..Default::default()
            },
        );
        let fire = |world: &mut World, attacker, now| {
            world.apply(
                &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                    attackerId: attacker,
                    targetId: 9,
                    ..Default::default()
                }),
                now,
            );
        };
        fire(&mut world, 7, 0);
        // Another joins: still ours, and the clock runs from its shot.
        fire(&mut world, 10, 15_000);
        assert_eq!(world.ships[&9].owner, Some((7, Some(15_000))));
        // Left alone 20 s: the next to fire holds it.
        fire(&mut world, 10, 35_000);
        assert_eq!(world.ships[&9].owner, Some((10, Some(35_000))));
        // Held (`LSH`): kept whoever fires.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|n|LSH|9|12".into(),
            }),
            36_000,
        );
        fire(&mut world, 7, 90_000);
        assert_eq!(world.ships[&9].owner, Some((12, None)));
    }

    #[test]
    fn ships_fly_to_where_they_were_sent() {
        let mut world = World::default();
        world.apply(&init(), 0);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                x: 0,
                y: 0,
                ..Default::default()
            },
        );
        // Sent at 1 s from 0/0 to 1000/500, arriving 2 s later.
        world.apply(
            &Message::MoveCommand(MoveCommand {
                userId: 9,
                x: 1000,
                y: 500,
                timeToTarget: 2000,
            }),
            1000,
        );
        assert_eq!(ships(world.view(1000).unwrap()), [ship(9, 0, 0)]);
        assert_eq!(ships(world.view(2000).unwrap()), [ship(9, 500, 250)]);
        // The UI hears where it flies and when it gets there.
        let view = world.view(2000).unwrap();
        let flying = view.ships.values().next().unwrap();
        assert_eq!(
            (flying.target.clone(), flying.arrives_in),
            (Some(MapPoint { x: 1000, y: 500 }), 1000)
        );
        assert!(world.moving(2000));
        assert_eq!(ships(world.view(9000).unwrap()), [ship(9, 1000, 500)]);
        assert!(!world.moving(9000));

        // Sent elsewhere halfway, it turns from where it is.
        world.apply(
            &Message::MoveCommand(MoveCommand {
                userId: 9,
                x: 1000,
                y: 0,
                timeToTarget: 1000,
            }),
            9000,
        );
        assert_eq!(ships(world.view(9500).unwrap()), [ship(9, 1000, 250)]);
    }

    #[test]
    fn a_jump_with_no_gate_puts_the_hero_where_the_server_has_it() {
        // Live: the server never took the move out of the station; the prediction flew to the
        // gate and jumped there, refused, for minutes.
        let mut world = World::default();
        world.apply(&init(), 0);
        let beacon = Message::BeaconCommand(BeaconCommand {
            positionX: 100,
            positionY: 200,
            positionAheadX: 100,
            positionAheadY: 200,
            inStation: true,
            ..Default::default()
        });
        world.apply(&beacon, 0);
        world.move_hero(5100, 200, 1000);
        let refused = Message::LegacyModule(LegacyModule {
            message: "0|A|STM|jumpgate_failed_no_gate".into(),
        });
        // Near where we think: the prediction stays.
        world.apply(&refused, 1100);
        assert!(world.view(1100).unwrap().x > 100);
        // Far off, a refusal or two (seen against OpenOrbit: asked the moment we got to the
        // gate, before the server had the ship there) leave it too.
        world.apply(&refused, 60_000);
        world.apply(&refused, 62_500);
        assert_eq!(world.view(62_500).unwrap().x, 5100);
        world.apply(&refused, 65_000);
        let view = world.view(65_000).unwrap();
        assert_eq!(((view.x, view.y), view.target), ((100, 200), None));
    }

    #[test]
    fn the_hero_flies_at_its_speed() {
        let mut world = World::default();
        world.apply(&init(), 0);
        world.apply(
            &Message::AttributeShipSpeedUpdateCommand(AttributeShipSpeedUpdateCommand {
                newSpeed: 500,
                displaySpeed: 500,
            }),
            0,
        );
        // 100/200 to 100/1200 is 1000 units: 2 s at 500 a second.
        let request = world.move_hero(100, 1200, 1000).unwrap();
        assert_eq!(
            (
                request.positionX,
                request.positionY,
                request.targetX,
                request.targetY
            ),
            // 200 + 100 is a multiple of 3, so y moves on one; 100 + 1200 isn't, so x moves back
            // one.
            (99, 201, 100, 1200)
        );
        let view = world.view(2000).unwrap();
        assert_eq!((view.x, view.y), (100, 700));
        assert_eq!(view.target, Some(MapPoint { x: 100, y: 1200 }));
        let view = world.view(3000).unwrap();
        assert_eq!(((view.x, view.y), view.target), ((100, 1200), None));

        // A beacon close to our hero changes nothing; one far off, the flight goes on from there.
        world.move_hero(100, 2200, 3000);
        let beacon = |y| {
            Message::BeaconCommand(BeaconCommand {
                positionX: 100,
                positionY: y,
                positionAheadX: 100,
                positionAheadY: y + 500,
                ..Default::default()
            })
        };
        world.apply(&beacon(1300), 3100);
        assert_eq!(world.view(3100).unwrap().y, 1250);
        world.apply(&beacon(1300), 3500);
        // 900 units on at 500 a second.
        assert_eq!(
            world.view(4400).unwrap().target,
            Some(MapPoint { x: 100, y: 2200 })
        );
        assert_eq!(world.view(5300).unwrap().target, None);
        let view = world.view(5300).unwrap();
        assert_eq!((view.x, view.y), (100, 2200));

        // Our flight done early while the server's ship still flies: it doesn't stop short.
        world.move_hero(100, 1000, 5300);
        world.apply(&beacon(900), 9000);
        assert_eq!(world.view(9000).unwrap().y, 1000);
        // Far off, the server's position wins, and flying on from there.
        world.move_hero(100, 3000, 9000);
        world.apply(&beacon(1000), 11000);
        let view = world.view(11000).unwrap();
        assert_eq!(
            (view.y, view.target, view.arrives_in),
            (1000, Some(MapPoint { x: 100, y: 3000 }), 4000)
        );

        // A new target mid-flight starts from where the hero is then.
        world.move_hero(100, 4000, 15000);
        let request = world.move_hero(0, 0, 16000).unwrap();
        assert_eq!((request.positionX, request.positionY), (99, 3500));
    }

    /// Voltikus held on the right edge of 5-1's Maze39 (x 25856 to 26368).
    #[test]
    fn a_move_from_a_walls_edge_gives_a_position_out_of_the_wall() {
        let wall =
            |(x, y): (i32, i32)| (25856..=26368).contains(&x) && (10496..=13568).contains(&y);
        let r = move_request_clear((26368, 13502), (26900, 13502), wall);
        assert!(!wall((r.positionX, r.positionY)), "{r:?}");
        assert!(r.positionX - 26368 <= 5, "{r:?}");
        assert_eq!((r.positionX + r.targetY) % 3, 0);
        assert_ne!((r.positionY + r.targetX) % 3, 0);
        // Clear of walls: as the client gives it.
        let free = move_request_clear((26500, 13502), (26900, 13502), wall);
        assert_eq!(free, client_move_request((26500, 13502), (26900, 13502)));
    }

    #[test]
    fn moves_carry_the_clients_checks() {
        for (from, to) in [
            ((0, 0), (0, 0)),
            ((18440, 2250), (16054, 5833)),
            ((5, 7), (11, 13)),
        ] {
            let r = client_move_request(from, to);
            assert_ne!((r.positionY + r.targetX) % 3, 0, "{from:?} {to:?}");
            assert_eq!((r.positionX + r.targetY) % 3, 0, "{from:?} {to:?}");
            assert!((r.positionX - from.0).abs() <= 2 && (r.positionY - from.1).abs() <= 1);
        }
    }

    #[test]
    fn knows_the_maps_portals_stations_zones_and_sides() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 7,
            factionId: 2,
            clanId: 70,
            ..Default::default()
        });
        gate(&mut world, 1, (2000, 11500), 0);
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 5,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::BATTLESTATION,
                })),
                userName: "Fornax".into(),
                factionId: 3,
                posX: 10624,
                posY: 2443,
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::MapAddPOICommand(MapAddPOICommand {
                poiId: "enter".into(),
                poiType: Some(Box::new(POITypeModule {
                    typeValue: POIType::ENTER_LEAVE,
                })),
                shape: ShapeType::CIRCLE,
                shapeCoordinates: vec![10624, 2443, 200],
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::MapAddPOICommand(MapAddPOICommand {
                poiId: "box".into(),
                shape: ShapeType::RECTANGLE,
                shapeCoordinates: vec![0, 0, 10, 20],
                ..Default::default()
            }),
            0,
        );
        // Our clan's station, though of another faction; and one of our faction at war with us.
        for (id, clan, faction, relation) in [
            (6, 70, 3, ClanRelationModuleType::NONE),
            (7, 80, 2, ClanRelationModuleType::AT_WAR),
        ] {
            world.apply(
                &Message::AssetCreateCommand(AssetCreateCommand {
                    assetId: id,
                    clanId: clan,
                    factionId: faction,
                    clanRelation: Some(Box::new(ClanRelationModule { r#type: relation })),
                    ..Default::default()
                }),
                0,
            );
        }
        for (id, npc, faction, diplomacy) in [
            (1, true, 0, ClanRelationModuleType::NONE),
            (2, false, 2, ClanRelationModuleType::NONE),
            (3, false, 1, ClanRelationModuleType::NONE),
            (4, false, 1, ClanRelationModuleType::ALLIED),
            (5, false, 2, ClanRelationModuleType::AT_WAR),
        ] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    npc,
                    factionId: faction,
                    clanDiplomacy: Some(Box::new(ClanRelationModule { r#type: diplomacy })),
                    ..Default::default()
                },
            );
        }

        let view = world.view(0).unwrap();
        assert_eq!(view.map_name, "2-3");
        assert_eq!(
            view.portals,
            [MapPortal {
                id: 1,
                x: 2000,
                y: 11500,
                to: Some("1-3".into())
            }]
        );
        assert_eq!(
            (view.stations[0].kind.as_str(), view.stations[0].ours),
            ("battlestation", false)
        );
        let ours: Vec<_> = view.stations.iter().map(|s| s.ours).collect();
        assert_eq!(ours, [false, true, false]);
        assert_eq!(view.zones[1].kind, "enter_leave");
        assert_eq!(
            view.zones[1].shape,
            ZoneShape::Circle {
                x: 10624,
                y: 2443,
                radius: 200
            }
        );
        let ZoneShape::Polygon { points } = &view.zones[0].shape else {
            panic!("a rectangle is a polygon");
        };
        assert_eq!(points[2], MapPoint { x: 10, y: 20 });
        let kinds: Vec<_> = view.ships.values().map(|s| s.kind).collect();
        use ShipKind::*;
        assert_eq!(kinds, [Npc, Ally, Enemy, Ally, Enemy]);

        // All of it belongs to the map.
        world.apply(
            &Message::MapChangedCommand(MapChangedCommand { newMapId: 8 }),
            0,
        );
        let view = world.view(0).unwrap();
        assert!(view.portals.is_empty() && view.stations.is_empty() && view.zones.is_empty());
        assert_eq!(
            (
                map_name(8),
                map_name(17),
                map_name(29),
                map_name(91).as_str()
            ),
            ("2-4".into(), "1-5".into(), "4-5".into(), "5-1")
        );
        assert_eq!(
            (map_name(307), map_name(51), map_name(666)),
            ("2-BL".into(), "GG α".into(), "map 666".into())
        );
    }

    #[test]
    fn remembers_a_box_out_of_sight_until_seen_gone() {
        let mut world = World::default();
        world.apply(&init(), 0);
        world.apply(
            &Message::AddBoxCommand(AddBoxCommand {
                hash: "far".into(),
                x: 5000,
                y: 200,
                ..Default::default()
            }),
            0,
        );
        let out_of_sight = Message::RemoveCollectableCommand(RemoveCollectableCommand {
            hash: "far".into(),
            collected: false,
        });
        world.apply(&out_of_sight, 0);
        let remembered = |world: &World| {
            world
                .view(0)
                .unwrap()
                .entities
                .values()
                .next()
                .map(|e| e.in_sight)
        };
        assert_eq!(remembered(&world), Some(false));

        // Back near it, it's forgotten only if the server doesn't show it again for a while.
        world.apply(
            &Message::HeroMoveCommand(HeroMoveCommand { x: 5000, y: 0 }),
            100,
        );
        world.apply(&Message::KeepAlive(Default::default()), 1900);
        assert_eq!(remembered(&world), Some(false));
        world.apply(&Message::KeepAlive(Default::default()), 2200);
        assert_eq!(remembered(&world), None);
    }

    #[test]
    fn the_hull_repairs_by_hitpoint_info() {
        let mut world = with_hero(ShipInitializationCommand {
            hitPoints: 92_488,
            hitMax: 260_000,
            ..Default::default()
        });
        world.apply(
            &Message::HitpointInfoCommand(HitpointInfoCommand {
                hitpoints: 260_000,
                hitpointsMax: 260_000,
                ..Default::default()
            }),
            1000,
        );
        assert_eq!(world.hero.as_ref().unwrap().hull_share(), 1.0);

        // Or by a legacy heal.
        world.hero.as_mut().unwrap().user_id = 7;
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|HL|7|7|HPT|130000|2888".into(),
            }),
            2000,
        );
        assert_eq!(world.hero.unwrap().hull_share(), 0.5);
    }

    #[test]
    fn gate_completions_and_cooldowns_from_the_log() {
        let mut world = World {
            map_id: Some(236),
            ..World::default()
        };
        let legacy = |text: &str| {
            Message::LegacyModule(LegacyModule {
                message: text.into(),
            })
        };
        world.apply(
            &legacy("0|A|STD|log_msg_gg_completed_tunnel_of_terror"),
            1000,
        );
        assert_eq!(world.gg.completed, 1);
        assert_eq!(
            world.gg.completed_log,
            Some((
                "log_msg_gg_completed_tunnel_of_terror".into(),
                Some(236),
                1000
            ))
        );
        world.apply(
            &legacy("0|n|s|0|0|msg_galaxy_gate_cooldown_active|{k:%HOURS%,v:3}{k:%MINUTES%,v:20}"),
            2000,
        );
        assert_eq!(world.gate_cooldown, Some((2000, 3, 20)));
        // Minutes past the hour: not taken.
        world.apply(
            &legacy("0|n|s|0|0|msg_galaxy_gate_cooldown_active|{k:%HOURS%,v:1}{k:%MINUTES%,v:75}"),
            3000,
        );
        assert_eq!(world.gate_cooldown, Some((2000, 3, 20)));
    }

    #[test]
    fn legacy_replies_about_the_box_asked_for() {
        let mut world = with_hero(ShipInitializationCommand {
            cargoSpace: 100,
            cargoSpaceMax: 1000,
            ..Default::default()
        });
        for hash in ["taken", "big"] {
            world.apply(
                &Message::AddBoxCommand(AddBoxCommand {
                    hash: hash.into(),
                    ..Default::default()
                }),
                0,
            );
        }
        let legacy = |text: &str| {
            Message::LegacyModule(LegacyModule {
                message: text.into(),
            })
        };

        // "Box already collected": the box asked for is gone.
        world.note_collect("taken", 0);
        assert_eq!(world.entities["taken"].retries, 1);
        world.apply(&legacy("0|A|ST|BAH"), 500);
        assert!(!world.entities.contains_key("taken"));

        // "Box too big": refused at the cargo there is, which the space updates follow.
        world.apply(
            &Message::AttributeSpaceUpdateCommand(AttributeSpaceUpdateCommand {
                spaceType: SpaceType::CARGO,
                spaceLeft: 600,
            }),
            0,
        );
        world.note_collect("big", 1000);
        world.apply(&legacy("0|A|ST|BTB"), 1200);
        assert_eq!(world.entities["big"].refused_at_cargo, 400);

        // Too long after asking, a reply is about nothing.
        world.note_collect("big", 2000);
        world.apply(&legacy("0|A|ST|BAH"), 5000);
        assert!(world.entities.contains_key("big"));
    }

    #[test]
    fn cargo_from_a_space_update_can_be_past_the_hold() {
        let mut world = with_hero(ShipInitializationCommand {
            cargoSpaceMax: 1000,
            ..Default::default()
        });
        let left = |space_left| {
            Message::AttributeSpaceUpdateCommand(AttributeSpaceUpdateCommand {
                spaceType: SpaceType::CARGO,
                spaceLeft: space_left,
            })
        };
        world.apply(&left(1500), 0);
        assert_eq!(world.hero.as_ref().unwrap().cargo, 0);
        // Overfilled (a Skylab transport landed on a full ship).
        world.apply(&left(-200), 0);
        assert_eq!(world.hero.as_ref().unwrap().cargo, 1200);
    }

    #[test]
    fn learns_where_gates_lead_from_jumps() {
        let mut world = World::default();
        world.apply(&init(), 0);
        let gate = |id, x, y| {
            Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: id,
                x,
                y,
                designId: 1,
                ..Default::default()
            })
        };
        world.apply(&gate(1, 18500, 2000), 0);
        world.apply(
            &Message::JumpInitiatedCommand(JumpInitiatedCommand {
                mapId: 5,
                gateId: 1,
            }),
            100,
        );
        // On the new map the ship comes out near a gate, which leads back.
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                mapId: 5,
                x: 2100,
                y: 11400,
                ..Default::default()
            }),
            3000,
        );
        world.apply(&gate(7, 18500, 11500), 3000);
        world.apply(&gate(8, 2000, 11500), 3000);
        let learned: Vec<_> = world
            .learned
            .iter()
            .map(|g| (g.map, g.x, g.y, g.to))
            .collect();
        assert_eq!(learned, [(3, 18500, 2000, 5), (5, 2000, 11500, 3)]);
        assert_eq!((world.map_id, world.map_since), (Some(5), 3000));

        // A jump with no gate to learn on arrival, then a revive elsewhere later: nothing about
        // the revive's gates is learned, from either.
        world.learned.clear();
        world.apply(&gate(9, 2000, 2000), 4000);
        world.apply(
            &Message::JumpInitiatedCommand(JumpInitiatedCommand {
                mapId: 6,
                gateId: 9,
            }),
            4100,
        );
        world.learned.clear();
        let arrive = |map, x, y| {
            Message::ShipInitializationCommand(ShipInitializationCommand {
                mapId: map,
                x,
                y,
                ..Default::default()
            })
        };
        world.apply(&arrive(6, 2100, 2100), 7000);
        world.apply(&arrive(1, 5000, 5000), 60_000);
        world.apply(&gate(10, 2000, 2000), 60_000);
        assert!(world.learned.is_empty(), "{:?}", world.learned);
        // Nor a stale arrival on a map whose gates show long after.
        world.apply(&gate(11, 3000, 3000), 4000);
        world.apply(
            &Message::JumpInitiatedCommand(JumpInitiatedCommand {
                mapId: 7,
                gateId: 11,
            }),
            61_000,
        );
        world.learned.clear();
        world.apply(&arrive(7, 2000, 2000), 62_000);
        world.apply(&gate(12, 2000, 2000), 80_000);
        assert!(world.learned.is_empty(), "{:?}", world.learned);

        // Into 5-1 (seen against OpenOrbit): the ship comes out at a way in (design 52) that
        // leads nowhere, not back to 4-5.
        world.apply(&gate(13, 12200, 13300), 90_000);
        world.apply(
            &Message::JumpInitiatedCommand(JumpInitiatedCommand {
                mapId: 91,
                gateId: 13,
            }),
            90_100,
        );
        world.learned.clear();
        world.apply(&arrive(91, 36800, 6800), 93_000);
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 14,
                x: 36800,
                y: 6800,
                designId: 52,
                ..Default::default()
            }),
            93_000,
        );
        assert!(world.learned.is_empty(), "{:?}", world.learned);
    }

    #[test]
    fn a_box_shown_again_keeps_its_collect_memory() {
        let mut world = World::default();
        world.apply(&init(), 0);
        let add = Message::AddBoxCommand(AddBoxCommand {
            hash: "b".into(),
            boxType: "BONUS_BOX".into(),
            x: 5000,
            y: 5000,
        });
        world.apply(&add, 0);
        world.note_collect("b", 0);
        world.entities.get_mut("b").unwrap().refused_at_cargo = 400;
        world.apply(
            &Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: "b".into(),
                collected: false,
            }),
            100,
        );
        world.apply(&add, 200);
        let b = &world.entities["b"];
        assert_eq!((b.in_sight, b.retries, b.refused_at_cargo), (true, 1, 400));
    }

    #[test]
    fn the_map_is_sized_by_its_id() {
        let mut world = World::default();
        assert_eq!(world.size(), NORMAL_MAP);
        // Fiesta I: small, its middle at 5250/3375.
        world.map_id = Some(494);
        assert_eq!(world.size(), atlas::SMALL_MAP);
        assert_eq!(world.middle(), (5250, 3375));
        world.map_id = Some(16);
        assert_eq!(world.size(), atlas::LARGE_MAP);
        world.map_id = Some(9);
        assert_eq!(world.size(), NORMAL_MAP);
    }

    #[test]
    fn the_wallet_follows_the_change_lines() {
        let mut world = crate::game::testing::with_hero(ShipInitializationCommand {
            userId: 7,
            credits: 1000,
            uridium: 50,
            ..Default::default()
        });
        let legacy = |m: &str| Message::LegacyModule(LegacyModule { message: m.into() });
        world.apply(&legacy("0|LM|ST|CRE|-500|500"), 0);
        world.apply(&legacy("0|A|URI|20|70"), 0);
        assert_eq!((world.credits(), world.uridium()), (500, 70));
    }

    #[test]
    fn the_server_saying_no_lasers_is_noted() {
        let mut world = World::default();
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|STM|no_lasers_on_board".into(),
            }),
            500,
        );
        assert_eq!(world.no_lasers_at, Some(500));
    }

    #[test]
    fn a_new_map_starts_empty() {
        let mut world = World::default();
        world.apply(&init(), 0);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AddOreCommand(AddOreCommand {
                hash: "ore".into(),
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::MapChangedCommand(MapChangedCommand { newMapId: 5 }),
            0,
        );
        let view = world.view(0).unwrap();
        assert_eq!(view.map_id, 5);
        assert!(view.ships.is_empty() && view.entities.is_empty());
    }

    #[test]
    fn nothing_before_the_ship_arrives() {
        let mut world = World::default();
        assert_eq!(world.view(0), None);
        world.apply(&Message::HeroMoveCommand(HeroMoveCommand { x: 1, y: 2 }), 0);
        assert_eq!(world.view(0), None);
        assert_eq!(world.move_hero(1, 2, 0), None);
    }
}

/// Replays a recording into a [`World`]: `ORBITER_REPLAY=<file.rec> cargo test -p orbiter-server
/// replay -- --ignored --nocapture`. It prints how often each message came, which didn't decode,
/// and the world at the end; with `ORBITER_REPLAY_SHOW=<part of a name>`, each such message.
#[cfg(test)]
mod replay {
    use std::collections::BTreeMap;

    use orbiter_protocol::Message;

    use super::World;

    #[test]
    #[ignore = "needs ORBITER_REPLAY"]
    fn replay() {
        let path = std::env::var("ORBITER_REPLAY").expect("ORBITER_REPLAY names a recording");
        let bytes = std::fs::read(path).unwrap();
        let header_end = bytes.iter().position(|&b| b == b'\n').unwrap();
        let header = std::str::from_utf8(&bytes[..header_end]).unwrap();
        assert!(header.starts_with("orbiter-recording 2 "), "{header}");
        println!("{header}");

        let mut world = World::default();
        let (mut counts, mut failed) = (BTreeMap::new(), BTreeMap::new());
        let mut rest = &bytes[header_end + 1..];
        let mut last_ms = 0;
        while rest.len() >= 8 {
            last_ms = u32::from_be_bytes(rest[..4].try_into().unwrap());
            let len = u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize;
            let body = &rest[8..8 + len];
            rest = &rest[8 + len..];
            match Message::decode(body) {
                Ok(message) => {
                    if let Ok(show) = std::env::var("ORBITER_REPLAY_SHOW")
                        && message.name().contains(show.as_str())
                    {
                        println!("{last_ms} {message:?}");
                    }
                    *counts.entry(message.name()).or_insert(0) += 1;
                    world.apply(&message, u64::from(last_ms));
                }
                Err(error) => {
                    let id = u16::from_be_bytes([body[0], body[1]]);
                    failed.entry(id).or_insert_with(|| error.to_string());
                }
            }
        }
        println!("{} s", last_ms / 1000);
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (name, n) in counts {
            println!("{n:6} {name}");
        }
        for (id, error) in failed {
            println!("failed {id}: {error}");
        }
        println!("{:?}", world.view(u64::from(last_ms)));
        println!("hero speed {:?}", world.hero.as_ref().map(|h| h.speed));
    }
}

#[cfg(test)]
mod view_tests {
    use crate::game::testing::spawn;
    use orbiter_protocol::*;

    use super::*;

    fn hero(clan: i32) -> Message {
        Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            typeId: "ship_aegis".into(),
            mapId: 1,
            factionId: 1,
            clanId: clan,
            ..Default::default()
        })
    }

    #[test]
    fn our_clan_is_on_our_side_whatever_its_company() {
        let mut world = World::default();
        world.apply(&hero(5), 0);
        for (id, clan) in [(8, 5), (9, 6)] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    typeId: "ship".into(),
                    factionId: 2,
                    clanId: clan,
                    ..Default::default()
                },
            );
        }
        let kinds: Vec<_> = world
            .view(0)
            .unwrap()
            .ships
            .values()
            .map(|s| s.kind)
            .collect();
        assert_eq!(kinds, [ShipKind::Ally, ShipKind::Enemy]);
    }

    #[test]
    fn a_clan_change_moves_the_hero_or_a_ship() {
        let mut world = World::default();
        world.apply(&hero(5), 0);
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 8,
                clanId: 5,
                ..Default::default()
            },
        );
        let changed = |user, clan: i32, tag: &str| {
            Message::ClanTagChangedCommand(ClanTagChangedCommand {
                userId: user,
                clanId: clan,
                clanTag: tag.into(),
            })
        };
        world.apply(&changed(7, 0, ""), 0);
        world.apply(&changed(8, 6, "NEW"), 0);
        assert_eq!(world.hero.as_ref().unwrap().clan_id, 0);
        assert_eq!(
            (world.ships[&8].clan_id, world.ships[&8].clan_tag.as_str()),
            (6, "NEW")
        );
    }

    #[test]
    fn shows_the_ship_its_effects_timers_locator_and_log() {
        let mut world = World::default();
        world.apply(&hero(0), 0);
        world.apply(
            &Message::VisualModifierCommand(VisualModifierCommand {
                userId: 7,
                modifier: VisualModifier::SPEED_BOOST,
                activated: true,
                ..Default::default()
            }),
            0,
        );
        let timer = |item: &str, state, time, max| {
            Message::MenuItemTimerCommand(MenuItemTimerCommand {
                menuItemId: item.into(),
                timerState: Some(Box::new(TimerStateModule {
                    timerStateValue: state,
                })),
                activatable: false,
                time,
                maxTime: max,
            })
        };
        world.apply(&timer("ability_a", TimerState::ACTIVE, 5000, 10_000), 1000);
        world.apply(
            &timer("ability_b", TimerState::COOLING_DOWN, 2000, 60_000),
            1000,
        );
        world.apply(&timer("ability_c", TimerState::READY, 0, 0), 1000);
        world.apply(
            &Message::PetGearLocatorUpdate(PetGearLocatorUpdate { x: 300, y: 400 }),
            1000,
        );
        world.note_log("Reward: +1 Credits".into(), 1000);

        // The P.E.T. out, then on the move: on the map as the hero's own.
        world.apply(
            &Message::PetHeroActivationCommand(PetHeroActivationCommand {
                ownerId: 7,
                petId: 77,
                petName: "Rex".into(),
                x: 100,
                y: 200,
                ..Default::default()
            }),
            1000,
        );
        world.apply(
            &Message::MoveCommand(MoveCommand {
                userId: 77,
                x: 1100,
                y: 200,
                timeToTarget: 2000,
            }),
            1000,
        );

        let view = world.view(2000).unwrap();
        let pet = &view.ships[&77];
        assert_eq!(
            (pet.name.as_str(), pet.kind, pet.x),
            ("Rex", ShipKind::Pet, 600)
        );
        assert_eq!(view.ship, "ship_aegis");
        assert_eq!(view.effects, ["SPEED_BOOST"]);
        let timers: Vec<_> = (view.timers.iter())
            .map(|t| (t.item.as_str(), t.active, t.left_ms, t.max_ms))
            .collect();
        assert_eq!(
            timers,
            [
                ("ability_a", true, 4000, 10_000),
                ("ability_b", false, 1000, 60_000)
            ]
        );

        assert_eq!(view.pet_locator, Some(MapPoint { x: 300, y: 400 }));
        // A negative one: none in range, no ping.
        let mut none = world.clone();
        none.apply(
            &Message::PetGearLocatorUpdate(PetGearLocatorUpdate { x: -1, y: -1 }),
            0,
        );
        assert_eq!(none.locator, None);
        assert_eq!(view.log[0].age_ms, 1000);

        // Over, gone.
        let later = world.view(40_000).unwrap();
        assert!(later.timers.is_empty() && later.log.is_empty() && later.pet_locator.is_none());
    }
}
