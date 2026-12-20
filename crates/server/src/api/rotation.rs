//! Auto Rotation: plans shared by every account, each account's
//! rotation and ship commands, and its gates' availability.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::ModuleKind;

/// An Auto Rotation plan: rules checked top to bottom, the first due
/// one running its profile and module; prime time and Farming (nothing due) otherwise. Plans are
/// shared by every account; each account picks one and starts it.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RotationPlan {
    /// Farming config: nothing due. Unset: the schedule's hour, else the account's profile.
    pub default_profile: Option<String>,
    /// Unset: the profile's own module (or the hour's).
    pub default_module: Option<ModuleKind>,
    /// Prime time config; unset: stay on the current one.
    pub prime_time_profile: Option<String>,
    /// The prime-time window, `HH:MM` on the server clock; either blank: none. It may cross
    /// midnight.
    pub prime_time_from: String,
    pub prime_time_to: String,
    /// The server clock is this clock plus so many hours (the window and the rules' days are
    /// the server's).
    pub server_offset_h: i32,
    pub max_combat_wait_s: u32,
    pub min_stay_s: u32,
    /// A gate rule's gate not entered this long while its module runs: it's looked at again
    /// after `retry_after_min`. The latter also
    /// for a gate done that doesn't wait for the daily reset.
    pub enter_within_min: u32,
    pub retry_after_min: u32,
    /// How long a !primetime / !farming holds; 0: until it's applied once.
    pub command_timeout_min: u32,
    pub log_status: bool,
    /// One per kind, in priority order: the first due wins.
    pub rules: Vec<RotationRule>,
}

impl Default for RotationPlan {
    fn default() -> Self {
        Self {
            default_profile: None,
            default_module: None,
            prime_time_profile: None,
            prime_time_from: String::new(),
            prime_time_to: String::new(),
            server_offset_h: 0,
            max_combat_wait_s: 60,
            min_stay_s: 120,
            enter_within_min: 20,
            retry_after_min: 60,
            command_timeout_min: 240,
            log_status: true,
            rules: RuleKind::ALL
                .iter()
                .map(|&kind| RotationRule::new(kind))
                .collect(),
        }
    }
}

impl RotationPlan {
    /// Every kind once, in its order; a missing kind added where its default priority puts it;
    /// a command's hold a day at most.
    pub fn normalised(mut self) -> Self {
        self.command_timeout_min = self.command_timeout_min.min(24 * 60);
        let mut seen = Vec::new();
        self.rules.retain(|r| {
            let new = !seen.contains(&r.kind);
            seen.push(r.kind);
            new
        });
        for kind in RuleKind::ALL {
            if !seen.contains(&kind) {
                let at = (self.rules.iter())
                    .position(|r| r.kind > kind)
                    .unwrap_or(self.rules.len());
                self.rules.insert(at, RotationRule::new(kind));
            }
        }
        self
    }

    /// The profiles it names: the Farming and prime time configs, then the rules'.
    pub fn profiles_mut(&mut self) -> impl Iterator<Item = &mut Option<String>> {
        [&mut self.default_profile, &mut self.prime_time_profile]
            .into_iter()
            .chain(self.rules.iter_mut().map(|r| &mut r.profile))
    }

    /// The profiles it names, as [`Self::profiles_mut`].
    pub fn profiles(&self) -> impl Iterator<Item = &Option<String>> {
        [&self.default_profile, &self.prime_time_profile]
            .into_iter()
            .chain(self.rules.iter().map(|r| &r.profile))
    }

    /// Whether it names profile `name`.
    pub fn names_profile(&self, name: &str) -> bool {
        self.profiles().any(|p| p.as_deref() == Some(name))
    }
}

/// A plan's rule: while its kind is due (and on one of its days), the
/// account runs its profile and module.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RotationRule {
    pub kind: RuleKind,
    pub enabled: bool,
    /// Unset: the one loaded.
    pub profile: Option<String>,
    /// Ignored where the kind runs its own (Galaxy Gates).
    pub module: Option<ModuleKind>,
    /// A gate run in the way of another rule or a mode leaves at its next exit portal; off, it
    /// finishes first.
    pub leave_early: bool,
    /// Days of the server's week, Monday 0; none: any day.
    pub days: Vec<u8>,
    /// Due only while the galaxy gate spinner's spin sale is on; unknown counts as off (the
    /// gate window is asked).
    pub gate_discount: bool,
}

impl Default for RotationRule {
    fn default() -> Self {
        Self::new(RuleKind::GalaxyGates)
    }
}

