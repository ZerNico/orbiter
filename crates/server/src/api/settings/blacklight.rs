//! The Behemoth, Invoke and Strokelight modules' settings, by section.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{PvpTargetingSettings, SmartFormationSettings};

/// The Behemoth, Invoke and Strokelight modules' settings, by section; maps by id.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlSettings {
    pub map: BlMapSettings,
    pub clear: BlClearSettings,
    pub wait: BlWaitSettings,
    pub collect: BlCollectSettings,
    pub pet: BlPetSettings,
    pub invoke: BlInvokeSettings,
    pub behemoth: BlBehemothSettings,
    /// PvP settings: whom the PvP helper below shoots, and first.
    pub pvp: PvpTargetingSettings,
    pub pvp_helper: BlPvpHelperSettings,
    pub cloak: BlCloakSettings,
    pub ammo: BlAmmoSettings,
    pub pvp_formation: SmartFormationSettings,
}

/// Map settings: the rotation (on 3-2-1, off 1-2-3), the maps to visit, the spot's radius,
/// moving on after so many deaths, and the safety (off: no fleeing, only a repair hold).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlMapSettings {
    pub rotation: bool,
    pub maps_to_visit: Vec<u32>,
    pub npc_radius: u32,
    pub enable_death_count: bool,
    pub death_count: u32,
    pub safety: bool,
    /// Strokelight only: one another player got first is left, and on as after a kill.
    pub skip_unowned_boss: bool,
    /// The boss out of sight where the P.E.T. locator pings it on this map: flown to.
    pub hunt_with_locator: bool,
}

impl Default for BlMapSettings {
    fn default() -> Self {
        Self {
            rotation: true,
            maps_to_visit: crate::game::company::BL_MAPS.to_vec(),
            npc_radius: 700,
            enable_death_count: false,
            death_count: 1,
            safety: false,
            skip_unowned_boss: false,
            hunt_with_locator: false,
        }
    }
}

/// Clear settings: the boss's adds left in its area are killed before moving on, on these maps;
/// Impulse too; NPCs attacking the ship while waiting.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlClearSettings {
    pub maps_to_clean: Vec<u32>,
    pub clean_impulse: bool,
    pub clean_aggressive_npc: bool,
}

impl Default for BlClearSettings {
    fn default() -> Self {
        Self {
            maps_to_clean: crate::game::company::BL_MAPS.to_vec(),
            clean_impulse: false,
            clean_aggressive_npc: false,
        }
    }
}

/// Wait settings: seconds before the spawn to fly to the spot (0 off), waiting at a portal or in
/// the preferred zone until then, roaming the spot, waiting at the portal after a jump for the
/// group (at most so long, 0 no limit), and seconds to wait after a jump.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlWaitSettings {
    pub time_to_spawn_s: u32,
    pub wait_on_portal: bool,
    pub wait_on_preferred_zone: bool,
    pub roam_on_spot: bool,
    pub wait_for_group: bool,
    pub wait_after_jump_s: u32,
    pub wait_for_group_max_s: u32,
}

impl Default for BlWaitSettings {
    fn default() -> Self {
        Self {
            time_to_spawn_s: 0,
            wait_on_portal: false,
            wait_on_preferred_zone: false,
            roam_on_spot: false,
            wait_for_group: false,
            wait_after_jump_s: 0,
            wait_for_group_max_s: 120,
        }
    }
}

/// PET settings: the P.E.T.'s damage (combat) beacon placed so many seconds before the boss is
/// due, on these maps.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlPetSettings {
    pub maps_to_use_dmg_beacon: Vec<u32>,
    pub spawn_beacon_s: u32,
}

impl Default for BlPetSettings {
    fn default() -> Self {
        Self {
            maps_to_use_dmg_beacon: crate::game::company::BL_MAPS.to_vec(),
            spawn_beacon_s: 10,
        }
    }
}

/// PvP helper: enemy players fought before the big BL NPCs, after them, or after every NPC,
/// within the attack radius, kept at the enemy radius; priority targets chased; clans by tag or
/// id never attacked.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlPvpHelperSettings {
    pub focus_enemy_first: bool,
    pub focus_enemy_last: bool,
    pub focus_enemy_after_big_npcs: bool,
    pub aggressive_chase_priority_targets: bool,
    pub clan_whitelist: String,
    pub enemy_radius: u32,
    pub attack_radius: u32,
}

impl Default for BlPvpHelperSettings {
    fn default() -> Self {
        Self {
            focus_enemy_first: false,
            focus_enemy_last: false,
            focus_enemy_after_big_npcs: false,
            aggressive_chase_priority_targets: false,
            clan_whitelist: String::new(),
            enemy_radius: 350,
            attack_radius: 1250,
        }
    }
}

/// Cloak settings: a CL04K (bought if none is held) for the trip after the boss's death, once
/// the field is cleared, and again whenever uncloaked waiting at the portal.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlCloakSettings {
    pub buy_on_main_npc_death: bool,
    pub buy_on_npcs_cleared: bool,
    pub rebuy: bool,
}

