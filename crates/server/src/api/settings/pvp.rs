//! The shared PvP settings, the smart formation, the PvP Helper's
//! radii, and Trainwreck.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::StationBuildSettings;

/// PvP smart formation (the shared PvP settings' formation ladder): the formation by the shield
/// left, and the other config below a shield. The PvP settings' and Black Light's PvP helper's; off,
/// the PvP module flies its run config below Run config below shield, Black Light goes by the
/// distance to the enemy.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SmartFormationSettings {
    pub smart_formation: bool,
    pub ring_to_heart_percent: u32,
    pub heart_to_star_percent: u32,
    pub star_to_drill_percent: u32,
    pub smart_config_change: bool,
    pub config_change_percent: u32,
    /// On a config with no shield, the hull share that changes the config (0: Change config below).
    pub config_change_hp_percent: u32,
}

impl Default for SmartFormationSettings {
    fn default() -> Self {
        Self {
            smart_formation: false,
            ring_to_heart_percent: 65,
            heart_to_star_percent: 60,
            star_to_drill_percent: 45,
            smart_config_change: false,
            config_change_percent: 25,
            config_change_hp_percent: 0,
        }
    }
}

/// The shared PvP settings (one blacklist, priority list and formation ladder for every PvP
/// feature), read by the PvP and Trainwreck modules.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PvpSettings {
    pub targeting: PvpTargetingSettings,
    /// Keep this far off the target, orbiting it.
    pub radius: u32,
    /// Enemies within this are attacked.
    pub attack_radius: u32,
    /// Base Defend and Base Destroyer: the ship flies back to the base beyond this.
    pub base_radius: u32,
    /// Base Defend and Base Destroyer: the stations' maps toured, not just the working map.
    pub cycle_maps_automatically: bool,
    /// Base Defend and Base Destroyer: a free asteroid waited on.
    pub wait_on_asteroid: bool,
    /// Map ids the tour leaves out.
    pub ignored_maps_for_cycling: Vec<u32>,
    pub use_rsb: bool,
    pub ignore_cloaked_enemies: bool,
    /// Out of combat, the configs' shields are refilled.
    pub smart_shield_repair: bool,
    /// The run config below this shield (the hull on a config without one), smart formation off.
    pub run_below_shield_percent: u32,
    pub formation: SmartFormationSettings,
    pub avoid_portals: bool,
    pub portal_avoid_radius: u32,
    pub default_ammo: String,
    /// The PvP module keeps moving while nobody's around.
    pub roam_when_empty: bool,
}

impl Default for PvpSettings {
    fn default() -> Self {
        Self {
            targeting: PvpTargetingSettings::default(),
            radius: 500,
            attack_radius: 1250,
            base_radius: 1250,
            cycle_maps_automatically: false,
            wait_on_asteroid: false,
            ignored_maps_for_cycling: Vec::new(),
            use_rsb: false,
            ignore_cloaked_enemies: true,
            smart_shield_repair: true,
            run_below_shield_percent: 25,
            formation: SmartFormationSettings::default(),
            avoid_portals: true,
            portal_avoid_radius: 600,
            default_ammo: "ammunition_laser_ucb-100".into(),
            roam_when_empty: true,
        }
    }
}

/// PvP Helper: enemy players fought beside any module; with Attack
/// while the bot is paused, only while the bot is paused. Its own are the radii; targeting,
/// misc, formation and engagement are the profile's shared PvP settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PvpHelperSettings {
    pub enabled: bool,
    /// Keep this far off the target, orbiting it.
    pub radius: u32,
    /// Enemies within this are attacked.
    pub attack_radius: u32,
    pub attack_with_bot_paused: bool,
}

impl Default for PvpHelperSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            radius: 500,
            attack_radius: 1250,
            attack_with_bot_paused: false,
        }
    }
}

