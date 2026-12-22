//! The module a profile runs, and the farming modules' settings: Quest, Train Builder, Hitac,
//! Spaceball, ???-Traveller, Cubikon, Palladium, Follow, Collect and the Ore Seller.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The modules a profile can run, one at a time.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ModuleKind {
    /// Flies to random places on the map.
    #[default]
    Patrol,
    /// Collects boxes, patrolling for more.
    Collect,
    /// Kills NPCs.
    NpcKiller,
    /// Kills NPCs and collects boxes on the way.
    KillCollect,
    /// Runs the galaxy gates on the map.
    GalaxyGate,
    /// Enters the Vortex of Terror through its portal on X-4 and runs its rooms.
    VortexOfTerror,
    /// Enters the Voyager's Ascent through its portal and window and fights its waves.
    VoyagersAscent,
    /// Enters the Trinity Trials through its portal and window and fights its waves.
    TrinityTrials,
    /// Runs the Gauntlet of Plutus (Easy or Normal) through its portal, its boss's warheads and
    /// turrets first.
    GauntletOfPlutus,
    /// Escorts the EM Freighter in the Mimesis Mutiny, farming keys between escorts.
    MimesisMutiny,
    /// Farms the Kristallon Apotheosis's event points on the working map and fights Emperor
    /// Kristallon in his arena, by the event's phase.
    KristallonApotheosis,
    /// Enters the Fiesta Gate through its portal and window at the tier the Galaxy Coupons pay
    /// for and fights its waves.
    FiestaGate,
    /// Follows a group member, helping it fight.
    Follow,
    /// Pushes the Spaceball on 4-4 and collects the cargo of ships destroyed near it.
    Spaceball,
    /// Jumps by the Jump CPU until it lands on the ??? map, then waits, runs or kills there.
    UnknownMap,
    /// Waits at the Cubikon spawn corners on an x-6 map, killing Cubikons and the NPCs near the
    /// corner.
    Cubikon,
    /// Kills and collects on 5-3, selling palladium on 5-2.
    Palladium,
    /// Stays connected and does nothing, the hero where it is.
    Zen,
    /// Chases the Hitac mothership over its maps, its escorts first.
    Hitac,
    /// Kills Mindfire Behemoth on the BL maps, waiting at its spot for the respawn and moving on
    /// after a kill.
    Behemoth,
    /// Hunts Invoke XVI on the BL maps by its respawns, from a home map.
    Invoke,
    /// Hunts Strokelight Barrage on the BL maps.
    Strokelight,
    /// Works the missions the account holds, one at a time.
    Quest,
    /// Levels a fresh account through its starter quests and the mission centers' missions, one
    /// stage at a time.
    TrainBuilder,
    /// Works the Season Pass's, the Return Battle Pass's and Mission Control's daily, weekly and
    /// season missions, rerolling those it can't do with free rerolls.
    DailyQuests,
    /// Enters the Treacherous Domain from the company's X-1 or X-8 while the world boss's event
    /// runs and fights the Dreadfyre Fortress there, its beacons first.
    TreacherousDomain,
    /// Runs the Hades group gate: in from the company's X-1 with the group, its three stages and
    /// the Emperor, the group kept on one stage.
    Hades,
    /// Waits on the company's X-7 for its group, enters the Quarantine Zone with its CPU and
    /// fights its waves and the Gygerim Overlord.
    Quarantine,
    /// Spawns the Eternal Blacklight's portal with its CPU on the company's BL map and fights its
    /// waves, its boosters picked.
    EternalBlacklight,
    /// The Eternal Blacklight with Hagen's fight: per-wave-band repair ranges and smart items
    /// (ISH, EMP, Orcus, HP-Link), the finisher, Uber Kristallons kept at a distance, the
    /// berserker orbit, the collect config on the Strokelight and the corner sweep.
    EternalBlacklightHagel,
    /// Hunts enemy players on the working map, by the PvP targeting.
    Pvp,
    /// Follows a master (the group leader, a tagged player, or by id), shooting its targets and
    /// defending it.
    Trainwreck,
    /// Works the Galaxy Trek event's daily missions for FTL keys (flying, fighting, mines,
    /// assembly, dispatch, galaxy gates, the Vortex of Greed).
    GalaxyTrekDailies,
    /// Enters the Deep Space Echoes' Command Hall from the company's X-1, flies its chosen
    /// ship through its levels (defend, destroy one target, destroy all), resetting or stopping
    /// at the levels set.
    DeepSpaceEchoes,
    /// Builds a clan battle station on a free asteroid from the account's modules.
    BaseBuilder,
    /// Guards the clan's battle station, fighting enemies at it.
    BaseDefend,
    /// Destroys open enemy battle stations, touring their maps.
    BaseDestroyer,
    /// Enters the Vortex of Greed from the company's X-1 while its session runs, farms its coins
    /// and evacuates with them.
    VortexOfGreed,
    /// Farms the Frozen Labyrinth side by side, chasing the Synk and the Skolls when set; while
    /// it's closed, the action set.
    Labyrinth,
    /// Runs the LoW group gate from the company's X-3: its relays charged, its NPCs and the
    /// Century Falcon fought.
    LowGate,
    /// Holds the working map and nothing else; the PvP Helper behaviour does the fighting.
    PvpHelper,
}