/// Ammo settings: A-BL for the first shots at a boss; lock and fire in one go; Strokelight's
/// double lock on spawn; SAB-50 on BL NPCs by the NPC Killer's SAB rules.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlAmmoSettings {
    pub abl_first: bool,
    pub direct_attack: bool,
    /// Strokelight only: locked and attacked at once on its spawn, twice in a row.
    pub double_lock_on_spawn: bool,
    pub sab: bool,
}

impl Default for BlAmmoSettings {
    fn default() -> Self {
        Self {
            abl_first: false,
            direct_attack: false,
            double_lock_on_spawn: false,
            sab: true,
        }
    }
}

/// Collect settings: the boss boxes collected, only with this much EXP boost (0 any); the
/// collect config from the Strokelight's hull share below `collect_npc_percent`, for at least
/// `collect_hold_s`; the seconds after the kill before moving on; a box this near picked up mid-fight
/// (0 off).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlCollectSettings {
    pub collect: bool,
    pub min_exp_boost: u32,
    pub collect_hold_s: u32,
    pub collect_npc_percent: u32,
    pub delay_before_map_change_s: f64,
    pub collect_detour_radius: u32,
}

impl Default for BlCollectSettings {
    fn default() -> Self {
        Self {
            collect: true,
            min_exp_boost: 0,
            collect_hold_s: 13,
            collect_npc_percent: 15,
            delay_before_map_change_s: 2.5,
            collect_detour_radius: 350,
        }
    }
}

/// Invoke settings: its respawn, the Impulse cleared first in a flooded field (one held while
/// within its radius and the drop buffer, the nearest taken over after the re-pick seconds; a
/// lap of the gather radius flown for the gather seconds or the whole stint, and whenever so
/// many Impulse crowd the ship), and when to move on (by respawns queued here, from a home map,
/// by the round trip's time). Behemoth's Impulse go by the same hold and crowd lap.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlInvokeSettings {
    pub wait_in_roam_config: bool,
    pub respawn_s: u32,
    pub max_impulse_in_field: u32,
    pub impulse_clear_target: u32,
    pub impulse_drop_buffer: u32,
    pub impulse_repick_s: u32,
    pub gather_circle_radius: u32,
    pub gather_s: u32,
    pub kite_whole_stint: bool,
    pub kite_impulse: bool,
    pub kite_impulse_crowd: u32,
    pub players_to_share_clearing: u32,
    pub players_to_leave_behind: u32,
    pub arrival_margin_s: u32,
    pub fallback_travel_s: u32,
    pub use_home_map: bool,
    pub home_map_from_company: bool,
    pub home_map: u32,
    pub engage_budget_s: u32,
    pub kills_before_map_change: u32,
    pub min_to_next_spawn_s: u32,
    /// With one map to visit: how far from the spot it roams hunting.
    pub hunt_roam_radius: u32,
}

impl Default for BlInvokeSettings {
    fn default() -> Self {
        Self {
            wait_in_roam_config: true,
            respawn_s: 300,
            max_impulse_in_field: 30,
            impulse_clear_target: 3,
            impulse_drop_buffer: 120,
            impulse_repick_s: 2,
            gather_circle_radius: 1200,
            gather_s: 12,
            kite_whole_stint: true,
            kite_impulse: true,
            kite_impulse_crowd: 4,
            players_to_share_clearing: 2,
            players_to_leave_behind: 2,
            arrival_margin_s: 20,
            fallback_travel_s: 45,
            use_home_map: true,
            home_map_from_company: true,
            home_map: crate::game::company::BL_MAPS[0],
            engage_budget_s: 90,
            kills_before_map_change: 3,
            min_to_next_spawn_s: 60,
            hunt_roam_radius: 3000,
        }
    }
}

/// Behemoth settings: Attend (and Impulse) cleared first while too many are in the field and
/// too few players help, for at most so long.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BlBehemothSettings {
    pub wait_in_roam_config: bool,
    pub max_attend_in_field: u32,
    pub attend_clear_target: u32,
    pub max_clearing_s: u32,
    pub players_to_share_clearing: u32,
    /// An Attend this near Behemoth (or in a crowd) is dragged out before it's fought: walked
    /// to the drag distance off Behemoth, the gap to it at most the follow radius; a crowd
    /// pulled from the pull standoff off its nearest NPC; followers kited round a ring.
    pub behemoth_danger_radius: u32,
    pub drag_distance: u32,
    pub attend_follow_radius: u32,
    pub pull_standoff: u32,
    pub crowd_size: u32,
    pub kite_radius: u32,
    pub max_impulse_in_field: u32,
    pub impulse_clear_target: u32,
    pub finish_impulse_before_attend: bool,
}

impl Default for BlBehemothSettings {
    fn default() -> Self {
        Self {
            wait_in_roam_config: false,
            max_attend_in_field: 15,
            attend_clear_target: 8,
            max_clearing_s: 180,
            players_to_share_clearing: 2,
            behemoth_danger_radius: 650,
            drag_distance: 1400,
            attend_follow_radius: 800,
            pull_standoff: 900,
            crowd_size: 4,
            kite_radius: 1000,
            max_impulse_in_field: 10,
            impulse_clear_target: 3,
            finish_impulse_before_attend: true,
        }
    }
}
