//! The gate modules' settings: the galaxy gates, the event gates (Vortexes, LoW, Voyagers,
//! Trinity, Plutus, Mimesis, Apotheosis, DSE, Fiesta, Treacherous, Hades, Quarantine, Eternal
//! Blacklight, Galaxy Trek) and what they do with no attempts or out of CPUs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{Formation, ModuleKind, ShipMode};

/// Vortex of Terrors module: its reward boxes and those the box table takes collected;
/// with "Pet loots odd-priority boxes", the hero leaves boxes of an odd priority to the P.E.T.'s
/// looter after each room (at most 170 s a room); its status logged; what's done while the gate
/// is out.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct VortexOfTerrorSettings {
    pub collect_boxes: bool,
    pub pet_loots_odd_priority: bool,
    pub log_status: bool,
    pub no_attempts: NoAttempts,
}

impl Default for VortexOfTerrorSettings {
    fn default() -> Self {
        Self {
            collect_boxes: true,
            pet_loots_odd_priority: false,
            log_status: false,
            no_attempts: NoAttempts::default(),
        }
    }
}

/// Vortex of Greed module: the Deadly Battleray fought or left
/// to others; to an Evacuation Zone once carrying this many Stellar Coins (0: once one's found),
/// or with this many seconds of the session left (30–420).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct VortexOfGreedSettings {
    pub fight_boss: bool,
    pub evacuate_at_coins: u32,
    pub evacuate_below_s: u32,
}

impl Default for VortexOfGreedSettings {
    fn default() -> Self {
        Self {
            fight_boss: true,
            evacuate_at_coins: 250,
            evacuate_below_s: 90,
        }
    }
}

/// Labyrinth module: the Frozen Labyrinth farmed side by side, its portals crossed with keys to the
/// Synk or an announced Skoll when chased, only through the maps and sides allowed unless there's
/// no other way; while it's closed, the action.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LabyrinthSettings {
    pub chase_synk: bool,
    pub chase_skoll: bool,
    pub lab_maps: Vec<LabMap>,
    pub zones: Vec<LabZone>,
    /// While it's closed (the recheck unused: it opens when the server says).
    pub when_closed: NoAttempts,
}

impl Default for LabyrinthSettings {
    fn default() -> Self {
        Self {
            chase_synk: false,
            chase_skoll: false,
            lab_maps: LabMap::ALL.to_vec(),
            zones: LabZone::ALL.to_vec(),
            when_closed: NoAttempts::default(),
        }
    }
}

/// The Frozen Labyrinth's 16 maps (430–445), in order.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LabMap {
    AtlasA,
    AtlasB,
    AtlasC,
    Cygni,
    Helvetios,
    Eridani,
    Sirius,
    Sadatoni,
    Persei,
    Volantis,
    Alcyone,
    Auriga,
    Bootes,
    Aquila,
    Orion,
    Maia,
}

impl LabMap {
    pub const ALL: [Self; 16] = [
        Self::AtlasA,
        Self::AtlasB,
        Self::AtlasC,
        Self::Cygni,
        Self::Helvetios,
        Self::Eridani,
        Self::Sirius,
        Self::Sadatoni,
        Self::Persei,
        Self::Volantis,
        Self::Alcyone,
        Self::Auriga,
        Self::Bootes,
        Self::Aquila,
        Self::Orion,
        Self::Maia,
    ];
}

/// A side of a labyrinth map, walled off from the others.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LabZone {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl LabZone {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];
}

/// LoW Gate module: inside, the group waited for (at most 5 min) before
/// the fight; or just parked in a corner (dead weight); the laser ammo the relays are charged
/// with.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LowGateSettings {
    pub wait_for_members: bool,
    pub dead_weight_mode: bool,
    pub relay_ammo: String,
}

impl Default for LowGateSettings {
    fn default() -> Self {
        Self {
            wait_for_members: true,
            dead_weight_mode: false,
            relay_ammo: "ammunition_laser_lcb-10".into(),
        }
    }
}

