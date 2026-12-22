//! Auto Loadout. A template's rows are filled in order (see [`fill_order`]): named items, or the
//! owned ones best at damage, shield or speed (`equipment_stats.json`, with each copy's upgrade
//! level), or ship modules one per family, as many as the hull's slots take
//! (`hangar_slots.json`; the P.E.T.'s as it says). When the profile's template isn't
//! what the flown ship wears, the ship goes to a hangar facility (its home station) and, docked:
//! 1. FETCH: the hangar's items and the ship's fit asked for;
//! 2. LOAD, SNAPSHOT: with something to change, the ship backed up as it is, and with "Back up
//!    the full server profile" its server profile loaded onto it and backed up too (unless
//!    empty), kept per account and hull;
//! 3. CLEAR: replacing more than so many items, both configs emptied first;
//! 4. APPLY: item moves between the inventory and the ship, its drones and P.E.T., the config
//!    not active first (all removals, then all additions), then the active one row by row, a
//!    row's items in one move (a drone's removals one by one; a P.E.T. or drone list not taken
//!    whole goes one item a move on its row); each move checked on the fit the server sends
//!    back; one refused three times is left out (the rest fitted on), three silences and the
//!    run's given up;
//! 5. SAVE: with "Save the template to the server profile", the fit saved as the ship's server
//!    profile, unless the ship doesn't wear the plan, a config is hollow or sparse;
//! 6. a failure after the clear (or the load) loads the server's saved profile back, unless it
//!    was empty; a ship left without a laser is held still until the next try.
//!
//! The template is the profile's binding (per module another), its items ranked for the
//! binding's context, else the template's, else the module's ("Module contexts"). Applied, new
//! items in the hangar that the template would take apply it again ("Re-apply when better gear
//! appears").
//!
//! The ship's extras row is additive: the CPUs fitted stay, the ones named are added, a slot CPU
//! first; only a lower slot CPU comes off, for a better one. The stock scenarios are read-only
//! templates (`Recommended · …`), as far as a template can say them.
//!
//! Items rank by [`equipment_rank`] in the template's context (else
//! the running module's): lasers by their damage a shot there, a set's on the ship by how many
//! the row holds (its lasers held for the ship, not the drones, where the set adds); modules by
//! their rolls, as the stock templates' families say; items asked for with rolls (the quantum
//! fluid core) the copies carrying most of them. The QFC row is planned and shown, never sent
//! (its slot token has never been seen on the wire).
//!
//! With "Take items from other ships", items another ship of the account wears count as owned
//! (after this ship's own); a run whose plan takes some first frees them: each other ship of the
//! roster's fit read until the hangars holding them are found, each such ship backed up and the
//! configs of it holding them cleared, then the roster and fit read again and planned on.
//!
//! Not done: the launcher rules of the objectives (the best launcher is its ladder), learned
//! slot counts, a fitted CPU taken off to make room for a slot CPU, a binding's hangar (Auto
//! Rotation switches ships), a run resumed on its earlier backup, backups listed among the
//! templates.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::api::{
    AutoLoadoutSettings, LoadoutAsk, LoadoutBest, LoadoutCatalogue, LoadoutContext, LoadoutCount,
    LoadoutItem, LoadoutPlace, LoadoutRow, LoadoutStat, LoadoutTemplate, ModuleKind, Profile,
    ZoneShape, fraction,
};
use crate::game::atlas::{Atlas, GG_MAPS};
use crate::game::behaviours::equipment_rank::{self, Module};
use crate::game::bot::Orders;
use crate::game::company::{company_map, home_map};
use crate::game::fmt::capital;
use crate::game::geometry::{Nearest, distance};
use crate::game::modules::gate::GateExit;
use crate::game::modules::palladium;
use crate::game::said::Said;
use crate::game::travel::Travel;
use crate::game::world::{Equipment, Fit, Ms, UNITY_ONLY, World, map_name, mins, secs};

/// Who asks a galaxy gate run to be left, for a loadout due.
const GATE_EXIT: &str = "loadout";
/// The roster and the fit asked for must come within this.
const FETCH_WAIT: Ms = 20_000;
/// A clear's answer.
const ACTION_WAIT: Ms = 30_000;
/// After a move, the fit asked for again with nothing pushed this long, then at these.
const REREQUEST: [Ms; 4] = [700, 5000, 10_000, 20_000];
/// No answer this long: a strike; three, and the run's over.
const SILENCE: Ms = 45_000;
const STRIKES: u32 = 3;
/// A push without a verdict yet: this long for it.
const VERDICT_GRACE: Ms = 2000;
/// Moves at least this far apart.
const MIN_PACE: Ms = 400;
/// Docked within this long, or the run waits for its retry (`REACH_HANGAR` budget).
const DOCK_BUDGET: Ms = 240_000;
/// A lost dock tries again after this.
const DOCK_LOST_RETRY: Ms = 60_000;

/// The ship rows in the order they're filled, then the P.E.T.'s.
const SHIP_ROWS: [&str; 10] = [
    "lasers",
    "generators",
    "ship_upgrades",
    "heavy_guns",
    "cannons",
    "cannon_shields",
    "extras",
    "drives",
    "lenses",
    QFC,
];
/// The quantum fluid core row: planned and shown, never sent (its slot token has never
/// been seen on the wire); one core of each type (ATK, DEF).
const QFC: &str = "QuantumFluidCore";
const PET_ROWS: [&str; 5] = ["lasers", "generators", "gears", "protocols", "heat"];
/// A drone's rows: its items, and its design (one).
const DRONE_ROWS: [&str; 2] = ["default", "design"];

/// The launcher ladder, the best first; any other launcher after these.
const LADDER: [&str; 4] = [
    "equipment_weapon_rocketlauncher_neptune",
    "equipment_weapon_rocketlauncher_hydra",
    "equipment_weapon_rocketlauncher_hst-2",
    "equipment_weapon_rocketlauncher_hst-1",
];
const LAUNCHER: &str = "equipment_weapon_rocketlauncher_";

/// The slot CPUs, the best first, and the extras slots each opens.
const SLOT_CPUS: [(&str, usize); 4] = [
    ("equipment_extra_cpu_sle-04", 10),
    ("equipment_extra_cpu_sle-03", 6),
    ("equipment_extra_cpu_sle-02", 4),
    ("equipment_extra_cpu_sle-01", 2),
];
/// Named on the extras row: the best slot CPU owned.
const SLOT_CPU_ANY: &str = "equipment_extra_cpu_sle-*";
/// Extras that come in tiers, the best first: an item named takes the best of its family owned,
/// when none of it is fitted.
const TIERS: [&[&str]; 2] = [
    &[
        "equipment_extra_repbot_rep-4",
        "equipment_extra_repbot_rep-3",
        "equipment_extra_repbot_rep-2",
        "equipment_extra_repbot_rep-1",
    ],
    &[
        "equipment_extra_cpu_ajp-01",
        "equipment_extra_cpu_jp-02",
        "equipment_extra_cpu_jp-01",
    ],
];

fn slot_cpu(loot: &str) -> Option<usize> {
    SLOT_CPUS.iter().find(|(l, _)| *l == loot).map(|(_, n)| *n)
}

/// The stock scenarios (`stock_loadouts.json`): rows as objectives, the presets
/// they name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StockDoc {
    common_ship_rows: Vec<StockRow>,
    common_pet_rows: Vec<StockRow>,
    generator_presets: BTreeMap<String, Objective>,
    drone_presets: BTreeMap<String, Vec<StockRow>>,
    extras_presets: BTreeMap<String, Vec<StockCpu>>,
    pet_gear_presets: BTreeMap<String, Vec<String>>,
    design_presets: BTreeMap<String, Vec<String>>,
    qfc_presets: BTreeMap<String, QfcPreset>,
    scenarios: Vec<Scenario>,
}

/// A QFC preset: any core, the ones carrying most of these rolls (`A|B`: either).
#[derive(Deserialize)]
struct QfcPreset {
    rolls: Vec<String>,
}

#[derive(Deserialize)]
struct StockRow {
    row: String,
    objective: Objective,
}

/// So many of the best at `kind` (all if no count), then the best at `then` to fill.
#[derive(Deserialize)]
struct Objective {
    kind: String,
    count: Option<u32>,
    then: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StockCpu {
    Loot(String),
    Item {
        #[serde(rename = "lootId")]
        loot: String,
        #[serde(rename = "needsRow")]
        needs_row: Option<String>,
        #[serde(rename = "skipWith", default)]
        skip_with: Vec<String>,
    },
}

#[derive(Deserialize)]
struct Scenario {
    name: String,
    id: String,
    /// The scenario's context (`NPC_OPEN`…).
    context: String,
    /// A child ("· speed") takes its parent's config 1.
    parent: Option<String>,
    config1: Option<StockConfig>,
    config2: StockConfig,
}

/// A config's presets, by name; its modules' families (`DMG(npc)`, `ANY(dmg)`…) and what they
/// value besides, its protocols, its QFC.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StockConfig {
    generators: String,
    drones: String,
    extras: String,
    modules: Vec<String>,
    module_secondary: Option<String>,
    qfc: Option<String>,
    designs: String,
    gears: String,
    protocols: Vec<StockProtocol>,
}

/// A protocol, as many as the row takes.
#[derive(Deserialize)]
struct StockProtocol {
    #[serde(rename = "lootId")]
    loot: String,
}

static STOCK_DOC: LazyLock<StockDoc> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/stock_loadouts.json"))
        .expect("the bundled stock loadouts")
});

/// The stock templates' names start with this.
pub const STOCK_PREFIX: &str = "Recommended · ";

/// The stock scenarios as templates (`Recommended · <scenario>`, any hull, the scenario's
/// context): ship lasers, cannons and drives the best damage, the generators, modules (their
/// families and secondary preset), drones, their designs, extras and QFC per the scenario's
/// presets, the best launcher; the P.E.T.'s lasers the best damage, its generators the best
/// shield, its gears and protocols as named. Left out, as a template can't say them: the
/// launcher rules per hull, and the cannon shields and lenses (nothing ranks there).
static STOCK: LazyLock<Vec<LoadoutTemplate>> = LazyLock::new(|| {
    let doc = &*STOCK_DOC;
    (doc.scenarios.iter())
        .map(|s| {
            let first = s.config1.as_ref().or_else(|| {
                let parent = s.parent.as_ref()?;
                doc.scenarios
                    .iter()
                    .find(|p| p.id == *parent)?
                    .config1
                    .as_ref()
            });
            let first = first.unwrap_or_else(|| panic!("stock scenario {}: no config 1", s.id));
            LoadoutTemplate {
                name: format!("{STOCK_PREFIX}{}", s.name),
                hull: None,
                context: Some(
                    equipment_rank::context_named(&s.context)
                        .unwrap_or_else(|| panic!("no loadout context {}", s.context)),
                ),
                configs: [stock_rows(first), stock_rows(&s.config2)],
            }
        })
        .collect()
});

pub fn stock() -> &'static [LoadoutTemplate] {
    &STOCK
}

fn stock_cpus(preset: &str) -> Vec<LoadoutItem> {
    let list = (STOCK_DOC.extras_presets.get(preset))
        .unwrap_or_else(|| panic!("no extras preset {preset}"));
    (list.iter())
        .map(|cpu| match cpu {
            StockCpu::Loot(loot) => LoadoutItem {
                loot: loot.clone(),
                ..Default::default()
            },
            StockCpu::Item {
                loot,
                needs_row,
                skip_with,
            } => LoadoutItem {
                loot: loot.clone(),
                needs_row: needs_row.clone(),
                skip_with: skip_with.clone(),
                ..Default::default()
            },
        })
        .collect()
}

/// A stock config's rows, in the ship's filling order, then the drones', then the P.E.T.'s.
fn stock_rows(config: &StockConfig) -> Vec<LoadoutRow> {
    let doc = &*STOCK_DOC;
    let mut rows = Vec::new();
    for token in SHIP_ROWS {
        let place = LoadoutPlace::Ship;
        match token {
            "generators" => {
                let o = (doc.generator_presets.get(&config.generators))
                    .unwrap_or_else(|| panic!("no generator preset {}", config.generators));
                rows.extend(objective_rows(place, token, o));
            }
            "heavy_guns" => rows.push(LoadoutRow {
                place,
                row: token.into(),
                asks: LoadoutAsk::Best {
                    stat: LoadoutStat::Launcher,
                },
                count: LoadoutCount::Fill {},
            }),
            "extras" => rows.push(LoadoutRow {
                place,
                row: token.into(),
                asks: LoadoutAsk::Items {
                    items: stock_cpus(&config.extras),
                },
                count: LoadoutCount::Fill {},
            }),
            "ship_upgrades" => rows.push(LoadoutRow {
                place,
                row: token.into(),
                asks: LoadoutAsk::Modules {
                    families: config.modules.clone(),
                    secondary: config.module_secondary.clone(),
                },
                count: LoadoutCount::Fill {},
            }),
            QFC => {
                if let Some(name) = &config.qfc {
                    let preset = (doc.qfc_presets.get(name))
                        .unwrap_or_else(|| panic!("no QFC preset {name}"));
                    rows.push(LoadoutRow {
                        place,
                        row: token.into(),
                        asks: LoadoutAsk::Items {
                            items: vec![LoadoutItem {
                                loot: "*".into(),
                                rolls: preset.rolls.clone(),
                                ..Default::default()
                            }],
                        },
                        count: LoadoutCount::Fill {},
                    });
                }
            }
            _ => {
                for r in doc.common_ship_rows.iter().filter(|r| r.row == token) {
                    rows.extend(objective_rows(place, token, &r.objective));
                }
            }
        }
    }
    let drones = (doc.drone_presets.get(&config.drones))
        .unwrap_or_else(|| panic!("no drone preset {}", config.drones));
    for r in drones {
        rows.extend(objective_rows(LoadoutPlace::Drones, &r.row, &r.objective));
    }
    let named = |place, row: &str, loots: &[String]| LoadoutRow {
        place,
        row: row.into(),
        asks: LoadoutAsk::Items {
            items: (loots.iter())
                .map(|loot| LoadoutItem {
                    loot: loot.clone(),
                    ..Default::default()
                })
                .collect(),
        },
        count: LoadoutCount::Fill {},
    };
    let preset = |presets: &'static BTreeMap<String, Vec<String>>, name: &str| {
        (presets.get(name)).unwrap_or_else(|| panic!("no preset {name}"))
    };
    rows.push(named(
        LoadoutPlace::Drones,
        "design",
        preset(&doc.design_presets, &config.designs),
    ));
    for r in &doc.common_pet_rows {
        rows.extend(objective_rows(LoadoutPlace::Pet, &r.row, &r.objective));
    }
    rows.push(named(
        LoadoutPlace::Pet,
        "gears",
        preset(&doc.pet_gear_presets, &config.gears),
    ));
    let protocols: Vec<String> = config.protocols.iter().map(|p| p.loot.clone()).collect();
    rows.push(named(LoadoutPlace::Pet, "protocols", &protocols));
    rows
}

/// What a template's items are ranked for: the binding's context, else the template's, else the
/// module's ("Module contexts"), else open maps.
pub fn context(
    template: &LoadoutTemplate,
    module: ModuleKind,
    s: &AutoLoadoutSettings,
) -> LoadoutContext {
    (s.context.or(template.context)).unwrap_or_else(|| {
        (s.module_contexts.iter())
            .find(|c| c.module == module)
            .map_or(LoadoutContext::NpcOpen, |c| c.context)
    })
}

/// An objective as rows: so many (else all) of the best at its kind, then the best at `then`;
/// a kind nothing ranks at in the row left out. Cannons (WEAPON) and drives (DRIVE) by damage.
fn objective_rows(place: LoadoutPlace, row: &str, o: &Objective) -> Vec<LoadoutRow> {
    let stat = |kind: &str| match kind {
        "DAMAGE" | "WEAPON" | "DRIVE" => Some(LoadoutStat::Damage),
        "SHIELD" => Some(LoadoutStat::Shield),
        "SPEED" => Some(LoadoutStat::Speed),
        _ => None,
    };
    let ranks = |stat: &LoadoutStat| ranks(*stat, place, row);
    let best = |stat, count| LoadoutRow {
        place,
        row: row.to_owned(),
        asks: LoadoutAsk::Best { stat },
        count,
    };
    let mut out = Vec::new();
    if let Some(s) = stat(&o.kind).filter(ranks) {
        let count = o
            .count
            .map_or(LoadoutCount::Fill {}, |n| LoadoutCount::Exactly { n });
        out.push(best(s, count));
    }
    if let Some(s) = o.then.as_deref().and_then(stat).filter(ranks) {
        out.push(best(s, LoadoutCount::Fill {}));
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum EquipOrder {
    /// `HangarListRequest`: the items and ships.
    List,
    /// `HangarShipEquipmentRequest`: a ship's fit.
    Fetch(i64),
    Move(Move),
    Clear {
        config: i32,
        ship: i64,
    },
    /// The ship's server-saved profile put back on.
    Load(i64),
    /// The ship's fit saved as its server profile (`HangarShipSaveConfigRequest`).
    Save(i64),
    /// `HangarShipActivateShipRequest`: fly this ship, docked (Auto Rotation's switch at a
    /// station).
    Activate(i64),
    /// `HangarShipRepairModuleRequest`: a destroyed station module in the hangar repaired, for
    /// credits (Base Builder's repairs).
    RepairModule(i64),
    /// `HangarShipAutoBuyCpuAmmoRequest`: the ammo an ammo- or rocket-buy CPU (its item id) buys
    /// by itself.
    CpuAmmo {
        item: i64,
        ammo: String,
    },
    /// `HangarShipSellDroneRequest`: a drone sold, by its id.
    SellDrone(i32),
}

/// Where to dock on this map: the station's equippable zone (its middle), else its hangar or
/// headquarters; and what it is.
pub fn dock_spot(
    world: &World,
    faction: i32,
    here: (i32, i32),
) -> Option<((i32, i32), &'static str)> {
    let zone = (world.zones.values())
        .filter(|z| z.kind == "equippable_zone" && z.active && !z.inverted)
        .filter_map(|z| match z.shape {
            ZoneShape::Circle { x, y, .. } => Some(((x, y), "equippable zone")),
            ZoneShape::Polygon { .. } => None,
        })
        .nearest(here, |a| a.0);
    zone.or_else(|| {
        (world.stations.values())
            .filter(|st| st.faction == faction || st.faction == 0)
            .filter(|st| st.kind.starts_with("hangar_") || st.hq())
            .min_by_key(|st| !st.kind.starts_with("hangar_"))
            .map(|st| ((st.x, st.y), "hangar"))
    })
}

/// The 5-2 pirate station has an equippable zone too.
const PIRATE_STATION: u32 = 92;

/// The map to dock on: the one it's on if it has a station to equip at (the company's x-1 or
/// x-8, the 5-2 pirate station), else the nearest of them by jumps, else the home map.
pub fn dock_map(world: &World, atlas: &Atlas, faction: i32) -> Option<u32> {
    let home = home_map(faction)?;
    let docks = [Some(home), company_map(8, faction), Some(PIRATE_STATION)];
    let docks = docks.into_iter().flatten();
    let Some(here) = world.map_id else {
        return Some(home);
    };
    (docks.filter_map(|m| Some((atlas.jumps_through(here, m, |_| true)?, m != home, m))))
        .min()
        .map_or(Some(home), |(_, _, m)| Some(m))
}

/// Off to the nearest station's equippable zone (see [`dock_map`]; travel takes the ship there
/// first, the company waited for): there, what it flies to.
pub fn head_to_dock(
    travel: &mut Travel,
    world: &World,
    profile: &Profile,
    atlas: &Atlas,
    faction: i32,
    now: Ms,
    orders: &mut Orders,
) -> Option<&'static str> {
    let dock = dock_map(world, atlas, faction)?;
    if !travel.tick_to(Some(dock), world, profile, atlas, now, orders) {
        return None;
    }
    let hero = world.hero.as_ref()?;
    let here = hero.motion.at(now);
    let (at, what) = dock_spot(world, faction, here)?;
    if distance(hero.motion.to, at) > 50.0 && distance(here, at) > 50.0 {
        orders.move_to = Some(at);
    }
    Some(what)
}

/// One move: items between the inventory and a row of a config (`HangarShipMoveItemsRequest`).
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub config: i32,
    pub hangar: i64,
    /// `ship`, `pet` or `drone`.
    pub on: &'static str,
    pub drone: i32,
    pub row: &'static str,
    /// Onto the row (from the inventory), or off it.
    pub equip: bool,
    pub items: Vec<i64>,
}

/// Where a row is: the ship, the P.E.T., or a drone (by id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum On {
    Ship,
    Drone(i32),
    Pet,
}

fn row_of<'a>(fit: &'a Fit, on: On, row: &str) -> &'a [i64] {
    let list = match on {
        On::Ship => fit.ship.get(row),
        On::Pet => fit.pet.get(row),
        On::Drone(id) => (fit.drones.iter())
            .find(|((d, r), _)| *d == id && *r == row)
            .map(|(_, list)| list),
    };
    list.map_or(&[], Vec::as_slice)
}

/// A row's slots in config `config` (0 or 1): the ship's by the hull (its extras as the config
/// says), a drone's by its type, the P.E.T.'s as it says; none when not known.
pub fn slots(world: &World, eq: &Equipment, config: usize, on: On, row: &str) -> Option<usize> {
    let fit = &eq.configs[config.min(1)];
    match on {
        On::Ship if row == "extras" => Some(eq.extras[config.min(1)]).filter(|n| *n > 0),
        On::Ship => hull_slots(eq, row),
        On::Drone(id) => Some(drone_slots(world, fit, id, row)),
        On::Pet => world.pet_slots.get(row).copied(),
    }
}

/// Whether a row takes an item of `loot`, by its kind: the ship's lasers a laser, the P.E.T.'s
/// gears a gear, a drone's design a design. The P.E.T.'s heat row takes nothing known.
pub fn takes(on: On, row: &str, loot: &str) -> bool {
    let prefixes: &[&str] = match (on, row) {
        (On::Ship | On::Pet, "lasers") => &["equipment_weapon_laser_"],
        (On::Ship | On::Pet, "generators") => &["equipment_generator_"],
        (On::Ship, "heavy_guns") => &[LAUNCHER],
        (On::Ship, "cannons") => &["equipment_weapon_cannon_"],
        (On::Ship, "cannon_shields") => &["equipment_cannon_shield_"],
        (On::Ship, "extras") => &["equipment_extra_"],
        (On::Ship, "ship_upgrades") => &["equipment_shipupgrade_"],
        (On::Ship, "drives") => &["equipment_weapon_drive_"],
        (On::Ship, "lenses") => &["equipment_lens_"],
        (On::Ship, QFC) => &["equipment_core_"],
        (On::Pet, "gears") => &["equipment_petgear_"],
        (On::Pet, "protocols") => &["equipment_aiprotocol_"],
        (On::Drone(_), "default") => &["equipment_weapon_laser_", "equipment_generator_"],
        (On::Drone(_), "design") => &["drone_designs_"],
        _ => &[],
    };
    prefixes.iter().any(|p| loot.starts_with(p))
        && STATS
            .get(loot)
            .is_none_or(|s| s.on.is_empty() || s.on.iter().any(|o| *o == on.word()))
}

