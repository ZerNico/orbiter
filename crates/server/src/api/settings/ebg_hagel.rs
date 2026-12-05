//! The Eternal Blacklight (Hagel) module.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{Formation, ShipMode};

/// The Eternal Blacklight (Hagel) module: its general
/// settings, the Orcus config, the P.E.T., and ten bands of 51 waves.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgHagelSettings {
    pub general: EbgHagelGeneral,
    pub ability: EbgHagelAbility,
    pub pet: EbgHagelPet,
    /// Waves 1-51, 52-102, … 460-510.
    pub waves: Vec<EbgHagelWave>,
}

impl Default for EbgHagelSettings {
    fn default() -> Self {
        Self {
            general: EbgHagelGeneral::default(),
            ability: EbgHagelAbility::default(),
            pet: EbgHagelPet::default(),
            waves: vec![EbgHagelWave::default(); 10],
        }
    }
}

/// Hagel's general settings. Shares 0 to 1.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgHagelGeneral {
    pub collect_mode: ShipMode,
    pub suicide_wave: u32,
    pub mode_prep_hp_share: f64,
    pub mode_ready_standoff: bool,
    pub mode_ready_radius: u32,
    pub mode_ready_timeout_s: u32,
    pub suicide_mode: ShipMode,
    pub hp_leech_waves: String,
    pub auto_cloaking: bool,
    pub buy_cloak: bool,
    pub aggressive_following: bool,
    pub wave_stop_aggressive_follow: u32,
    pub dodge_after_ability: bool,
    pub only_kill_table_npcs: bool,
    pub log_orbit_diagnostics: bool,
    pub log_smart_items: bool,
}

impl Default for EbgHagelGeneral {
    fn default() -> Self {
        Self {
            collect_mode: ShipMode::new(2, Formation::Veteran),
            suicide_wave: 103,
            mode_prep_hp_share: 0.25,
            mode_ready_standoff: true,
            mode_ready_radius: 2000,
            mode_ready_timeout_s: 30,
            suicide_mode: ShipMode::new(2, Formation::Diamond),
            hp_leech_waves: String::new(),
            auto_cloaking: true,
            buy_cloak: false,
            aggressive_following: true,
            wave_stop_aggressive_follow: 103,
            dodge_after_ability: true,
            only_kill_table_npcs: true,
            log_orbit_diagnostics: false,
            log_smart_items: false,
        }
    }
}

/// Hagel's Orcus config: the config held as Orcus Assimilate runs out.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgHagelAbility {
    pub enabled: bool,
    /// 1 or 2.
    pub cooldown_config: u8,
}

impl Default for EbgHagelAbility {
    fn default() -> Self {
        Self {
            enabled: true,
            cooldown_config: 2,
        }
    }
}

/// What holds Hagel's HP-Link back.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HagelSafetyCheck {
    Orcus,
    PrismaticEndurance,
    InstaShield,
    EnergyLeech,
    Radiation,
}

/// Hagel's P.E.T. Shares 0 to 1.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgHagelPet {
    pub enabled: bool,
    pub hp_link_hero_hp_share: f64,
    pub hp_link_min_pet_hp_share: f64,
    /// 0: any.
    pub hp_link_max_distance: u32,
    pub hp_link_every_target: bool,
    pub safety_checks: Vec<HagelSafetyCheck>,
    pub use_combo_repair: bool,
    pub combo_hero_hp_share: f64,
    pub stay_in_fight_during_link: bool,
    pub use_repair_gear: bool,
    pub repair_below_pet_hp_share: f64,
}

impl Default for EbgHagelPet {
    fn default() -> Self {
        Self {
            enabled: true,
            hp_link_hero_hp_share: 0.7,
            hp_link_min_pet_hp_share: 0.9,
            hp_link_max_distance: 2500,
            hp_link_every_target: false,
            safety_checks: vec![HagelSafetyCheck::Orcus, HagelSafetyCheck::InstaShield],
            use_combo_repair: true,
            combo_hero_hp_share: 0.8,
            stay_in_fight_during_link: true,
            use_repair_gear: true,
            repair_below_pet_hp_share: 0.85,
        }
    }
}

/// A share range, 0 to 1.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HpRange {
    pub min: f64,
    pub max: f64,
}

impl Default for HpRange {
    fn default() -> Self {
        Self { min: 0.4, max: 0.8 }
    }
}

/// A band of 51 waves. Shares 0 to 1.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EbgHagelWave {
    pub use_custom_repair_range: bool,
    pub repair_hp_range: HpRange,
    pub use_special_ish: bool,
    pub ish_hp_share: f64,
    pub use_special_emp: bool,
    pub emp_hp_share: f64,
    pub use_special_hp_link: bool,
    pub finish_wounded: bool,
    pub finish_target_below_hp_share: f64,
    pub finish_min_hero_hp_share: f64,
    pub finish_radius: u32,
    pub use_uber_kristallon_repair: bool,
    pub uber_kristallon_hp_range: HpRange,
    pub careful_with_uber_kristallon: bool,
    pub uber_kristallon_safe_radius: u32,
    pub use_berserker_mode: bool,
    pub berserker_mode_wave: u32,
    /// By the NPC table's key: what's used on it.
    pub npcs: BTreeMap<String, HagelNpc>,
}

impl Default for EbgHagelWave {
    fn default() -> Self {
        Self {
            use_custom_repair_range: false,
            repair_hp_range: HpRange::default(),
            use_special_ish: true,
            ish_hp_share: 0.8,
            use_special_emp: false,
            emp_hp_share: 0.8,
            use_special_hp_link: true,
            finish_wounded: true,
            finish_target_below_hp_share: 0.2,
            finish_min_hero_hp_share: 0.35,
            finish_radius: 300,
            use_uber_kristallon_repair: false,
            uber_kristallon_hp_range: HpRange {
                min: 0.65,
                max: 0.95,
            },
            careful_with_uber_kristallon: false,
            uber_kristallon_safe_radius: 1300,
            use_berserker_mode: false,
            berserker_mode_wave: 103,
            npcs: BTreeMap::new(),
        }
    }
}

/// An NPC's row in a wave band's table: ISH, EMP, HP-Link and Orcus (berserker)
/// on it.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HagelNpc {
    pub ish: bool,
    pub emp: bool,
    pub hp_link: bool,
    pub berserker: bool,
}