/// Voyagers' Ascent module: the level entered (0: the highest open, else 1 Easy to 5
/// Nightmare, at most the highest open), and what's done once a fresh window shows no free run
/// and no token left; its status logged.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct VoyagersAscentSettings {
    pub difficulty_level: u8,
    pub no_attempts: NoAttempts,
    pub log_status: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for VoyagersAscentSettings {
    fn default() -> Self {
        Self {
            difficulty_level: 0,
            no_attempts: NoAttempts::default(),
            log_status: false,
            corner_rule: true,
        }
    }
}

/// Trinity Trials module: the difficulty entered (0: the hardest available, from
/// Nightmare down while refused; else 1 Easy to 5 Nightmare, pinned), and what's done once no
/// attribute has an attempt left; its status logged.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrinityTrialsSettings {
    pub difficulty: u8,
    pub no_attempts: NoAttempts,
    pub log_status: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for TrinityTrialsSettings {
    fn default() -> Self {
        Self {
            difficulty: 0,
            no_attempts: NoAttempts::default(),
            log_status: false,
            corner_rule: true,
        }
    }
}

/// Gauntlet of Plutus module: Easy (from X-1) or Normal (from X-8); the config pinned
/// while Plutus is below 30 % (the kill burst); EMP-01 against Plutus's slow; boxes collected
/// after each wave; its status logged.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GauntletOfPlutusSettings {
    pub easy_version: bool,
    pub end_gate_config: ShipMode,
    pub auto_emp: bool,
    pub collect_after_wave: bool,
    pub log_status: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for GauntletOfPlutusSettings {
    fn default() -> Self {
        Self {
            easy_version: false,
            end_gate_config: ShipMode::default(),
            auto_emp: false,
            collect_after_wave: true,
            log_status: false,
            corner_rule: true,
        }
    }
}

/// Mimesis Mutiny module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct MimesisMutinySettings {
    /// Boxes collected while farming keys.
    pub collect_boxes: bool,
    /// Out of the escort below this once it's over, the leftover boxes swept till then.
    pub leave_below_hp_percent: u32,
    /// Boxes this near the hero picked up mid-fight.
    pub collect_while_fighting: u32,
    /// The elite fought this long before the next.
    pub rotate_elites_ms: u32,
    /// Energy Leech this many minutes into the run (-1: never), below `leech_below_hp_percent`.
    pub leech_after_min: i32,
    pub leech_below_hp_percent: u32,
    /// Home by the Jump CPU on the way to the entrance.
    pub use_jump_cpu: bool,
    /// The config after the run.
    pub end_mode: ShipMode,
    /// Off to the entrance this long before the freighter, waiting `follow_radius` from it.
    pub start_travel_s: u32,
    pub follow_radius: u32,
    pub log_status: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
    /// What's done between escorts.
    pub no_attempts: NoAttempts,
}

impl Default for MimesisMutinySettings {
    fn default() -> Self {
        Self {
            collect_boxes: true,
            leave_below_hp_percent: 10,
            collect_while_fighting: 400,
            rotate_elites_ms: 2500,
            leech_after_min: 10,
            leech_below_hp_percent: 50,
            use_jump_cpu: false,
            end_mode: ShipMode::default(),
            start_travel_s: 120,
            follow_radius: 500,
            log_status: false,
            corner_rule: true,
            no_attempts: NoAttempts {
                fallback: FallbackSettings {
                    action: NoAttemptsAction::FarmWorkingMap,
                    ..FallbackSettings::default()
                },
                ..NoAttempts::default()
            },
        }
    }
}

/// Kristallon Apotheosis module: which phases it takes part in (farming the event's
/// points, the boss fights), the X-1 the arena's entered from, and what's done while the event's
/// inactive or in a phase not taken part in.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct KristallonApotheosisSettings {
    pub farm_points: bool,
    pub enter_boss: bool,
    pub entry_map: ApotheosisEntryMap,
    pub inactive: NoAttempts,
}

impl Default for KristallonApotheosisSettings {
    fn default() -> Self {
        Self {
            farm_points: true,
            enter_boss: true,
            entry_map: ApotheosisEntryMap::OwnFaction,
            inactive: NoAttempts::default(),
        }
    }
}