impl ModuleKind {
    /// Its name, as the settings show it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Patrol => "Patrol",
            Self::Collect => "Collect",
            Self::NpcKiller => "NPC Killer",
            Self::KillCollect => "Kill & Collect",
            Self::GalaxyGate => "Galaxy Gate",
            Self::VortexOfTerror => "Vortex of Terrors",
            Self::VoyagersAscent => "Voyager's Ascent",
            Self::TrinityTrials => "Trinity Trials",
            Self::GauntletOfPlutus => "Gauntlet of Plutus",
            Self::MimesisMutiny => "Mimesis Mutiny",
            Self::KristallonApotheosis => "Kristallon Apotheosis",
            Self::FiestaGate => "Fiesta Gate",
            Self::Follow => "Follow",
            Self::Spaceball => "Spaceball",
            Self::UnknownMap => "???-Traveller",
            Self::Cubikon => "Cubikon",
            Self::Palladium => "Palladium",
            Self::Zen => "Zen",
            Self::Hitac => "Hitac Assault",
            Self::Behemoth => "Behemoth Module",
            Self::Invoke => "Invoke Module",
            Self::Strokelight => "Strokelight",
            Self::Quest => "Quest",
            Self::TrainBuilder => "Train Builder",
            Self::DailyQuests => "Daily Quests",
            Self::TreacherousDomain => "Treacherous Domain",
            Self::Hades => "Hades Gate",
            Self::Quarantine => "Quarantine",
            Self::EternalBlacklight => "Eternal Blacklight",
            Self::EternalBlacklightHagel => "Eternal Blacklight (Hagel)",
            Self::Pvp => "PvP Module",
            Self::Trainwreck => "Trainwreck",
            Self::GalaxyTrekDailies => "Galaxy Trek Dailies",
            Self::DeepSpaceEchoes => "Deep Space Echoes",
            Self::BaseBuilder => "Base Builder",
            Self::BaseDefend => "Base Defend",
            Self::BaseDestroyer => "Base Destroyer",
            Self::VortexOfGreed => "Vortex of Greed",
            Self::Labyrinth => "Labyrinth module",
            Self::LowGate => "LoW Gate",
            Self::PvpHelper => "PvP Helper (idle module)",
        }
    }
}

/// Quest Module: the working map instead of the quest's best one; the NPC table's
/// kills instead of the quest's NPCs; the quest worked shown as what the bot does.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct QuestSettings {
    pub respect_working_map: bool,
    pub respect_npc_table: bool,
    pub show_status: bool,
    /// Quests taken at the quest giver when they're on offer.
    pub take: Vec<i32>,
    /// Only the quests to take (and the event quests taken) are worked, no other held one.
    pub only_taken: bool,
    /// Event quests on offer are taken too, so an event's chain goes on without its ids.
    pub take_events: bool,
    /// NPCs that don't spawn regularly (an event's) are located with the P.E.T.'s Enemy Locator:
    /// it's taken out for it, the ship flies to its pings.
    pub pet_locator: bool,
    /// The maps quests are worked on (none: any); a quest naming its map is worked there anyway.
    pub maps: Vec<u32>,
    pub push: PushQuestSettings,
}

