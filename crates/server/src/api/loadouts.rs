//! Auto Loadout's template library, shared by every account, and what a template would fit.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A loadout template: configs 1 and 2, each rows filled in their order, the first
/// served first. Templates are the fleet's, shared by every account.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Eq, Default, Hash)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LoadoutTemplate {
    pub name: String,
    /// The ship's loot id it's for (`ship_leonov`); None: any hull.
    pub hull: Option<String>,
    /// What its items are ranked for (which rolls count, a laser's damage); None: the running
    /// module's, else open maps.
    pub context: Option<LoadoutContext>,
    pub configs: [Vec<LoadoutRow>; 2],
}

/// What a loadout is for: NPC damage rolls count everywhere but in
/// PvP, PvP and faction damage only there; a laser deals what it does there (Prometheus against
/// Blacklight aliens, Asmodeus's fervor where kills keep coming).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LoadoutContext {
    NpcOpen,
    NpcBlacklight,
    Gate,
    Boss,
    Pvp,
    Mimesis,
}

/// A row of a template: which slots, what it asks for, how many.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoadoutRow {
    pub place: LoadoutPlace,
    /// The slot row (its `slotSet` token): `lasers`, `generators`…; the drones' is `default`.
    pub row: String,
    pub asks: LoadoutAsk,
    pub count: LoadoutCount,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LoadoutPlace {
    Ship,
    /// Every drone's slots, as one pool.
    Drones,
    Pet,
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "type")]
#[ts(export)]
pub enum LoadoutAsk {
    /// The owned items best at this, by their base stat and upgrade level.
    Best { stat: LoadoutStat },
    /// These items, in this order of preference.
    Items { items: Vec<LoadoutItem> },
    /// Ship upgrade modules, one per colour (the server's rule), by module families in
    /// this order (`DMG(npc)`, `HP(speed)`, `ANY(honour)`…: each its colour and the rolls it ranks
    /// on), each the best owned by its rolls; `secondary`: a preset of the other rolls
    /// valued on every module (`pve`, `honour`…), None: each family on its own roll.
    Modules {
        families: Vec<String>,
        secondary: Option<String>,
    },
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LoadoutStat {
    Damage,
    Shield,
    Speed,
    /// The rocket launcher, by this ladder: Neptune, Hydra, HST-2, HST-1, then any other.
    Launcher,
}

/// An item asked for by loot id: so many, or None: as many as there's room for. On the ship's
/// extras row (CPUs, one of each) `equipment_extra_cpu_sle-*` is the best slot CPU owned.
#[derive(Serialize, Deserialize, TS, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoadoutItem {
    pub loot: String,
    pub count: Option<u32>,
    /// Only if the config's plan holds this row (`cannons`…) filled.
    #[serde(default)]
    pub needs_row: Option<String>,
    /// Not if the row holds all of these already.
    #[serde(default)]
    pub skip_with: Vec<String>,
    /// The rolls wanted: the copies carrying the most of them first, then by each
    /// one's value in this order; `A|B`: either. With these, `loot` may end in `*` (any).
    #[serde(default)]
    pub rolls: Vec<String>,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "type")]
#[ts(export)]
pub enum LoadoutCount {
    /// Every slot the rows before it left.
    Fill {},
    /// So many, fewer if fewer are left.
    Exactly { n: u32 },
}

/// What a template would put on an account's ship now: its hull, and per config each row's
/// items (by loot id, how many) and how many it's short of.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct LoadoutPreview {
    pub ship: String,
    pub rows: [Vec<LoadoutRowPreview>; 2],
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct LoadoutRowPreview {
    pub items: Vec<LoadoutPick>,
    pub short: u32,
}

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct LoadoutPick {
    pub loot: String,
    pub n: u32,
    /// The copies' rolls (`DMG_NPC 13, HONOUR 9`); empty: none known.
    pub rolls: String,
}

/// What a template can name: the hulls known (by loot id), the items in the catalogue, what
/// "the best" can be per row, and the CPUs for the extras row (the `all` preset).
/// `stock`: the recommended templates, read-only, picked by name as the library's.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct LoadoutCatalogue {
    pub hulls: Vec<String>,
    pub items: Vec<String>,
    pub best: Vec<LoadoutBest>,
    pub cpus: Vec<LoadoutItem>,
    pub stock: Vec<LoadoutTemplate>,
    /// The module families (`DMG(npc)`…) and presets of the rolls valued beside them.
    pub families: Vec<String>,
    pub secondaries: Vec<String>,
}

/// The stats "the best" can rank a row by.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct LoadoutBest {
    pub place: LoadoutPlace,
    pub row: String,
    pub stats: Vec<LoadoutStat>,
}