/// Deep Space Echoes module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DeepSpaceEchoesSettings {
    /// Farm replays low levels, Push climbs to `push_stop_at_level`.
    pub mode: DseMode,
    /// Farm: back to `farm_restart_at_level` once past this.
    pub farm_reset_above_level: u32,
    pub farm_restart_at_level: u32,
    /// Never spent past this (tickets, level jumps, keys).
    pub uridium_reserve: u32,
    /// The bosses for "Attack only the boss", by name (part of one is enough).
    pub boss_names: String,
    /// RSB-75 on every big target of a timed level.
    pub rsb_every_target: bool,
    pub storm_shield_charge: bool,
    /// Its status logged ("Log diagnostics").
    pub diagnostics: bool,
    /// Each level type's tactics.
    pub defense: DseDefenseSettings,
    pub kill_target: DseKillTargetSettings,
    pub kill_all: DseKillAllSettings,
    /// Back to X-1 once stopped.
    pub leave_when_done: bool,
    /// The hall's Echo chests opened, by grade, and keys bought for them.
    pub collect_common_chests: bool,
    pub collect_rare_chests: bool,
    pub collect_epic_chests: bool,
    pub collect_legendary_chests: bool,
    pub auto_buy_keys: bool,
    pub push_stop_at_level: u32,
    /// The ship flown, by hangar id (0: none chosen).
    #[ts(type = "number")]
    pub ship_hangar: i64,
    /// The entry ticket bought.
    pub auto_buy_ticket: bool,
}

impl Default for DeepSpaceEchoesSettings {
    fn default() -> Self {
        Self {
            mode: DseMode::Farm,
            farm_reset_above_level: 40,
            farm_restart_at_level: 1,
            uridium_reserve: 100_000,
            boss_names: String::new(),
            rsb_every_target: true,
            storm_shield_charge: false,
            diagnostics: false,
            defense: DseDefenseSettings::default(),
            kill_target: DseKillTargetSettings::default(),
            kill_all: DseKillAllSettings::default(),
            leave_when_done: true,
            collect_common_chests: true,
            collect_rare_chests: true,
            collect_epic_chests: true,
            collect_legendary_chests: true,
            auto_buy_keys: false,
            push_stop_at_level: 50,
            ship_hangar: 0,
            auto_buy_ticket: true,
        }
    }
}

/// Farm low levels, or push for the highest.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DseMode {
    #[default]
    Farm,
    Push,
}

/// Defense levels (protect the Command Center, escort the Transport Ship): each NPC's table
/// radius scaled (%), never past 600; the attackers fought first; waiting this far from the
/// ally with none about; flying this far beside the Transport Ship; Insta-shield on
/// Missile-Storm fire.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DseDefenseSettings {
    pub radius_percent: u32,
    pub target_order: DseDefenseOrder,
    pub wait_distance: u32,
    pub follow_transport: bool,
    pub follow_distance: u32,
    pub insta_shield: bool,
}

impl Default for DseDefenseSettings {
    fn default() -> Self {
        Self {
            radius_percent: 70,
            target_order: DseDefenseOrder::ProtectAlly,
            wait_distance: 2000,
            follow_transport: true,
            follow_distance: 400,
            insta_shield: true,
        }
    }
}

/// Who's fought first on a defense level.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DseDefenseOrder {
    #[default]
    ProtectAlly,
    Nearest,
    BossesFirst,
}

/// Destroy-one-target levels: the radius scaled (%), the target or the nearest first,
/// Insta-shield on Missile-Storm fire.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DseKillTargetSettings {
    pub radius_percent: u32,
    pub target_order: DseBossOrder,
    pub insta_shield: bool,
}

impl Default for DseKillTargetSettings {
    fn default() -> Self {
        Self {
            radius_percent: 100,
            target_order: DseBossOrder::TargetOnly,
            insta_shield: true,
        }
    }
}

/// Who's fought first on a destroy-one-target level.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DseBossOrder {
    #[default]
    TargetOnly,
    Nearest,
}

/// Destroy-all levels: the radius scaled (%), Missile-Storms or the nearest first, only the
/// boss while it lives, Insta-shield on Missile-Storm fire.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DseKillAllSettings {
    pub radius_percent: u32,
    pub target_order: DseDestroyAllOrder,
    pub boss_only: bool,
    pub insta_shield: bool,
}