impl On {
    /// The move's endpoint: `ship`, `pet` or `drone`.
    pub fn word(self) -> &'static str {
        match self {
            On::Ship => "ship",
            On::Pet => "pet",
            On::Drone(_) => "drone",
        }
    }
}

/// The move of `items` onto (`equip`) or off a row of config `config` (0 or 1), as a run sends it.
pub fn move_order(
    eq: &Equipment,
    config: usize,
    on: On,
    row: &'static str,
    equip: bool,
    items: Vec<i64>,
) -> EquipOrder {
    EquipOrder::Move(Move {
        config: config as i32 + 1,
        hangar: eq.hangar,
        on: on.word(),
        drone: match on {
            On::Drone(id) => id,
            _ => 0,
        },
        row,
        equip,
        items,
    })
}

/// An item's base stat, for ranking (`equipment_stats.json`).
#[derive(Deserialize, Default)]
#[serde(default)]
struct Stat {
    stat: Option<LoadoutStat>,
    /// The row it goes in.
    row: String,
    base: f64,
    /// Percent of the base per upgrade level.
    bonus: f64,
    /// `ship`, `drone`, `pet`: where it can go.
    on: Vec<String>,
}

#[derive(Deserialize)]
struct StatsDoc {
    items: BTreeMap<String, Stat>,
}

static STATS: LazyLock<BTreeMap<String, Stat>> = LazyLock::new(|| {
    let doc: StatsDoc = serde_json::from_str(include_str!("../data/equipment_stats.json"))
        .expect("the bundled equipment stats");
    doc.items
});

/// Slots per hull and row, and per drone type (`hangar_slots.json`).
#[derive(Deserialize)]
struct Slots {
    ships: BTreeMap<String, BTreeMap<String, usize>>,
    drones: BTreeMap<String, usize>,
}

static SLOTS: LazyLock<Slots> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/hangar_slots.json"))
        .expect("the bundled hangar slots")
});

/// The hulls and items a template can name, what "the best" ranks per row, and the CPUs.
pub fn catalogue() -> LoadoutCatalogue {
    let rows = (SHIP_ROWS.iter().map(|r| (LoadoutPlace::Ship, *r)))
        .chain(DRONE_ROWS.iter().map(|r| (LoadoutPlace::Drones, *r)))
        .chain(PET_ROWS.iter().map(|r| (LoadoutPlace::Pet, *r)));
    let best = rows
        .map(|(place, row)| LoadoutBest {
            place,
            row: row.to_owned(),
            stats: [
                LoadoutStat::Damage,
                LoadoutStat::Shield,
                LoadoutStat::Speed,
                LoadoutStat::Launcher,
            ]
            .into_iter()
            .filter(|stat| ranks(*stat, place, row))
            .collect(),
        })
        .collect();
    LoadoutCatalogue {
        hulls: SLOTS.ships.keys().cloned().collect(),
        items: STATS.keys().cloned().collect(),
        best,
        // The stock extras preset `all`.
        cpus: stock_cpus("all"),
        stock: stock().to_vec(),
        families: equipment_rank::families(),
        secondaries: equipment_rank::secondaries(),
    }
}

/// Anything known ranks at `stat` in `row` of `place`.
fn ranks(stat: LoadoutStat, place: LoadoutPlace, row: &str) -> bool {
    (STATS.keys()).any(|l| score(l, 0, stat, place, row, LoadoutContext::NpcOpen).is_some())
}

/// `loot` is a set's laser whose bonus counts in `ctx`.
fn set_adds(loot: &str, ctx: LoadoutContext) -> bool {
    STATS
        .get(loot)
        .is_some_and(|s| equipment_rank::set_counts(loot, s.base, ctx))
}

/// How good a copy of `loot` at `level` is at `stat` in `row` of `place` in `ctx`; None: not
/// that kind. Launchers by the ladder; lasers by their damage a shot there (a set's bonus not
/// counted: see [`laser_row`]).
fn score(
    loot: &str,
    level: i32,
    stat: LoadoutStat,
    place: LoadoutPlace,
    row: &str,
    ctx: LoadoutContext,
) -> Option<f64> {
    if stat == LoadoutStat::Launcher {
        let rung = LADDER
            .iter()
            .position(|l| *l == loot)
            .unwrap_or(LADDER.len());
        return (place == LoadoutPlace::Ship && row == "heavy_guns" && loot.starts_with(LAUNCHER))
            .then(|| (LADDER.len() - rung) as f64);
    }
    let s = STATS.get(loot).filter(|s| s.stat == Some(stat))?;
    let (on, fits) = match place {
        LoadoutPlace::Ship => ("ship", s.row == row),
        LoadoutPlace::Pet => ("pet", s.row == row),
        LoadoutPlace::Drones => (
            "drone",
            row == "default" && (s.row == "lasers" || s.row == "generators"),
        ),
    };
    let base = if s.row == "lasers" {
        equipment_rank::per_shot(loot, s.base, ctx, place == LoadoutPlace::Ship, 0)
    } else {
        s.base
    };
    (fits && s.on.iter().any(|o| o == on)).then(|| base * level_factor(s, level))
}

/// What an upgrade level adds: so many percent a level.
fn level_factor(s: &Stat, level: i32) -> f64 {
    1.0 + s.bonus * f64::from(level.max(0)) / 100.0
}

/// The ship's best laser row of `n` among `candidates` (id, loot, level), the best first:
/// every laser on its own damage here, or all copies of a set (up to
/// `n`) with the bonus so many give and the best of the rest; the row dealing the most.
fn laser_row(candidates: &[(i64, &str, i32)], n: usize, ctx: LoadoutContext) -> Vec<i64> {
    let stat = |loot: &str| STATS.get(loot).filter(|s| s.row == "lasers");
    let plain = |(_, loot, level): &(i64, &str, i32)| {
        stat(loot).map_or(0.0, |s| {
            equipment_rank::per_shot(loot, s.base, ctx, true, 0) * level_factor(s, *level)
        })
    };
    let ranked = |list: &mut Vec<(f64, i64)>| list.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut options: Vec<Vec<(f64, i64)>> = Vec::new();
    let mut alone: Vec<(f64, i64)> = candidates.iter().map(|c| (plain(c), c.0)).collect();
    ranked(&mut alone);
    alone.truncate(n);
    options.push(alone);
    let sets: BTreeSet<&str> = (candidates.iter())
        .filter(|(_, l, _)| stat(l).is_some() && set_adds(l, ctx))
        .map(|(_, l, _)| *l)
        .collect();
    for set in sets {
        let Some(s) = stat(set) else { continue };
        let mut copies: Vec<&(i64, &str, i32)> = candidates.iter().filter(|c| c.1 == set).collect();
        copies.sort_by_key(|c| std::cmp::Reverse(c.2));
        copies.truncate(n);
        let shot = equipment_rank::per_shot(set, s.base, ctx, true, copies.len() as u32);
        let mut row: Vec<(f64, i64)> = (copies.iter())
            .map(|(id, _, level)| (shot * level_factor(s, *level), *id))
            .collect();
        let mut rest: Vec<(f64, i64)> = (candidates.iter())
            .filter(|c| c.1 != set)
            .map(|c| (plain(c), c.0))
            .collect();
        ranked(&mut rest);
        row.extend(rest.into_iter().take(n - row.len()));
        ranked(&mut row);
        options.push(row);
    }
    let total = |row: &[(f64, i64)]| row.iter().map(|(v, _)| v).sum::<f64>();
    // The first of the best: on a tie, no set held.
    let mut best = &options[0];
    for o in &options[1..] {
        if total(o) > total(best) {
            best = o;
        }
    }
    best.iter().map(|(_, id)| *id).collect()
}

/// A template row's slot row token, if it's one there is for its place.
fn token(row: &LoadoutRow) -> Option<&'static str> {
    match row.place {
        LoadoutPlace::Ship => SHIP_ROWS.iter().find(|r| **r == row.row).copied(),
        LoadoutPlace::Pet => PET_ROWS.iter().find(|r| **r == row.row).copied(),
        LoadoutPlace::Drones => DRONE_ROWS.iter().find(|r| **r == row.row).copied(),
    }
}

fn place_name(place: LoadoutPlace) -> &'static str {
    match place {
        LoadoutPlace::Ship => "ship",
        LoadoutPlace::Drones => "drones",
        LoadoutPlace::Pet => "P.E.T.",
    }
}

/// A plan and fit read judged by [`AutoLoadout::worn`]: the plan's key, the fit's and the roster's
/// read times.
type Read = (u64, Ms, Option<Ms>);

/// A drone's slots in a row: its type's, else what it holds now; one design each.
fn drone_slots(world: &World, fit: &Fit, drone: i32, row: &str) -> usize {
    if row == "design" {
        return 1;
    }
    (world.drone_kinds.get(&drone))
        .and_then(|kind| SLOTS.drones.get(kind).copied())
        .unwrap_or_else(|| row_of(fit, On::Drone(drone), row).len())
}

/// The fit wanted: per config, place and row, the item ids; what's short.
type Want = BTreeMap<(usize, On, &'static str), Vec<i64>>;

/// What a run applies: the template, whether the profile's binding swaps its configs, and the
/// context its items rank for.
#[derive(Clone, Copy)]
struct Plan<'a> {
    template: &'a LoadoutTemplate,
    swap: bool,
    ctx: LoadoutContext,
    /// Items other ships wear count as owned.
    others: bool,
}

impl Plan<'_> {
    /// The fitted config template config `k` goes in: the swap puts it in `1 - k`.
    fn config(&self, k: usize) -> usize {
        if self.swap { 1 - k } else { k }
    }

    /// What makes a template another to apply: its hull, rows and context (a rename doesn't).
    fn key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.template.hull.hash(&mut h);
        self.template.configs.hash(&mut h);
        self.swap.hash(&mut h);
        self.ctx.hash(&mut h);
        self.others.hash(&mut h);
        h.finish()
    }

    /// Whether it picks items by their rolls (modules, or items named with rolls).
    fn by_rolls(&self) -> bool {
        (self.template.configs.iter().flatten()).any(|row| match &row.asks {
            LoadoutAsk::Modules { .. } => true,
            LoadoutAsk::Items { items } => items.iter().any(|i| !i.rolls.is_empty()),
            LoadoutAsk::Best { .. } => false,
        })
    }

    /// Whether the items read know every item `eq` wears (their rolls too, for a plan going by
    /// them). Right after a connection they can lack some, and a plan made on them takes a fit
    /// worn as it should be for another: no verdict on it then.
    fn known(&self, world: &World, eq: &Equipment) -> bool {
        let rolls = self.by_rolls();
        (eq.configs.iter().flat_map(fitted)).all(|id| {
            world.inventory.contains_key(&id) && (!rolls || world.rolls.contains_key(&id))
        })
    }
}

/// Each template row's picks (by the template's configs and row order): the item ids, and how
/// many it's short of (missing or empty slots).
type RowPicks = [Vec<(Vec<i64>, usize)>; 2];

/// The copies of `loot` (None: any) that can go in a row now holding `current`, the preferred
/// first: in the row, then free, then worn elsewhere on this ship, then (with `others`) worn by
/// another ship.
fn owned(
    world: &World,
    eq: &Equipment,
    others: bool,
    used: &BTreeSet<i64>,
    current: &[i64],
    loot: Option<&str>,
) -> Vec<(i64, i32)> {
    let mut list: Vec<(u8, i64, i32)> = (world.inventory.iter())
        .filter(|(id, i)| {
            !used.contains(*id)
                && (others || i.hangar == 0 || i.hangar == eq.hangar)
                && loot.is_none_or(|l| i.loot == l)
        })
        .map(|(id, i)| {
            let rank = if current.contains(id) {
                0
            } else if i.hangar == 0 {
                1
            } else if i.hangar == eq.hangar {
                2
            } else {
                3
            };
            (rank, *id, i.level)
        })
        .collect();
    list.sort();
    list.into_iter().map(|(_, id, level)| (id, level)).collect()
}

/// Whether `loot` is one a row's `pattern` names: itself, a prefix ending in `*`, or `*`: any
/// of the row's (on the QFC row a core).
fn matches(pattern: &str, loot: &str, row: &str) -> bool {
    match pattern.strip_suffix('*') {
        None => pattern == loot,
        Some("") if row == QFC => loot.starts_with("equipment_core_"),
        Some("") => STATS.get(loot).is_some_and(|s| s.row == row),
        Some(prefix) => loot.starts_with(prefix),
    }
}

/// A core's type (one per type): ATK (`ax`) or DEF (`df`).
fn core_type(loot: &str) -> &str {
    loot.trim_start_matches("equipment_core_")
        .split('-')
        .next()
        .unwrap_or(loot)
}

/// A row that only adds: the ship's extras.
fn additive(row: &LoadoutRow) -> bool {
    row.place == LoadoutPlace::Ship && row.row == "extras"
}

/// The order a config's rows are filled in: the named items first,
/// the ship's, the drones', the P.E.T.'s; then the best, the drones' first (a laser does the most
/// there), the ship's, the P.E.T.'s lasers and heat before its other rows; the additive rows
/// last, as what they ask for can hang on the plan's other rows. Else the template's order.
fn fill_order(rows: &[LoadoutRow]) -> Vec<usize> {
    let key = |row: &LoadoutRow| -> (u8, u8, u8) {
        if additive(row) {
            return (2, 0, 0);
        }
        let place = |order: [LoadoutPlace; 3]| order.iter().position(|p| *p == row.place);
        let place = |order| place(order).unwrap_or(0) as u8;
        use LoadoutPlace::*;
        match row.asks {
            LoadoutAsk::Items { .. } => (0, place([Ship, Drones, Pet]), 0),
            LoadoutAsk::Best { .. } | LoadoutAsk::Modules { .. } => {
                let pet = match row.row.as_str() {
                    "lasers" => 0,
                    "heat" => 1,
                    _ => 2,
                };
                (
                    1,
                    place([Drones, Ship, Pet]),
                    if row.place == Pet { pet } else { 0 },
                )
            }
        }
    };
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|i| key(&rows[*i]));
    order
}

/// A ship row's slots, by the hull.
fn hull_slots(eq: &Equipment, token: &str) -> Option<usize> {
    (SLOTS.ships.get(&eq.loot))
        .and_then(|r| r.get(token))
        .copied()
}

/// The ship's laser slots, by the hull (else what the row holds now).
fn ship_slots(eq: &Equipment, fit: &Fit, token: &str) -> Option<usize> {
    hull_slots(eq, token)
        .or_else(|| (token == "lasers").then(|| row_of(fit, On::Ship, token).len()))
}

/// The lasers of a set held for the ship: with a ship's lasers row asking
/// for the best damage, the copies of a set its best row takes, where the set adds here; the
/// drones and the P.E.T. ranking the best don't take them.
fn held_for_ship(
    rows: &[LoadoutRow],
    ctx: LoadoutContext,
    others: bool,
    world: &World,
    eq: &Equipment,
    fit: &Fit,
) -> BTreeSet<i64> {
    let asks = rows.iter().find(|r| {
        r.place == LoadoutPlace::Ship
            && r.row == "lasers"
            && r.asks
                == (LoadoutAsk::Best {
                    stat: LoadoutStat::Damage,
                })
    });
    let Some(row) = asks else {
        return BTreeSet::new();
    };
    let slots = ship_slots(eq, fit, "lasers").unwrap_or(0);
    let n = match row.count {
        LoadoutCount::Fill {} => slots,
        LoadoutCount::Exactly { n } => (n as usize).min(slots),
    };
    let none = BTreeSet::new();
    let fill = Fill {
        world,
        eq,
        ctx,
        others,
        used: &none,
        current: row_of(fit, On::Ship, "lasers"),
        row,
        token: "lasers",
    };
    let set = |id: &i64| (world.inventory.get(id)).is_some_and(|i| set_adds(&i.loot, ctx));
    (fill.best(LoadoutStat::Damage, &none, n).into_iter())
        .filter(set)
        .collect()
}