impl RotationRule {
    pub fn new(kind: RuleKind) -> Self {
        Self {
            kind,
            enabled: false,
            profile: None,
            module: None,
            leave_early: true,
            days: Vec::new(),
            gate_discount: false,
        }
    }
}

/// What a rule waits for, in their default
/// priority. Galaxy Gates is always due; the Vortex of Greed, Daily Quests and the Fiesta Gate
/// come after it.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RuleKind {
    UrgentQuest,
    VortexOfTerror,
    TrinityTrials,
    VoyagersAscent,
    GauntletOfPlutus,
    GalaxyTrek,
    Curcubitors,
    NpcEvent,
    AgatusEvent,
    WorldBoss,
    KristallonApotheosis,
    MimesisMutiny,
    DeepSpaceEchoes,
    GalaxyGates,
    VortexOfGreed,
    DailyQuests,
    FiestaGate,
    /// A gate with an availability key, for the tests.
    #[cfg(test)]
    #[ts(skip)]
    TestGate,
}

impl RuleKind {
    pub const ALL: [Self; 17] = [
        Self::UrgentQuest,
        Self::VortexOfTerror,
        Self::TrinityTrials,
        Self::VoyagersAscent,
        Self::GauntletOfPlutus,
        Self::GalaxyTrek,
        Self::Curcubitors,
        Self::NpcEvent,
        Self::AgatusEvent,
        Self::WorldBoss,
        Self::KristallonApotheosis,
        Self::MimesisMutiny,
        Self::DeepSpaceEchoes,
        Self::GalaxyGates,
        Self::VortexOfGreed,
        Self::DailyQuests,
        Self::FiestaGate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::UrgentQuest => "Urgent quest",
            Self::Curcubitors => "Curcubitors",
            Self::NpcEvent => "NPC event (any)",
            Self::AgatusEvent => "Agatus event",
            Self::WorldBoss => "World boss",
            // The rule's plural, the module's not.
            Self::GalaxyGates => "Galaxy Gates",
            #[cfg(test)]
            Self::TestGate => "Test gate",
            // The others are their module's.
            _ => self.module().expect("a rule for a module").name(),
        }
    }

    /// The gate it's for (`gateKey`): due while the account's gate availability has it open,
    /// and owned by the rotation while its rule is on, the gate module's own "no attempts"
    /// action skipped then. Galaxy Gates has none: it's always due.
    pub fn gate_key(self) -> Option<&'static str> {
        match self {
            Self::UrgentQuest
            | Self::Curcubitors
            | Self::NpcEvent
            | Self::AgatusEvent
            | Self::WorldBoss
            | Self::KristallonApotheosis
            | Self::GalaxyGates => None,
            Self::VortexOfTerror => Some("vortex_of_terror"),
            Self::TrinityTrials => Some("trinity_trials"),
            Self::VoyagersAscent => Some("voyagers_ascent"),
            Self::GauntletOfPlutus => Some("gauntlet_of_plutus"),
            Self::GalaxyTrek => Some("galaxy_trek_dailies"),
            Self::MimesisMutiny => Some("mimesis_mutiny"),
            Self::DeepSpaceEchoes => Some("deep_space_echoes"),
            Self::VortexOfGreed => Some("vortex_of_greed"),
            Self::DailyQuests => Some("daily_quests"),
            Self::FiestaGate => Some("fiesta_gate"),
            #[cfg(test)]
            Self::TestGate => Some("test_gate"),
        }
    }

    pub fn is_gate(self) -> bool {
        self.gate_key().is_some()
    }

    /// What its module asks the rotation about (by the rule's gate key or id):
    /// its gate key, or Kristallon Apotheosis's id, an event with no gate key.
    pub fn owner_key(self) -> Option<&'static str> {
        match self {
            Self::KristallonApotheosis => Some("kristallon_apotheosis"),
            _ => self.gate_key(),
        }
    }

    /// The module it runs, whatever the rule says.
    pub fn module(self) -> Option<ModuleKind> {
        match self {
            Self::GalaxyGates => Some(ModuleKind::GalaxyGate),
            Self::VortexOfTerror => Some(ModuleKind::VortexOfTerror),
            Self::TrinityTrials => Some(ModuleKind::TrinityTrials),
            Self::VoyagersAscent => Some(ModuleKind::VoyagersAscent),
            Self::GauntletOfPlutus => Some(ModuleKind::GauntletOfPlutus),
            Self::GalaxyTrek => Some(ModuleKind::GalaxyTrekDailies),
            Self::MimesisMutiny => Some(ModuleKind::MimesisMutiny),
            Self::DeepSpaceEchoes => Some(ModuleKind::DeepSpaceEchoes),
            Self::KristallonApotheosis => Some(ModuleKind::KristallonApotheosis),
            Self::VortexOfGreed => Some(ModuleKind::VortexOfGreed),
            Self::DailyQuests => Some(ModuleKind::DailyQuests),
            Self::FiestaGate => Some(ModuleKind::FiestaGate),
            _ => None,
        }
    }

    /// An event the Event Config Changer would also act on.
    pub fn is_event(self) -> bool {
        matches!(
            self,
            Self::Curcubitors | Self::NpcEvent | Self::AgatusEvent | Self::WorldBoss
        )
    }
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct NamedRotationPlan {
    pub name: String,
    pub plan: RotationPlan,
}