/// Push quests: missions to kill players worked by attacking the nearest one without
/// PvP protection (of a tag, or any), else Saturn NPCs; on the maps to visit, the next one when
/// nothing was shot for so long.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PushQuestSettings {
    pub enabled: bool,
    /// The tag of the players to kill; none: everyone.
    pub players_tag: Option<String>,
    pub use_saturn_npcs: bool,
    pub maps: Vec<u32>,
    pub rotate_after_min: u32,
}

impl Default for PushQuestSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            players_tag: None,
            use_saturn_npcs: false,
            maps: Vec::new(),
            rotate_after_min: 5,
        }
    }
}

impl Default for QuestSettings {
    fn default() -> Self {
        Self {
            respect_working_map: false,
            respect_npc_table: false,
            show_status: true,
            take: Vec::new(),
            only_taken: false,
            take_events: false,
            pet_locator: false,
            maps: Vec::new(),
            push: PushQuestSettings::default(),
        }
    }
}

/// Daily Quests: the missions worked (the passes', Mission Control's; daily, weekly, season or
/// one-off), the kinds it works, the P.E.T.'s Enemy Locator, retries and free rerolls.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DailyQuestsSettings {
    pub season_pass: bool,
    pub return_battle_pass: bool,
    pub mission_control: bool,
    pub daily: bool,
    pub weekly: bool,
    /// The Season Pass's season missions and the Return Battle Pass's one-off ones.
    pub season: bool,
    pub tasks: DailyQuestTasks,
    pub use_pet_locator: bool,
    /// A pass's daily or weekly mission it can't do rerolled, a free reroll first.
    pub reroll_unworkable: bool,
    /// Season Pass rerolls it may pay uridium for a day, once the free one is used (0: none).
    pub uridium_rerolls_a_day: u32,
}

impl Default for DailyQuestsSettings {
    fn default() -> Self {
        Self {
            season_pass: true,
            return_battle_pass: true,
            mission_control: true,
            daily: true,
            weekly: true,
            season: true,
            tasks: DailyQuestTasks::default(),
            use_pet_locator: false,
            reroll_unworkable: true,
            uridium_rerolls_a_day: 0,
        }
    }
}

/// The mission kinds Daily Quests works; Mission Control's by what they pay (none ticked: any).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DailyQuestTasks {
    pub npc_kills: bool,
    pub collecting: bool,
    pub selling_ore: bool,
    /// "Use mines" missions: an ACM-01 laid every half minute.
    pub using_mines: bool,
    /// "Kill players" missions done on Saturn NPCs.
    pub saturn_npcs: bool,
    pub rewards: DailyQuestRewards,
}

impl Default for DailyQuestTasks {
    fn default() -> Self {
        Self {
            npc_kills: true,
            collecting: true,
            selling_ore: true,
            using_mines: true,
            saturn_npcs: false,
            rewards: DailyQuestRewards::default(),
        }
    }
}

/// The rewards a Mission Control mission must pay one of to be taken and worked.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DailyQuestRewards {
    pub armory_tokens: bool,
    pub echo_keys: bool,
}

/// Train Builder: one levelling stage at a time.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainBuilderSettings {
    /// The company a fresh account takes when its server asks at login.
    pub company: Company,
    /// The account's level among the module's lines.
    pub show_level: bool,
    pub show_quest_status: bool,
    pub levels_0_7: TrainLevels0To7,
    pub levels_7_17: TrainLevels7To17,
    pub prometheus: TrainPrometheus,
    pub afterwards: TrainAfterwards,
}

impl Default for TrainBuilderSettings {
    fn default() -> Self {
        Self {
            company: Company::Unset,
            show_level: true,
            show_quest_status: true,
            levels_0_7: TrainLevels0To7::default(),
            levels_7_17: TrainLevels7To17::default(),
            prometheus: TrainPrometheus::default(),
            afterwards: TrainAfterwards::default(),
        }
    }
}

/// A company; unset: none chosen for the account.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Company {
    #[default]
    Unset,
    Mmo,
    Eic,
    Vru,
}

impl Company {
    /// The game's `factionID`: 1 MMO, 2 EIC, 3 VRU.
    pub fn faction(self) -> Option<i32> {
        match self {
            Self::Unset => None,
            Self::Mmo => Some(1),
            Self::Eic => Some(2),
            Self::Vru => Some(3),
        }
    }
}