impl Default for DseKillAllSettings {
    fn default() -> Self {
        Self {
            radius_percent: 100,
            target_order: DseDestroyAllOrder::MissileStormFirst,
            boss_only: false,
            insta_shield: true,
        }
    }
}

/// Who's fought first on a destroy-all level.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DseDestroyAllOrder {
    #[default]
    MissileStormFirst,
    Nearest,
}

/// The X-1 Emperor Kristallon's arena is entered from.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ApotheosisEntryMap {
    #[default]
    OwnFaction,
    Map11,
    Map21,
    Map31,
}

/// Fiesta Gate module: the tier entered (0: the hardest unlocked the coupons pay for, else only
/// 1 Tranquil to 5 Mythic, waited for while locked or short), never paying below the coupon
/// reserve; reached
/// activity rewards claimed outside the gate; status changes logged.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FiestaGateSettings {
    pub difficulty: u8,
    pub coupon_reserve: u32,
    pub auto_claim_rewards: bool,
    pub log_status: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for FiestaGateSettings {
    fn default() -> Self {
        Self {
            difficulty: 0,
            coupon_reserve: 0,
            auto_claim_rewards: true,
            log_status: false,
            corner_rule: true,
        }
    }
}

/// Treacherous Domain module: back in after dying in it (else not again until its
/// window's over); in from the company's X-8 rather than its X-1.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TreacherousDomainSettings {
    pub reenter_on_death: bool,
    pub prefer_outpost_entry: bool,
}

impl Default for TreacherousDomainSettings {
    fn default() -> Self {
        Self {
            reenter_on_death: true,
            prefer_outpost_entry: false,
        }
    }
}

/// Hades Gate module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HadesSettings {
    /// The hull repaired below this, until `repair_until_percent`.
    pub repair_from_percent: u32,
    pub repair_until_percent: u32,
    /// The config once the boss is below `switch_end_config_percent` of its hull.
    pub end_gate_config: ShipMode,
    pub switch_end_config_percent: u32,
    /// The leader waits for a full group at each stage.
    pub wait_players: bool,
    /// Players of the other polarity kept this far.
    pub polarity_safe_distance: u32,
    /// Where to wait for the NPCs, on a ring `start_ring_radius` round the middle.
    pub start_position: HadesStartPosition,
    pub start_ring_radius: u32,
    /// At most this long still after a jump.
    pub arrival_wait_ms: u32,
    /// A member holding up a stage kicked after this long, one on another stage or outside
    /// after `kick_elsewhere_s` (0: never).
    pub kick_stragglers_s: u32,
    pub kick_elsewhere_s: u32,
    /// The account's own Hades gate spun and placed.
    pub spin: GateSpinSettings,
    /// Its fixes.
    pub ghost_npc_reconnect: bool,
    pub stuck_gate_radiation_death: bool,
    pub wrong_gate_exit: bool,
    pub polarity_flee: bool,
    pub group_reset_on_error: bool,
    pub split_instance_rejoin: bool,
    /// ISH-01 against the sticky bomb after `ish_delay_ms`.
    pub ish_enabled: bool,
    pub ish_delay_ms: u32,
    /// Inside, each target, switch and kill, and the fight each second, logged.
    pub log_combat_diagnostics: bool,
}

impl Default for HadesSettings {
    fn default() -> Self {
        Self {
            repair_from_percent: 50,
            repair_until_percent: 90,
            end_gate_config: ShipMode::new(2, Formation::Veteran),
            switch_end_config_percent: 10,
            wait_players: false,
            polarity_safe_distance: 400,
            start_position: HadesStartPosition::Group,
            start_ring_radius: 1700,
            arrival_wait_ms: 2000,
            kick_stragglers_s: 45,
            kick_elsewhere_s: 15,
            spin: GateSpinSettings::default(),
            ghost_npc_reconnect: true,
            stuck_gate_radiation_death: true,
            wrong_gate_exit: true,
            polarity_flee: true,
            group_reset_on_error: true,
            split_instance_rejoin: true,
            ish_enabled: true,
            // Within its range of 1000 to 10000.
            ish_delay_ms: 2000,
            log_combat_diagnostics: false,
        }
    }
}

