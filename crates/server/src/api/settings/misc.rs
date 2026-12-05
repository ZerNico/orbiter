//! The Miscellaneous, P.E.T. and Auto CPU pages, and the players kept with their tags.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The P.E.T. page.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PetSettings {
    pub enabled: bool,
    /// Repair it when destroyed.
    pub repair: bool,
    /// Buy fuel when it runs out.
    pub buy_fuel: bool,
    /// The gear to use, by the game's id: 1 Passive, 2 Guard, 4 Auto Loot…
    pub gear: i16,
}

impl Default for PetSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            repair: true,
            buy_fuel: false,
            gear: 1,
        }
    }
}

/// Auto CPU: which CPUs to keep switched on, and firing by hand without them.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AutoCpuSettings {
    pub enabled: bool,
    pub repair_bot: bool,
    pub rocket: bool,
    pub rocket_launcher: bool,
    pub particle_cannon: bool,
    pub singularity_drive: bool,
    pub manual_fallback: bool,
}

impl Default for AutoCpuSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            repair_bot: true,
            rocket: true,
            rocket_launcher: true,
            particle_cannon: true,
            singularity_drive: true,
            manual_fallback: true,
        }
    }
}

/// A tag for players: its name and colour (`#rrggbb`).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PlayerTag {
    pub name: String,
    pub color: String,
}

/// A player kept in the list.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PlayerInfo {
    pub username: String,
    pub clan: String,
    /// The names of its tags.
    pub tags: Vec<String>,
}

/// A name to look up, and the tags the player gets once found: the tries that failed, and why
/// it was given up, once it is.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PlayerLookup {
    pub name: String,
    pub tags: Vec<String>,
    pub attempts: u32,
    pub error: Option<String>,
}

/// The Miscellaneous page: disconnecting and recovering, and the human behavior engine.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct MiscSettings {
    /// The language the account's backpage is asked in (a code like
    /// `en`); empty: the server's.
    pub backpage_language: String,
    /// Log out and stay out while on.
    pub disconnect_account: bool,
    /// Log out when the honor drops below zero, and stay out this many minutes (0: until
    /// turned off).
    pub disconnect_if_honor_lost: bool,
    pub stay_disconnected_min: u32,
    /// In the game, a server silent this many seconds is joined again (at most 60).
    pub reconnect_after_silence_s: u32,
    pub human: HumanSettings,
    /// On each death, the last ten minutes' frames and log saved (see `replay`).
    pub save_death_replay: bool,
    /// On each death, an entry in `logs/<account>.deaths.log`.
    pub death_log: bool,
    /// The game's log window lines (rewards and the like) in the account's log, and in
    /// `logs/<account>.game.log`.
    pub game_log_in_account_log: bool,
    pub game_log_file: bool,
}

impl Default for MiscSettings {
    fn default() -> Self {
        Self {
            backpage_language: "en".to_owned(),
            disconnect_account: false,
            disconnect_if_honor_lost: true,
            stay_disconnected_min: 120,
            reconnect_after_silence_s: 10,
            human: HumanSettings::default(),
            save_death_replay: true,
            death_log: true,
            game_log_in_account_log: true,
            game_log_file: false,
        }
    }
}

/// The human behavior engine: moves less exact, with pauses.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HumanSettings {
    pub enabled: bool,
    pub movement_jitter: bool,
    pub reaction_delays: bool,
    pub micro_pauses: bool,
    pub session_fatigue: bool,
}

impl Default for HumanSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            movement_jitter: true,
            reaction_delays: true,
            micro_pauses: true,
            session_fatigue: false,
        }
    }
}