/// An item's rolls as the preview says them: `DMG_NPC 13, HONOUR 9`.
fn rolls_text(world: &World, id: i64) -> String {
    (world.rolls.get(&id).into_iter().flatten())
        .map(|(code, v)| format!("{code} {v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A row's items now: the ship's or the P.E.T.'s, the drones' all together in their order.
fn row_now(world: &World, fit: &Fit, place: LoadoutPlace, token: &str) -> Vec<i64> {
    match place {
        LoadoutPlace::Ship => row_of(fit, On::Ship, token).to_vec(),
        LoadoutPlace::Pet => row_of(fit, On::Pet, token).to_vec(),
        LoadoutPlace::Drones => (world.drones.iter())
            .flat_map(|d| row_of(fit, On::Drone(*d), token).iter().copied())
            .collect(),
    }
}

/// A row's slots: the hull's, the drones' together, the P.E.T.'s; none when not known.
fn row_slots(
    world: &World,
    eq: &Equipment,
    fit: &Fit,
    place: LoadoutPlace,
    token: &str,
) -> Option<usize> {
    match place {
        LoadoutPlace::Ship => hull_slots(eq, token),
        LoadoutPlace::Drones => Some(
            (world.drones.iter())
                .map(|d| drone_slots(world, fit, *d, token))
                .sum(),
        ),
        LoadoutPlace::Pet => world.pet_slots.get(token).copied(),
    }
}

/// A row being filled: the items it may take from (not `used` by the rows before it) and what it
/// holds now.
struct Fill<'a> {
    world: &'a World,
    eq: &'a Equipment,
    ctx: LoadoutContext,
    others: bool,
    used: &'a BTreeSet<i64>,
    current: &'a [i64],
    row: &'a LoadoutRow,
    token: &'static str,
}

impl Fill<'_> {
    /// [`owned`] for this row.
    fn owned(&self, loot: Option<&str>) -> Vec<(i64, i32)> {
        owned(
            self.world,
            self.eq,
            self.others,
            self.used,
            self.current,
            loot,
        )
    }

    fn loot(&self, id: &i64) -> Option<&str> {
        self.world.inventory.get(id).map(|i| i.loot.as_str())
    }

    /// The `n` owned best at `stat` here, the ship's laser row by [`laser_row`]; the drones and
    /// the P.E.T. leave a set's lasers `held` for the ship.
    fn best(&self, stat: LoadoutStat, held: &BTreeSet<i64>, n: usize) -> Vec<i64> {
        let (row, token, ctx) = (self.row, self.token, self.ctx);
        let candidates: Vec<(i64, &str, i32)> = (self.owned(None).into_iter())
            .filter(|(id, _)| row.place == LoadoutPlace::Ship || !held.contains(id))
            .filter_map(|(id, level)| {
                let loot = self.loot(&id)?;
                score(loot, level, stat, row.place, token, ctx)?;
                Some((id, loot, level))
            })
            .collect();
        if row.place == LoadoutPlace::Ship && token == "lasers" && stat == LoadoutStat::Damage {
            return laser_row(&candidates, n, ctx);
        }
        let mut ranked: Vec<(f64, i64)> = (candidates.iter())
            .filter_map(|(id, loot, level)| {
                Some((score(loot, *level, stat, row.place, token, ctx)?, *id))
            })
            .collect();
        // Stable: equal ones stay in the preferred order.
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked.into_iter().take(n).map(|(_, id)| id).collect()
    }

    /// `n` modules, one per colour (`filled`: the row's other rows' too), by the families.
    fn modules(
        &self,
        families: &[String],
        secondary: Option<&str>,
        filled: &[i64],
        n: usize,
    ) -> Vec<i64> {
        let colour = |id: &i64| self.loot(id).and_then(equipment_rank::colour);
        let taken: Vec<&'static str> = filled.iter().filter_map(colour).collect();
        let modules: Vec<Module> = (self.owned(None).into_iter())
            .filter_map(|(id, _)| {
                Some(Module {
                    id,
                    colour: colour(&id)?,
                    rolls: self.world.rolls.get(&id).map(Vec::as_slice),
                })
            })
            .collect();
        equipment_rank::pick(
            &modules,
            families,
            secondary,
            self.ctx,
            &self.eq.loot,
            n,
            &taken,
        )
    }

    /// The named items in their order, up to `n`: the ids, how many named with a count aren't
    /// owned (each said in `short`), and `n` (the drones' design left as it is: what it holds).
    fn items(
        &self,
        items: &[LoadoutItem],
        mut n: usize,
        config: usize,
        short: &mut Vec<String>,
    ) -> (Vec<i64>, usize, usize) {
        let (row, token, ctx, world) = (self.row, self.token, self.ctx, self.world);
        let rolls_of = |id: &i64| world.rolls.get(id).map(Vec::as_slice);
        let mut ids = Vec::new();
        let mut missing = 0;
        // The drones' design: the first owned for every drone, else the ones owned,
        // the most copies first; none owned, left as it is.
        let mut items: Vec<&LoadoutItem> = items.iter().collect();
        if row.place == LoadoutPlace::Drones && token == "design" {
            let copies = |loot: &str| self.owned(Some(loot)).len();
            match items.iter().find(|i| copies(&i.loot) >= n) {
                Some(all) => items = vec![*all],
                None => items.sort_by_key(|i| std::cmp::Reverse(copies(&i.loot))),
            }
            if items.iter().all(|i| copies(&i.loot) == 0) {
                ids.extend(self.current.iter().filter(|id| !self.used.contains(id)));
                n = ids.len();
                items.clear();
            }
        }
        // The P.E.T.'s gears: one of each (its Gear Manager picks among them).
        let one_each = row.place == LoadoutPlace::Pet && token == "gears";
        // One core of each type.
        let kind = |id: &i64| self.loot(id).map(core_type);
        for LoadoutItem {
            loot, count, rolls, ..
        } in items
        {
            let left = n.saturating_sub(ids.len());
            if left == 0 {
                break;
            }
            let asked = count
                .map_or(if one_each { 1 } else { left }, |c| c as usize)
                .min(left);
            let named = (!loot.contains('*')).then_some(loot.as_str());
            let mut copies: Vec<i64> = (self.owned(named).into_iter())
                .map(|(id, _)| id)
                .filter(|id| {
                    !ids.contains(id) && self.loot(id).is_some_and(|l| matches(loot, l, token))
                })
                .collect();
            if !rolls.is_empty() {
                // The copies carrying the most of the rolls, then by each's value in order;
                // stable.
                let key = |id: &i64| {
                    let values: Vec<i32> = (rolls.iter())
                        .map(|r| equipment_rank::wanted(rolls_of(id), r, ctx))
                        .collect();
                    (values.iter().filter(|v| **v > 0).count(), values)
                };
                copies.sort_by_key(|id| std::cmp::Reverse(key(id)));
            }
            let mut got: Vec<i64> = Vec::new();
            for id in copies {
                if got.len() >= asked {
                    break;
                }
                if token == QFC && (ids.iter().chain(&got)).any(|other| kind(other) == kind(&id)) {
                    continue;
                }
                got.push(id);
            }
            if count.is_some() && got.len() < asked {
                missing += asked - got.len();
                short.push(format!(
                    "{}× {loot} ({} {token}, config {})",
                    asked - got.len(),
                    place_name(row.place),
                    config + 1
                ));
            }
            ids.extend(got);
        }
        (ids, missing, n)
    }
}

impl Plan<'_> {
    /// The template made item ids of the hangar's items, its rows in their order: each as many
    /// as its count, the hull's slots (else the row's now) and the rows before it leave. Copies
    /// already in the row first, then free ones, then ones this ship wears elsewhere; an item
    /// goes in one row a config. The drones' rows share their slots, each item kept on the drone
    /// that has it.
    fn resolve(&self, world: &World, eq: &Equipment) -> (Want, Vec<String>) {
        let (want, short, _) = self.rows(world, eq);
        (want, short)
    }

    /// [`Plan::resolve`], with what each row got, its rows in [`fill_order`].
    fn rows(&self, world: &World, eq: &Equipment) -> (Want, Vec<String>, RowPicks) {
        let ctx = self.ctx;
        let mut want = Want::new();
        let mut short = Vec::new();
        let mut picks: RowPicks = [Vec::new(), Vec::new()];
        for (k, rows) in self.template.configs.iter().enumerate() {
            let config = self.config(k);
            let fit = &eq.configs[config];
            let mut used = BTreeSet::new();
            let mut filled: BTreeMap<(LoadoutPlace, &'static str), Vec<i64>> = BTreeMap::new();
            let held = held_for_ship(rows, ctx, self.others, world, eq, fit);
            picks[k] = vec![(Vec::new(), 0); rows.len()];
            for i in fill_order(rows) {
                let row = &rows[i];
                let Some(token) = token(row) else {
                    short.push(format!(
                        "no {} row {} (config {})",
                        place_name(row.place),
                        row.row,
                        config + 1
                    ));
                    continue;
                };
                let current = row_now(world, fit, row.place, token);
                let here = filled
                    .get(&(row.place, token))
                    .map_or(&[][..], Vec::as_slice);
                let (ids, missing, empty) = if additive(row) {
                    // The plan holds a row: the template's, else the fit's (left as it is).
                    let holds = |r: &str| match filled
                        .iter()
                        .find(|((p, t), _)| *p == LoadoutPlace::Ship && *t == r)
                    {
                        Some((_, ids)) => !ids.is_empty(),
                        None => !row_of(fit, On::Ship, r).is_empty(),
                    };
                    let width = (eq.extras[config] > 0).then_some(eq.extras[config]);
                    extras(row, width, &current, holds, world, eq, self.others, &used)
                } else {
                    let slots = row_slots(world, eq, fit, row.place, token);
                    let room = slots.unwrap_or(current.len()).saturating_sub(here.len());
                    let n = match row.count {
                        LoadoutCount::Fill {} => room,
                        // Slots unknown: as many as asked (the server cuts what doesn't fit).
                        LoadoutCount::Exactly { n } if slots.is_none() => n as usize,
                        LoadoutCount::Exactly { n } => (n as usize).min(room),
                    };
                    let fill = Fill {
                        world,
                        eq,
                        ctx,
                        others: self.others,
                        used: &used,
                        current: &current,
                        row,
                        token,
                    };
                    let (ids, missing, n) = match &row.asks {
                        LoadoutAsk::Best { stat } => (fill.best(*stat, &held, n), 0, n),
                        LoadoutAsk::Modules {
                            families,
                            secondary,
                        } => (fill.modules(families, secondary.as_deref(), here, n), 0, n),
                        LoadoutAsk::Items { items } => fill.items(items, n, config, &mut short),
                    };
                    let empty = n.saturating_sub(ids.len() + missing);
                    (ids, missing, empty)
                };
                if empty > 0 {
                    short.push(format!(
                        "{empty} empty ({} {token}, config {})",
                        place_name(row.place),
                        config + 1
                    ));
                }
                used.extend(ids.iter().copied());
                picks[k][i] = (ids.clone(), missing + empty);
                filled.entry((row.place, token)).or_default().extend(ids);
            }
            for ((place, token), ids) in filled {
                match place {
                    LoadoutPlace::Ship => {
                        want.insert((config, On::Ship, token), ids);
                    }
                    LoadoutPlace::Pet => {
                        want.insert((config, On::Pet, token), ids);
                    }
                    LoadoutPlace::Drones => {
                        for (drone, ids) in share_drones(&ids, world, fit, token) {
                            want.insert((config, On::Drone(drone), token), ids);
                        }
                    }
                }
            }
        }
        (want, short, picks)
    }
}

/// The extras row: the CPUs fitted stay; the named ones, one of each, are added in
/// their order while there's room, so on a full row the last yield; a slot CPU first, as it opens
/// slots (`sle-*`: the best owned), and a lower one fitted swapped for a better one owned; then
/// the repair bot, which a ship can't do without: a full row gives up a fitted item it doesn't
/// name for it. An item
/// skipped when its `needs_row` isn't in the plan, or the row holds all its `skip_with`. `width`:
/// the fit's slots (None: as many as asked); `others`: as [`owned`]. The ids, how many named with a
/// count aren't owned, the slots left empty.
#[allow(clippy::too_many_arguments)]
fn extras(
    row: &LoadoutRow,
    mut width: Option<usize>,
    current: &[i64],
    holds: impl Fn(&str) -> bool,
    world: &World,
    eq: &Equipment,
    others: bool,
    used: &BTreeSet<i64>,
) -> (Vec<i64>, usize, usize) {
    let loot_of = |id: &i64| world.inventory.get(id).map(|i| i.loot.as_str());
    let mut ids: Vec<i64> = current
        .iter()
        .filter(|id| !used.contains(id))
        .copied()
        .collect();
    let mut missing = 0;
    // The best rank nothing here: the row as it is.
    if let LoadoutAsk::Items { items } = &row.asks {
        let cap = match row.count {
            LoadoutCount::Fill {} => usize::MAX,
            LoadoutCount::Exactly { n } => n as usize,
        };
        let mut added = 0;
        // Where the row names `loot` (its family's member, a slot CPU for `sle-*`); None: not named.
        let named_at = |loot: &str| {
            items.iter().position(|i| {
                i.loot == loot
                    || (i.loot == SLOT_CPU_ANY && slot_cpu(loot).is_some())
                    || TIERS
                        .iter()
                        .any(|t| t.contains(&i.loot.as_str()) && t.contains(&loot))
            })
        };
        let mut items: Vec<&LoadoutItem> = items.iter().collect();
        items.sort_by_key(|i| {
            if i.loot == SLOT_CPU_ANY || slot_cpu(&i.loot).is_some() {
                0
            } else if TIERS[0].contains(&i.loot.as_str()) {
                1
            } else {
                2
            }
        });
        for item in items {
            let has = |loot: &str| ids.iter().any(|id| loot_of(id) == Some(loot));
            if item.needs_row.as_deref().is_some_and(|r| !holds(r))
                || (!item.skip_with.is_empty() && item.skip_with.iter().all(|l| has(l)))
            {
                continue;
            }
            let rank = |loot: &str| SLOT_CPUS.iter().position(|(l, _)| *l == loot);
            let slot = item.loot == SLOT_CPU_ANY || rank(&item.loot).is_some();
            // For a slot CPU: the one fitted, its rank (0 the best).
            let fitted = (ids.iter())
                .find_map(|id| Some((*id, rank(loot_of(id)?)?)))
                .filter(|_| slot);
            let loots: Vec<&str> = if slot {
                // Only a better one than fitted.
                let list: Vec<&str> = (SLOT_CPUS.iter().map(|(l, _)| *l))
                    .filter(|l| item.loot == SLOT_CPU_ANY || *l == item.loot)
                    .filter(|l| fitted.is_none_or(|(_, r)| rank(l) < Some(r)))
                    .collect();
                if list.is_empty() {
                    continue;
                }
                list
            } else if let Some(tier) = TIERS.iter().find(|t| t.contains(&item.loot.as_str())) {
                if tier.iter().any(|l| has(l)) {
                    continue;
                }
                tier.to_vec()
            } else if has(&item.loot) {
                continue;
            } else {
                vec![item.loot.as_str()]
            };
            let copy = (loots.iter()).find_map(|l| {
                owned(world, eq, others, used, current, Some(l))
                    .first()
                    .copied()
            });
            let bonus = |id: i64| loot_of(&id).and_then(slot_cpu).unwrap_or(0);
            match (copy, fitted) {
                // A lower slot CPU fitted: the better one in its place, room or not.
                (Some((id, _)), Some((old, _))) => {
                    if let Some(at) = ids.iter().position(|i| *i == old) {
                        ids[at] = id;
                    }
                    if let Some(w) = width.as_mut() {
                        *w = (*w + bonus(id)).saturating_sub(bonus(old));
                    }
                }
                (None, None) if item.count.is_some() => missing += 1,
                (Some((id, _)), None) if added < cap && width.is_none_or(|w| ids.len() < w) => {
                    ids.push(id);
                    added += 1;
                    if let Some(w) = width.as_mut() {
                        *w += bonus(id);
                    }
                }
                // Full, no slot CPU fitted: the slot CPU takes the place of the fitted item the
                // row wants least (as below, never the repair bot); the slots it opens take that
                // one back further on.
                (Some((id, _)), None) if slot && added < cap => {
                    let least = (ids.iter().enumerate())
                        .filter_map(|(at, i)| Some((at, loot_of(i)?)))
                        .filter(|(_, l)| !TIERS[0].contains(l))
                        .max_by_key(|(_, l)| named_at(l).map_or(usize::MAX, |n| n))
                        .map(|(at, _)| at);
                    if let Some(at) = least {
                        ids[at] = id;
                        added += 1;
                        if let Some(w) = width.as_mut() {
                            *w += bonus(id);
                        }
                    }
                }
                // Full: the repair bot takes the place of the fitted item the row wants least
                // (one it doesn't name first, else the one it names last); never a slot CPU.
                (Some((id, _)), None)
                    if added < cap && loot_of(&id).is_some_and(|l| TIERS[0].contains(&l)) =>
                {
                    let least = (ids.iter().enumerate())
                        .filter_map(|(at, i)| Some((at, loot_of(i)?)))
                        .filter(|(_, l)| slot_cpu(l).is_none() && !TIERS[0].contains(l))
                        .max_by_key(|(_, l)| named_at(l).map_or(usize::MAX, |n| n))
                        .map(|(at, _)| at);
                    if let Some(at) = least {
                        ids[at] = id;
                        added += 1;
                    }
                }
                _ => {}
            }
        }
    }
    let empty = width.map_or(0, |w| w.saturating_sub(ids.len()));
    (ids, missing, empty)
}

/// What a template would put on an account's ship now, row by row (each item with its rolls),
/// ranked for the template's context, else `module`'s: its last known fit and items (none
/// known: none).
pub fn preview(
    template: &LoadoutTemplate,
    module: ModuleKind,
    s: &AutoLoadoutSettings,
    world: &World,
) -> Option<crate::api::LoadoutPreview> {
    use crate::api::{LoadoutPick, LoadoutRowPreview};
    let eq = world.equipment.as_ref()?;
    let ctx = context(template, module, s);
    let plan = Plan {
        template,
        swap: false,
        ctx,
        others: s.take_from_other_ships,
    };
    let (_, _, picks) = plan.rows(world, eq);
    let rows = picks.map(|rows| {
        (rows.into_iter())
            .map(|(ids, short)| {
                let mut items: Vec<LoadoutPick> = Vec::new();
                for (id, loot) in
                    (ids.iter()).filter_map(|id| Some((*id, &world.inventory.get(id)?.loot)))
                {
                    let rolls = rolls_text(world, id);
                    match (items.iter_mut()).find(|p| &p.loot == loot && p.rolls == rolls) {
                        Some(p) => p.n += 1,
                        None => items.push(LoadoutPick {
                            loot: loot.clone(),
                            n: 1,
                            rolls,
                        }),
                    }
                }
                LoadoutRowPreview {
                    items,
                    short: short as u32,
                }
            })
            .collect()
    });
    Some(crate::api::LoadoutPreview {
        ship: eq.loot.clone(),
        rows,
    })
}

/// The drones' items in a row shared out: each kept on the drone that has it, the rest in the
/// drones' order, as many as each drone's slots.
fn share_drones(ids: &[i64], world: &World, fit: &Fit, row: &str) -> Vec<(i32, Vec<i64>)> {
    let mut out: Vec<(i32, usize, Vec<i64>)> = (world.drones.iter())
        .map(|d| (*d, drone_slots(world, fit, *d, row), Vec::new()))
        .collect();
    let mut rest = Vec::new();
    for &id in ids {
        let home = (out.iter_mut()).find(|(d, slots, list)| {
            list.len() < *slots && row_of(fit, On::Drone(*d), row).contains(&id)
        });
        match home {
            Some((_, _, list)) => list.push(id),
            None => rest.push(id),
        }
    }
    for id in rest {
        if let Some((_, _, list)) = out.iter_mut().find(|(_, slots, list)| list.len() < *slots) {
            list.push(id);
        }
    }
    out.into_iter().map(|(d, _, list)| (d, list)).collect()
}

/// A step: one row, one way.
#[derive(Debug, Clone, PartialEq)]
struct Step {
    config: usize,
    on: On,
    row: &'static str,
    equip: bool,
    items: Vec<i64>,
}

/// The moves from the fit to the one wanted: the config not active first, all
/// its removals (last row first) then all additions; the active one row by row, an item in
/// another row taken off there first. A row's items a step, but for a drone's removals, one item
/// a step (a list not taken whole splits its row's, see [`single_file`]); the extras' slot CPUs a
/// step before the rest, as they open the slots. `cleared`: both configs emptied, nothing to take
/// off.
fn steps(want: &Want, world: &World, eq: &Equipment, cleared: bool) -> Vec<Step> {
    let active = usize::try_from(eq.active - 1).unwrap_or(0).min(1);
    let current = |config: usize, on: On, row: &str| -> Vec<i64> {
        if cleared {
            Vec::new()
        } else {
            row_of(&eq.configs[config], on, row).to_vec()
        }
    };
    let mut out = Vec::new();
    let push = |out: &mut Vec<Step>, config, on, row, equip, items: Vec<i64>| {
        if items.is_empty() {
            return;
        }
        if on == On::Ship && row == "extras" && equip {
            let (first, rest): (Vec<i64>, Vec<i64>) = items.into_iter().partition(|id| {
                (world.inventory.get(id)).is_some_and(|i| slot_cpu(&i.loot).is_some())
            });
            for items in [first, rest].into_iter().filter(|l| !l.is_empty()) {
                out.push(Step {
                    config,
                    on,
                    row,
                    equip,
                    items,
                });
            }
        } else if !equip && matches!(on, On::Drone(_)) {
            for item in items {
                out.push(Step {
                    config,
                    on,
                    row,
                    equip,
                    items: vec![item],
                });
            }
        } else {
            out.push(Step {
                config,
                on,
                row,
                equip,
                items,
            });
        }
    };
    for config in [1 - active, active] {
        // The QFC row never sent.
        let rows: Vec<_> = (want.iter())
            .filter(|((c, on, row), _)| *c == config && (*on, *row) != (On::Ship, QFC))
            .collect();
        let off = |on, row, ids: &[i64]| -> Vec<i64> {
            (current(config, on, row).into_iter())
                .filter(|id| !ids.contains(id))
                .collect()
        };
        let on_ = |on, row, ids: &[i64]| -> Vec<i64> {
            let now = current(config, on, row);
            ids.iter().filter(|id| !now.contains(id)).copied().collect()
        };
        if config != active {
            for ((_, on, row), ids) in rows.iter().rev() {
                push(&mut out, config, *on, row, false, off(*on, row, ids));
            }
            for ((_, on, row), ids) in &rows {
                push(&mut out, config, *on, row, true, on_(*on, row, ids));
            }
        } else {
            let mut taken: BTreeSet<i64> = BTreeSet::new();
            for ((_, on, row), ids) in &rows {
                let removing = off(*on, row, ids);
                taken.extend(&removing);
                push(&mut out, config, *on, row, false, removing);
                // An item wanted here that sits in another row of this config: off there first.
                for id in on_(*on, row, ids) {
                    let elsewhere = (eq.configs[config].ship.iter())
                        .map(|(r, list)| (On::Ship, *r, list))
                        .chain(eq.configs[config].pet.iter().map(|(r, l)| (On::Pet, *r, l)))
                        .chain(
                            (eq.configs[config].drones.iter())
                                .map(|((d, r), l)| (On::Drone(*d), *r, l)),
                        )
                        .find(|(o, r, list)| (*o, *r) != (*on, *row) && list.contains(&id));
                    if !cleared
                        && let Some((o, r, _)) = elsewhere
                        && taken.insert(id)
                    {
                        push(&mut out, config, o, r, false, vec![id]);
                    }
                }
                push(&mut out, config, *on, row, true, on_(*on, row, ids));
            }
        }
    }
    out
}

/// A list of a P.E.T. or drone row not taken whole (refused, or not all of it there after):
/// that row's steps left, this one's on, one item a step from now on. Whether it split any.
fn single_file(run: &mut Run, step: &Step, why: &str) -> bool {
    if step.on == On::Ship || step.items.len() < 2 {
        return false;
    }
    let same = |s: &Step| (s.config, s.on, s.row) == (step.config, step.on, step.row);
    let rest = run.steps.split_off(run.next);
    for s in rest {
        if same(&s) && s.items.len() > 1 {
            (run.steps).extend(s.items.iter().map(|&id| Step {
                items: vec![id],
                ..s.clone()
            }));
        } else {
            run.steps.push(s);
        }
    }
    tracing::info!(
        "auto loadout: {} list not taken whole ({why}): one item a move on this row from now on",
        step.row
    );
    true
}

/// Whether a step shows in the fit.
fn done(step: &Step, eq: &Equipment) -> bool {
    let row = row_of(&eq.configs[step.config], step.on, step.row);
    if step.equip {
        step.items.iter().all(|id| row.contains(id))
    } else {
        step.items.iter().all(|id| !row.contains(id))
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Fetch,
    /// Items the plan takes off other ships freed.
    Holders,
    /// The server profile loaded onto the ship, for the backup (`LOAD`).
    Load,
    Clear(i32),
    Apply,
    /// The fit saved as the ship's server profile (`SAVE`).
    Save,
    Rollback,
}

struct Run {
    key: u64,
    started: Ms,
    /// The fit to plan on came after this (after the server profile's load).
    fit_after: Ms,
    /// The backup taken: from the server profile or as fitted; its items per config.
    backup: Option<[usize; 2]>,
    loaded: Option<bool>,
    /// The server profile loaded looked at (backed up unless empty); it was empty: it's no
    /// backup, and never loaded back.
    server_seen: bool,
    server_empty: bool,
    to_back_up: Option<LoadoutTemplate>,
    stage: Stage,
    stage_at: Ms,
    cleared: bool,
    steps: Vec<Step>,
    next: usize,
    sent_at: Option<Ms>,
    asked: usize,
    strikes: u32,
    /// The step's moves refused in a row.
    refusals: u32,
    moves: u32,
    short: Vec<String>,
    /// The fit planned on the fit fetched (a clear empties it after).
    want: Want,
    /// Other ships holding wanted items: looked for and cleared once a run.
    holders: Option<Holders>,
}

/// Freeing the items other ships wear.
#[derive(Default)]
struct Holders {
    /// Per hangar holding some, the wanted items it holds.
    wanted: BTreeMap<i64, BTreeSet<i64>>,
    /// The roster's other ships still to read the fit of, and the one asked (since when).
    queue: Vec<i64>,
    asked: Option<(i64, Ms)>,
    /// Configs to clear (ship, config), and the clear sent (since when); a refused one is
    /// tried again after [`CLEAR_RETRY_WAIT`], [`CLEAR_TRIES`] times in all.
    clears: Vec<(i64, i32)>,
    clearing: Option<(i64, i32, Ms)>,
    tries: u32,
    retry_at: Ms,
    /// What the ship being cleared holds that's wanted, for the log when it stays stuck.
    holding: BTreeSet<i64>,
}

/// A refused clear of another ship's config (the game answers `eqt_error_generic` now and
/// then) is tried again this often, this long after.
const CLEAR_TRIES: u32 = 3;
const CLEAR_RETRY_WAIT: Ms = 3000;

impl Run {
    fn new(key: u64, now: Ms) -> Self {
        Self {
            key,
            started: now,
            fit_after: now,
            backup: None,
            loaded: None,
            server_seen: false,
            server_empty: false,
            to_back_up: None,
            stage: Stage::Fetch,
            stage_at: now,
            cleared: false,
            steps: Vec::new(),
            next: 0,
            sent_at: None,
            asked: 0,
            strikes: 0,
            refusals: 0,
            moves: 0,
            short: Vec::new(),
            want: Want::new(),
            holders: None,
        }
    }
}

/// Why the running module keeps its ship as it is: Palladium's sell ship in hangar mode, which
/// only sells (unless `template` is its own sell loadout); the Galaxy Gate's spin ship, which
/// only spins.
fn skips(world: &World, profile: &Profile, template: &LoadoutTemplate) -> Option<&'static str> {
    if profile.module == ModuleKind::GalaxyGate
        && crate::game::modules::spin_ship::on_spin_ship(world, &profile.galaxy_gate)
    {
        return Some("it is the Galaxy Gate's spin ship, which only spins - left as it is");
    }
    let (sell, _) = palladium::hangars(world, profile)?;
    let own = profile.palladium.sell_loadout.as_deref() == Some(template.name.as_str());
    (profile.module == ModuleKind::Palladium && world.hangar == Some(sell) && !own)
        .then_some("it is Palladium's sell ship, which only sells - left as it is")
}

#[derive(Default)]
pub struct AutoLoadout {
    /// The profile and template as they last changed, and since when.
    pair: Option<(String, u64)>,
    pair_since: Ms,
    /// What was applied last: the template, on which ship.
    applied: Option<(u64, i64)>,
    /// The hangar's items seen for a promotion (each by its id, loot and level).
    seen: BTreeSet<u64>,
    /// The fit last judged for a promotion: one that ends in "already wears" isn't again.
    judged: Option<u64>,
    /// A backup to keep (its hull, it, how many per hull), for the account's files.
    pub to_back_up: Option<(String, LoadoutTemplate, u32)>,
    retry: Option<(u64, Ms)>,
    run: Option<Run>,
    dock_since: Option<Ms>,
    said: Said,
    /// On this connection, the roster and fit asked for (so a fit can be captured), and since
    /// when.
    looked: (bool, bool),
    looked_at: Option<Ms>,
    /// A hangar whose ship is never taken from: Palladium's sell ship, which needs its gear.
    keep: Option<i64>,
    /// How often the roster and fit were asked again on this connection, as they didn't come.
    relooks: u32,
    /// The last verdict of [`Self::worn`]: for which plan and fit read (its key, the fit's and
    /// the roster's read times), and whether worn. The same read isn't judged (and logged) again
    /// every tick, as on the way to the dock.
    verdict: Option<(Read, bool)>,
    /// The template judged not worn, on its way to the dock: the ship stays with the trip while
    /// the fit is read again (after a jump to another game server), not handed back between.
    heading: Option<u64>,
    /// Moves the game refused [`STRIKES`] times (ship, config, row, items): items it won't take
    /// there. They don't make a fit "not worn" again (a trip to the dock after every jump).
    refused: BTreeSet<(i64, usize, &'static str, Vec<i64>)>,
    /// What it waits on, said at its last tick (see [`Self::waiting`]).
    waiting: Option<String>,
}

impl AutoLoadout {
    /// The moves still open to `want`, but those refused before.
    fn open(&self, want: &Want, world: &World, eq: &Equipment) -> Vec<Step> {
        let mut open = steps(want, world, eq, false);
        open.retain(|s| {
            let key = (eq.ship, s.config, s.row, s.items.clone());
            !self.refused.contains(&key)
        });
        open
    }

    /// A new connection: a run on it is over (the fit's asked for again).
    pub fn joined(&mut self) {
        self.relooks = 0;
        self.run = None;
        self.dock_since = None;
        self.looked = (false, false);
        self.looked_at = None;
    }

    /// The roster and the flown ship's fit asked for once, to know them: the game answers
    /// anywhere, only changing the fit needs the dock.
    fn look(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        if world.hero.is_none() {
            return;
        }
        if !self.looked.0 {
            self.looked.0 = true;
            self.looked_at = Some(now);
            orders.equip.push(EquipOrder::List);
        } else if !self.looked.1
            && let Some(ship) = world.flown_ship()
        {
            self.looked.1 = true;
            orders.equip.push(EquipOrder::Fetch(ship));
        }
    }

    /// Whether the flown ship wears `plan` already, by the roster and fit read since looking;
    /// None while they're awaited (at most [`FETCH_WAIT`], then it's taken as not worn).
    fn worn(&mut self, plan: Plan, world: &World, now: Ms) -> Option<bool> {
        let since = self.looked_at?;
        let fresh = |at: Option<Ms>| at.is_some_and(|at| at >= since);
        let eq = (world.equipment.as_ref())
            .filter(|e| e.at >= since && fresh(world.hangar_ships_at))
            .filter(|e| world.flown_ship() == Some(e.ship))
            .filter(|e| plan.known(world, e));
        let Some(eq) = eq else {
            if now < since + FETCH_WAIT {
                return None;
            }
            // Asked too early (right at login the game lets it pass): asked again. Without
            // them nothing is known to change: never a trip to the dock on a guess.
            self.relooks += 1;
            tracing::info!(
                "auto loadout: the roster and fit didn't come: asking again (try {})",
                self.relooks + 1
            );
            self.looked = (false, false);
            return None;
        };
        self.relooks = 0;
        if plan.template.hull.as_ref().is_some_and(|h| *h != eq.loot) {
            return Some(false);
        }
        let read = (plan.key(), eq.at, world.hangar_ships_at);
        if let Some((judged, worn)) = self.verdict
            && judged == read
        {
            return Some(worn);
        }
        let (want, _) = plan.resolve(world, eq);
        let open = self.open(&want, world, eq);
        self.verdict = Some((read, open.is_empty()));
        if let Some(first) = open.first() {
            tracing::info!(
                "auto loadout: ship {} doesn't wear '{}': {} move(s), first {} {:?} on config {} ({})",
                eq.ship,
                plan.template.name,
                open.len(),
                if first.equip { "put" } else { "take off" },
                first.items,
                first.config + 1,
                first.row
            );
        }
        Some(open.is_empty())
    }

    /// Applied, the hangar's items changed since last seen: a template that would now take
    /// more or better is applied again ("Re-apply when better gear appears"), once for a fit
    /// (ammo bought or ore sold changes the items, not the fit wanted).
    fn promote(&mut self, plan: Plan, key: u64, world: &World) {
        let template = plan.template;
        let Some(eq) = world.equipment.as_ref() else {
            return;
        };
        // Not applied, or a fit for another hull (left as it is).
        if self.applied != Some((key, eq.ship))
            || template.hull.as_ref().is_some_and(|h| *h != eq.loot)
        {
            return;
        }
        // Items not all read yet (right after a connection): nothing judged on them.
        if !plan.known(world, eq) {
            return;
        }
        // Only an item (or level) not seen before is new gear: one missing from a list read
        // halfway, then back, isn't. The first look (after a start) only learns them.
        let first = self.seen.is_empty();
        let mut new = false;
        for (id, item) in &world.inventory {
            let mut h = DefaultHasher::new();
            (id, &item.loot, item.level).hash(&mut h);
            new |= self.seen.insert(h.finish());
        }
        if !new {
            return;
        }
        let (want, _) = plan.resolve(world, eq);
        let mut h = DefaultHasher::new();
        want.hash(&mut h);
        let fit = h.finish();
        let judged = self.judged.replace(fit) == Some(fit);
        if !judged && !self.open(&want, world, eq).is_empty() {
            // Logged every time (the said line drops repeats): each one may cost a trip.
            tracing::info!(
                "auto loadout: better gear for '{}': applying it again",
                template.name
            );
        } else if first {
            return;
        } else {
            // Nothing to do by the fit known, but that fit is from before the gear came: a
            // bought drone (or P.E.T.) adds places only a fresh read of the hangar shows. Read
            // again and judged on that; worn already, no trip to the dock.
            tracing::info!(
                "auto loadout: new gear: reading the fit again for '{}'",
                template.name
            );
        }
        self.applied = None;
        // The roster and fit read afresh first: the trip to the dock only when they still
        // differ (an item list read halfway looked like new gear after a restart).
        self.looked = (false, false);
    }

    fn say(&mut self, what: String) {
        self.said.say("auto loadout", &what);
        self.waiting = Some(what);
    }

    /// What keeps the template off the ship, as its last tick said, while no run is under way:
    /// for the map.
    pub fn waiting(&self) -> Option<&str> {
        self.run.as_ref().map_or(self.waiting.as_deref(), |_| None)
    }

    /// Off: no run, the gate run not asked to leave; the ship left to the rest.
    fn stand_down(&mut self, gate_exit: &mut GateExit) -> bool {
        self.run = None;
        gate_exit.release(GATE_EXIT);
        true
    }

    /// Whether it leaves the ship to the rest: false while it flies to a hangar or applies.
    /// `template`: the library's template the profile names.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        travel: &mut Travel,
        gate_exit: &mut GateExit,
        world: &World,
        profile: &Profile,
        profile_name: &str,
        template: Option<&LoadoutTemplate>,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.auto_loadout;
        self.waiting = None;
        if !s.enabled {
            return self.stand_down(gate_exit);
        }
        if self.run.is_none() {
            self.look(world, now, orders);
        }
        let (named, swap) = s.binding(profile.module);
        let Some(template) = template else {
            if let Some(name) = named {
                self.say(format!("no template '{name}' in the library"));
            }
            return self.stand_down(gate_exit);
        };
        self.keep = (profile.module == ModuleKind::Palladium)
            .then(|| palladium::hangars(world, profile).map(|(sell, _)| sell))
            .flatten();
        // The module's own ship left as it is.
        if let Some(why) = skips(world, profile, template) {
            self.say(format!("'{}' not applied: {why}", template.name));
            return self.stand_down(gate_exit);
        }
        let plan = Plan {
            template,
            swap,
            ctx: context(template, profile.module, s),
            others: s.take_from_other_ships,
        };
        let key = plan.key();
        let pair = (profile_name.to_owned(), key);
        if self.pair.as_ref() != Some(&pair) {
            self.pair = Some(pair);
            self.pair_since = now;
        }
        let Some(hero) = &world.hero else { return true };
        // The ship flown, by the roster (a fit read last can be another's, as the sell ship's
        // before switching back): else by the fit.
        let ship = (world.flown_ship()).or(world.equipment.as_ref().map(|e| e.ship));
        if s.promote_on_arrival && self.run.is_none() {
            self.promote(plan, key, world);
        }
        // Due: settled, not applied to this ship already (as far as known; a new fit is checked
        // when docked), not waiting for a retry.
        let due = now >= self.pair_since + secs(s.settle_s)
            && (self.run.is_some()
                || !(self.applied)
                    .is_some_and(|(k, s)| k == key && ship.is_none_or(|ship| ship == s))
                    && !self.retry.is_some_and(|(k, at)| k == key && now < at));
        // In a galaxy gate: its run asked to leave at the next exit portal, if allowed.
        let in_gate = world.map_id.filter(|m| GG_MAPS.contains(m));
        match in_gate {
            Some(map) if due && world.death.is_none() => {
                let why = if !s.leave_gate_early {
                    Some("Leave gate early is off")
                } else if !s.fly_to_dock {
                    Some("Fly to dock is off")
                } else {
                    None
                };
                let inside = format!(
                    "'{}' is due, but we're inside {}",
                    template.name,
                    map_name(map)
                );
                if let Some(why) = why {
                    gate_exit.release(GATE_EXIT);
                    self.say(format!("{inside}; letting the gate run finish ({why})"));
                } else {
                    gate_exit.request(GATE_EXIT);
                    self.say(format!(
                        "{inside}, asked it to leave at the next exit portal"
                    ));
                }
            }
            _ => gate_exit.release(GATE_EXIT),
        }
        if world.death.is_some() || in_gate.is_some() {
            self.run = None;
            return true;
        }
        if !due {
            // Unarmed with lasers owned (a run that went wrong): kept still until it's tried
            // again, never flown on to fight with nothing.
            let failed = self.retry.filter(|&(k, at)| k == key && now < at);
            if let Some((_, at)) = failed {
                let min = (at - now).div_ceil(60_000);
                self.waiting = Some(format!("'{}' tried again in {min} min", template.name));
            }
            if failed.is_some() && unarmed(world) {
                self.say(format!(
                    "no laser on the ship: holding until '{}' is tried again",
                    template.name
                ));
                orders.stop = hero.motion.moving(now);
                return false;
            }
            return true;
        }
        if !world.equip_ready {
            if let Some(run) = self.run.take() {
                self.say("the dock was lost: trying again in a minute".into());
                self.retry = Some((run.key, now + DOCK_LOST_RETRY));
                return true;
            }
            // The fit read where the ship is: worn already, no trip to the dock; not answered
            // yet, a little wait for it.
            if self.run.is_none() {
                match self.worn(plan, world, now) {
                    Some(true) => {
                        tracing::info!(
                            "auto loadout: ship {} already wears '{}'",
                            ship.unwrap_or_default(),
                            template.name
                        );
                        self.applied = ship.map(|ship| (key, ship));
                        self.heading = None;
                        return true;
                    }
                    None if self.heading != Some(key) => return true,
                    None => {}
                    Some(false) => self.heading = Some(key),
                }
            }
            if !s.fly_to_dock {
                self.say(format!("'{}' is due: waiting for a dock", template.name));
                return true;
            }
            return self.fly_to_dock(
                travel,
                world,
                profile,
                atlas,
                hero.faction,
                key,
                now,
                orders,
            );
        }
        self.dock_since = None;
        self.heading = None;
        orders.stop = hero.motion.moving(now);
        if self.run.is_none() {
            tracing::info!(
                "auto loadout: docked, fetching the fit for '{}'",
                template.name
            );
            orders.equip.push(EquipOrder::List);
            self.run = Some(Run::new(key, now));
        }
        self.step(plan, s, world, now, orders);
        if let Some(backup) = self.run.as_mut().and_then(|r| r.to_back_up.take()) {
            let hull = backup.hull.clone().unwrap_or_default();
            self.to_back_up = Some((hull, backup, s.backups_per_hull.max(1)));
        }
        false
    }

    /// Off to the home station's hangar (travel takes the ship to its home map first).
    #[allow(clippy::too_many_arguments)]
    fn fly_to_dock(
        &mut self,
        travel: &mut Travel,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        faction: i32,
        key: u64,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let since = *self.dock_since.get_or_insert(now);
        if now >= since + DOCK_BUDGET {
            self.say(format!(
                "could not get docked within {} s",
                DOCK_BUDGET / 1000
            ));
            self.dock_since = None;
            self.heading = None;
            self.retry = Some((key, now + DOCK_LOST_RETRY));
            return true;
        }
        if let Some(what) = head_to_dock(travel, world, profile, atlas, faction, now, orders) {
            self.say(format!("flying to the {what} to apply the loadout"));
        }
        false
    }

    /// The run's stage this tick; a failure retried later, the configs loaded back if cleared.
    fn step(
        &mut self,
        plan: Plan,
        s: &AutoLoadoutSettings,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(stage) = self.run.as_ref().map(|r| r.stage.clone()) else {
            return;
        };
        let failed = match stage {
            Stage::Fetch => self.fetch(plan, s, world, now, orders),
            Stage::Holders => self.holders(plan, world, now, orders),
            Stage::Load => self.load(world, now, orders),
            Stage::Save => self.save(plan, world, now),
            Stage::Clear(config) => self.clear(config, world, now, orders),
            Stage::Apply => self.apply(plan, s, world, now, orders),
            Stage::Rollback => self.rollback(world, now),
        };
        let (Some(why), Some(run)) = (failed, self.run.as_mut()) else {
            return;
        };
        tracing::warn!("auto loadout: '{}' failed: {why}", plan.template.name);
        self.retry = Some((run.key, now + mins(s.retry_min.max(1))));
        if run.cleared && run.server_empty {
            tracing::warn!(
                "auto loadout: the server profile is empty, not loading it back: the ship keeps \
                 what it wears now"
            );
            self.run = None;
        } else if run.cleared
            && let Some(eq) = world.equipment.as_ref()
        {
            tracing::info!(
                "auto loadout: loading the server profile back onto ship {}",
                eq.ship
            );
            orders.equip.push(EquipOrder::Load(eq.ship));
            run.stage = Stage::Rollback;
            run.sent_at = Some(now);
        } else {
            self.run = None;
        }
    }

    /// The roster and the fit fetched, then the plan made on them: cleared first past Clear
    /// over, the ship backed up before anything's changed. `Some`: why it failed.
    fn fetch(
        &mut self,
        plan: Plan,
        s: &AutoLoadoutSettings,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let template = plan.template;
        let run = self.run.as_mut()?;
        let fresh = |at: Option<Ms>| at.is_some_and(|at| at >= run.started);
        // The flown ship's id, once the roster names it; its fit then.
        let ship = world.flown_ship();
        if fresh(world.hangar_ships_at)
            && let Some(ship) = ship
            && run.sent_at.is_none()
        {
            orders.equip.push(EquipOrder::Fetch(ship));
            run.sent_at = Some(now);
        }
        let eq =
            (world.equipment.as_ref()).filter(|e| e.at >= run.fit_after && Some(e.ship) == ship);
        let Some(eq) = eq.filter(|_| fresh(world.hangar_ships_at)) else {
            return (now >= run.fit_after + FETCH_WAIT)
                .then(|| "the roster and fit never arrived".to_owned());
        };
        // A template for a hull: another hull's slots don't take it.
        if let Some(hull) = template.hull.as_ref().filter(|h| **h != eq.loot) {
            tracing::info!(
                "auto loadout: '{}' is a {} fit, this ship is a {}: left as it is",
                template.name,
                hull.trim_start_matches("ship_"),
                eq.loot.trim_start_matches("ship_")
            );
            self.applied = Some((run.key, eq.ship));
            self.run = None;
            return None;
        }
        // Items other ships wear: looked for once a run, then planned without them.
        let plan = Plan {
            others: plan.others && run.holders.is_none(),
            ..plan
        };
        let (want, short) = plan.resolve(world, eq);
        if plan.others {
            let mut wanted = held_elsewhere(&want, world, eq);
            if let Some(keep) = self.keep {
                wanted.remove(&keep);
            }
            let queue: Vec<i64> = (world.hangar_ships.iter().rev())
                .map(|(id, _, _)| *id)
                .filter(|id| *id != eq.ship)
                .collect();
            let found = !wanted.is_empty();
            run.holders = Some(Holders {
                wanted,
                queue,
                ..Holders::default()
            });
            if found {
                (run.stage, run.stage_at, run.sent_at) = (Stage::Holders, now, None);
                return None;
            }
        }
        let all = steps(&want, world, eq, false);
        // Before anything's changed, the ship backed up: its server profile loaded onto it first
        // with "Back up the full server profile".
        if !all.is_empty() && run.backup.is_none() {
            if s.backup_from_server_load && run.loaded.is_none() {
                // The fit as it is kept first: the server profile may be empty, and loading it
                // empties the ship.
                let (backup, counts) = back_up(world, eq, &template.name, false);
                run.backup = Some(counts);
                run.to_back_up = backup;
                orders.equip.push(EquipOrder::Load(eq.ship));
                (run.stage, run.stage_at, run.sent_at) = (Stage::Load, now, Some(now));
                return None;
            }
            let (backup, counts) = back_up(world, eq, &template.name, false);
            run.backup = Some(counts);
            run.to_back_up = backup;
        }
        if run.loaded == Some(true) && !run.server_seen {
            run.server_seen = true;
            if eq.configs.iter().all(|c| fitted(c).next().is_none()) {
                tracing::warn!(
                    "auto loadout: the server profile of ship {} is empty: the fit as it was is \
                     the backup, and it's never loaded back",
                    eq.ship
                );
                run.server_empty = true;
            } else if !all.is_empty() {
                let (backup, _) = back_up(world, eq, &template.name, true);
                run.to_back_up = backup;
            }
        }
        if all.is_empty() {
            tracing::info!(
                "auto loadout: ship {} already wears '{}'",
                eq.ship,
                template.name
            );
            self.applied = Some((run.key, eq.ship));
            self.run = None;
            return None;
        }
        let removals: usize = (all.iter())
            .filter(|s| !s.equip)
            .map(|s| s.items.len())
            .sum();
        run.short = short;
        run.want = want;
        run.sent_at = None;
        run.stage_at = now;
        if s.clear_over == 0 || removals > s.clear_over as usize {
            tracing::info!("auto loadout: {removals} items to take off: clearing both configs");
            run.stage = Stage::Clear(1);
        } else {
            run.steps = all;
            run.stage = Stage::Apply;
        }
        None
    }

    /// The other ships' fits read one by one until each hangar holding wanted items is found;
    /// each such ship backed up and its configs holding them cleared; then the roster and fit
    /// read again, planned on as usual. A clear refused or a ship not found: those items short.
    /// Never fails.
    fn holders(
        &mut self,
        plan: Plan,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let run = self.run.as_mut()?;
        let h = run.holders.as_mut()?;
        if let Some((ship, config, at)) = h.clearing {
            let failed = match world.equip_answer_since(at) {
                Some((true, _)) => None,
                Some((false, why)) => Some(format!("refused: {why}")),
                None if now >= at + ACTION_WAIT => Some("not answered".to_owned()),
                None => return None,
            };
            h.clearing = None;
            if let Some(failed) = failed {
                h.tries += 1;
                if h.tries < CLEAR_TRIES {
                    tracing::warn!(
                        "auto loadout: clearing config {config} of ship {ship} {failed}: \
                         trying again ({}/{CLEAR_TRIES})",
                        h.tries + 1
                    );
                    h.clears.push((ship, config));
                    h.retry_at = now + CLEAR_RETRY_WAIT;
                    return None;
                }
                tracing::warn!(
                    "auto loadout: clearing config {config} of ship {ship} {failed} \
                     {CLEAR_TRIES} times: what it still wears there stays on it ({})",
                    loot_counts(world, &h.holding)
                );
            }
            h.tries = 0;
        }
        if now < h.retry_at {
            return None;
        }
        if let Some((ship, config)) = h.clears.pop() {
            orders.equip.push(EquipOrder::Clear { config, ship });
            h.clearing = Some((ship, config, now));
            return None;
        }
        if let Some((ship, at)) = h.asked {
            let eq = world.fit_of(ship).filter(|e| e.at >= at);
            let Some(eq) = eq else {
                if now >= at + FETCH_WAIT {
                    tracing::warn!("auto loadout: ship {ship}'s fit never arrived");
                    h.asked = None;
                }
                return None;
            };
            h.asked = None;
            // Not a hangar holding any: left alone.
            let items = h.wanted.remove(&eq.hangar)?;
            // Its configs holding any, config 1 cleared first.
            let configs: Vec<i32> = (1..=2)
                .filter(|c| fitted(&eq.configs[*c as usize - 1]).any(|id| items.contains(&id)))
                .collect();
            let hull = capital(eq.loot.trim_start_matches("ship_"));
            tracing::info!(
                "auto loadout: took {} from {hull} (ship {ship}) for '{}': clearing config {}",
                loot_counts(world, &items),
                plan.template.name,
                (configs.iter().map(i32::to_string))
                    .collect::<Vec<_>>()
                    .join(" and ")
            );
            let taken = format!("taken for {}", plan.template.name);
            let (backup, _) = back_up(world, eq, &taken, false);
            run.to_back_up = backup;
            h.clears = (configs.into_iter().rev())
                .map(|config| (ship, config))
                .collect();
            h.holding = items;
            return None;
        }
        if !h.wanted.is_empty()
            && let Some(ship) = h.queue.pop()
        {
            orders.equip.push(EquipOrder::Fetch(ship));
            h.asked = Some((ship, now));
            return None;
        }
        if !h.wanted.is_empty() {
            let left: BTreeSet<i64> = h.wanted.values().flatten().copied().collect();
            tracing::info!(
                "auto loadout: no ship of the roster wears {}: left short",
                loot_counts(world, &left)
            );
        }
        // The roster (its items' hangars) and the fit read again.
        orders.equip.push(EquipOrder::List);
        (run.started, run.fit_after, run.sent_at) = (now, now, None);
        (run.stage, run.stage_at) = (Stage::Fetch, now);
        None
    }

    /// The server profile's load answered (or not in time): the fit asked for again, the plan
    /// made on it. Never fails.
    fn load(&mut self, world: &World, now: Ms, orders: &mut Orders) -> Option<String> {
        let run = self.run.as_mut()?;
        let at = run.sent_at.unwrap_or(now);
        let loaded = match world.equip_answer_since(at) {
            Some((ok, why)) => {
                if !ok {
                    tracing::warn!(
                        "auto loadout: the server profile didn't load ({why}): backing up the fit as it is"
                    );
                }
                ok
            }
            None if now >= at + ACTION_WAIT => false,
            None => return None,
        };
        run.loaded = Some(loaded);
        run.cleared |= loaded;
        run.fit_after = now;
        run.stage = Stage::Fetch;
        run.sent_at = Some(now);
        if let Some(eq) = world.equipment.as_ref() {
            orders.equip.push(EquipOrder::Fetch(eq.ship));
        }
        None
    }

    /// The save as the server profile answered, or not in time: the run's over. Never fails.
    fn save(&mut self, plan: Plan, world: &World, now: Ms) -> Option<String> {
        let at = self.run.as_ref()?.sent_at.unwrap_or(now);
        match world.equip_answer_since(at) {
            Some((ok, why)) => {
                if ok {
                    tracing::info!(
                        "auto loadout: '{}' saved as the server profile",
                        plan.template.name
                    );
                } else {
                    tracing::warn!("auto loadout: saving the server profile refused: {why}");
                }
                self.run = None;
            }
            None if now >= at + ACTION_WAIT => {
                tracing::warn!("auto loadout: saving the server profile not answered");
                self.run = None;
            }
            None => {}
        }
        None
    }

    /// Config `config` cleared, then the next, then the plan made on empty configs.
    fn clear(
        &mut self,
        config: i32,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let run = self.run.as_mut()?;
        let eq = world.equipment.as_ref()?;
        let Some(at) = run.sent_at else {
            orders.equip.push(EquipOrder::Clear {
                config,
                ship: eq.ship,
            });
            run.sent_at = Some(now);
            run.cleared = true;
            return None;
        };
        match world.equip_answer_since(at) {
            Some((true, _)) => {
                run.sent_at = None;
                if config == 1 {
                    run.stage = Stage::Clear(2);
                } else {
                    // The plan, on empty configs.
                    run.steps = steps(&run.want, world, eq, true);
                    run.stage = Stage::Apply;
                }
                None
            }
            Some((false, why)) => Some(format!("clearing config {config} refused: {why}")),
            None if now >= at + ACTION_WAIT => {
                Some(format!("clearing config {config} not answered"))
            }
            None => None,
        }
    }

    /// The next move sent and watched (pushed, refused, cut, unanswered), at the move pace; with
    /// none left, the fit applied and saved as the server profile when it's fit to be.
    fn apply(
        &mut self,
        plan: Plan,
        s: &AutoLoadoutSettings,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let template = plan.template;
        let run = self.run.as_mut()?;
        let eq = world.equipment.as_ref()?;
        let Some(step) = run.steps.get(run.next).cloned() else {
            let short = if run.short.is_empty() {
                String::new()
            } else {
                format!("; short of {}", run.short.join(", "))
            };
            tracing::info!(
                "auto loadout: applied '{}' to ship {}: {} move(s){short}",
                template.name,
                eq.ship,
                run.moves
            );
            self.applied = Some((run.key, eq.ship));
            self.retry = None;
            // Saved as the server profile, unless it isn't fit to be.
            if s.save_server_profile {
                let refusal = save_refusal(
                    &run.want,
                    template,
                    plan.swap,
                    world,
                    eq,
                    run.backup,
                    fraction(s.save_min_percent),
                );
                if let Some(why) = refusal {
                    tracing::info!("auto loadout: not saved as the server profile: {why}");
                } else {
                    orders.equip.push(EquipOrder::Save(eq.ship));
                    (run.stage, run.sent_at) = (Stage::Save, Some(now));
                    return None;
                }
            }
            self.run = None;
            return None;
        };
        let Some(at) = run.sent_at else {
            let gap = if step.on == On::Ship {
                MIN_PACE
            } else {
                Ms::from(s.move_pace_ms).max(MIN_PACE)
            };
            if done(&step, eq) {
                run.next += 1;
            } else if now >= run.stage_at + gap {
                orders.equip.push(move_order(
                    eq,
                    step.config,
                    step.on,
                    step.row,
                    step.equip,
                    step.items.clone(),
                ));
                run.sent_at = Some(now);
                run.asked = 0;
                run.moves += 1;
            }
            return None;
        };
        let pushed = eq.at > at;
        let verdict = world.equip_answer.as_ref().filter(|(t, _, _)| *t > at);
        let next = |run: &mut Run| {
            run.next += 1;
            run.sent_at = None;
            run.stage_at = now;
        };
        if pushed && done(&step, eq) {
            run.refusals = 0;
            next(run);
        } else if let Some((_, false, why)) = verdict
            && why == UNITY_ONLY
        {
            // A session id login (a browser's): never from this one.
            return Some(
                "the game takes equipment changes from the Unity client only: \
                 log in with the password"
                    .to_owned(),
            );
        } else if let Some((_, false, why)) = verdict
            && single_file(run, &step, why)
        {
            run.sent_at = None;
            run.stage_at = now;
        } else if let Some((_, false, why)) = verdict {
            // A refused move is the game saying no to those items there (a module the hull
            // doesn't take, say): tried again, then left out, the rest fitted on.
            run.refusals += 1;
            tracing::info!(
                "auto loadout: {} {:?} refused ({why}): try {}/{STRIKES}",
                step.row,
                step.items,
                run.refusals
            );
            run.sent_at = None;
            run.stage_at = now;
            if run.refusals >= STRIKES {
                tracing::warn!(
                    "auto loadout: {} {:?} refused {STRIKES} times ({why}): left out",
                    step.row,
                    step.items
                );
                run.short
                    .push(format!("{:?} ({}, refused: {why})", step.items, step.row));
                (self.refused).insert((eq.ship, step.config, step.row, step.items.clone()));
                run.refusals = 0;
                next(run);
            }
        } else if let Some((t, true, _)) = verdict
            && eq.at > *t
            && now >= t + VERDICT_GRACE
        {
            // Taken, but not there after a push since: no room for it (the server cut it).
            if single_file(run, &step, "not all of it fitted") {
                run.sent_at = None;
                run.stage_at = now;
            } else {
                run.short.push(format!("{:?} ({})", step.items, step.row));
                next(run);
            }
        } else if now >= at + SILENCE {
            run.strikes += 1;
            run.sent_at = None;
            run.stage_at = now;
        } else if REREQUEST
            .get(run.asked)
            .is_some_and(|&after| now >= at + after)
        {
            run.asked += 1;
            orders.equip.push(EquipOrder::Fetch(eq.ship));
        }
        (run.strikes >= STRIKES).then(|| format!("{STRIKES} strikes"))
    }

    /// The load back answered, or not in time: the run's over. Never fails.
    fn rollback(&mut self, world: &World, now: Ms) -> Option<String> {
        let sent_at = self.run.as_ref()?.sent_at;
        if sent_at.is_some_and(|at| now >= at + ACTION_WAIT)
            || (world.equip_answer.as_ref())
                .is_some_and(|(t, _, _)| sent_at.is_some_and(|at| *t >= at))
        {
            self.run = None;
        }
        None
    }
}

/// The flown config wears no laser while the account owns some.
fn unarmed(world: &World) -> bool {
    let Some(eq) = world.equipment.as_ref() else {
        return false;
    };
    let active = usize::try_from(eq.active - 1).unwrap_or(0).min(1);
    row_of(&eq.configs[active], On::Ship, "lasers").is_empty()
        && (world.inventory.values()).any(|i| i.loot.starts_with("equipment_weapon_laser_"))
}

/// The items `want` takes that another ship wears (not the QFC row's, never sent), by the hangar
/// wearing them.
fn held_elsewhere(want: &Want, world: &World, eq: &Equipment) -> BTreeMap<i64, BTreeSet<i64>> {
    let mut out: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for ((_, on, row), ids) in want {
        if (*on, *row) == (On::Ship, QFC) {
            continue;
        }
        for id in ids {
            if let Some(i) = world.inventory.get(id)
                && i.hangar != 0
                && i.hangar != eq.hangar
            {
                out.entry(i.hangar).or_default().insert(*id);
            }
        }
    }
    out
}

/// Every item a config wears: the ship's, the P.E.T.'s, the drones'.
fn fitted(fit: &Fit) -> impl Iterator<Item = i64> + '_ {
    let rows = fit.ship.values().chain(fit.pet.values());
    rows.chain(fit.drones.values()).flatten().copied()
}