/// An account's Auto Rotation: the plan it follows, and
/// whether that runs; its ships for prime time and Farming.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AccountRotation {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan: Option<String>,
    pub running: bool,
    pub prime_time: ModeTarget,
    pub farming: ModeTarget,
    /// Leave a gate early for a mode switch.
    pub leave_gate_early: bool,
    /// !primetime / !farming start the bot if it's stopped (`resumeAfterSwitch`).
    pub resume_after_switch: bool,
    /// On startup, load the profile of the ship being flown.
    pub align_profile_on_startup: bool,
}

impl AccountRotation {
    /// Its two ships: Prime Time's, then Farming's.
    pub fn ships(&self) -> [&ModeTarget; 2] {
        [&self.prime_time, &self.farming]
    }

    pub fn ships_mut(&mut self) -> [&mut ModeTarget; 2] {
        [&mut self.prime_time, &mut self.farming]
    }
}

impl Default for AccountRotation {
    fn default() -> Self {
        Self {
            plan: None,
            running: false,
            prime_time: ModeTarget::default(),
            farming: ModeTarget::default(),
            leave_gate_early: true,
            resume_after_switch: true,
            align_profile_on_startup: true,
        }
    }
}

/// A ship mode: prime time, or Farming.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RotationMode {
    PrimeTime,
    Farming,
}

/// A !primetime / !farming given on the Auto Rotation page: that mode over the window and the
/// rules until it expires (the plan's
/// `commandTimeoutMin` from `at`). Not saved.
#[derive(Serialize, TS, Clone, Copy, Debug, PartialEq)]
#[ts(export)]
pub struct ShipCommand {
    pub mode: RotationMode,
    /// When, Unix ms.
    #[ts(type = "number")]
    pub at: i64,
}

/// Why a gate is out.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GateSource {
    /// A run finished; its cooldown.
    Completed,
    /// Nothing left today: until the daily reset.
    DailyDone,
    /// No attempts, no portal, the event off or not entered in time: looked at again later.
    NoAttempts,
    /// The server said it's on cooldown.
    ServerCooldown,
}

/// A gate out until a time, and since when; Unix ms.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GateOut {
    #[ts(type = "number")]
    pub until: i64,
    pub source: GateSource,
    #[ts(type = "number")]
    pub at: i64,
}

/// The hour a gate done for the day opens again, on the server's clock (this one plus the
/// running plan's server offset) or this PC's. The account's,
/// not the plan's.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DailyReset {
    pub hour: u8,
    pub server: bool,
}

impl Default for DailyReset {
    fn default() -> Self {
        Self {
            hour: 0,
            server: true,
        }
    }
}

/// An account's gates: its daily reset, and each gate out, by key
/// (`vortex_of_terror`, the rule kinds' `gate_key`).
#[derive(Serialize, Deserialize, TS, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GateAvailability {
    pub daily_reset: DailyReset,
    pub gates: BTreeMap<String, GateOut>,
    /// The Galaxy Gate's spin ship is flown: the ship (its id) to switch back to, kept over a
    /// restart.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub spin_back: Option<i64>,
}

/// A ship mode's ship: its hangar and profile, either unset (not
/// used). The loadout comes with the profile (its Auto Loadout).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ModeTarget {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hangar: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub profile: Option<String>,
}

/// What the account's Auto Rotation is doing: a line, and each rule's status.
#[derive(Serialize, TS, Clone, Debug, PartialEq, Default)]
#[ts(export)]
pub struct RotationView {
    pub line: String,
    pub rules: Vec<RuleStatus>,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct RuleStatus {
    pub kind: RuleKind,
    pub status: String,
}
