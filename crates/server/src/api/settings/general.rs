//! The General page: roaming, travel, safety and its safe places, running, the ship
//! configs and formations per activity, and the daily server restart.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The game server's daily restart (General › Daily server restart), in server time:
/// the starmap's clock, else this machine's UTC on Central European time. Urgent Quest takes no
/// offer near it.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ServerRestart {
    pub hour: u8,
    pub minute: u8,
}

impl Default for ServerRestart {
    fn default() -> Self {
        Self {
            hour: 5,
            minute: 30,
        }
    }
}

/// General → Roaming.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RoamingSettings {
    /// Roam the preferred zones in turn, by the shortest round, rather than at random.
    pub sequential: bool,
    /// Attack only NPCs inside the preferred zones.
    pub only_kill_preferred: bool,
}

/// General → Travel: what every flight goes around.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TravelSettings {
    /// Fly around hostile battle stations' weapon modules.
    pub avoid_cbs: bool,
    /// Never travel through or to a map the hero's level is too low for.
    pub respect_map_levels: bool,
    /// Fly around mines.
    pub avoid_mines: bool,
    /// Travel by the advanced jump CPU when the way by portals is at least
    /// `jump_cpu_min_portals` long.
    pub use_jump_cpu: bool,
    pub jump_cpu_min_portals: u32,
}

impl Default for TravelSettings {
    fn default() -> Self {
        Self {
            avoid_cbs: true,
            respect_map_levels: true,
            avoid_mines: true,
            use_jump_cpu: false,
            jump_cpu_min_portals: 3,
        }
    }
}

/// A safe place's modes on a map, where it is.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SafetyPlace {
    pub kind: PlaceKind,
    pub x: i32,
    pub y: i32,
    /// Which escapes may go there.
    pub run_mode: RunMode,
    /// When to jump through it (portals).
    pub jump_mode: JumpMode,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PlaceKind {
    Portal,
    Cbs,
    Base,
}

/// Which escapes may use a place, strictest last.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunMode {
    Always,
    EnemyFleeOnly,
    RepairOnly,
    Refresh,
    Never,
}

/// When to jump through a portal escaping.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum JumpMode {
    Never,
    Escaping,
    Fleeing,
    Repairing,
    Always,
    AlwaysOtherSide,
}

/// When to flee and repair (General › Safety).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SafetySettings {
    /// Repair when the hull is below this…
    pub repair_hp_below_percent: u32,
    /// …until it is back at this.
    pub repair_hp_until_percent: u32,
    /// Repair when the hull is below this and no NPC is being fought.
    pub repair_hp_no_npc_percent: u32,
    /// Also refill the shield to this before going on.
    pub refill_shield_to_percent: u32,
    /// Waiting to be repaired, also refill the other config's shield.
    pub repair_both_configs: bool,
    /// The ship config and formation while waiting to be repaired.
    pub repair_config: ShipMode,
    /// Where to come back after the ship is destroyed.
    pub revive_location: ReviveLocation,
    /// Seconds to wait after a revive before going on.
    pub wait_after_revive_s: u32,
    /// Repair at the base's repair dock right after a revive, while it has at least
    /// `instant_repair_min` repairs left.
    pub instant_repair: bool,
    pub instant_repair_min: u32,
    /// Revive at the base instead after this many deaths in a row elsewhere.
    pub revive_at_base: bool,
    pub revive_at_base_deaths: u32,
}

impl Default for SafetySettings {
    fn default() -> Self {
        Self {
            repair_hp_below_percent: 40,
            repair_hp_until_percent: 95,
            repair_hp_no_npc_percent: 50,
            refill_shield_to_percent: 100,
            repair_both_configs: false,
            repair_config: ShipMode::default(),
            revive_location: ReviveLocation::Base,
            wait_after_revive_s: 3,
            instant_repair: false,
            instant_repair_min: 500,
            revive_at_base: true,
            revive_at_base_deaths: 3,
        }
    }
}

/// The ship config and formation per activity (General › Ship config per activity).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ConfigSettings {
    /// Attacking NPCs.
    pub offensive: ShipMode,
    /// Roaming and collecting boxes.
    pub roam: ShipMode,
    /// Collecting special boxes (event modules).
    pub collect: ShipMode,
    /// Fleeing and travelling.
    pub run: ShipMode,
}

/// A ship config and drone formation.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ShipMode {
    /// 1 or 2.
    pub config: u8,
    /// `None` leaves the formation as it is.
    pub formation: Option<Formation>,
}