/// The starter quests: the clan applied to, found by its name or tag.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainLevels0To7 {
    pub enabled: bool,
    pub stop_at_level_7: bool,
    pub clan_tag: String,
}

impl Default for TrainLevels0To7 {
    fn default() -> Self {
        Self {
            enabled: false,
            stop_at_level_7: true,
            clan_tag: String::new(),
        }
    }
}

/// The mission centers' missions, their push quests always on (`push.enabled`
/// unused).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainLevels7To17 {
    pub enabled: bool,
    pub respect_npc_table: bool,
    pub push: PushQuestSettings,
}

/// The Prometheus quest chain.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainPrometheus {
    pub enabled: bool,
    pub respect_npc_table: bool,
    pub safe_mode: bool,
}

/// The missions the account holds, on this map (none: where the ship is).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainAfterwards {
    pub enabled: bool,
    pub working_map: Option<u32>,
    pub respect_npc_table: bool,
    pub push: PushQuestSettings,
}

/// Hitac Assault: the bot farms or waits at a gate between spawns; announced spawns
/// on the enemy companies' maps and on 4-1 to 4-3 are chased too, or not; a sighting stays good
/// for its map's stay time and this many seconds more.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HitacSettings {
    /// A few landed hits on every escort before one's killed (the escorts' boxes go to the top
    /// three damage dealers): so many each.
    pub tag_minions: bool,
    pub tag_hits: u32,
    /// Docked escorts' ring around the mothership, in % of the measured one (0: on it).
    pub dock_ring_scale_percent: u32,
    pub farm_while_waiting: bool,
    pub enemy_maps: bool,
    pub pvp_maps: bool,
    pub chase_grace_s: u32,
}

impl Default for HitacSettings {
    fn default() -> Self {
        Self {
            tag_minions: false,
            tag_hits: 3,
            dock_ring_scale_percent: 100,
            farm_while_waiting: false,
            enemy_maps: true,
            pvp_maps: false,
            chase_grace_s: 60,
        }
    }
}

/// Spaceball module: how far from the ball to stay while pushing it, the cargo of
/// destroyed ships collected within a radius, and travel to 4-4.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SpaceballSettings {
    pub follow_distance: u32,
    pub collect_cargo: bool,
    pub collect_radius: u32,
    pub travel_to_map: bool,
}

impl Default for SpaceballSettings {
    fn default() -> Self {
        Self {
            follow_distance: 450,
            collect_cargo: true,
            collect_radius: 1500,
            travel_to_map: true,
        }
    }
}

/// ???-Traveller: what to do on the ??? map, whether to buy a Jump CPU out of jumps,
/// and whether to go back after a death there.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UnknownMapSettings {
    pub on_arrival: OnArrival,
    pub auto_buy: bool,
    pub keep_travelling: bool,
}

impl Default for UnknownMapSettings {
    fn default() -> Self {
        Self {
            on_arrival: OnArrival::Corners,
            auto_buy: true,
            keep_travelling: true,
        }
    }
}

/// On the ??? map: wait at the nearest border, run corner to corner while NPCs are there, or
/// kill and collect with the NPC and box tables.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum OnArrival {
    Border,
    Corners,
    Kill,
}

/// Cubikon module: the x-6 map, the corners waited at in order (none skips a slot)
/// and how the next is chosen; other NPCs killed near the corner, within the attack radius and
/// given up past the drop radius; the Bifenon picked up whatever the box table says, the table's
/// boxes too if asked, within the collect radius of the ship or the corner.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CubikonSettings {
    pub map: CubikonMap,
    pub first_corner: Option<CubikonCorner>,
    pub second_corner: Option<CubikonCorner>,
    pub third_corner: Option<CubikonCorner>,
    pub fourth_corner: Option<CubikonCorner>,
    pub rotation: CubikonRotation,
    pub kill_near_corner: bool,
    pub attack_radius: u32,
    pub drop_radius: u32,
    pub collect_bifenon: bool,
    pub collect_boxes: bool,
    pub collect_radius: u32,
    pub corners: CubikonCorners,
}

