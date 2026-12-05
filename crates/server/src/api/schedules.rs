//! The Scheduler's week schedules, shared by every account, and a profile's choice of one.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::ModuleKind;

/// A week of hours, each painted with a brush or left a gap. Schedules are shared by every
/// account.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Schedule {
    pub notes: String,
    pub brushes: Vec<Brush>,
    /// 7 × 24 hours, Monday 00:00 first: the brush (an index into `brushes`) or a gap.
    pub week: Vec<Option<u32>>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            notes: String::new(),
            brushes: Vec::new(),
            week: vec![None; 7 * 24],
        }
    }
}

/// What a schedule's hours do: run the bot, maybe on another profile, module or
/// map, or not. Unset is the profile's own.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Brush {
    pub run: bool,
    pub profile: Option<String>,
    pub module: Option<ModuleKind>,
    pub working_map: Option<u32>,
    pub label: String,
}

/// The profile's schedule.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SchedulerSettings {
    /// The accounts on the profile follow its schedule.
    pub enabled: bool,
    pub schedule: Option<String>,
    /// Off hours fly to safety and log out, rather than pause in place.
    pub logout_when_off: bool,
}

impl Default for SchedulerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            schedule: None,
            logout_when_off: true,
        }
    }
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct NamedSchedule {
    pub name: String,
    pub schedule: Schedule,
}