/// Quarantine module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct QuarantineSettings {
    /// The group it waits for on X-7.
    pub min_group_members: u32,
    pub wait_for_more_s: u32,
    /// The pause after a run.
    pub post_run_pause_s: u32,
    /// The safety on all the way to the portal, else only while waiting for the group.
    pub play_safe: bool,
    /// Where it waits for a wave.
    pub start_position: QuarantineStartPosition,
    /// How far inside its range it keeps from the Overlord, a share of it.
    pub boss_safety_diff: f64,
    /// Plague Rockets fought.
    pub attack_plague_rocket: bool,
    /// The P.E.T.'s combat beacon on the Overlord.
    pub use_combat_beacon: bool,
    /// The PRC booster bought inside below `prc_booster_buy_below_min` left.
    pub buy_prc_booster: bool,
    pub prc_booster_buy_below_min: u32,
    /// What's done out of CPUs.
    pub low_cpu: LowCpu,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for QuarantineSettings {
    fn default() -> Self {
        Self {
            min_group_members: 3,
            wait_for_more_s: 20,
            post_run_pause_s: 15,
            play_safe: true,
            start_position: QuarantineStartPosition::Group,
            boss_safety_diff: 0.05,
            attack_plague_rocket: true,
            use_combat_beacon: true,
            buy_prc_booster: false,
            prc_booster_buy_below_min: 30,
            low_cpu: LowCpu::default(),
            corner_rule: true,
        }
    }
}

/// Eternal Blacklight module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EternalBlacklightSettings {
    /// The boosters picked by priority.
    pub auto_booster: bool,
    pub booster_priority: EbgBoosterPriority,
    /// The safety on the way to the BL map.
    pub play_safe: bool,
    pub post_run_pause_s: u32,
    pub cloak_outside_gate: bool,
    /// What's done out of CPUs.
    pub low_cpu: LowCpu,
    /// The waves Energy Leech fires on, a list.
    pub energy_leech_waves: String,
    /// The wave it dies at, and its config for it.
    pub suicide_at_wave: u32,
    pub suicide_mode: ShipMode,
    /// The Strokelight config below `strokelight_hp_share` of the Strokelight's hull.
    pub use_strokelight_mode: bool,
    pub strokelight_mode: ShipMode,
    pub strokelight_hp_share: f64,
    /// The Strokelight locked on as it spawns.
    pub double_lock_on_spawn: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
    pub corner_attack_radius: u32,
    /// Uber Kristallons split into different corners.
    pub split_uber_kristallons: bool,
}

impl Default for EternalBlacklightSettings {
    fn default() -> Self {
        Self {
            auto_booster: true,
            booster_priority: EbgBoosterPriority::default(),
            play_safe: true,
            post_run_pause_s: 30,
            cloak_outside_gate: false,
            low_cpu: LowCpu::default(),
            energy_leech_waves: String::new(),
            suicide_at_wave: 103,
            suicide_mode: ShipMode::new(1, Formation::Diamond),
            use_strokelight_mode: true,
            strokelight_mode: ShipMode::new(2, Formation::Veteran),
            strokelight_hp_share: 0.15,
            double_lock_on_spawn: false,
            corner_rule: true,
            corner_attack_radius: 599,
            split_uber_kristallons: false,
        }
    }
}

/// Galaxy Trek Dailies module: which daily missions to attempt (and in which order
/// their gates are spun), the mine, recipe, gates and retrievers each needs, what's done once
/// nothing's left, chores kept going under other modules, spinning, and its gate combat.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GalaxyTrekDailiesSettings {
    pub quests: BTreeMap<TrekQuest, TrekQuestSetting>,
    pub mine_type: TrekMine,
    /// The recipe built and collected for the assembly mission (its loot id).
    pub assembly_recipe: String,
    pub ggeu_gate: GgeuGate,
    pub abg_gate: AbgGate,
    pub dzk_gate: DzkGate,
    pub permit_retriever: PermitRetriever,
    pub permit_plus_retriever: PermitPlusRetriever,
    pub no_attempts: NoAttempts,
    pub background_dailies: bool,
    /// The gates the gate missions need spun.
    pub spin: GateSpinSettings,
    pub build_ggeu_assembly: bool,
    /// Cornered NPCs left for last.
    pub corner_rule: bool,
}