impl Default for CubikonSettings {
    fn default() -> Self {
        Self {
            map: CubikonMap::OwnFaction,
            first_corner: Some(CubikonCorner::TopLeft),
            second_corner: Some(CubikonCorner::TopRight),
            third_corner: Some(CubikonCorner::BottomRight),
            fourth_corner: Some(CubikonCorner::BottomLeft),
            rotation: CubikonRotation::InOrder,
            kill_near_corner: true,
            attack_radius: 500,
            drop_radius: 700,
            collect_bifenon: true,
            collect_boxes: false,
            collect_radius: 1000,
            corners: CubikonCorners::default(),
        }
    }
}

/// Where Cubikons are hunted: the company's x-6, a given one, or the working map (no travel).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CubikonMap {
    OwnFaction,
    #[serde(rename = "map1_6")]
    Map1_6,
    #[serde(rename = "map2_6")]
    Map2_6,
    #[serde(rename = "map3_6")]
    Map3_6,
    WorkingMap,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CubikonCorner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

/// The next corner: the next in order each time a new Cubikon is fought, or where a Cubikon was
/// seen longest ago.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CubikonRotation {
    InOrder,
    LongestUnseen,
}

/// Where the Cubikons spawn.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CubikonCorners {
    pub top_left_x: i32,
    pub top_left_y: i32,
    pub top_right_x: i32,
    pub top_right_y: i32,
    pub bottom_right_x: i32,
    pub bottom_right_y: i32,
    pub bottom_left_x: i32,
    pub bottom_left_y: i32,
}

impl Default for CubikonCorners {
    fn default() -> Self {
        Self {
            top_left_x: 7500,
            top_left_y: 4000,
            top_right_x: 13500,
            top_right_y: 4000,
            bottom_right_x: 13500,
            bottom_right_y: 8000,
            bottom_left_x: 7500,
            bottom_left_y: 8000,
        }
    }
}

/// Palladium module (single ship): the cargo sold on 5-2 at this level, palladium
/// first; the P.E.T. out or not, on this gear.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PalladiumSettings {
    pub sell_at_cargo_percent: u32,
    /// Hangar mode, both set: the ship that sells on 5-2 and the one that collects on 5-3. By
    /// account: each account's is the one of its own hangars here.
    pub sell_hangars: Vec<i32>,
    pub collect_hangars: Vec<i32>,
    pub sell_ship_logout_in_base: bool,
    /// The library's template Auto Loadout puts on the sell ship (rows it doesn't name left as
    /// they are); None: the sell ship left as it is.
    pub sell_loadout: Option<String>,
    pub use_pet: bool,
    pub pet_gear: i16,
}

impl Default for PalladiumSettings {
    fn default() -> Self {
        Self {
            sell_at_cargo_percent: 100,
            sell_hangars: Vec::new(),
            collect_hangars: Vec::new(),
            sell_ship_logout_in_base: true,
            sell_loadout: None,
            use_pet: true,
            pet_gear: 5,
        }
    }
}

/// Follow module: a group member (the master: by id, else the group leader, else any)
/// followed, its target fought, the group defended, boxes near it collected.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FollowSettings {
    /// The master's user id (0: none).
    pub master_id: u32,
    pub follow_group_leader: bool,
    pub follow_radius: u32,
    /// Stay this far off the master, on a side of its own.
    pub follow_offset: u32,
    pub help_attack: bool,
    pub defend_group: bool,
    pub collect_while_idle: bool,
    pub collect_radius: u32,
    /// The master's drone formation, flown too.
    pub copy_formation: bool,
    /// Hold the master's last position a while when it's gone.
    pub keep_at_dead_location: bool,
    /// ISH and EMP at this share of the hull (0: never).
    pub use_ish_at_hp_percent: u32,
    pub use_emp_at_hp_percent: u32,
    pub travel_to_master_map: bool,
    pub accept_group_invites: bool,
    /// Join again when the master should be in sight but isn't.
    pub reload_if_master_missing: bool,
    /// The master's mission NPCs it sees none of, found with the P.E.T.'s Enemy Locator for it.
    pub locate_for_master: bool,
}

impl Default for FollowSettings {
    fn default() -> Self {
        Self {
            master_id: 0,
            follow_group_leader: true,
            follow_radius: 400,
            follow_offset: 300,
            help_attack: true,
            defend_group: false,
            collect_while_idle: true,
            collect_radius: 800,
            copy_formation: false,
            keep_at_dead_location: true,
            use_ish_at_hp_percent: 40,
            use_emp_at_hp_percent: 30,
            travel_to_master_map: true,
            accept_group_invites: true,
            reload_if_master_missing: true,
            locate_for_master: false,
        }
    }
}