impl ShipMode {
    pub const fn new(config: u8, formation: Formation) -> Self {
        Self {
            config,
            formation: Some(formation),
        }
    }
}

impl Default for ShipMode {
    fn default() -> Self {
        Self::new(1, Formation::Standard)
    }
}

/// The drone formations, by their item.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Formation {
    Standard,
    Turtle,
    Arrow,
    Lance,
    Star,
    Pincer,
    DoubleArrow,
    Diamond,
    Chevron,
    Moth,
    Crab,
    Heart,
    Barrage,
    Bat,
    Ring,
    Drill,
    Veteran,
    Dome,
    Wheel,
    X,
    Wavy,
}

impl Formation {
    pub const ALL: [Formation; 21] = [
        Self::Standard,
        Self::Turtle,
        Self::Arrow,
        Self::Lance,
        Self::Star,
        Self::Pincer,
        Self::DoubleArrow,
        Self::Diamond,
        Self::Chevron,
        Self::Moth,
        Self::Crab,
        Self::Heart,
        Self::Barrage,
        Self::Bat,
        Self::Ring,
        Self::Drill,
        Self::Veteran,
        Self::Dome,
        Self::Wheel,
        Self::X,
        Self::Wavy,
    ];

    /// Its item on the item bar.
    pub fn item(self) -> &'static str {
        match self {
            Self::Standard => "drone_formation_default",
            Self::Turtle => "drone_formation_f-01-tu",
            Self::Arrow => "drone_formation_f-02-ar",
            Self::Lance => "drone_formation_f-03-la",
            Self::Star => "drone_formation_f-04-st",
            Self::Pincer => "drone_formation_f-05-pi",
            Self::DoubleArrow => "drone_formation_f-06-da",
            Self::Diamond => "drone_formation_f-07-di",
            Self::Chevron => "drone_formation_f-08-ch",
            Self::Moth => "drone_formation_f-09-mo",
            Self::Crab => "drone_formation_f-10-cr",
            Self::Heart => "drone_formation_f-11-he",
            Self::Barrage => "drone_formation_f-12-ba",
            Self::Bat => "drone_formation_f-13-bt",
            Self::Ring => "drone_formation_f-3d-rg",
            Self::Drill => "drone_formation_f-3d-dr",
            Self::Veteran => "drone_formation_f-3d-vt",
            Self::Dome => "drone_formation_f-3d-dm",
            Self::Wheel => "drone_formation_f-3d-wl",
            Self::X => "drone_formation_f-3d-x",
            Self::Wavy => "drone_formation_f-3d-wv",
        }
    }
}

/// Where a destroyed ship comes back.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReviveLocation {
    #[default]
    Base,
    /// At a portal of the map it was destroyed on.
    Portal,
    /// Where it was destroyed.
    Local,
}

/// When to run from enemy players (General › Running).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RunningSettings {
    pub run_from_enemies: bool,
    /// Seconds an enemy that attacked is still run from.
    pub remember_enemies_s: u32,
    /// Run from enemies within the sight distance, not only ones attacking.
    pub run_by_line_of_sight: bool,
    /// Fleeing on sight ends once no enemy has been seen for 30 s, rather than never.
    pub stop_running_out_of_sight: bool,
    pub max_sight_distance: u32,
    /// A safe place nearer than this is fled to; past it, the first one nearer to us than to
    /// any enemy.
    pub run_to_furthest_portal: u32,
    /// Fleeing before being fired on, a safe place whose way there runs into an enemy's range
    /// is passed over for one at most 1.5 times as far, and once on the way for another; fired
    /// on, the nearest.
    pub smart_fleeing: bool,
    /// Fleeing an enemy that fires, use the ship's ability (the jump CPU) when the safe place is
    /// at least this far.
    pub ship_ability_min_distance: u32,
    /// Players carrying this tag are run from too, whatever their side.
    pub enemy_tag: Option<String>,
}

impl Default for RunningSettings {
    fn default() -> Self {
        Self {
            run_from_enemies: true,
            remember_enemies_s: 300,
            run_by_line_of_sight: false,
            stop_running_out_of_sight: true,
            max_sight_distance: 4000,
            run_to_furthest_portal: 1500,
            smart_fleeing: true,
            ship_ability_min_distance: 2000,
            enemy_tag: None,
        }
    }
}