impl Default for GalaxyTrekDailiesSettings {
    fn default() -> Self {
        Self {
            quests: (TrekQuest::ALL.iter())
                .map(|&q| (q, q.default_setting()))
                .collect(),
            mine_type: TrekMine::default(),
            assembly_recipe: "recipe_blueprint-upgrade-resource-isoc".into(),
            ggeu_gate: GgeuGate::default(),
            abg_gate: AbgGate::default(),
            dzk_gate: DzkGate::default(),
            permit_retriever: PermitRetriever::default(),
            permit_plus_retriever: PermitPlusRetriever::default(),
            no_attempts: NoAttempts::default(),
            background_dailies: false,
            spin: GateSpinSettings::default(),
            build_ggeu_assembly: true,
            corner_rule: true,
        }
    }
}

/// The Eternal Blacklight's booster kinds by priority, lower first, 99 never.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgBoosterPriority {
    pub damage: u32,
    pub damage_laser: u32,
    pub hitpoints: u32,
    pub speed: u32,
    pub damage_rockets: u32,
    pub hitchance_laser: u32,
    pub ability_cooldown_time: u32,
    pub shield: u32,
}

impl Default for EbgBoosterPriority {
    fn default() -> Self {
        Self {
            damage: 0,
            damage_laser: 0,
            hitpoints: 1,
            speed: 2,
            damage_rockets: 3,
            hitchance_laser: 4,
            ability_cooldown_time: 5,
            shield: 6,
        }
    }
}

impl GalaxyTrekDailiesSettings {
    /// A mission kind's row, its default if the table has none.
    pub fn quest(&self, quest: TrekQuest) -> TrekQuestSetting {
        (self.quests.get(&quest).copied()).unwrap_or_else(|| quest.default_setting())
    }
}

/// A Galaxy Trek daily mission's kind.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TrekQuest {
    Login,
    TravelDistance,
    Endurance,
    NpcDamage,
    Rockets,
    CargoBoxes,
    LaserAmmo,
    Mines,
    Assembly,
    PermitPlus,
    Permits,
    Ggeu,
    DseDamage,
    VogDamage,
    AbgGates,
    DzkGates,
}

impl TrekQuest {
    pub const ALL: [Self; 16] = [
        Self::Login,
        Self::TravelDistance,
        Self::Endurance,
        Self::NpcDamage,
        Self::Rockets,
        Self::CargoBoxes,
        Self::LaserAmmo,
        Self::Mines,
        Self::Assembly,
        Self::PermitPlus,
        Self::Permits,
        Self::Ggeu,
        Self::DseDamage,
        Self::VogDamage,
        Self::AbgGates,
        Self::DzkGates,
    ];

    /// Its row by default, by its category: the passive ones (log in
    /// to laser ammo) on at 5 (log in at 6), the resource ones (mines to GGEU) on at 1, the map
    /// ones (DSE, Vortex of Greed) on at 2, the gate ones off at 3.
    pub fn default_setting(self) -> TrekQuestSetting {
        use TrekQuest::*;
        let (enabled, priority) = match self {
            Login => (true, 6),
            TravelDistance | Endurance | NpcDamage | Rockets | CargoBoxes | LaserAmmo => (true, 5),
            Mines | Assembly | PermitPlus | Permits | Ggeu => (true, 1),
            DseDamage | VogDamage => (true, 2),
            AbgGates | DzkGates => (false, 3),
        };
        TrekQuestSetting { enabled, priority }
    }
}

/// Whether a Galaxy Trek mission kind is attempted, and its place among those whose gates are
/// spun (lowest first).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrekQuestSetting {
    pub enabled: bool,
    pub priority: i32,
}

/// The mine dropped for the mines mission.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TrekMine {
    #[default]
    Acm01,
    Ddm01,
    Empm01,
    Sabm01,
    Im01,
    Slm01,
}

impl TrekMine {
    /// Its item bar id.
    pub fn item(self) -> &'static str {
        match self {
            Self::Acm01 => "ammunition_mine_acm-01",
            Self::Ddm01 => "ammunition_mine_ddm-01",
            Self::Empm01 => "ammunition_mine_empm-01",
            Self::Sabm01 => "ammunition_mine_sabm-01",
            Self::Im01 => "ammunition_mine_im-01",
            Self::Slm01 => "ammunition_mine_slm-01",
        }
    }
}