/// Ore Seller: at a cargo level, off to a refinery to sell the
/// ores chosen, then back.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct OreSellerSettings {
    /// "Also sell at a cargo level".
    pub enabled: bool,
    /// At this percent of the cargo.
    pub sell_at_cargo_percent: u32,
    pub sell_map: SellMap,
    pub ores: Vec<SellOre>,
    pub sell_interval_ms: u32,
    /// An ore that didn't sell is clicked again after this long.
    pub retry_after_s: u32,
    /// After the last sale, before going back.
    pub wait_after_ms: u32,
    pub dock_timeout_s: u32,
}

impl Default for OreSellerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            sell_at_cargo_percent: 100,
            sell_map: SellMap::PirateBase,
            ores: vec![
                SellOre::Prometium,
                SellOre::Endurium,
                SellOre::Terbium,
                SellOre::Prometid,
                SellOre::Duranium,
                SellOre::Promerium,
            ],
            sell_interval_ms: 750,
            retry_after_s: 60,
            wait_after_ms: 500,
            dock_timeout_s: 60,
        }
    }
}

/// Where the ores are sold.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SellMap {
    /// x-1.
    HomeBase,
    /// x-8.
    OutpostBase,
    /// 5-2.
    PirateBase,
}

/// The ores the Ore Seller sells, in its order (palladium aside).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SellOre {
    Prometium,
    Endurium,
    Terbium,
    Prometid,
    Duranium,
    Promerium,
    Seprom,
    Osmium,
}

impl SellOre {
    pub const ALL: [SellOre; 8] = [
        Self::Prometium,
        Self::Endurium,
        Self::Terbium,
        Self::Prometid,
        Self::Duranium,
        Self::Promerium,
        Self::Seprom,
        Self::Osmium,
    ];

    /// Its `OreType`.
    pub fn id(self) -> i32 {
        match self {
            Self::Prometium => 0,
            Self::Endurium => 1,
            Self::Terbium => 2,
            Self::Prometid => 4,
            Self::Duranium => 5,
            Self::Promerium => 6,
            Self::Seprom => 7,
            Self::Osmium => 28,
        }
    }
}

/// How the collector picks the next box among those of the first priority.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BoxOrder {
    /// The nearest, staying with the one it's after unless another is much nearer.
    #[default]
    Nearest,
    /// The one most worth it: near, fresh, not about to be taken by a player, among others.
    Smart,
    /// Along one planned route through them all.
    Route,
}

/// The Collect module's settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CollectSettings {
    /// Keep away from enemy players that fire (or fired lately), and leave their boxes.
    pub stay_away_from_enemies: bool,
    /// Cloak with the cloak CPU while visible, at most every 30 s.
    pub auto_cloak: bool,
    /// Only boxes this near the hero, in map units.
    pub search_radius: u32,
    /// Kill & Collect: collect the boxes near before the next NPC.
    pub prioritize_boxes: bool,
    /// Leave a box a player flies right to and reaches before half our time.
    pub ignore_contested: bool,
    /// Requests to a box after the first before it's given up.
    pub max_retries: u32,
    /// Fly back to boxes seen before that are out of sight now.
    pub remember_out_of_view: bool,
    /// How the next box is picked among those of the first priority.
    pub order: BoxOrder,
    /// Per box type, as the game names them (`BONUS_BOX`, …): every type met so far.
    pub boxes: BTreeMap<String, BoxSettings>,
}

impl Default for CollectSettings {
    fn default() -> Self {
        Self {
            stay_away_from_enemies: false,
            auto_cloak: false,
            search_radius: 800,
            prioritize_boxes: false,
            ignore_contested: true,
            max_retries: 3,
            order: BoxOrder::Nearest,
            remember_out_of_view: true,
            boxes: BTreeMap::from([(
                "BONUS_BOX".to_owned(),
                BoxSettings {
                    collect: true,
                    ..BoxSettings::default()
                },
            )]),
        }
    }
}

/// One row of the box table.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BoxSettings {
    pub collect: bool,
    /// Lower first; then the nearest.
    pub priority: i32,
    /// How long to stay at the box after asking for it, in ms (some take a while to open).
    pub wait_ms: u32,
}
