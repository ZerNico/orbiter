//! Base Builder, Base Defend and Base Destroyer, and the station blocks they share.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::PvpSettings;

/// Base Builder.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BaseBuilderSettings {
    pub build_min: u32,
    pub policy: ModulePolicySettings,
    pub start_build: bool,
    /// Destroyed modules in the hangar repaired (for credits), docked.
    pub repair_destroyed_modules: bool,
    /// Off to the home station's hangar to repair them, then back.
    pub travel_to_repair: bool,
    /// The hangar's list read before building (a trip to the hangar when it isn't known).
    pub survey_hangar_on_start: bool,
    /// A repair trip only for this many destroyed modules.
    pub min_modules_per_repair_trip: u32,
    /// A module dearer than this isn't repaired (0: any).
    pub max_credits_per_repair: u32,
    pub build_when_available: bool,
    pub hunt_next_asteroid: bool,
    pub approach_distance: u32,
    /// Map ids never chosen to build on (the working map set by hand is still worked).
    pub ignored_maps: Vec<u32>,
    pub station_opening: StationOpeningSettings,
}

impl Default for BaseBuilderSettings {
    fn default() -> Self {
        Self {
            build_min: 30,
            policy: ModulePolicySettings {
                allow_degraded_modules: true,
                ..ModulePolicySettings::default()
            },
            start_build: true,
            repair_destroyed_modules: true,
            travel_to_repair: true,
            survey_hangar_on_start: true,
            min_modules_per_repair_trip: 3,
            max_credits_per_repair: 5_000_000,
            build_when_available: true,
            hunt_next_asteroid: false,
            approach_distance: 500,
            ignored_maps: Vec::new(),
            station_opening: StationOpeningSettings::default(),
        }
    }
}

/// Base Defend: its own PvP settings (with the engagement), its
/// patrol settings and station blocks.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BaseDefendSettings {
    pub pvp: PvpSettings,
    pub patrol: BasePatrolSettings,
    pub station: StationCareSettings,
    pub station_build: StationBuildSettings,
}

/// Base Defend's patrol settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BasePatrolSettings {
    pub roam_ring: bool,
    pub park_on_module: bool,
    pub drift_inside_ring: bool,
    pub protect_modules_first: bool,
}

impl Default for BasePatrolSettings {
    fn default() -> Self {
        Self {
            roam_ring: false,
            park_on_module: false,
            drift_inside_ring: false,
            protect_modules_first: true,
        }
    }
}

/// Base Destroyer.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BaseDestroyerSettings {
    /// Its own PvP settings (with the engagement), for the defenders.
    pub pvp: PvpSettings,
    pub modules_first: bool,
    pub defenders_first: bool,
    pub defenders_last: bool,
    pub approach_distance: u32,
    pub orbit: StationOrbitSettings,
    pub station: StationCareSettings,
    pub station_build: StationBuildSettings,
    pub wait_for_shield_min: u32,
    pub defend_when_nothing_to_destroy: bool,
    pub build_free_asteroids: bool,
}

impl Default for BaseDestroyerSettings {
    fn default() -> Self {
        Self {
            pvp: PvpSettings::default(),
            modules_first: false,
            defenders_first: false,
            defenders_last: false,
            approach_distance: 1250,
            orbit: StationOrbitSettings::default(),
            station: StationCareSettings::default(),
            station_build: StationBuildSettings::default(),
            wait_for_shield_min: 15,
            defend_when_nothing_to_destroy: true,
            build_free_asteroids: true,
        }
    }
}

/// How to move while shooting a station.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum OrbitMode {
    Circle,
    #[default]
    Kite,
    StandStill,
}

/// Orbiting the station.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationOrbitSettings {
    pub mode: OrbitMode,
    pub range: u32,
    pub only_modules_that_shoot_back: bool,
    pub clear_whole_ring: bool,
}

impl Default for StationOrbitSettings {
    fn default() -> Self {
        Self {
            mode: OrbitMode::Kite,
            range: 600,
            only_modules_that_shoot_back: true,
            clear_whole_ring: false,
        }
    }
}

/// Our station looked after: Base Defend's and Base Destroyer's station blocks.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationCareSettings {
    pub repair: StationRepairSettings,
    pub restock: StationRestockSettings,
    pub opening: StationOpeningSettings,
}

/// Emergency repairs of our station's modules, for uridium.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationRepairSettings {
    pub enabled: bool,
    pub repair_below_percent: u32,
    pub max_uridium_per_module: u32,
    pub session_uridium_budget: u32,
}

impl Default for StationRepairSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            repair_below_percent: 40,
            max_uridium_per_module: 5000,
            session_uridium_budget: 25_000,
        }
    }
}

/// Destroyed slots of our station refilled from our stock.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationRestockSettings {
    pub enabled: bool,
    pub policy: ModulePolicySettings,
    pub upgrade_lower_level_modules: bool,
    pub keep_centre_modules: bool,
    pub max_modules_per_session: u32,
}

impl Default for StationRestockSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            policy: ModulePolicySettings::default(),
            upgrade_lower_level_modules: true,
            keep_centre_modules: true,
            max_modules_per_session: 6,
        }
    }
}

/// The levels a module placed needs, and whether to finish with
/// whatever is left: Base Builder's and Station restock's.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ModulePolicySettings {
    pub min_centre_level: u32,
    pub min_support_level: u32,
    pub min_laser_level: u32,
    pub allow_degraded_modules: bool,
}

impl Default for ModulePolicySettings {
    fn default() -> Self {
        Self {
            min_centre_level: 16,
            min_support_level: 16,
            min_laser_level: 13,
            allow_degraded_modules: false,
        }
    }
}

/// Our station's deflector taken down in the window (server
/// time) or when its shield runs low.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationOpeningSettings {
    pub enabled: bool,
    pub window_start_hour: u32,
    pub window_start_minute: u32,
    pub window_end_hour: u32,
    pub window_end_minute: u32,
    pub stack_below_h: u32,
    pub open_for_min: u32,
    pub open_below_shield_min: u32,
    pub low_shield_open_for_min: u32,
    /// Base Defend cycling: our station opened, on to the next (a dedicated opener).
    pub open_and_move_on: bool,
    pub max_enemies_nearby: u32,
    pub enemy_radius: u32,
    /// Players under PvP protection don't count as enemies nearby.
    pub ignore_pve_mode_players: bool,
    /// Clan tags, comma-separated: only their players count as enemies nearby (none: all).
    pub blocking_clan_tags: String,
    pub min_module_health_percent: u32,
    /// Wanting to open, the modules are repaired up to that health first (Station repair's
    /// prices).
    pub repair_to_open: bool,
}

impl Default for StationOpeningSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            window_start_hour: 18,
            window_start_minute: 0,
            window_end_hour: 21,
            window_end_minute: 0,
            stack_below_h: 24,
            open_for_min: 180,
            open_below_shield_min: 0,
            low_shield_open_for_min: 30,
            open_and_move_on: false,
            max_enemies_nearby: 0,
            enemy_radius: 6000,
            ignore_pve_mode_players: true,
            blocking_clan_tags: String::new(),
            min_module_health_percent: 85,
            repair_to_open: false,
        }
    }
}

/// A bounded side trip to build a free asteroid.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StationBuildSettings {
    pub enabled: bool,
    pub max_min: u32,
    pub max_attackers: u32,
    pub ally_radius: u32,
    pub after_destroying_s: u32,
}

impl Default for StationBuildSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_min: 45,
            max_attackers: 0,
            ally_radius: 3000,
            after_destroying_s: 30,
        }
    }
}