/// Whom PvP shoots, and first: tags by name.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PvpTargetingSettings {
    /// Never attacked.
    pub whitelist_tag: Option<String>,
    /// Only these focused (unset: everyone).
    pub blacklist_tag: Option<String>,
    /// Others too while no blacklisted player is in sight.
    pub shoot_others: bool,
    /// Clan tags (`[TAG]` or `TAG`) or clan ids, comma-separated.
    pub clan_blacklist: String,
    pub solace_first: bool,
    pub spearhead_first: bool,
    pub citadel_first: bool,
    pub ignore_disruptor: bool,
    pub disruptor_high: bool,
    pub disruptor_low: bool,
    /// Attacked before anyone.
    pub train_leader_tag: Option<String>,
    /// Only the Citadels with this tag first.
    pub citadel_priority_tag: Option<String>,
    pub invert_priority: bool,
    pub pet_passive_on_disruptor: bool,
    pub only_respond: bool,
    pub respond_to_same_company: bool,
    pub ignore_pve_mode: bool,
    /// After targets beyond the attack radius (as far as the NPC killer's distance ignore), out
    /// of the preferred zone too.
    pub chase_enemy: bool,
}

impl Default for PvpTargetingSettings {
    fn default() -> Self {
        Self {
            whitelist_tag: None,
            blacklist_tag: None,
            shoot_others: false,
            clan_blacklist: String::new(),
            solace_first: false,
            spearhead_first: false,
            citadel_first: false,
            ignore_disruptor: false,
            disruptor_high: false,
            disruptor_low: false,
            train_leader_tag: None,
            citadel_priority_tag: None,
            invert_priority: false,
            pet_passive_on_disruptor: true,
            only_respond: false,
            respond_to_same_company: false,
            ignore_pve_mode: false,
            chase_enemy: false,
        }
    }
}

/// Trainwreck: a master (the group leader, a tagged player, or by id) followed, its
/// targets shot, it and the hero defended, enemies near attacked, boxes collected.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrainwreckSettings {
    pub player_tag_enabled: bool,
    pub player_tag: Option<String>,
    pub group_master_enabled: bool,
    pub id_master_enabled: bool,
    /// Player ids, comma-separated.
    pub id_master_ids: String,
    pub prioritize_group_master: bool,
    /// Always within 50 of the master (or its destination).
    pub strict_mode: bool,
    pub strict_mode_destination: bool,
    pub chase_enemy: bool,
    pub auto_attack_enemies: bool,
    pub attack_player: bool,
    pub attack_npc: bool,
    pub defend_master: bool,
    pub prioritize_defend_master: bool,
    pub defend_yourself: bool,
    pub alien_defend_yourself: bool,
    pub prioritize_defend_yourself: bool,
    pub use_rsb: bool,
    pub default_ammo: String,
    pub default_npc_ammo: String,
    pub enable_safety: bool,
    pub collect: bool,
    pub collect_while_attacking: bool,
    pub collect_radius: u32,
    pub boss_box_collect_mode: bool,
    pub attack_radius: u32,
    pub auto_attack_radius: u32,
    /// The master's clan battle station target shot too.
    pub attack_cbs: bool,
    pub continue_without_master: bool,
    pub copy_master_formation: bool,
    pub roam_formation_delay_ms: u32,
    pub fight_on_after_leader_dies_s: u32,
    pub group_leader_map_sync: bool,
    /// The leader's map read from the group panel this often.
    pub map_sync_check_interval_s: u32,
    pub follow_via_portal_jump: bool,
    /// Help the leader build: our modules placed on the asteroid it builds.
    pub station_build: StationBuildSettings,
}

impl Default for TrainwreckSettings {
    fn default() -> Self {
        Self {
            player_tag_enabled: false,
            player_tag: None,
            group_master_enabled: true,
            id_master_enabled: false,
            id_master_ids: String::new(),
            prioritize_group_master: true,
            strict_mode: false,
            strict_mode_destination: false,
            chase_enemy: false,
            auto_attack_enemies: true,
            attack_player: true,
            attack_npc: false,
            defend_master: true,
            prioritize_defend_master: false,
            defend_yourself: true,
            alien_defend_yourself: false,
            prioritize_defend_yourself: false,
            use_rsb: false,
            default_ammo: "ammunition_laser_ucb-100".into(),
            default_npc_ammo: "ammunition_laser_ucb-100".into(),
            enable_safety: true,
            collect: false,
            collect_while_attacking: false,
            collect_radius: 1000,
            boss_box_collect_mode: true,
            attack_radius: 1250,
            auto_attack_radius: 800,
            attack_cbs: false,
            continue_without_master: false,
            copy_master_formation: false,
            roam_formation_delay_ms: 3000,
            fight_on_after_leader_dies_s: 20,
            group_leader_map_sync: true,
            map_sync_check_interval_s: 5,
            follow_via_portal_jump: false,
            station_build: StationBuildSettings::default(),
        }
    }
}