/// The gate dispatched to spend a GGEU.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GgeuGate {
    Alpha,
    Beta,
    Gamma,
    Delta,
    Epsilon,
    Zeta,
    Kappa,
    #[default]
    Lambda,
}

/// The α/β/γ gate run first for that mission: any, the most built first.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AbgGate {
    #[default]
    Any,
    Alpha,
    Beta,
    Gamma,
}

/// The δ/ζ/κ gate run first for that mission.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DzkGate {
    #[default]
    Any,
    Delta,
    Zeta,
    Kappa,
}

/// The retriever sent for the permits mission (tiers 3 to 5, which cost a permit).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PermitRetriever {
    A03,
    A04,
    A05,
    B03,
    B04,
    B05,
    #[default]
    R03,
    R04,
    R05,
    H03,
    H04,
    H05,
}

impl PermitRetriever {
    /// Its dispatch id.
    pub fn id(self) -> i16 {
        match self {
            Self::A03 => 3,
            Self::A04 => 4,
            Self::A05 => 5,
            Self::B03 => 9,
            Self::B04 => 10,
            Self::B05 => 11,
            Self::R03 => 15,
            Self::R04 => 16,
            Self::R05 => 17,
            Self::H03 => 19,
            Self::H04 => 20,
            Self::H05 => 21,
        }
    }
}

/// The retriever sent for the Permit Plus mission (tier 6).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PermitPlusRetriever {
    A06,
    B06,
    #[default]
    R06,
}

impl PermitPlusRetriever {
    /// Its dispatch id.
    pub fn id(self) -> i16 {
        match self {
            Self::A06 => 6,
            Self::B06 => 12,
            Self::R06 => 18,
        }
    }
}

/// Where Hades waits for the NPCs: the middle, a point of the
/// ring at random, one by the member's place in the group, or a point of the ring.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HadesStartPosition {
    Centre,
    Random,
    #[default]
    Group,
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
}

/// Where in the Quarantine Zone it waits for a wave: one of eight
/// spots, a spot per group member by their ids, or a random one.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum QuarantineStartPosition {
    Random,
    #[default]
    Group,
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
}

/// Out of CPUs (at most this many, for this long, the item bar
/// loaded), what's done.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LowCpu {
    pub min_cpu_to_enter: u32,
    pub confirm_s: u32,
    #[serde(flatten)]
    pub fallback: FallbackSettings,
}

impl Default for LowCpu {
    fn default() -> Self {
        Self {
            min_cpu_to_enter: 0,
            confirm_s: 30,
            fallback: FallbackSettings::default(),
        }
    }
}

/// Galaxy Gate module: the enabled gate with the lowest priority that's on the map
/// with lives to spare is run, wave by wave; it's left at the exit once done (or at a wave).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GalaxyGateSettings {
    /// By gate, like `alpha`.
    pub gates: BTreeMap<String, GateRow>,
    /// The enabled gates spun and placed, highest priority first.
    pub spin: GateSpinSettings,
    /// Only the gates Kronos still needs finished are spun, until it's complete.
    pub spin_for_kronos: bool,
    /// The ship spun on, by hangar id (0: the one flown): a spin's hull reward goes onto the
    /// ship flown, so the batch is spun docked on this one, then the ship flown is back.
    #[ts(type = "number")]
    pub spin_ship_hangar: i64,
    pub collect_boxes: bool,
    /// Collect what's left before taking the next wave's portal.
    pub collect_before_jump: bool,
    /// Back off from a herd toward the map's top-left third, and circle the way that keeps
    /// near a ring round a point in its top-left quarter.
    pub drag_top_left: bool,
    pub post_gate_wait_s: u32,
    /// Wounded NPCs fled to the top-left or bottom-right corner, and those running for it
    /// while another fights near, are left for last, then cleaned up from this far.
    pub cornered_last: bool,
    pub corner_radius: u32,
    /// Circle the way that stays away from the map's edges.
    pub avoid_walls: bool,
    /// Others with the ship in range: back off in a line instead of circling.
    pub herd_retreat: bool,
    /// The repair flee's direction picked once and flown straight.
    pub repair_straight_flee: bool,
    /// The config and formation for the payout: on the last wave nearly down (when the NPCs
    /// all have at most this share of their hull), once the map's been clear this long (0:
    /// not then), and leaving.
    pub end_gate_config: ShipMode,
    pub end_gate_lead_hp_percent: u32,
    pub end_gate_clear_s: u32,
    /// No progress this long: reconnect at 3/5 of it, then die in the radiation (on lives to
    /// spare).
    pub stuck_radiation_reset: bool,
    pub stuck_reset_s: u32,
    /// Inside, each target, switch and kill, and the fight each second, logged.
    pub log_combat_diagnostics: bool,
}