/// Items said by loot, so many each: `4× equipment_weapon_laser_lf-4, 1× …`.
fn loot_counts(world: &World, ids: &BTreeSet<i64>) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for id in ids {
        let loot = world.inventory.get(id).map_or("?", |i| i.loot.as_str());
        *counts.entry(loot).or_default() += 1;
    }
    (counts.iter())
        .map(|(loot, n)| format!("{n}× {loot}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The fit as it is now, kept as a template of its items: named for
/// when and for what, the server profile or as it was fitted; its items per config.
fn back_up(
    world: &World,
    eq: &Equipment,
    applying: &str,
    server: bool,
) -> (Option<LoadoutTemplate>, [usize; 2]) {
    let mut backup = capture_fit(world, eq);
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    let what = if server {
        "server profile"
    } else {
        "fitted state"
    };
    backup.name = format!("{what} {stamp}: {applying}");
    tracing::info!("auto loadout: backed up the {what} as '{}'", backup.name);
    let counts = backup.configs.clone().map(|rows| items(&rows));
    (Some(backup), counts)
}

/// A config's items, as a named template's rows count them.
fn items(rows: &[LoadoutRow]) -> usize {
    (rows.iter())
        .map(|r| match r.count {
            LoadoutCount::Exactly { n } => n as usize,
            LoadoutCount::Fill {} => 0,
        })
        .sum()
}

/// Why the fit isn't saved as the server profile: the ship doesn't
/// wear the plan; a config the template fills has no laser nor generator ("hollow"); a config
/// holds less than `fraction` of the backup's items ("sparse").
fn save_refusal(
    want: &Want,
    template: &LoadoutTemplate,
    swap: bool,
    world: &World,
    eq: &Equipment,
    backup: Option<[usize; 2]>,
    fraction: f64,
) -> Option<String> {
    let open = steps(want, world, eq, false).len();
    if open > 0 {
        return Some(format!(
            "the ship does not wear the plan: {open} move(s) open"
        ));
    }
    for (c, fit) in eq.configs.iter().enumerate() {
        // The binding's swap puts template config `k` into fitted config `1 - k`.
        let named = !template.configs[if swap { 1 - c } else { c }].is_empty();
        let (lasers, generators) = (
            row_of(fit, On::Ship, "lasers").len(),
            row_of(fit, On::Ship, "generators").len(),
        );
        if named && lasers + generators == 0 {
            return Some(format!(
                "config {} is hollow: {lasers} laser(s), {generators} generator(s)",
                c + 1
            ));
        }
    }
    let backup = backup.filter(|_| fraction > 0.0)?;
    for (c, fit) in eq.configs.iter().enumerate() {
        let worn = fit
            .ship
            .values()
            .chain(fit.pet.values())
            .chain(fit.drones.values())
            .map(Vec::len)
            .sum::<usize>();
        if (worn as f64) < fraction * backup[c] as f64 {
            return Some(format!(
                "sparse: {worn} item(s) fitted against the backup's {} (at least {}% wanted)",
                backup[c],
                (fraction * 100.0).round()
            ));
        }
    }
    None
}

/// A config's rows of named items: per row, each item so many times, the row exactly that full;
/// the ship's, the drones' (each row as one), the P.E.T.'s.
fn named_rows(
    ship: &BTreeMap<String, Vec<String>>,
    drones: &BTreeMap<String, Vec<String>>,
    pet: &BTreeMap<String, Vec<String>>,
) -> Vec<LoadoutRow> {
    let row = |place, row: &str, loots: &[String]| {
        let mut items: Vec<LoadoutItem> = Vec::new();
        for loot in loots {
            match items.iter_mut().find(|i| i.loot == *loot) {
                Some(item) => item.count = Some(item.count.unwrap_or(0) + 1),
                None => items.push(LoadoutItem {
                    loot: loot.clone(),
                    count: Some(1),
                    ..Default::default()
                }),
            }
        }
        LoadoutRow {
            place,
            row: row.to_owned(),
            asks: LoadoutAsk::Items { items },
            count: LoadoutCount::Exactly {
                n: loots.len() as u32,
            },
        }
    };
    let mut out = Vec::new();
    let rows =
        |map: &BTreeMap<String, Vec<String>>, order: &[&str]| -> Vec<(String, Vec<String>)> {
            // Known rows in their filling order, then any other.
            let mut list: Vec<_> = (map.iter())
                .filter(|(_, loots)| !loots.is_empty())
                .map(|(r, l)| (r.clone(), l.clone()))
                .collect();
            list.sort_by_key(|(r, _)| order.iter().position(|o| o == r).unwrap_or(order.len()));
            list
        };
    for (r, loots) in rows(ship, &SHIP_ROWS) {
        out.push(row(LoadoutPlace::Ship, &r, &loots));
    }
    for (r, loots) in rows(drones, &DRONE_ROWS) {
        out.push(row(LoadoutPlace::Drones, &r, &loots));
    }
    for (r, loots) in rows(pet, &PET_ROWS) {
        out.push(row(LoadoutPlace::Pet, &r, &loots));
    }
    out
}

/// The flown ship's fit as a template: rows of its items by loot id, so many each.
pub fn capture(world: &World) -> Option<LoadoutTemplate> {
    Some(capture_fit(world, world.equipment.as_ref()?))
}

/// A ship's fit as a template.
fn capture_fit(world: &World, eq: &Equipment) -> LoadoutTemplate {
    let loot = |ids: &[i64]| -> Vec<String> {
        ids.iter()
            .filter_map(|id| world.inventory.get(id).map(|i| i.loot.clone()))
            .collect()
    };
    let config = |fit: &Fit| {
        let map = |rows: &BTreeMap<&'static str, Vec<i64>>| -> BTreeMap<String, Vec<String>> {
            (rows.iter())
                .map(|(r, ids)| ((*r).to_owned(), loot(ids)))
                .collect()
        };
        let drones: BTreeMap<String, Vec<String>> = (DRONE_ROWS.iter())
            .map(|r| {
                let ids: Vec<String> = (world.drones.iter())
                    .flat_map(|d| loot(row_of(fit, On::Drone(*d), r)))
                    .collect();
                ((*r).to_owned(), ids)
            })
            .collect();
        named_rows(&map(&fit.ship), &drones, &map(&fit.pet))
    };
    LoadoutTemplate {
        name: format!("{} fit", capital(eq.loot.trim_start_matches("ship_"))),
        hull: Some(eq.loot.clone()),
        context: None,
        configs: [config(&eq.configs[0]), config(&eq.configs[1])],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use crate::game::world::Item;

    const OPEN: LoadoutContext = LoadoutContext::NpcOpen;
    /// Where an LF-3 deals its base (on NPCs it's +15 %, past an LF-4).
    const PVP: LoadoutContext = LoadoutContext::Pvp;

    fn resolve(
        template: &LoadoutTemplate,
        swap: bool,
        ctx: LoadoutContext,
        world: &World,
        eq: &Equipment,
    ) -> (Want, Vec<String>) {
        let plan = Plan {
            template,
            swap,
            ctx,
            others: false,
        };
        plan.resolve(world, eq)
    }

    fn world() -> World {
        let mut world = World::default();
        for (id, loot, hangar) in [
            (1, "lf-3", 7),
            (2, "lf-3", 7),
            (3, "lf-4", 0),
            (4, "lf-4", 0),
            (5, "b02", 7),
            (6, "b02", 9),
        ] {
            let item = Item {
                loot: loot.into(),
                amount: 1,
                hangar,
                ..Item::default()
            };
            world.inventory.insert(id, item);
        }
        world
    }

    fn equipment() -> Equipment {
        let mut eq = Equipment {
            ship: 100,
            hangar: 7,
            active: 1,
            ..Equipment::default()
        };
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        eq.configs[0].ship.insert("generators", vec![5]);
        eq.configs[1].ship.insert("lasers", vec![1]);
        eq
    }

    fn named(place: LoadoutPlace, row: &str, loots: &[&str]) -> LoadoutRow {
        let loots: Vec<String> = loots.iter().map(|l| (*l).to_owned()).collect();
        let one = BTreeMap::from([(row.to_owned(), loots)]);
        let none = BTreeMap::new();
        let mut rows = match place {
            LoadoutPlace::Ship => named_rows(&one, &none, &none),
            LoadoutPlace::Drones => named_rows(&none, &one, &none),
            LoadoutPlace::Pet => named_rows(&none, &none, &one),
        };
        rows.pop().unwrap()
    }

    fn template(lasers: &[&str]) -> LoadoutTemplate {
        let rows: Vec<LoadoutRow> = (!lasers.is_empty())
            .then(|| named(LoadoutPlace::Ship, "lasers", lasers))
            .into_iter()
            .collect();
        LoadoutTemplate {
            configs: [rows.clone(), rows],
            ..LoadoutTemplate::default()
        }
    }

    fn best(place: LoadoutPlace, row: &str, stat: LoadoutStat, count: LoadoutCount) -> LoadoutRow {
        LoadoutRow {
            place,
            row: row.into(),
            asks: LoadoutAsk::Best { stat },
            count,
        }
    }

    const LF3: &str = "equipment_weapon_laser_lf-3";
    const LF4: &str = "equipment_weapon_laser_lf-4";
    const MP1: &str = "equipment_weapon_laser_mp-1";

    /// A Leonov (6 lasers) with two Iris drones (2 slots each) and these lasers: (id, loot,
    /// level), all stored.
    fn leonov(lasers: &[(i64, &str, i32)]) -> (World, Equipment) {
        let mut world = World::default();
        for &(id, loot, level) in lasers {
            let item = Item {
                loot: loot.into(),
                amount: 1,
                level,
                ..Item::default()
            };
            world.inventory.insert(id, item);
        }
        world.drones = vec![50, 51];
        world.drone_kinds = BTreeMap::from([(50, "drone_iris".into()), (51, "drone_iris".into())]);
        let eq = Equipment {
            ship: 100,
            hangar: 7,
            loot: "ship_leonov".into(),
            active: 1,
            ..Equipment::default()
        };
        (world, eq)
    }

    fn loots(world: &World, ids: &[i64]) -> Vec<String> {
        ids.iter()
            .map(|id| world.inventory[id].loot.clone())
            .collect()
    }

    #[test]
    fn the_diff_takes_off_then_puts_on_the_inactive_config_first() {
        let world = world();
        let eq = equipment();
        // Already worn: nothing.
        let (want, short) = resolve(&template(&["lf-3", "lf-3"]), false, OPEN, &world, &eq);
        assert!(short.is_empty());
        let s = steps(&want, &world, &eq, false);
        // Config 2 has one lf-3: one more on (2, or the free... both lf-3 are this ship's).
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].config, s[0].equip, s[0].items.len()), (1, true, 1));
        // Two LF-4 instead: config 2 first (off, then on), then config 1.
        let (want, _) = resolve(&template(&["lf-4", "lf-4"]), false, OPEN, &world, &eq);
        let s = steps(&want, &world, &eq, false);
        let plan: Vec<_> = s
            .iter()
            .map(|s| (s.config, s.equip, s.items.clone()))
            .collect();
        assert_eq!(
            plan,
            vec![
                (1, false, vec![1]),
                (1, true, vec![3, 4]),
                (0, false, vec![1, 2]),
                (0, true, vec![3, 4]),
            ]
        );
        // An item another ship wears: short.
        let mut t = template(&[]);
        t.configs[0] = vec![named(LoadoutPlace::Ship, "generators", &["b02", "b02"])];
        let (_, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(short, vec!["1× b02 (ship generators, config 1)"]);
    }

    #[test]
    fn items_another_ship_wears_count_with_take_from_other_ships_and_are_short_without() {
        let world = world();
        let eq = equipment();
        let mut t = template(&[]);
        t.configs[0] = vec![named(LoadoutPlace::Ship, "generators", &["b02", "b02"])];
        let plan = |others| Plan {
            template: &t,
            swap: false,
            ctx: OPEN,
            others,
        };
        // Off: the B02 on ship 9's hangar is short.
        let (want, short) = plan(false).resolve(&world, &eq);
        assert_eq!(short, vec!["1× b02 (ship generators, config 1)"]);
        assert!(held_elsewhere(&want, &world, &eq).is_empty());
        // On: taken, after this ship's own; hangar 9 holds it.
        let (want, short) = plan(true).resolve(&world, &eq);
        assert!(short.is_empty());
        assert_eq!(want[&(0, On::Ship, "generators")], vec![5, 6]);
        assert_eq!(
            held_elsewhere(&want, &world, &eq),
            BTreeMap::from([(9, BTreeSet::from([6]))])
        );
    }

    #[test]
    fn a_run_clears_the_configs_of_the_ship_holding_wanted_items_before_moving() {
        // Flown: the Leonov (hangar 7) with two LF-3. The Liberator (hangar 9) wears two LF-4 in
        // config 1; ship 300 (hangar 11) an LF-3, nothing wanted.
        let (mut world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0), (3, LF4, 0), (4, LF4, 0)]);
        world.inventory.insert(
            5,
            Item {
                loot: LF3.into(),
                amount: 1,
                hangar: 11,
                ..Item::default()
            },
        );
        for (id, hangar) in [(1, 7), (2, 7), (3, 9), (4, 9)] {
            world.inventory.get_mut(&id).unwrap().hangar = hangar;
        }
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq.clone());
        (world.hangar_ships, world.hangar_ships_at) = (
            vec![
                (100, "ship_leonov".into(), true),
                (300, "ship_goliath".into(), false),
                (200, "ship_liberator".into(), false),
            ],
            Some(0),
        );
        let other = |ship, hangar, loot: &str, lasers: Vec<i64>, at| {
            let mut e = Equipment {
                ship,
                hangar,
                loot: loot.into(),
                active: 1,
                at,
                ..Equipment::default()
            };
            e.configs[0].ship.insert("lasers", lasers);
            e
        };
        let t = template(&[LF4, LF4]);
        let s = AutoLoadoutSettings {
            clear_over: 100,
            backup_from_server_load: false,
            ..AutoLoadoutSettings::default()
        };
        let mut l = AutoLoadout {
            run: Some(Run {
                sent_at: Some(0),
                ..Run::new(7, 0)
            }),
            ..AutoLoadout::default()
        };
        let step = |l: &mut AutoLoadout, world: &World, now| {
            let mut orders = Orders::default();
            let plan = Plan {
                template: &t,
                swap: false,
                ctx: OPEN,
                others: true,
            };
            l.step(plan, &s, world, now, &mut orders);
            orders.equip
        };
        let stage = |l: &AutoLoadout| l.run.as_ref().unwrap().stage.clone();
        // The plan takes the Liberator's LF-4: the other ships' fits read, in the roster's order.
        assert_eq!(step(&mut l, &world, 10), []);
        assert_eq!(stage(&l), Stage::Holders);
        assert_eq!(step(&mut l, &world, 20), [EquipOrder::Fetch(300)]);
        world.equipment = Some(other(300, 11, "ship_goliath", vec![5], 30));
        // Ship 300 holds nothing wanted: left alone.
        assert_eq!(step(&mut l, &world, 40), []);
        assert!(l.run.as_ref().unwrap().to_back_up.is_none());
        assert_eq!(step(&mut l, &world, 50), [EquipOrder::Fetch(200)]);
        world.equipment = Some(other(200, 9, "ship_liberator", vec![3, 4], 60));
        // The Liberator: backed up, then its config 1 (the only one holding them) cleared.
        assert_eq!(step(&mut l, &world, 70), []);
        let backup = l.run.as_mut().unwrap().to_back_up.take().unwrap();
        assert_eq!(backup.hull.as_deref(), Some("ship_liberator"));
        assert_eq!(
            step(&mut l, &world, 80),
            [EquipOrder::Clear {
                config: 1,
                ship: 200
            }]
        );
        // Refused (the game does now and then): tried again a little later.
        world.equip_answer = Some((85, false, "eqt_error_generic".into()));
        assert_eq!(step(&mut l, &world, 90), []);
        assert_eq!(step(&mut l, &world, 1000), []);
        assert_eq!(
            step(&mut l, &world, 90 + CLEAR_RETRY_WAIT),
            [EquipOrder::Clear {
                config: 1,
                ship: 200
            }]
        );
        world.equip_answer = Some((95 + CLEAR_RETRY_WAIT, true, String::new()));
        // Then the roster and the flown ship's fit read again.
        assert_eq!(
            step(&mut l, &world, 100 + CLEAR_RETRY_WAIT),
            [EquipOrder::List]
        );
        assert_eq!(stage(&l), Stage::Fetch);
        for id in [3, 4] {
            world.inventory.get_mut(&id).unwrap().hangar = 0;
        }
        let later = CLEAR_RETRY_WAIT;
        world.hangar_ships_at = Some(105 + later);
        assert_eq!(step(&mut l, &world, 110 + later), [EquipOrder::Fetch(100)]);
        // The Liberator's fit still there: waited for the flown ship's.
        assert_eq!(step(&mut l, &world, 115 + later), []);
        eq.at = 120 + later;
        world.equipment = Some(eq);
        step(&mut l, &world, 130 + later);
        let run = l.run.as_ref().unwrap();
        assert_eq!(run.stage, Stage::Apply);
        assert!(
            (run.steps.iter()).any(|s| s.config == 0 && s.equip && s.items == vec![3, 4]),
            "{:?}",
            run.steps
        );
    }

    #[test]
    fn the_binding_picks_per_module_and_the_context_goes_binding_template_module() {
        let mut s = AutoLoadoutSettings {
            template: Some("farm".into()),
            ..AutoLoadoutSettings::default()
        };
        s.modules.push(crate::api::ModuleLoadout {
            module: ModuleKind::GalaxyGate,
            template: Some("gates".into()),
            swap: true,
        });
        assert_eq!(s.binding(ModuleKind::NpcKiller), (Some("farm"), false));
        assert_eq!(s.binding(ModuleKind::GalaxyGate), (Some("gates"), true));
        let mut t = template(&[]);
        assert_eq!(context(&t, ModuleKind::Hitac, &s), LoadoutContext::Boss);
        assert_eq!(context(&t, ModuleKind::Pvp, &s), PVP);
        assert_eq!(context(&t, ModuleKind::Collect, &s), OPEN);
        s.module_contexts.retain(|c| c.module != ModuleKind::Hitac);
        assert_eq!(context(&t, ModuleKind::Hitac, &s), OPEN);
        t.context = Some(LoadoutContext::Gate);
        assert_eq!(context(&t, ModuleKind::Hitac, &s), LoadoutContext::Gate);
        s.context = Some(PVP);
        assert_eq!(context(&t, ModuleKind::Hitac, &s), PVP);
    }

    #[test]
    fn better_gear_arriving_applies_the_template_again() {
        let (mut world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0)]);
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        eq.configs[1].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq.clone());
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 2 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let mut l = AutoLoadout {
            applied: Some((7, 100)),
            ..AutoLoadout::default()
        };
        // Worn as the template has it: stays applied.
        l.promote(
            Plan {
                template: &t,
                swap: false,
                ctx: PVP,
                others: false,
            },
            7,
            &world,
        );
        assert_eq!(l.applied, Some((7, 100)));
        // An LF-4 arrives (better in PvP): applied again.
        world.inventory.insert(
            3,
            Item {
                loot: LF4.into(),
                amount: 1,
                ..Item::default()
            },
        );
        l.promote(
            Plan {
                template: &t,
                swap: false,
                ctx: PVP,
                others: false,
            },
            7,
            &world,
        );
        assert_eq!(l.applied, None);
    }

    #[test]
    fn a_spare_copy_upgraded_past_a_worn_one_is_applied_again() {
        let (mut world, mut eq) = leonov(&[(1, LF4, 0), (2, LF4, 0), (3, LF4, 0)]);
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 2 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let plan = || Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        let mut l = AutoLoadout {
            applied: Some((7, 100)),
            ..AutoLoadout::default()
        };
        // The first look learns the items: worn, stays applied.
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, Some((7, 100)));
        // The spare copy's upgrade is collected: only its level changes, and it now beats a
        // worn one.
        world.inventory.get_mut(&3).unwrap().level = 4;
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, None);
    }

    #[test]
    fn a_re_apply_that_found_the_fit_worn_is_not_repeated_for_the_same_gear() {
        let (mut world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0), (3, LF4, 0)]);
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 2 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let plan = || Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        let mut l = AutoLoadout {
            applied: Some((7, 100)),
            ..AutoLoadout::default()
        };
        // The LF-4 looks better here: applied again.
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, None);
        // Docked, the fetched fit already wears it (the view here disagrees).
        l.applied = Some((7, 100));
        // Ammo bought: the items change, the fit wanted doesn't. Only the fit read again (the
        // view may be from before the gear came), no better gear; a fit worn costs no trip.
        let ammo = Item {
            loot: "ammunition_laser_lcb-10".into(),
            amount: 500,
            ..Item::default()
        };
        world.inventory.insert(9, ammo.clone());
        l.looked = (true, true);
        l.promote(plan(), 7, &world);
        assert_eq!((l.applied, l.looked), (None, (false, false)));
        // The same ammo again: nothing new, nothing read.
        l.applied = Some((7, 100));
        l.looked = (true, true);
        world.inventory.insert(9, ammo);
        l.promote(plan(), 7, &world);
        assert_eq!((l.applied, l.looked), (Some((7, 100)), (true, true)));
        // Another LF-4: a new fit wanted, applied again.
        world.inventory.insert(
            4,
            Item {
                loot: LF4.into(),
                amount: 1,
                ..Item::default()
            },
        );
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, None);
    }

    #[test]
    fn the_server_profile_is_loaded_and_backed_up_before_the_apply_and_saved_after() {
        let (mut world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0), (3, LF4, 0), (4, LF4, 0)]);
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        eq.configs[1].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq.clone());
        (world.hangar_ships, world.hangar_ships_at) =
            (vec![(100, "ship_leonov".into(), true)], Some(0));
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 2 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let s = AutoLoadoutSettings {
            clear_over: 100,
            ..AutoLoadoutSettings::default()
        };
        // The fit asked for, and come.
        let mut l = AutoLoadout {
            run: Some(Run {
                sent_at: Some(0),
                ..Run::new(7, 0)
            }),
            ..AutoLoadout::default()
        };
        let step = |l: &mut AutoLoadout, world: &World, now| {
            let mut orders = Orders::default();
            let plan = Plan {
                template: &t,
                swap: false,
                ctx: PVP,
                others: false,
            };
            l.step(plan, &s, world, now, &mut orders);
            orders.equip
        };
        // Off to the LF-4s: the server profile loaded first.
        assert_eq!(step(&mut l, &world, 10), [EquipOrder::Load(100)]);
        world.equip_answer = Some((20, true, String::new()));
        assert_eq!(step(&mut l, &world, 30), [EquipOrder::Fetch(100)]);
        assert_eq!(l.run.as_ref().unwrap().stage, Stage::Fetch);
        // Its fit: backed up, then the moves.
        world.equipment.as_mut().unwrap().at = 40;
        step(&mut l, &world, 50);
        let run = l.run.as_mut().unwrap();
        assert_eq!(
            (run.stage.clone(), run.backup),
            (Stage::Apply, Some([2, 2]))
        );
        let backup = run.to_back_up.as_ref().unwrap();
        assert!(backup.name.starts_with("server profile "));
        assert!(backup.name.ends_with(": "));
        // Saved only when the ship wears the plan, its configs not hollow nor sparse.
        let want = run.want.clone();
        assert!(
            save_refusal(&want, &t, false, &world, &eq, Some([2, 2]), 0.5)
                .unwrap()
                .starts_with("the ship does not wear the plan")
        );
        let mut worn = eq.clone();
        worn.configs[0].ship.insert("lasers", vec![3, 4]);
        assert_eq!(
            save_refusal(&want, &t, false, &world, &worn, Some([2, 2]), 0.5),
            None
        );
        assert!(
            save_refusal(&want, &t, false, &world, &worn, Some([2, 10]), 0.5)
                .unwrap()
                .starts_with("sparse: 2 item(s)")
        );
        worn.configs[0].ship.clear();
        let mut empty_want = want.clone();
        empty_want.clear();
        assert!(
            save_refusal(&empty_want, &t, false, &world, &worn, None, 0.5)
                .unwrap()
                .starts_with("config 1 is hollow")
        );
        // Swapped, the template's config 1 is fitted config 2, which isn't hollow.
        assert_eq!(
            save_refusal(&empty_want, &t, true, &world, &worn, None, 0.5),
            None
        );
    }

    #[test]
    fn an_empty_server_profile_is_no_backup_and_a_refused_row_is_left_out() {
        let (mut world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0), (3, LF4, 0), (4, LF4, 0)]);
        eq.configs[0].ship.insert("lasers", vec![1, 2]);
        world.equipment = Some(eq.clone());
        (world.hangar_ships, world.hangar_ships_at) =
            (vec![(100, "ship_leonov".into(), true)], Some(0));
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 2 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let s = AutoLoadoutSettings {
            clear_over: 100,
            ..AutoLoadoutSettings::default()
        };
        let mut l = AutoLoadout {
            run: Some(Run {
                sent_at: Some(0),
                ..Run::new(7, 0)
            }),
            ..AutoLoadout::default()
        };
        let step = |l: &mut AutoLoadout, world: &World, now| {
            let mut orders = Orders::default();
            let plan = Plan {
                template: &t,
                swap: false,
                ctx: PVP,
                others: false,
            };
            l.step(plan, &s, world, now, &mut orders);
            orders.equip
        };
        // The fit as it is backed up before the server profile is loaded.
        assert_eq!(step(&mut l, &world, 10), [EquipOrder::Load(100)]);
        let fitted = l.run.as_mut().unwrap().to_back_up.take().unwrap();
        assert!(fitted.name.starts_with("fitted state "));
        // The server profile was empty: the ship is too now. No backup of it.
        world.equip_answer = Some((20, true, String::new()));
        assert_eq!(step(&mut l, &world, 30), [EquipOrder::Fetch(100)]);
        let mut empty = eq.clone();
        empty.configs[0].ship.clear();
        empty.at = 40;
        world.equipment = Some(empty);
        step(&mut l, &world, 50);
        let run = l.run.as_ref().unwrap();
        assert!(run.server_empty && run.to_back_up.is_none());
        assert_eq!(run.stage, Stage::Apply);
        // The lasers refused three times: left out, not a failure loading the empty profile back.
        let mut now = 1000;
        for _ in 0..STRIKES {
            let orders = step(&mut l, &world, now);
            assert!(
                matches!(orders.as_slice(), [EquipOrder::Move(_)]),
                "{orders:?}"
            );
            world.equip_answer = Some((now + 5, false, "error_can_not_equip_to_slot".into()));
            now += 1000;
            step(&mut l, &world, now);
            now += 1000;
        }
        let orders = step(&mut l, &world, now);
        assert!(
            !orders.iter().any(|o| matches!(o, EquipOrder::Load(_))),
            "{orders:?}"
        );
        assert!(l.run.is_none() || l.run.as_ref().unwrap().stage != Stage::Rollback);
        assert!(l.applied.is_some());
        // On another game server (a jump), the refused lasers don't make the fit "not worn".
        l.joined();
        let plan = Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        let eq = world.equipment.clone().unwrap();
        let (want, _) = plan.resolve(&world, &eq);
        assert!(!steps(&want, &world, &eq, false).is_empty());
        assert!(l.open(&want, &world, &eq).is_empty());
    }

    #[test]
    fn the_best_ranks_by_base_and_upgrade_level_up_to_the_hulls_slots() {
        // An LF-3 at level 16 (175 × 1.08 = 189) beats none of the LF-4s (200), but an MP-1.
        let (world, eq) = leonov(&[
            (1, MP1, 0),
            (2, LF3, 16),
            (3, LF4, 0),
            (4, LF4, 0),
            (5, LF3, 0),
            (6, LF3, 2),
            (7, MP1, 0),
            (8, "equipment_generator_speed_g3n-7900", 0),
        ]);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Fill {},
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let (want, short) = resolve(&t, false, PVP, &world, &eq);
        // The Leonov takes 6: both LF-4, the LF-3s best first, then an MP-1.
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![3, 4, 2, 6, 5, 1]);
        assert!(short.is_empty());
        // Exactly 2: the two LF-4; ten asked: the hull's 6.
        let mut t = t;
        t.configs[0][0].count = LoadoutCount::Exactly { n: 2 };
        assert_eq!(
            resolve(&t, false, PVP, &world, &eq).0[&(0, On::Ship, "lasers")],
            vec![3, 4]
        );
        t.configs[0][0].count = LoadoutCount::Exactly { n: 10 };
        assert_eq!(
            resolve(&t, false, PVP, &world, &eq).0[&(0, On::Ship, "lasers")].len(),
            6
        );
    }

    #[test]
    fn rows_are_filled_in_order_each_getting_the_rest() {
        let (mut world, eq) = leonov(&[
            (1, LF4, 0),
            (2, LF4, 0),
            (3, LF4, 0),
            (4, LF3, 0),
            (5, LF3, 0),
            (6, MP1, 0),
        ]);
        let damage = |place, row| best(place, row, LoadoutStat::Damage, LoadoutCount::Fill {});
        // The drones first: four slots, the three LF-4 and an LF-3; the ship the rest.
        let t = LoadoutTemplate {
            configs: [
                vec![
                    damage(LoadoutPlace::Drones, "default"),
                    damage(LoadoutPlace::Ship, "lasers"),
                ],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let (want, short) = resolve(&t, false, PVP, &world, &eq);
        let drones: Vec<i64> = [50, 51]
            .iter()
            .flat_map(|d| want[&(0, On::Drone(*d), "default")].clone())
            .collect();
        assert_eq!(loots(&world, &drones), vec![LF4, LF4, LF4, LF3]);
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![5, 6]);
        assert_eq!(short, vec!["4 empty (ship lasers, config 1)"]);
        // The other way round: the drones still first.
        let t = LoadoutTemplate {
            configs: [t.configs[0].iter().rev().cloned().collect(), vec![]],
            ..t
        };
        let (want, _) = resolve(&t, false, PVP, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![5, 6]);
        // Named items before any best: the ship's LF-4s, the drones get the rest.
        let t = LoadoutTemplate {
            configs: [
                vec![
                    damage(LoadoutPlace::Drones, "default"),
                    named(LoadoutPlace::Ship, "lasers", &[LF4, LF4]),
                ],
                vec![],
            ],
            ..t
        };
        let (want, _) = resolve(&t, false, PVP, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![1, 2]);
        let drones: Vec<i64> = [50, 51]
            .iter()
            .flat_map(|d| want[&(0, On::Drone(*d), "default")].clone())
            .collect();
        assert_eq!(loots(&world, &drones), vec![LF4, LF3, LF3, MP1]);
        // A row's slots taken by one before it: Rest gets what's left of them.
        let generators = |stat, count| best(LoadoutPlace::Ship, "generators", stat, count);
        for id in 10..20 {
            let loot = if id < 14 {
                "equipment_generator_speed_g3n-7900"
            } else {
                "equipment_generator_shield_sg3n-b02"
            };
            let item = Item {
                loot: loot.into(),
                amount: 1,
                ..Item::default()
            };
            world.inventory.insert(id, item);
        }
        let t = LoadoutTemplate {
            configs: [
                vec![
                    generators(LoadoutStat::Speed, LoadoutCount::Exactly { n: 2 }),
                    generators(LoadoutStat::Shield, LoadoutCount::Fill {}),
                ],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let (want, _) = resolve(&t, false, PVP, &world, &eq);
        // The Leonov's 6 generators: 2 speed, 4 shield.
        assert_eq!(
            want[&(0, On::Ship, "generators")],
            vec![10, 11, 14, 15, 16, 17]
        );
    }

    #[test]
    fn named_items_go_by_preference_and_unknown_slots_by_the_row_now() {
        let (mut world, mut eq) = leonov(&[(1, LF4, 0), (2, LF3, 0), (3, LF3, 0), (4, MP1, 0)]);
        // LF-4 first, then LF-3s to fill: the ship's 6 lasers, two short of anything.
        let t = LoadoutTemplate {
            configs: [
                vec![LoadoutRow {
                    place: LoadoutPlace::Ship,
                    row: "lasers".into(),
                    asks: LoadoutAsk::Items {
                        items: vec![
                            LoadoutItem {
                                loot: LF4.into(),
                                count: Some(1),
                                ..Default::default()
                            },
                            LoadoutItem {
                                loot: LF3.into(),
                                ..Default::default()
                            },
                        ],
                    },
                    count: LoadoutCount::Fill {},
                }],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let (want, short) = resolve(&t, false, PVP, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![1, 2, 3]);
        assert_eq!(short, vec!["3 empty (ship lasers, config 1)"]);
        // A hull not in the table: as many as the row holds now.
        eq.loot = "ship_unknown".into();
        eq.configs[0].ship.insert("lasers", vec![4, 2]);
        let (want, _) = resolve(&t, false, PVP, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "lasers")], vec![1, 2]);
        // A drone of a type not known: its slots as it holds now.
        world.drone_kinds.clear();
        eq.configs[0].drones.insert((50, "default"), vec![4]);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Drones,
                    "default",
                    LoadoutStat::Damage,
                    LoadoutCount::Fill {},
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        let (want, _) = resolve(&t, false, PVP, &world, &eq);
        assert_eq!(want[&(0, On::Drone(50), "default")], vec![1]);
        assert!(want[&(0, On::Drone(51), "default")].is_empty());
    }

    #[test]
    fn a_captured_fit_is_worn_as_it_is() {
        let (mut world, mut eq) = leonov(&[
            (1, LF4, 0),
            (2, LF3, 0),
            (3, LF3, 0),
            (4, MP1, 0),
            (5, LF4, 3),
            (6, LF3, 0),
        ]);
        for item in world.inventory.values_mut() {
            item.hangar = 7;
        }
        eq.configs[0].ship.insert("lasers", vec![4, 2, 3]);
        eq.configs[0].drones.insert((50, "default"), vec![1]);
        eq.configs[0].drones.insert((51, "default"), vec![5, 6]);
        eq.configs[1].ship.insert("lasers", vec![1, 4]);
        eq.configs[1].pet.insert("lasers", vec![2]);
        world.equipment = Some(eq.clone());
        let t = capture(&world).unwrap();
        assert_eq!(
            (t.name.as_str(), t.hull.as_deref()),
            ("Leonov fit", Some("ship_leonov"))
        );
        assert_eq!(t.configs[0].len(), 2);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert!(short.is_empty(), "{short:?}");
        assert!(steps(&want, &world, &eq, false).is_empty());
        // Swapped: config 1's fit goes on config 2 and the other way round.
        let (want, _) = resolve(&t, true, OPEN, &world, &eq);
        assert_eq!(
            loots(&world, &want[&(1, On::Ship, "lasers")]),
            vec![MP1, LF3, LF3]
        );
    }

    fn cpu(loot: &str) -> String {
        format!("equipment_extra_cpu_{loot}")
    }

    /// An extras row asking for these, Fill.
    fn extras_row(items: Vec<LoadoutItem>) -> LoadoutTemplate {
        LoadoutTemplate {
            configs: [
                vec![LoadoutRow {
                    place: LoadoutPlace::Ship,
                    row: "extras".into(),
                    asks: LoadoutAsk::Items { items },
                    count: LoadoutCount::Fill {},
                }],
                vec![],
            ],
            ..LoadoutTemplate::default()
        }
    }

    fn plain(loot: &str) -> LoadoutItem {
        LoadoutItem {
            loot: loot.into(),
            ..Default::default()
        }
    }

    /// A Leonov owning these (id, loot), stored.
    fn owning(items: &[(i64, &str)]) -> (World, Equipment) {
        let list: Vec<(i64, &str, i32)> = items.iter().map(|&(id, l)| (id, l, 0)).collect();
        leonov(&list)
    }

    #[test]
    fn the_extras_row_keeps_what_is_fitted_and_adds_in_order_while_there_is_room() {
        let (world, mut eq) = owning(&[
            (1, &cpu("fb-x")),
            (2, &cpu("arol-x")),
            (3, &cpu("rllb-x")),
            (4, &cpu("ish-01")),
            (5, &cpu("arol-x")),
        ]);
        // FB-X fitted (not named), three slots wide.
        eq.configs[0].ship.insert("extras", vec![1]);
        eq.extras = [3, 0];
        let t = extras_row(vec![
            plain(&cpu("arol-x")),
            plain(&cpu("rllb-x")),
            plain(&cpu("ish-01")),
        ]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        // One AROL-X (of two), RLLB-X; ISH-01 the last, it yields; FB-X stays.
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 2, 3]);
        assert!(short.is_empty(), "{short:?}");
        let s = steps(&want, &world, &eq, false);
        assert!(s.iter().all(|s| s.equip), "nothing taken off: {s:?}");
        // The width not known: as many as asked, one of each.
        eq.extras = [0, 0];
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 2, 3, 4]);
    }

    #[test]
    fn the_extras_width_is_the_fits() {
        use orbiter_protocol::{HangarShipEquipmentCommand, Message};
        let mut world = World::default();
        world.apply(
            &Message::HangarShipEquipmentCommand(HangarShipEquipmentCommand {
                shipId: 100,
                extrasSlotsSize1: 3,
                extrasSlotsSize2: 13,
                ..Default::default()
            }),
            0,
        );
        assert_eq!(world.equipment.unwrap().extras, [3, 13]);
    }

    #[test]
    fn the_drones_designs_and_the_pets_slots_are_read() {
        use orbiter_protocol::{
            HangarDroneEquipmentMsg, HangarShipEquipmentCommand, HangarShipPetView,
            HangarShipsCommand, Message, SingleDroneEquipmentMsg,
        };
        let mut world = World::default();
        let drone = SingleDroneEquipmentMsg {
            droneId: 7,
            defaults: vec![1, 2],
            design: vec![3],
            ..Default::default()
        };
        let set = HangarDroneEquipmentMsg {
            setId: 1,
            setDroneEquipment: vec![Some(Box::new(drone))],
            ..Default::default()
        };
        world.apply(
            &Message::HangarShipEquipmentCommand(HangarShipEquipmentCommand {
                shipId: 100,
                droneConfigs: vec![Some(Box::new(set))],
                ..Default::default()
            }),
            0,
        );
        let fit = &world.equipment.as_ref().unwrap().configs[0];
        assert_eq!(row_of(fit, On::Drone(7), "default"), [1, 2]);
        assert_eq!(row_of(fit, On::Drone(7), "design"), [3]);
        let pet = HangarShipPetView {
            maxGearSlots: 3,
            maxProtocolSlots: 4,
            ..Default::default()
        };
        world.apply(
            &Message::HangarShipsCommand(HangarShipsCommand {
                petView: Some(Box::new(pet)),
                ..Default::default()
            }),
            0,
        );
        assert_eq!(world.pet_slots["gears"], 3);
        assert_eq!(world.pet_slots["protocols"], 4);
    }

    #[test]
    fn a_slot_cpu_goes_on_first_and_widens_the_row() {
        let (world, mut eq) = owning(&[
            (1, &cpu("fb-x")),
            (2, &cpu("sle-01")),
            (3, &cpu("sle-03")),
            (4, &cpu("arol-x")),
            (5, &cpu("rllb-x")),
            (6, &cpu("ish-01")),
        ]);
        eq.configs[0].ship.insert("extras", vec![1]);
        eq.extras = [2, 0];
        // The slot CPU named last: still first, the best owned (SLE-03, +6).
        let t = extras_row(vec![
            plain(&cpu("arol-x")),
            plain(&cpu("rllb-x")),
            plain(&cpu("ish-01")),
            plain(SLOT_CPU_ANY),
        ]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3, 4, 5, 6]);
        // 2 + 6 wide, 5 held.
        assert_eq!(short, vec!["3 empty (ship extras, config 1)"]);
        // Moved on a step before the rest.
        let s: Vec<_> = (steps(&want, &world, &eq, false).into_iter())
            .filter(|s| s.config == 0)
            .map(|s| s.items)
            .collect();
        assert_eq!(s, vec![vec![3], vec![4, 5, 6]]);
        // The best fitted: none added.
        eq.configs[0].ship.insert("extras", vec![1, 3]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3]);
    }

    #[test]
    fn a_slot_cpu_won_later_makes_room_on_a_full_row() {
        let (world, mut eq) = owning(&[
            (1, &cpu("rllb-x")),
            (2, &cpu("arol-x")),
            (3, "equipment_extra_repbot_rep-4"),
            (4, &cpu("sle-02")),
            (5, &cpu("ajp-01")),
            (6, "equipment_extra_cpu_g3x-crgo-x"),
        ]);
        // Fitted full (3 of 3) before the SLE-02 was owned.
        eq.configs[0].ship.insert("extras", vec![1, 2, 3]);
        eq.extras = [3, 0];
        let t = extras_row(vec![
            plain(SLOT_CPU_ANY),
            plain(&cpu("rllb-x")),
            plain(&cpu("arol-x")),
            plain(&cpu("ajp-01")),
            plain("equipment_extra_repbot_rep-4"),
            plain("equipment_extra_cpu_g3x-crgo-x"),
        ]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        let mut got = want[&(0, On::Ship, "extras")].clone();
        got.sort_unstable();
        assert_eq!(got, vec![1, 2, 3, 4, 5, 6], "{short:?}");
        assert!(!steps(&want, &world, &eq, false).is_empty());
    }

    #[test]
    fn a_tiered_extra_named_takes_the_best_of_its_family_owned_when_none_is_fitted() {
        let (world, mut eq) = owning(&[
            (1, "equipment_extra_repbot_rep-2"),
            (2, "equipment_extra_repbot_rep-1"),
            (3, &cpu("jp-01")),
            (4, &cpu("arol-x")),
        ]);
        eq.extras = [3, 0];
        // The stock presets name the REP-4 and AJP-01; a new account owns a REP-2 and a JP-01.
        let t = extras_row(vec![
            plain("equipment_extra_repbot_rep-4"),
            plain(&cpu("ajp-01")),
            plain(&cpu("arol-x")),
        ]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3, 4]);
        // One of the family fitted: no second.
        eq.configs[0].ship.insert("extras", vec![2]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![2, 3, 4]);
    }

    #[test]
    fn the_hangar_list_adds_items_the_inventory_doesnt_know_yet() {
        use orbiter_protocol::{
            HangarShipEquipmentInventoryItem, HangarShipsCommand, InventoryItemPack, Message,
        };
        let mut world = World::default();
        let item = |id, loot: &str, hangar| {
            Some(Box::new(HangarShipEquipmentInventoryItem {
                itemid: id,
                lootId: loot.into(),
                itemCount: 1,
                hangarId: hangar,
                ..Default::default()
            }))
        };
        let roster = |hangar| {
            Message::HangarShipsCommand(HangarShipsCommand {
                items: vec![Some(Box::new(InventoryItemPack {
                    items: vec![item(7, "equipment_weapon_laser_lf-1", hangar)],
                }))],
                ..Default::default()
            })
        };
        world.apply(&roster(9), 0);
        assert_eq!(world.inventory[&7].loot, "equipment_weapon_laser_lf-1");
        assert_eq!(world.inventory[&7].hangar, 9);
        // Its ship cleared: free, as the next roster says.
        world.apply(&roster(0), 10);
        assert_eq!(world.inventory[&7].hangar, 0);
    }

    #[test]
    fn a_lower_slot_cpu_is_swapped_for_a_better_one_owned() {
        let (world, mut eq) = owning(&[
            (1, &cpu("fb-x")),
            (2, &cpu("sle-01")),
            (3, &cpu("sle-03")),
            (4, &cpu("arol-x")),
            (5, &cpu("sle-02")),
        ]);
        // SLE-01 and FB-X fitted, the row full at 2 wide.
        eq.configs[0].ship.insert("extras", vec![1, 2]);
        eq.extras = [2, 0];
        let t = extras_row(vec![plain(SLOT_CPU_ANY), plain(&cpu("arol-x"))]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        // SLE-03 in SLE-01's place: 2 - 2 + 6 wide, then AROL-X.
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3, 4]);
        assert_eq!(short, vec!["3 empty (ship extras, config 1)"]);
        // SLE-01 off, SLE-03 on before the rest; FB-X stays.
        let s: Vec<_> = (steps(&want, &world, &eq, false).into_iter())
            .filter(|s| s.config == 0)
            .map(|s| (s.equip, s.items))
            .collect();
        assert_eq!(s, vec![(false, vec![2]), (true, vec![3]), (true, vec![4])]);
        // SLE-02 named: better than the SLE-01 fitted, so it goes on.
        let t = extras_row(vec![plain(&cpu("sle-02"))]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 5]);
        // Named last: still swapped first, and the room it opens taken.
        let t = extras_row(vec![plain(&cpu("arol-x")), plain(SLOT_CPU_ANY)]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3, 4]);
        // SLE-03 fitted: a lower one is never swapped in.
        eq.configs[0].ship.insert("extras", vec![1, 3]);
        let t = extras_row(vec![plain(&cpu("sle-02")), plain(SLOT_CPU_ANY)]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3]);
    }

    #[test]
    fn every_stock_scenario_translates_and_resolves() {
        let stock = stock();
        assert_eq!(stock.len(), 24);
        let by = |name: &str| {
            (stock.iter())
                .find(|t| t.name == format!("{STOCK_PREFIX}{name}"))
                .unwrap_or_else(|| panic!("{name}"))
        };
        for t in stock {
            assert!(t.name.len() <= 60, "{}", t.name);
            assert!(t.hull.is_none());
            for rows in &t.configs {
                assert!(rows.iter().all(|r| token(r).is_some()), "{}", t.name);
                let has = |place, row: &str| rows.iter().any(|r| r.place == place && r.row == row);
                for row in [
                    "lasers",
                    "generators",
                    "heavy_guns",
                    "cannons",
                    "extras",
                    "drives",
                    "ship_upgrades",
                ] {
                    assert!(has(LoadoutPlace::Ship, row), "{} {row}", t.name);
                }
                for (place, row) in [
                    (LoadoutPlace::Drones, "default"),
                    (LoadoutPlace::Drones, "design"),
                    (LoadoutPlace::Pet, "gears"),
                    (LoadoutPlace::Pet, "protocols"),
                ] {
                    assert!(has(place, row), "{} {row}", t.name);
                }
            }
        }
        let best = |place, row: &str, stat, count| LoadoutRow {
            place,
            row: row.into(),
            asks: LoadoutAsk::Best { stat },
            count,
        };
        use LoadoutCount::{Exactly, Fill};
        use LoadoutPlace::{Drones, Pet, Ship};
        use LoadoutStat::*;
        let farming = by("Farming: open maps");
        let rows = |config: &[LoadoutRow], place, row: &str| -> Vec<LoadoutRow> {
            (config.iter())
                .filter(|r| r.place == place && r.row == row)
                .cloned()
                .collect()
        };
        // Config 1: ten speed then shields; every drone slot a laser.
        assert_eq!(
            rows(&farming.configs[0], Ship, "generators"),
            vec![
                best(Ship, "generators", Speed, Exactly { n: 10 }),
                best(Ship, "generators", Shield, Fill {}),
            ]
        );
        assert_eq!(
            rows(&farming.configs[0], Drones, "default"),
            vec![best(Drones, "default", Damage, Fill {})]
        );
        // Config 2: shielded speed, four lasers then shields on the drones.
        assert_eq!(
            rows(&farming.configs[1], Ship, "generators"),
            vec![best(Ship, "generators", Speed, Fill {})]
        );
        assert_eq!(
            rows(&farming.configs[1], Drones, "default"),
            vec![
                best(Drones, "default", Damage, Exactly { n: 4 }),
                best(Drones, "default", Shield, Fill {}),
            ]
        );
        // The P.E.T.: lasers and shields (its heat ranks nothing).
        assert_eq!(
            rows(&farming.configs[0], Pet, "generators"),
            vec![best(Pet, "generators", Shield, Fill {})]
        );
        assert!(rows(&farming.configs[0], Pet, "heat").is_empty());
        assert_eq!(
            rows(&farming.configs[0], Ship, "extras")[0].asks,
            LoadoutAsk::Items {
                items: stock_cpus("all")
            }
        );
        // PvP: its CPUs, the smart bomb among them; the tank all shields.
        let pvp = by("PvP: tank");
        let LoadoutAsk::Items { items } = &rows(&pvp.configs[0], Ship, "extras")[0].asks else {
            panic!("items");
        };
        assert!(items.iter().any(|i| i.loot == cpu("smb-01")));
        assert_eq!(
            rows(&pvp.configs[0], Ship, "generators"),
            vec![best(Ship, "generators", Shield, Fill {})]
        );
        // A child: its parent's config 1, its own config 2.
        let child = by("Farming: open maps · speed");
        assert_eq!(child.configs[0], farming.configs[0]);
        // Modules: the families and what they value besides; the scenario's context.
        let modules = |t: &LoadoutTemplate, config: usize| match &rows(
            &t.configs[config],
            Ship,
            "ship_upgrades",
        )[0]
        .asks
        {
            LoadoutAsk::Modules {
                families,
                secondary,
            } => {
                assert!(
                    families
                        .iter()
                        .all(|f| equipment_rank::families().contains(f)),
                    "{families:?}"
                );
                (families.join(" "), secondary.clone().unwrap_or_default())
            }
            _ => panic!("modules"),
        };
        let pair = |f: &str, s: &str| (f.to_owned(), s.to_owned());
        assert_eq!(modules(farming, 0), pair("ANY(dmg)", "pve"));
        assert_eq!(modules(farming, 1), pair("DMG(npc) SPC(pen) HP SHD", "pve"));
        assert_eq!(
            modules(by("Gates"), 1),
            pair("ANY(honour) SPC(pen) DMG HP SHD", "honour")
        );
        assert_eq!(
            modules(by("Station siege"), 0),
            pair("DMG HP SPC(pen) SHD", "")
        );
        assert_eq!(farming.context, Some(LoadoutContext::NpcOpen));
        assert_eq!(pvp.context, Some(LoadoutContext::Pvp));
        assert_eq!(child.context, Some(LoadoutContext::NpcOpen));
        // The QFC: any core, by the rolls for NPCs.
        let LoadoutAsk::Items { items } = &rows(&farming.configs[0], Ship, QFC)[0].asks else {
            panic!("items");
        };
        assert_eq!(items[0].loot, "*");
        assert_eq!(
            items[0].rolls,
            ["DAMAGE|DMG_NPC", "SHIELD_PENETRATION", "HITPOINTS"]
        );
        // Designs, gears and protocols by name, best first.
        let LoadoutAsk::Items { items } = &rows(&farming.configs[0], Drones, "design")[0].asks
        else {
            panic!("items");
        };
        assert_eq!(items[0].loot, "drone_designs_cerberus-inferno");
        assert_eq!(items.len(), 10);
        let LoadoutAsk::Items { items } = &rows(&farming.configs[1], Pet, "protocols")[0].asks
        else {
            panic!("items");
        };
        assert_eq!(items[0].loot, "equipment_aiprotocol_ai-r1");
        assert_eq!(items[0].count, None);
        // Each resolves on a Leonov owning a bit of everything.
        let (mut world, mut eq) = owning(&[
            (1, LF4),
            (2, LF3),
            (3, "equipment_generator_speed_g3n-7900"),
            (4, "equipment_generator_shield_sg3n-b02"),
            (5, "equipment_weapon_rocketlauncher_hydra"),
            (6, &cpu("sle-04")),
            (7, &cpu("fb-x")),
            (8, "equipment_shipupgrade_dmg-a01"),
            (9, "equipment_shipupgrade_hp-a01"),
            (11, "equipment_shipupgrade_spc-a01"),
            (12, "drone_designs_spartan"),
            (13, "drone_designs_spartan"),
            (14, "equipment_petgear_g-rep1"),
            (15, "equipment_aiprotocol_ai-al1"),
            (16, "equipment_aiprotocol_ai-r1"),
        ]);
        world.pet_slots = BTreeMap::from([("gears", 2), ("protocols", 2)]);
        eq.configs[0].drones.insert((50, "design"), vec![]);
        world.equipment = Some(eq.clone());
        for t in stock {
            let (want, short) = resolve(t, false, OPEN, &world, &eq);
            assert!(
                short.iter().all(|s| s.contains("empty")),
                "{}: {short:?}",
                t.name
            );
            assert_eq!(want[&(0, On::Ship, "heavy_guns")], vec![5], "{}", t.name);
            assert_eq!(want[&(0, On::Ship, "extras")], vec![6, 7], "{}", t.name);
            // The Leonov's three modules, one of each owned.
            let mut fitted = want[&(0, On::Ship, "ship_upgrades")].clone();
            fitted.sort();
            assert_eq!(fitted, vec![8, 9, 11], "{}", t.name);
            // Spartans on both drones: every list has it.
            assert_eq!(want[&(0, On::Drone(50), "design")], vec![12], "{}", t.name);
            assert_eq!(want[&(0, On::Drone(51), "design")], vec![13], "{}", t.name);
            assert_eq!(want[&(0, On::Pet, "gears")], vec![14], "{}", t.name);
            assert!(want[&(0, On::Pet, "protocols")].len() <= 1, "{}", t.name);
            assert!(
                preview(
                    t,
                    ModuleKind::Patrol,
                    &AutoLoadoutSettings::default(),
                    &world
                )
                .is_some()
            );
        }
    }

    #[test]
    fn the_cpu_preset_asks_for_the_auto_cpus_by_the_plan() {
        let (world, mut eq) = owning(&[
            (1, &cpu("rg-sl")),
            (2, &cpu("ags-x")),
            (3, &cpu("rok-t01")),
            (10, "equipment_weapon_cannon_c-helios"),
        ]);
        let preset = extras_row(stock_cpus("all"));
        // A cannon fitted, no drive: RG-SL; no AGS-X, so the rocket turbo.
        eq.configs[0].ship.insert("cannons", vec![10]);
        let (want, _) = resolve(&preset, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3]);
        // A drive too (the fit's, the template has no row for it): both, no rocket turbo.
        eq.configs[0].ship.insert("drives", vec![10]);
        let (want, _) = resolve(&preset, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 2]);
        // The template empties the cannons (a row asking for none it has): no RG-SL.
        let mut t = preset.clone();
        let none = LoadoutRow {
            place: LoadoutPlace::Ship,
            row: "cannons".into(),
            asks: LoadoutAsk::Items { items: vec![] },
            count: LoadoutCount::Fill {},
        };
        t.configs[0].insert(0, none);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![2, 3]);
        // Nothing owned of a preset without counts: not short.
        let (_, short) = resolve(&preset, false, OPEN, &World::default(), &eq);
        assert!(short.is_empty(), "{short:?}");
    }

    #[test]
    fn the_best_launcher_goes_by_the_ladder() {
        let (world, mut eq) = owning(&[
            (1, "equipment_weapon_rocketlauncher_hst-1"),
            (2, "equipment_weapon_rocketlauncher_triskelion"),
            (3, "equipment_weapon_rocketlauncher_hydra"),
            (4, LF4),
        ]);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "heavy_guns",
                    LoadoutStat::Launcher,
                    LoadoutCount::Fill {},
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        // The Leonov's one: the Hydra.
        assert_eq!(
            resolve(&t, false, OPEN, &world, &eq).0[&(0, On::Ship, "heavy_guns")],
            vec![3]
        );
        // More slots: the ladder, then any other launcher.
        eq.loot = "ship_unknown".into();
        let mut t = t;
        t.configs[0][0].count = LoadoutCount::Exactly { n: 4 };
        assert_eq!(
            resolve(&t, false, OPEN, &world, &eq).0[&(0, On::Ship, "heavy_guns")],
            vec![3, 1, 2]
        );
    }

    #[test]
    fn the_best_is_offered_where_it_ranks() {
        let cat = catalogue();
        let stats = |place, row: &str| {
            (cat.best.iter())
                .find(|b| b.place == place && b.row == row)
                .map(|b| b.stats.clone())
                .unwrap()
        };
        use LoadoutStat::*;
        assert_eq!(stats(LoadoutPlace::Ship, "lasers"), vec![Damage]);
        assert_eq!(stats(LoadoutPlace::Ship, "generators"), vec![Shield, Speed]);
        assert_eq!(stats(LoadoutPlace::Ship, "heavy_guns"), vec![Launcher]);
        assert!(stats(LoadoutPlace::Ship, "extras").is_empty());
        assert_eq!(
            stats(LoadoutPlace::Drones, "default"),
            vec![Damage, Shield, Speed]
        );
        assert_eq!(cat.cpus.len(), 14);
    }

    #[test]
    fn the_preview_counts_each_rows_items_by_kind() {
        use crate::api::{LoadoutPick, LoadoutRowPreview};
        let (mut world, eq) = leonov(&[
            (1, LF4, 0),
            (2, LF3, 0),
            (3, LF4, 0),
            (4, LF3, 0),
            (5, LF3, 0),
        ]);
        let t = LoadoutTemplate {
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Fill {},
                )],
                vec![],
            ],
            context: Some(PVP),
            ..LoadoutTemplate::default()
        };
        assert!(
            preview(
                &t,
                ModuleKind::Patrol,
                &AutoLoadoutSettings::default(),
                &world
            )
            .is_none()
        );
        world.equipment = Some(eq);
        let p = preview(
            &t,
            ModuleKind::Patrol,
            &AutoLoadoutSettings::default(),
            &world,
        )
        .unwrap();
        assert_eq!(p.ship, "ship_leonov");
        let pick = |loot: &str, n| LoadoutPick {
            loot: loot.into(),
            n,
            rolls: String::new(),
        };
        assert_eq!(
            p.rows,
            [
                vec![LoadoutRowPreview {
                    items: vec![pick(LF4, 2), pick(LF3, 3)],
                    short: 1,
                }],
                vec![],
            ]
        );
    }

    fn modules_row(families: &[&str], count: LoadoutCount) -> LoadoutTemplate {
        let row = LoadoutRow {
            place: LoadoutPlace::Ship,
            row: "ship_upgrades".into(),
            asks: LoadoutAsk::Modules {
                families: families.iter().map(|f| (*f).to_owned()).collect(),
                secondary: Some("pve".into()),
            },
            count,
        };
        LoadoutTemplate {
            configs: [vec![row], vec![]],
            ..LoadoutTemplate::default()
        }
    }

    #[test]
    fn modules_go_one_per_colour_by_their_rolls_in_the_families_order() {
        let module = |kind: &str| format!("equipment_shipupgrade_{kind}");
        let (mut world, mut eq) = owning(&[
            (1, &module("dmg-a01")),
            (2, &module("dmg-x1")),
            (3, &module("hp-a01")),
            (4, &module("shd-a01")),
            (5, &module("spc-x1")),
            (6, LF4),
            (7, &module("shd-x2")),
        ]);
        for (id, rolls) in [
            (1, "DAMAGE,5"),
            (2, "DMG_NPC,12"),
            (3, "HITPOINTS,20"),
            (4, "SHIELD,10"),
            (5, "SHIELD_PENETRATION,6"),
            (7, "SHIELD,30;SPEED,-4"),
        ] {
            world.rolls.insert(id, crate::game::world::rolls(rolls));
        }
        let ups = |t: &LoadoutTemplate, ctx, world: &World, eq: &Equipment| {
            resolve(t, false, ctx, world, eq).0[&(0, On::Ship, "ship_upgrades")].clone()
        };
        // The Leonov's three: the NPC damage module (12 against 5), the shield (the better one
        // slows: never), the penetration module.
        let t = modules_row(&["DMG", "SHD", "SPC(pen)", "HP"], LoadoutCount::Fill {});
        assert_eq!(ups(&t, OPEN, &world, &eq), vec![2, 4, 5]);
        // In PvP NPC damage counts nothing.
        assert_eq!(ups(&t, LoadoutContext::Pvp, &world, &eq), vec![1, 4, 5]);
        // Only the families listed.
        let t = modules_row(&["SHD"], LoadoutCount::Fill {});
        assert_eq!(ups(&t, OPEN, &world, &eq), vec![4]);
        // So many only.
        let t = modules_row(&["HP", "DMG"], LoadoutCount::Exactly { n: 1 });
        assert_eq!(ups(&t, OPEN, &world, &eq), vec![3]);
        // A row before it took a colour: not again.
        let mut t = modules_row(&["DMG", "HP"], LoadoutCount::Fill {});
        let first = named(LoadoutPlace::Ship, "ship_upgrades", &[&module("dmg-a01")]);
        t.configs[0].insert(0, first);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "ship_upgrades")], vec![1, 3]);
        assert!(short.iter().all(|s| s.contains("empty")), "{short:?}");
        // Rolls not known: by colour, the one fitted kept over another.
        world.rolls.clear();
        eq.configs[0].ship.insert("ship_upgrades", vec![2]);
        let t = modules_row(&["DMG", "SHD", "SPC(pen)", "HP"], LoadoutCount::Fill {});
        assert_eq!(ups(&t, OPEN, &world, &eq), vec![2, 4, 5]);
        // None owned: the row empty.
        let (want, _) = resolve(&t, false, OPEN, &World::default(), &eq);
        assert!(want[&(0, On::Ship, "ship_upgrades")].is_empty());
    }

    #[test]
    fn set_lasers_are_held_for_the_ship_where_the_set_adds() {
        const OS: &str = "equipment_weapon_laser_os-l";
        const PR: &str = "equipment_weapon_laser_pr-l";
        // A Leonov (6 lasers), two Iris (4 slots): 4 Odysseus, 6 LF-4.
        let mut lasers: Vec<(i64, &str, i32)> = (1..=4).map(|i| (i, OS, 0)).collect();
        lasers.extend((5..=10).map(|i| (i, LF4, 0)));
        let (world, eq) = leonov(&lasers);
        let t = LoadoutTemplate {
            configs: [
                vec![
                    best(
                        LoadoutPlace::Drones,
                        "default",
                        LoadoutStat::Damage,
                        LoadoutCount::Fill {},
                    ),
                    best(
                        LoadoutPlace::Ship,
                        "lasers",
                        LoadoutStat::Damage,
                        LoadoutCount::Fill {},
                    ),
                ],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        // The drones first, but the Odysseus stay for the ship: its row with them (4 × 220 ×
        // 1.21 + 2 × 200) beats six LF-4.
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        let ship = loots(&world, &want[&(0, On::Ship, "lasers")]);
        assert_eq!(ship.iter().filter(|l| *l == OS).count(), 4);
        let drones: Vec<i64> = [50, 51]
            .iter()
            .flat_map(|d| want[&(0, On::Drone(*d), "default")].clone())
            .collect();
        assert!(loots(&world, &drones).iter().all(|l| l == LF4));
        // No set (Prometheus): drones first, the best there.
        let mut lasers: Vec<(i64, &str, i32)> = (1..=4).map(|i| (i, PR, 0)).collect();
        lasers.extend((5..=10).map(|i| (i, LF4, 0)));
        let (world, eq) = leonov(&lasers);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        let drones: Vec<i64> = [50, 51]
            .iter()
            .flat_map(|d| want[&(0, On::Drone(*d), "default")].clone())
            .collect();
        assert!(loots(&world, &drones).iter().all(|l| l == PR));
    }

    #[test]
    fn the_qfc_takes_a_core_of_each_type_by_its_rolls_and_is_never_sent() {
        let core = |c: &str| format!("equipment_core_{c}");
        let (mut world, mut eq) = owning(&[
            (1, &core("ax-10")),
            (2, &core("ax-20")),
            (3, &core("df-10")),
            (4, &core("df-20")),
        ]);
        eq.loot = "ship_orcus".into();
        for (id, rolls) in [
            (1, "DAMAGE,5;HITPOINTS,3"),
            (2, "DMG_NPC,9"),
            (3, "HITPOINTS,2"),
            (4, "SHIELD_PENETRATION,1;HITPOINTS,1"),
        ] {
            world.rolls.insert(id, crate::game::world::rolls(rolls));
        }
        let t = stock()
            .iter()
            .find(|t| t.name.ends_with("Farming: open maps"))
            .unwrap();
        let qfc = LoadoutTemplate {
            configs: [
                t.configs[0]
                    .iter()
                    .filter(|r| r.row == QFC)
                    .cloned()
                    .collect(),
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        // Two rolls carried before one; one of each type.
        let (want, short) = resolve(&qfc, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, QFC)], vec![1, 4]);
        assert!(short.is_empty(), "{short:?}");
        assert!(steps(&want, &world, &eq, false).is_empty());
        // The preview says them with their rolls.
        world.equipment = Some(eq.clone());
        let p = preview(
            &qfc,
            ModuleKind::Patrol,
            &AutoLoadoutSettings::default(),
            &world,
        )
        .unwrap();
        assert_eq!(p.rows[0][0].items[0].rolls, "DAMAGE 5, HITPOINTS 3");
    }

    fn design_row(designs: &[&str]) -> LoadoutTemplate {
        let row = LoadoutRow {
            place: LoadoutPlace::Drones,
            row: "design".into(),
            asks: LoadoutAsk::Items {
                items: designs.iter().map(|d| plain(d)).collect(),
            },
            count: LoadoutCount::Fill {},
        };
        LoadoutTemplate {
            configs: [vec![row], vec![]],
            ..LoadoutTemplate::default()
        }
    }

    #[test]
    fn drone_designs_the_first_for_every_drone_else_mixed_by_copies() {
        const HAVOC: &str = "drone_designs_havoc";
        const HERCULES: &str = "drone_designs_hercules";
        const SPARTAN: &str = "drone_designs_spartan";
        let (mut world, mut eq) = owning(&[
            (1, HAVOC),
            (2, HERCULES),
            (3, HERCULES),
            (4, SPARTAN),
            (5, SPARTAN),
        ]);
        world.drones = vec![50, 51, 52];
        let design = |want: &Want| -> Vec<i64> {
            (want.iter())
                .filter(|((c, _, row), _)| *c == 0 && *row == "design")
                .flat_map(|(_, ids)| ids.clone())
                .collect()
        };
        // None covers three drones: the most copies first (Spartan before Hercules, in the
        // list's order), then the rest.
        let t = design_row(&[HAVOC, SPARTAN, HERCULES]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(design(&want), vec![4, 5, 2]);
        assert!(short.is_empty(), "{short:?}");
        // Two drones: Spartan, the first in the list both can wear, though Havoc's before it.
        world.drones = vec![50, 51];
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(design(&want), vec![4, 5]);
        // None of the list owned: left as it is, not short.
        eq.configs[0].drones.insert((51, "design"), vec![1]);
        let t = design_row(&["drone_designs_cerberus"]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(design(&want), vec![1]);
        assert!(short.is_empty(), "{short:?}");
        // A design goes in one drone's design slot.
        let s = steps(&want, &world, &eq, false);
        assert!(s.is_empty(), "{s:?}");
    }

    #[test]
    fn pet_gears_one_each_and_protocols_to_fill_its_slots() {
        const REP: &str = "equipment_petgear_g-rep1";
        const AL: &str = "equipment_aiprotocol_ai-al1";
        let (mut world, eq) = owning(&[
            (1, REP),
            (2, REP),
            (3, "equipment_petgear_g-el1"),
            (4, AL),
            (5, AL),
            (6, AL),
        ]);
        let pet = |row: &str, loots: &[&str]| LoadoutRow {
            place: LoadoutPlace::Pet,
            row: row.into(),
            asks: LoadoutAsk::Items {
                items: loots.iter().map(|l| plain(l)).collect(),
            },
            count: LoadoutCount::Fill {},
        };
        let t = LoadoutTemplate {
            configs: [
                vec![
                    pet(
                        "gears",
                        &[REP, "equipment_petgear_g-hpl1", "equipment_petgear_g-el1"],
                    ),
                    pet("protocols", &[AL]),
                ],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        // Slots not known: as many as fitted now (none).
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert!(want[&(0, On::Pet, "gears")].is_empty());
        // The P.E.T.'s slots: one G-REP of two, G-EL; two protocols, all its slots.
        world.pet_slots = BTreeMap::from([("gears", 4), ("protocols", 2)]);
        let (want, short) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Pet, "gears")], vec![1, 3]);
        assert_eq!(want[&(0, On::Pet, "protocols")], vec![4, 5]);
        assert_eq!(short, vec!["2 empty (P.E.T. gears, config 1)"]);
        // A move per row, all its items in one.
        let s = steps(&want, &world, &eq, false);
        let rows: Vec<_> = s.iter().map(|s| (s.on, s.row, s.items.clone())).collect();
        assert_eq!(
            rows,
            [
                (On::Pet, "gears", vec![1, 3]),
                (On::Pet, "protocols", vec![4, 5])
            ]
        );
    }

    #[test]
    fn a_pet_or_drone_list_not_taken_whole_goes_one_item_a_move_on_its_row() {
        let step = |on, row, items: &[i64]| Step {
            config: 0,
            on,
            row,
            equip: true,
            items: items.to_vec(),
        };
        let gears = step(On::Pet, "gears", &[1, 2]);
        let mut run = Run {
            steps: vec![
                step(On::Ship, "lasers", &[7, 8]),
                gears.clone(),
                step(On::Pet, "protocols", &[3, 4]),
                step(On::Pet, "gears", &[5, 6]),
            ],
            next: 1,
            ..Run::new(1, 0)
        };
        // The ship's rows and single items aren't split.
        let lasers = run.steps[0].clone();
        assert!(!single_file(&mut run, &lasers, "refused"));
        assert!(!single_file(
            &mut run,
            &step(On::Pet, "gears", &[1]),
            "refused"
        ));
        assert!(single_file(&mut run, &gears, "refused"));
        let rows: Vec<_> = (run.steps.iter())
            .map(|s| (s.row, s.items.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("lasers", vec![7, 8]),
                ("gears", vec![1]),
                ("gears", vec![2]),
                ("protocols", vec![3, 4]),
                ("gears", vec![5]),
                ("gears", vec![6]),
            ]
        );
        // A drone's additions are one move, its removals one item a move.
        let (world, mut eq) = owning(&[]);
        eq.configs[0].drones.insert((9, "default"), vec![13, 14]);
        let want = BTreeMap::from([((0, On::Drone(9), "default"), vec![11, 12])]);
        let s = steps(&want, &world, &eq, false);
        let moves: Vec<_> = s.iter().map(|s| (s.equip, s.items.clone())).collect();
        assert_eq!(
            moves,
            [(false, vec![13]), (false, vec![14]), (true, vec![11, 12])]
        );
    }

    #[test]
    fn palladiums_sell_ship_is_left_as_it_is_unless_given_a_template() {
        use orbiter_protocol::ShipInitializationCommand;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 51,
            ..Default::default()
        });
        (world.hangars, world.hangar) = (vec![(1, String::new()), (2, String::new())], Some(2));
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.auto_loadout;
        let fit = template(&["lf-4"]);
        (s.enabled, s.template, s.settle_s) = (true, Some(fit.name.clone()), 0);
        profile.module = ModuleKind::Palladium;
        (
            profile.palladium.sell_hangars,
            profile.palladium.collect_hangars,
        ) = (vec![2], vec![1]);
        let mut exit = GateExit::default();
        let mut tick = |world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            AutoLoadout::default().tick(
                &mut Travel::new(1),
                &mut exit,
                world,
                profile,
                "p",
                Some(&fit),
                &Atlas::known(),
                1000,
                &mut orders,
            );
            exit.wants_exit()
        };
        // The sell ship: not due, so the gate run isn't asked to leave.
        assert!(!tick(&world, &profile));
        // The collect ship, or another module: due.
        world.hangar = Some(1);
        assert!(tick(&world, &profile));
        // The sell ship given its own template: that one is put on it.
        world.hangar = Some(2);
        profile.palladium.sell_loadout = Some(fit.name.clone());
        assert!(tick(&world, &profile));
        profile.palladium.sell_loadout = Some("another".into());
        assert!(!tick(&world, &profile));
        profile.palladium.sell_loadout = None;
        profile.module = ModuleKind::default();
        assert!(tick(&world, &profile));
    }

    #[test]
    fn due_in_a_galaxy_gate_it_asks_the_run_to_leave_if_allowed() {
        use orbiter_protocol::ShipInitializationCommand;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 51,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.auto_loadout;
        let fit = template(&["lf-4"]);
        (s.enabled, s.template, s.settle_s) = (true, Some(fit.name.clone()), 0);
        let mut al = AutoLoadout::default();
        let mut exit = GateExit::default();
        let mut tick = |al: &mut AutoLoadout, world: &World, profile: &Profile| {
            let mut orders = Orders::default();
            let free = al.tick(
                &mut Travel::new(1),
                &mut exit,
                world,
                profile,
                "p",
                Some(&fit),
                &Atlas::known(),
                1000,
                &mut orders,
            );
            (free, exit.wants_exit())
        };
        assert_eq!(tick(&mut al, &world, &profile), (true, true));
        // What it waits on, for the map.
        assert_eq!(
            al.waiting(),
            Some("'' is due, but we're inside GG α, asked it to leave at the next exit portal")
        );
        // Leave gate early off: the run finishes.
        profile.behaviours.auto_loadout.leave_gate_early = false;
        assert_eq!(tick(&mut al, &world, &profile), (true, false));
        // Out of the gate: no longer asked.
        profile.behaviours.auto_loadout.leave_gate_early = true;
        assert_eq!(tick(&mut al, &world, &profile), (true, true));
        world.map_id = Some(1);
        assert!(!tick(&mut al, &world, &profile).1);
        // Off: nothing to wait on.
        profile.behaviours.auto_loadout.enabled = false;
        tick(&mut al, &world, &profile);
        assert_eq!(al.waiting(), None);
    }

    #[test]
    fn the_nearest_base_is_docked_at_x8_or_the_pirate_station_too() {
        use orbiter_protocol::{Message, ShipInitializationCommand};
        let on = |map| {
            let mut world = World::default();
            let init = ShipInitializationCommand {
                mapId: map,
                factionId: 3,
                ..Default::default()
            };
            world.apply(&Message::ShipInitializationCommand(init), 0);
            world
        };
        let atlas = Atlas::known();
        // VRU: on 3-7, 3-8 (28); on 3-2, 3-1 (9); on 3-8 itself, there; on 5-1, the 5-2 station.
        assert_eq!(dock_map(&on(27), &atlas, 3), Some(28));
        assert_eq!(dock_map(&on(10), &atlas, 3), Some(9));
        assert_eq!(dock_map(&on(28), &atlas, 3), Some(28));
        assert_eq!(dock_map(&on(91), &atlas, 3), Some(92));
    }

    #[test]
    fn the_fit_is_read_in_space_and_the_dock_flown_to_only_to_change_it() {
        use orbiter_protocol::{Message, ShipInitializationCommand};
        let (mut world, mut eq) = leonov(&[(1, LF4, 0)]);
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                mapId: 1,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.auto_loadout;
        let fit = LoadoutTemplate {
            name: "one laser".into(),
            configs: [
                vec![best(
                    LoadoutPlace::Ship,
                    "lasers",
                    LoadoutStat::Damage,
                    LoadoutCount::Exactly { n: 1 },
                )],
                vec![],
            ],
            ..LoadoutTemplate::default()
        };
        (s.enabled, s.template, s.settle_s) = (true, Some(fit.name.clone()), 0);
        let mut exit = GateExit::default();
        let mut tick = |al: &mut AutoLoadout, world: &World, now| {
            let mut orders = Orders::default();
            let free = al.tick(
                &mut Travel::new(1),
                &mut exit,
                world,
                &profile,
                "p",
                Some(&fit),
                &Atlas::known(),
                now,
                &mut orders,
            );
            (free, orders.equip)
        };
        // Undocked: the roster asked for, then the fit, the module flying meanwhile.
        let mut al = AutoLoadout::default();
        assert_eq!(tick(&mut al, &world, 1000), (true, vec![EquipOrder::List]));
        (world.hangar_ships, world.hangar_ships_at) =
            (vec![(100, "ship_leonov".into(), true)], Some(1100));
        assert_eq!(
            tick(&mut al, &world, 1200),
            (true, vec![EquipOrder::Fetch(100)])
        );
        // Worn already: no trip to the dock.
        for config in &mut eq.configs {
            config.ship.insert("lasers", vec![1]);
        }
        eq.at = 1300;
        world.equipment = Some(eq.clone());
        assert!(tick(&mut al, &world, 1400).0);
        assert!(al.applied.is_some());
        // Not worn: off to the dock.
        let mut al = AutoLoadout::default();
        tick(&mut al, &world, 2000);
        for config in &mut eq.configs {
            config.ship.insert("lasers", vec![]);
        }
        eq.at = 2100;
        world.hangar_ships_at = Some(2050);
        world.equipment = Some(eq);
        assert!(!tick(&mut al, &world, 2200).0);
        // A jump to another game server: the fit is read again, and the trip goes on meanwhile
        // (the module given the ship between would fly it elsewhere).
        al.joined();
        let (free, asked) = tick(&mut al, &world, 3000);
        assert!(!free);
        assert_eq!(asked, vec![EquipOrder::List]);
        assert!(!tick(&mut al, &world, 3100).0);
    }

    #[test]
    fn the_repair_bot_goes_on_first_and_displaces_an_extra_the_row_doesnt_name() {
        let (world, mut eq) = owning(&[
            (1, &cpu("alb-x")),
            (2, &cpu("rd-x")),
            (3, "equipment_extra_repbot_rep-4"),
            (4, &cpu("ajp-01")),
        ]);
        // Two slots, full with two the row doesn't name.
        eq.configs[0].ship.insert("extras", vec![1, 2]);
        eq.extras = [2, 0];
        let t = extras_row(vec![
            plain(&cpu("ajp-01")),
            plain("equipment_extra_repbot_rep-4"),
        ]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        // The repair bot in for one of them; the jump CPU waits for room.
        assert_eq!(want[&(0, On::Ship, "extras")], vec![1, 3]);
        // Both named: the one named last makes way.
        eq.configs[0].ship.insert("extras", vec![4, 1]);
        let t = extras_row(vec![
            plain(&cpu("alb-x")),
            plain(&cpu("ajp-01")),
            plain("equipment_extra_repbot_rep-4"),
        ]);
        let (want, _) = resolve(&t, false, OPEN, &world, &eq);
        assert_eq!(want[&(0, On::Ship, "extras")], vec![3, 1]);
    }

    /// Two LF-3s worn on both configs; the template: the 2 best lasers.
    fn two_lasers() -> (World, Equipment, LoadoutTemplate) {
        let (world, mut eq) = leonov(&[(1, LF3, 0), (2, LF3, 0)]);
        for config in &mut eq.configs {
            config.ship.insert("lasers", vec![1, 2]);
        }
        let row = best(
            LoadoutPlace::Ship,
            "lasers",
            LoadoutStat::Damage,
            LoadoutCount::Exactly { n: 2 },
        );
        let t = LoadoutTemplate {
            name: "two lasers".into(),
            configs: [vec![row.clone()], vec![row]],
            ..LoadoutTemplate::default()
        };
        (world, eq, t)
    }

    /// A tick of Auto Loadout on its own, the template applied as the profile's: whether it
    /// left the ship to the rest.
    fn tick_alone(al: &mut AutoLoadout, world: &World, t: &LoadoutTemplate, now: Ms) -> bool {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.auto_loadout;
        (s.enabled, s.template, s.settle_s) = (true, Some(t.name.clone()), 0);
        al.tick(
            &mut Travel::new(1),
            &mut GateExit::default(),
            world,
            &profile,
            "p",
            Some(t),
            &Atlas::known(),
            now,
            &mut Orders::default(),
        )
    }

    fn in_space(world: &mut World) {
        use orbiter_protocol::{Message, ShipInitializationCommand};
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                mapId: 1,
                ..Default::default()
            }),
            0,
        );
    }

    #[test]
    fn a_fit_read_before_the_items_is_no_reason_to_fly_to_the_dock() {
        let (mut world, mut eq, t) = two_lasers();
        in_space(&mut world);
        // A new connection: the roster and the fit came, the items not yet.
        let items = std::mem::take(&mut world.inventory);
        let mut al = AutoLoadout::default();
        tick_alone(&mut al, &world, &t, 1000);
        (world.hangar_ships, world.hangar_ships_at) =
            (vec![(100, "ship_leonov".into(), true)], Some(1100));
        eq.at = 1200;
        world.equipment = Some(eq);
        assert!(tick_alone(&mut al, &world, &t, 1300));
        assert!(tick_alone(&mut al, &world, &t, 10_000));
        assert_eq!(al.applied, None);
        // They come: worn already, no trip.
        world.inventory = items;
        assert!(tick_alone(&mut al, &world, &t, 15_000));
        assert!(al.applied.is_some());
    }

    #[test]
    fn a_fit_read_is_judged_once_not_every_tick_on_the_way_to_the_dock() {
        let (mut world, mut eq, t) = two_lasers();
        let plan = || Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        (world.hangar_ships, world.hangar_ships_at) =
            (vec![(100, "ship_leonov".into(), true)], Some(1100));
        eq.at = 1200;
        let worn_fit = eq.clone();
        // Nothing fitted: not worn, judged once.
        for config in &mut eq.configs {
            config.ship.clear();
        }
        world.equipment = Some(eq);
        let mut al = AutoLoadout {
            looked_at: Some(1000),
            ..AutoLoadout::default()
        };
        assert_eq!(al.worn(plan(), &world, 1300), Some(false));
        let judged = al.verdict;
        assert!(judged.is_some());
        // The same read on later ticks: the verdict kept, not judged again.
        al.verdict = Some((judged.unwrap().0, true));
        assert_eq!(al.worn(plan(), &world, 1400), Some(true));
        // A fresh read is judged afresh.
        let mut fresh = worn_fit;
        fresh.at = 2000;
        world.equipment = Some(fresh);
        assert_eq!(al.worn(plan(), &world, 2100), Some(true));
        assert_ne!(al.verdict.unwrap().0, judged.unwrap().0);
    }

    #[test]
    fn items_read_halfway_are_no_better_gear() {
        let (mut world, eq, t) = two_lasers();
        world.equipment = Some(eq);
        let plan = || Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        let mut l = AutoLoadout {
            applied: Some((7, 100)),
            ..AutoLoadout::default()
        };
        // One laser worn not in the items yet (a new connection): nothing judged.
        let second = world.inventory.remove(&2).unwrap();
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, Some((7, 100)));
        world.inventory.insert(2, second);
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, Some((7, 100)));
    }

    #[test]
    fn gear_gone_and_back_is_not_better_gear_again() {
        let (mut world, eq, t) = two_lasers();
        world.equipment = Some(eq);
        let lf4 = Item {
            loot: LF4.into(),
            amount: 1,
            ..Item::default()
        };
        world.inventory.insert(3, lf4.clone());
        let plan = || Plan {
            template: &t,
            swap: false,
            ctx: PVP,
            others: false,
        };
        let mut l = AutoLoadout {
            applied: Some((7, 100)),
            ..AutoLoadout::default()
        };
        // The LF-4 looks better: applied again, and docked it was found worn.
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, None);
        l.applied = Some((7, 100));
        // The items read without it, then with it again: nothing new.
        world.inventory.remove(&3);
        l.promote(plan(), 7, &world);
        world.inventory.insert(3, lf4);
        l.promote(plan(), 7, &world);
        assert_eq!(l.applied, Some((7, 100)));
    }

    #[test]
    fn another_ships_fit_read_last_doesnt_make_the_flown_one_due() {
        let (mut world, mut eq, t) = two_lasers();
        in_space(&mut world);
        let key = Plan {
            template: &t,
            swap: false,
            ctx: context(
                &t,
                Profile::default().module,
                &AutoLoadoutSettings::default(),
            ),
            others: true,
        }
        .key();
        // Applied to ship 100, flown again; the fit last read is the sell ship's (200).
        let mut al = AutoLoadout {
            applied: Some((key, 100)),
            ..AutoLoadout::default()
        };
        world.hangar_ships = vec![
            (100, "ship_leonov".into(), true),
            (200, "ship_leonov".into(), false),
        ];
        (eq.ship, eq.at) = (200, 0);
        world.equipment = Some(eq);
        tick_alone(&mut al, &world, &t, 1000);
        tick_alone(&mut al, &world, &t, 1100);
        tick_alone(&mut al, &world, &t, 30_000);
        assert_eq!(al.relooks, 0);
        assert_eq!(al.applied, Some((key, 100)));
    }
}
