//! The NPC Killer page: the default ammo, RSB and SAB, and each NPC's row.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{Condition, Formation};

/// The NPC Killer page.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NpcKillerSettings {
    /// The ammo used unless an NPC's row says otherwise: items of the item bar.
    pub default_laser: String,
    pub default_rocket: String,
    pub default_launcher: String,
    /// `None`: no particle ammo.
    pub particle: Option<String>,
    pub rsb: RsbSettings,
    pub sab: SabSettings,
    /// Each NPC by its name (numbered variants as one, `Name *`): whether and how to kill it.
    pub npcs: BTreeMap<String, NpcRow>,
    pub max_orbit_iterations: u32,
    /// Orbit this many percent tighter round an NPC below a quarter of its hull (Aggro flag).
    pub aggressive_follow_tighten_percent: u32,
    /// A target farther than this is given up (0: never).
    pub ignore_npc_distance: u32,
    /// Orbiting a nearly dead NPC from afar, in the run config.
    pub run_config_while_orbiting: bool,
    /// Where an NPC flagged Drag to spot is led, and how near the spot it's fought.
    pub drag_spot: DragSpot,
    pub drag_arrive_distance: u32,
}

impl Default for NpcKillerSettings {
    fn default() -> Self {
        Self {
            default_laser: "ammunition_laser_lcb-10".into(),
            default_rocket: "ammunition_rocket_plt-2026".into(),
            default_launcher: "ammunition_rocketlauncher_eco-10".into(),
            particle: None,
            rsb: RsbSettings::default(),
            sab: SabSettings::default(),
            npcs: BTreeMap::new(),
            max_orbit_iterations: 5,
            aggressive_follow_tighten_percent: 5,
            ignore_npc_distance: 3000,
            run_config_while_orbiting: true,
            drag_spot: DragSpot::Safety,
            drag_arrive_distance: 500,
        }
    }
}

/// An NPC's row of the table.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NpcRow {
    pub kill: bool,
    /// Lower first.
    pub priority: i32,
    /// How far from it to orbit.
    pub radius: u32,
    /// Ammo and formation for it, instead of the defaults.
    pub laser: Option<String>,
    pub rocket: Option<String>,
    pub launcher: Option<String>,
    pub particle: Option<String>,
    pub formation: Option<Formation>,
    pub flags: Vec<NpcFlag>,
    /// The maps it was seen on, ascending, for the table's map filter.
    pub maps: Vec<u32>,
}

impl Default for NpcRow {
    fn default() -> Self {
        Self {
            kill: false,
            priority: 0,
            radius: 560,
            laser: None,
            rocket: None,
            launcher: None,
            particle: None,
            formation: None,
            flags: Vec::new(),
            maps: Vec::new(),
        }
    }
}

/// How an NPC is fought.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NpcFlag {
    /// Orbit tighter once it's below a quarter of its hull.
    AggressiveFollow,
    /// Only once another player attacks it.
    AttackSecond,
    /// Even when another player attacks it.
    IgnoreAttacked,
    /// While fighting it, only boxes near it.
    IgnoreBoxes,
    /// Even when another player holds it.
    IgnoreOwnership,
    /// Only while Energy Leech is on.
    LeechOnly,
    /// Keep at range rather than circle.
    NoCircle,
    /// Never SAB-50 on it.
    NoSab,
    /// Only once it went for us.
    Passive,
    PetLocator,
    /// RCB-140 on it.
    UseRcb,
    /// RSB-75 on it.
    UseRsb,
    /// The other ship config on it.
    OppositeConfig,
    /// Orcus Assimilate on it (the Eternal Blacklight).
    UseOrcus,
    /// The Eternal Blacklight (Hagel)'s: the collect config as it dies, like the
    /// Strokelight; never followed aggressively; kept at a distance after Orcus; berserker
    /// orbit on it; kept at the safe radius while it moves, like an Uber Kristallon.
    FormationChanger,
    IgnoreAggressiveFollow,
    DodgeAfterAbility,
    BerserkerMode,
    CarefulTarget,
    /// Led to the drag spot before it's fought.
    DragToSpot,
    /// Flown around, a wide berth off (the 5-3 Battleray, say).
    Avoid,
}

/// Where an NPC flagged Drag to spot is led: the company's base, the
/// nearest usable portal, or the nearer of the two.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DragSpot {
    Base,
    Portal,
    #[default]
    Safety,
}

/// RSB-75: the rapid salvo laser on NPCs flagged for it, while there's enough.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RsbSettings {
    pub enabled: bool,
    pub ammo: String,
    pub min_count: u32,
}

impl Default for RsbSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            ammo: "ammunition_laser_rsb-75".into(),
            min_count: 50,
        }
    }
}

/// SAB-50: drain the NPC's shield into ours while ours is low.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SabSettings {
    pub enabled: bool,
    /// Our shield at or below this percent…
    pub hero_shield_at_most_percent: u32,
    /// …and the NPC's above these points (0: any) and percent (0: any).
    pub npc_shield_points: u32,
    pub npc_shield_percent: u32,
    /// "Only while": an extra gate.
    pub condition: Condition,
}

impl Default for SabSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            hero_shield_at_most_percent: 33,
            npc_shield_points: 0,
            npc_shield_percent: 25,
            condition: Condition::default(),
        }
    }
}