impl Default for GalaxyGateSettings {
    fn default() -> Self {
        Self {
            gates: BTreeMap::new(),
            spin: GateSpinSettings::default(),
            spin_for_kronos: false,
            spin_ship_hangar: 0,
            collect_boxes: true,
            collect_before_jump: true,
            drag_top_left: true,
            post_gate_wait_s: 60,
            cornered_last: true,
            corner_radius: 599,
            avoid_walls: false,
            herd_retreat: true,
            repair_straight_flee: true,
            end_gate_config: ShipMode::new(2, Formation::Veteran),
            end_gate_lead_hp_percent: 25,
            end_gate_clear_s: 3,
            stuck_radiation_reset: true,
            stuck_reset_s: 300,
            log_combat_diagnostics: false,
        }
    }
}

/// Gate spinning, a gate module's own: its gates spun while it runs, in batches of 100, 10, 5 or
/// 1 by how far each is built, within the uridium price cap and reserve (or free energy only); a
/// built gate placed on the map.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GateSpinSettings {
    pub enabled: bool,
    /// Only spin with free energy, never uridium.
    pub energy_only: bool,
    /// Uridium kept.
    pub min_uri: u32,
    /// Pause while a spin costs more uridium than this.
    pub max_spin_cost: u32,
    pub use_multiplier: bool,
    pub auto_place: bool,
    /// Alpha, Beta and Gamma share their parts: off, spinning stops while one of them is 2/2
    /// (on the map and a full set built); on, it goes on for the others.
    pub spin_past_full_sibling: bool,
    /// Batches of 100, 10 and 5 while the gate is built less than these percents; single
    /// spins after.
    pub x100_until_percent: u32,
    pub x10_until_percent: u32,
    pub x5_until_percent: u32,
    pub wait_ms: u32,
}

impl Default for GateSpinSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            energy_only: false,
            min_uri: 1_000_000,
            max_spin_cost: 100,
            use_multiplier: true,
            auto_place: true,
            spin_past_full_sibling: false,
            x100_until_percent: 30,
            x10_until_percent: 50,
            x5_until_percent: 90,
            wait_ms: 1000,
        }
    }
}

/// A gate: run or not, its priority (lower first), the lives it keeps, and the wave it's left
/// at (0: none).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GateRow {
    pub enabled: bool,
    pub priority: i32,
    pub min_lives: i32,
    pub jump_out_wave: i32,
}

/// What a gate module does when its gate has no attempts left or isn't open, each gate module
/// naming it its own way. Not used while the
/// account's running Auto Rotation plan has a rule for the gate: the rotation decides then.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NoAttempts {
    #[serde(flatten)]
    pub fallback: FallbackSettings,
    /// Pause: this long, or until the gate opens if that's later.
    pub pause_s: u32,
    /// A gate out for now (no portal, the event off) is looked at again after this.
    pub recheck_s: u32,
}

impl Default for NoAttempts {
    fn default() -> Self {
        Self {
            fallback: FallbackSettings::default(),
            pause_s: 3600,
            recheck_s: 3600,
        }
    }
}

/// What's done instead, and the profile or module switched to: `NoAttempts`'
/// and `LowCpu`'s.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FallbackSettings {
    pub action: NoAttemptsAction,
    pub profile: Option<String>,
    pub module: Option<ModuleKind>,
}

/// What a gate module does out of CPUs, or with no attempts left.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NoAttemptsAction {
    StopBot,
    #[default]
    Pause,
    SwitchProfile,
    SwitchModule,
    FarmWorkingMap,
}
