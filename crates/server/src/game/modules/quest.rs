//! The Quest Module: works the missions the account holds (with "Only work the quests to take",
//! only those and the event ones), never aborting one; the quests to take (and with "Take event
//! quests" the event ones on offer, an event chain's next once one is over) are fetched at the
//! giver first. A trip comes before the rest (a time limit runs): the map types to visit in
//! order, the company's own, then a map to be on. Damage to NPCs is done by shooting them as a
//! kill. Only the quest selected in the HUD counts a kill, so one is led with at a time: of the
//! quests that can be done on the map the ship is on, the HUD's, else the one led with, else the
//! lowest; it's selected (three asks each, then left unselected) and its open kill and collect
//! conditions here are what Kill & Collect goes for (the NPCs named by `game.xml`'s ids, bonus or
//! cargo boxes, ore). Only when nothing held can be done there does it move: to the map where the
//! most open conditions can be done (its own company's first, then the nearest), a condition's
//! own map counting for it alone; the working map instead, if respected. Push missions are worked
//! once no other quest is. The server completes a quest by itself. With
//! nothing to work, it waits at the nearest portal safety would flee through, else any.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, RwLock};

use orbiter_protocol::ConditionType as C;

use super::KillCollect;
use super::NpcKiller;
use super::collect::{BoxFn, forced};
use super::npc_killer::{Fight, RowFn, npc_key};
use super::pvp;
use super::train_builder::faction_map;
use crate::api::{NpcRow, Profile, PushQuestSettings, QuestConditionView, QuestView};
use crate::game::atlas::Atlas;
use crate::game::behaviours::fleet_locator;
use crate::game::behaviours::safety;
use crate::game::bot::{Module, Orders};
use crate::game::company::{BL_MAPS, company_map, company_of, slot_of};
use crate::game::geometry::{Nearest, distance};
use crate::game::pathfinder::obstacles;
use crate::game::requests;
use crate::game::world::effect::PVP_PROTECTION;
use crate::game::world::{Ms, ORE_NAMES, Quest, QuestCondition, Ship, World, due, map_name, mins};
use crate::game::{fmt, levels};

/// The quest re-picked, and its targets looked at, at most this often.
const PICK_EVERY: Ms = 500;
/// A HUD selection asked again after this long, and given up after so many.
const SELECT_GAP: Ms = 5000;
const SELECT_TRIES: u32 = 3;
/// With nothing to work, near a portal is this near.
const PORTAL_NEAR: f64 = 60.0;
/// An enemy company's map costs as many jumps as this.
const ENEMY_MAP: usize = 1000;
/// A visit to the quest giver for quests to take, at most this often.
const VISIT_EVERY: Ms = 900_000;
/// Looking for an event chain's next quest: at most this often.
const REVISIT_EVERY: Ms = 60_000;
/// An event quest it can't work asked to be cancelled again after this long.
const CANCEL_AGAIN: Ms = 60_000;
/// Looking for NPCs no map is known for: this long on each map tried.
const EXPLORE_STAY: Ms = 90_000;
/// On a map its NPCs spawn on, none of them seen this long: the map counts as empty for a while
/// (an event's few meteoroids may be all shot), the next nearest is gone to.
const SEARCH_STAY: Ms = 180_000;
const EMPTY_FOR: Ms = 900_000;
/// A P.E.T. locator ping this fresh says one is on the map.
const PING_FRESH: Ms = 15_000;

/// `game.xml`'s NPC names, by the id quests name them by. Bundled: the client ships `game.xml`
/// in its install (`xml_assets_all.bundle`) and never downloads it at runtime; `pnpm
/// proto:update` writes them from the client.
static NPC_NAMES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/npc_names.json")).expect("the bundled NPC names")
});

/// The NPCs (ids) on each map (id), as the client's space map lists them (`spacemap-config.xml`'s
/// `<npcs>`, in `xml_assets_all.bundle`, like [`NPC_NAMES`]): 35 maps, with the Ubers and bosses
/// on 4-5 and 5-x the hand table lacks.
static NPC_SPAWNS: LazyLock<BTreeMap<u32, Vec<u32>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/npc_spawns.json")).expect("the bundled NPC maps")
});

/// The ores quest conditions name by id, as the client's quest texts say
/// (`quest_task_matches_ore_<id>`; fetched, see [`set_ores`]): `ORE_NAMES` rows by id.
static ORES: RwLock<BTreeMap<i32, &'static str>> = RwLock::new(BTreeMap::new());

/// The ids of ores the client's quest texts don't name.
const MORE_ORES: [(i32, &str); 3] = [(14, "Seprom"), (15, "Palladium"), (42, "Osmium")];

/// The ores quests name by id, from the client's quest texts (`resource_quest.xml`), by their
/// names there (`Prometium`; `ORE_NAMES` has no spaces); [`MORE_ORES`] for those it doesn't name.
pub fn set_ores(names: &BTreeMap<i32, String>) {
    let key = |n: &str| n.replace(' ', "").to_lowercase();
    let row = |name: &str| (ORE_NAMES.iter()).find(|n| key(n) == key(name));
    let mut ores: BTreeMap<i32, &'static str> = (names.iter())
        .filter_map(|(&id, name)| Some((id, *row(name)?)))
        .collect();
    for (id, name) in MORE_ORES {
        if !ores.values().any(|n| *n == name) {
            ores.entry(id).or_insert(name);
        }
    }
    *ORES.write().unwrap() = ores;
}

/// The quests' titles, from the client's quest texts (`quest_title_<id>`).
static TITLES: RwLock<BTreeMap<i32, String>> = RwLock::new(BTreeMap::new());

/// The quests' titles, by id (fetched, or the cached copy).
pub fn set_titles(titles: &BTreeMap<i32, String>) {
    *TITLES.write().unwrap() = titles.clone();
}

/// A quest's title, where the client's quest texts name it.
pub fn title(id: i32) -> Option<String> {
    TITLES.read().unwrap().get(&id).cloned()
}

/// Whether the client's quest texts named their ores yet (fetched or cached): before, only
/// [`MORE_ORES`] are known.
pub fn ores_known() -> bool {
    !ORES.read().unwrap().is_empty()
}

/// The ore quests name by `id`, by its `ORE_NAMES` row.
fn ore(id: &str) -> Option<&'static str> {
    let id = id.parse::<i32>().ok()?;
    let found = ORES.read().unwrap().get(&id).copied();
    found.or_else(|| MORE_ORES.iter().find(|(i, _)| *i == id).map(|(_, n)| *n))
}

/// The game's `OreType` of an ore quests name by id (`1` Prometium is `OreType` 0).
pub fn ore_type(id: &str) -> Option<i32> {
    let name = ore(id)?;
    let i = (ORE_NAMES.iter()).position(|n| n.eq_ignore_ascii_case(name))?;
    i32::try_from(i).ok()
}

/// The id quests name an ore (`OreType`) by, as the client's quest texts say.
pub fn quest_ore_id(ore: i32) -> Option<i32> {
    let name = ORE_NAMES.get(usize::try_from(ore).ok()?)?;
    let found = (ORES.read().unwrap().iter())
        .find(|(_, n)| n.eq_ignore_ascii_case(name))
        .map(|(&id, _)| id);
    found.or_else(|| {
        (MORE_ORES.iter())
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(id, _)| *id)
    })
}

/// Where an ore lies about: the map numbers (of any company) or maps.
fn ore_field(ore: &str) -> Option<&'static [u32]> {
    Some(match ore.to_lowercase().as_str() {
        "prometium" => &[1, 2],
        "endurium" => &[1, 2, 3, 4],
        "terbium" => &[2, 3, 4],
        "palladium" => &[91, 93],
        _ => return None,
    })
}

/// Where an ore lies thickest: the map numbers it's looked for on first (none: its fields).
fn rich_maps(ore: &str) -> Option<&'static [u32]> {
    Some(match ore.to_lowercase().as_str() {
        "prometium" => &[2],
        "endurium" | "terbium" => &[3, 4],
        _ => return None,
    })
}

/// Where on a map an ore lies (left, top, right, bottom): by the map's name, else its number.
fn ore_zones(ore: &str, map: u32) -> &'static [[i32; 4]] {
    let name = map_name(map);
    let slot = slot_of(map).filter(|_| map < 91);
    let zones: &[(&str, &'static [[i32; 4]])] = match ore.to_lowercase().as_str() {
        "prometium" => &[
            ("1-1", &[[4000, 500, 8500, 4500]]),
            (
                "2-1",
                &[[12000, 500, 16000, 4500], [16000, 4000, 20000, 9000]],
            ),
            ("3-1", &[[9000, 4000, 19200, 12500]]),
            ("x-2", &[[6500, 2500, 9500, 5500]]),
        ],
        "endurium" => &[
            ("1-1", &[[9000, 3500, 16700, 11500]]),
            ("2-1", &[[9000, 500, 16500, 9000]]),
            ("3-1", &[[8000, 2000, 16200, 9000]]),
            ("x-2", &[[1100, 2500, 6600, 7500]]),
            (
                "x-3",
                &[[1100, 1500, 4500, 4500], [6500, 1500, 13500, 5500]],
            ),
            (
                "x-4",
                &[[5500, 500, 15000, 7500], [15000, 6000, 20000, 11500]],
            ),
        ],
        "terbium" => &[
            ("x-2", &[[6500, 7000, 9500, 9500]]),
            ("x-3", &[[3500, 3500, 6500, 6500]]),
            ("x-4", &[[1200, 2700, 5500, 7500]]),
        ],
        _ => &[],
    };
    let generic = slot.map(|n| format!("x-{n}"));
    (zones.iter().find(|(k, _)| *k == name))
        .or_else(|| zones.iter().find(|(k, _)| Some(*k) == generic.as_deref()))
        .map_or(&[], |(_, z)| *z)
}

/// The NPCs an ore drops from, and the ores any NPC drops.
fn ore_npcs(ore: &str) -> Option<&'static [&'static str]> {
    Some(match ore.to_lowercase().as_str() {
        "mucosum" => &[
            "Lordakia",
            "Boss Lordakia",
            "Lordakium",
            "Boss Lordakium",
            "Sibelonit",
            "Boss Sibelonit",
        ],
        "scrapium" | "scrap" => &["Saimon", "Boss Saimon", "Mordon", "Boss Mordon"],
        "prismatium" => &[
            "Kristallin",
            "Boss Kristallin",
            "Kristallon",
            "Boss Kristallon",
        ],
        "plasmide" => &["Devolarium", "Boss Devolarium", "Sibelon", "Boss Sibelon"],
        "aurus" => &[
            "Interceptor",
            "Saboteur",
            "Barracuda",
            "Annihilator",
            "Battleray",
        ],
        "bifenon" => &[
            "Interceptor",
            "Barracuda",
            "Saboteur",
            "Annihilator",
            "Battleray",
            "Cubikon",
        ],
        _ => return None,
    })
}

/// Where the aliens spawn, by map number of every company (`x-N`, 9 for `x-BL`), as the DarkOrbit
/// wiki's "Location of aliens" lists them. Added to the client's lists ([`NPC_SPAWNS`]) for the
/// NPCs it lacks (Blighted, Protegit, Lordakium Spore, more Black Light NPCs). What the NPC table
/// saw counts too.
const COMPANY_SPAWNS: [(u32, &[&str]); 9] = [
    (1, &["Streuner", "Recruit Streuner", "Aider Streuner"]),
    (
        2,
        &[
            "Streuner",
            "Boss Streuner",
            "Recruit Streuner",
            "Aider Streuner",
            "Lordakia",
            "Boss Lordakia",
        ],
    ),
    (
        3,
        &[
            "Lordakia",
            "Saimon",
            "Boss Saimon",
            "Mordon",
            "Boss Mordon",
            "Devolarium",
            "Boss Devolarium",
        ],
    ),
    (
        4,
        &[
            "Lordakia",
            "Saimon",
            "Boss Saimon",
            "Mordon",
            "Sibelon",
            "Boss Sibelon",
        ],
    ),
    (
        5,
        &[
            "Lordakia",
            "Lordakium Spore",
            "Sibelonit",
            "Boss Sibelonit",
            "Lordakium",
            "Boss Lordakium",
        ],
    ),
    (
        6,
        &[
            "Kristallin",
            "Boss Kristallin",
            "Blighted Kristallin",
            "Kristallon",
            "Boss Kristallon",
            "Protegit",
            "Cubikon",
            "Urge IV",
            "Regard CXI",
        ],
    ),
    (
        7,
        &[
            "Kristallin",
            "Boss Kristallin",
            "Kristallon",
            "Boss Kristallon",
            "Blighted Kristallon",
            "Blighted Gygerthrall",
            "Attitude XIII",
            "Observe X",
        ],
    ),
    (
        8,
        &[
            "StreuneR",
            "Boss StreuneR",
            "Capital I",
            "Find VII",
            "Purpose XXI",
        ],
    ),
    (
        9,
        &["Impulse II", "Attend IX", "Invoke XVI", "Mindfire Behemoth"],
    ),
];

/// The same for the other maps, by id: 4-1 to 4-5, 5-1 to 5-3.
const MAP_SPAWNS: [(&[u32], &[&str]); 3] = [
    (&[13, 14, 15, 16, 29], &["Deadly Battleray", "Interceptor"]),
    (
        &[91, 92],
        &["Interceptor", "Barracuda", "Saboteur", "Annihilator"],
    ),
    (
        &[93],
        &[
            "Interceptor",
            "Barracuda",
            "Saboteur",
            "Annihilator",
            "Battleray",
        ],
    ),
];

/// Where event NPCs spawn while their event runs, by company map number (`x-N`) and other maps, as
/// the DarkOrbit wiki says: only for finding them, they're no regular NPCs (see [`regular`]).
const EVENT_SPAWNS: [(&[u32], &[u32], &[&str]); 2] = [
    // The Ice Meteoroids event (December): the Icy come out of shot meteoroids.
    (&[3, 4, 5, 6, 7, 8], &[16, 29], &["Ice Meteoroid", "Icy"]),
    (&[], &[16, 29], &["Super Ice Meteoroid"]),
];

/// Whether an NPC (its name as seen) spawns on some map by the client's lists or the hand tables:
/// not an event's, as `<=< Icy >=>`, summoned by the Ice Meteoroid.
pub fn regular(name: &str) -> bool {
    static REGULAR: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
        let listed = (NPC_SPAWNS.values().flatten())
            .filter_map(|id| NPC_NAMES.get(&id.to_string()))
            .map(|n| bare(n));
        let company = COMPANY_SPAWNS.iter().flat_map(|(_, names)| names.iter());
        let maps = MAP_SPAWNS.iter().flat_map(|(_, names)| names.iter());
        listed
            .chain(company.chain(maps).map(|n| n.to_lowercase()))
            .collect()
    });
    REGULAR.contains(&bare(name))
}

/// The maps an NPC (bare name) spawns on: the client's lists, and the hand tables.
pub fn spawns(name: &str) -> BTreeSet<u32> {
    let named = |id: &u32| (NPC_NAMES.get(&id.to_string())).is_some_and(|n| bare(n) == name);
    let mut maps: BTreeSet<u32> = (NPC_SPAWNS.iter())
        .filter(|(_, ids)| ids.iter().any(named))
        .map(|(&map, _)| map)
        .collect();
    for (number, names) in COMPANY_SPAWNS {
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            maps.extend((1..=3).filter_map(|company| company_map(number, company)));
        }
    }
    for (ids, names) in MAP_SPAWNS {
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            maps.extend(ids);
        }
    }
    for (numbers, ids, names) in EVENT_SPAWNS {
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            for &number in numbers {
                maps.extend((1..=3).filter_map(|company| company_map(number, company)));
            }
            maps.extend(ids);
        }
    }
    maps
}

const ORE_FROM_ANY_NPC: [&str; 3] = ["prometid", "duranium", "promerium"];
const CARGO: &str = "FROM_SHIP";
const BONUS: &str = "BONUS_BOX";

pub(super) fn kill_type(k: C) -> bool {
    matches!(k, C::KILL_NPC | C::KILL_NPCS | C::KILL | C::KILL_ANY)
}

fn player_kill(k: C) -> bool {
    matches!(k, C::KILL_PLAYER | C::KILL_PLAYERS)
}

/// Damage to NPCs (named, or any): worked by shooting them as a kill.
fn npc_damage(k: C) -> bool {
    matches!(k, C::DAMAGE | C::DEAL_DAMAGE | C::DAMAGE_NPCS)
}

/// Shooting NPCs: kills and damage.
fn shoot_type(k: C) -> bool {
    kill_type(k) || npc_damage(k)
}

fn collect_type(k: C) -> bool {
    matches!(
        k,
        C::COLLECT
            | C::CARGO
            | C::COLLECT_LOOT
            | C::COLLECT_BONUS_BOX
            | C::COLLECT_BONUS_BOX_TYPE
            | C::COLLECT_BOOTY_BOX_TYPE
            | C::COLLECT_SHIP_LOOT
            | C::COLLECT_SHIP_DESIGN_LOOT
    )
}

/// Kills, collecting and damage: worked in space.
pub(super) fn field_kind(k: C) -> bool {
    kill_type(k)
        || player_kill(k)
        || collect_type(k)
        || matches!(
            k,
            C::DEAL_DAMAGE | C::DAMAGE | C::DAMAGE_NPCS | C::DAMAGE_PLAYERS
        )
}

/// Work in space: the first open condition decides.
fn in_field(q: &Quest) -> bool {
    let open: Vec<C> = (q.conditions.values().filter(|c| c.open()))
        .map(|c| c.kind)
        .collect();
    // The slot bar and "visit a map type" phases come first.
    let before = |k: &C| matches!(k, C::PUT_ITEM_IN_SLOT_BAR | C::VISIT_MAP_TYPE);
    // Inside the starter gate its waves are the field.
    let field = |&k: &C| field_kind(k) || k == C::FINISH_STARTER_GATE;
    !open.iter().any(before) && open.iter().any(field)
}

/// The ore a collect condition wants, by name.
fn ore_of(c: &QuestCondition) -> Option<String> {
    let first = c.matches.first()?;
    match c.kind {
        C::COLLECT => ore(first).map(str::to_owned),
        C::COLLECT_LOOT => first.strip_prefix("resource_ore_").map(str::to_owned),
        _ => None,
    }
}

/// What a quest's open conditions want killed and collected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Targets {
    /// NPC names, lower case.
    pub kill: BTreeSet<String>,
    pub kill_any: bool,
    /// Box types, as the box table names them (ores by name).
    pub boxes: BTreeSet<String>,
    /// Ores lying about to collect.
    fields: BTreeSet<String>,
    /// Kill what the NPC table says, for cargo boxes or ore any NPC drops.
    pub from_table: bool,
    /// Condition types it can't work.
    pub unmapped: Vec<String>,
    /// NPCs shot only to bring out the ones wanted (an Ice Meteoroid for Icy): in `kill` too,
    /// gone for after them.
    pub summoners: BTreeSet<String>,
}

/// NPCs that come only out of another (bare names) as it's shot, and its `game.xml` id: the Ice
/// Meteoroid summons Icy.
const SUMMONED: [(&str, &str, i32); 1] = [("icy", "ice meteoroid", 54)];

/// The NPC `name` (bare) comes out of, and its id.
fn summoner(name: &str) -> Option<(&'static str, i32)> {
    (SUMMONED.iter())
        .find(|(n, _, _)| *n == name)
        .map(|&(_, s, id)| (s, id))
}

/// A row's priority added for a summoner: those wanted themselves first, even with the
/// summoner the current target (its bonus is 20 at most, see the NPC killer's `best`).
const SUMMONER_PRIORITY: i32 = 30;

impl Targets {
    /// Something to go for.
    pub fn any(&self) -> bool {
        self.kill_any || !self.kill.is_empty() || !self.boxes.is_empty()
    }

    /// Another quest's too.
    fn merge(&mut self, t: Targets) {
        let wanted = |t: &Targets| -> BTreeSet<String> {
            t.kill.difference(&t.summoners).cloned().collect()
        };
        let direct: BTreeSet<String> = wanted(self).union(&wanted(&t)).cloned().collect();
        self.kill.extend(t.kill.iter().cloned());
        self.kill_any |= t.kill_any;
        self.boxes.extend(t.boxes);
        self.fields.extend(t.fields);
        self.from_table |= t.from_table;
        self.unmapped.extend(t.unmapped);
        // A summoner only while neither wants it for itself.
        self.summoners.extend(t.summoners);
        self.summoners.retain(|s| !direct.contains(s));
    }
}

pub fn targets(q: &Quest) -> Targets {
    targets_of(q, &|_| true)
}

/// What the open conditions `keep` passes want.
fn targets_of(q: &Quest, keep: &dyn Fn(&QuestCondition) -> bool) -> Targets {
    let mut t = Targets::default();
    let (mut has_kill, mut ship_loot) = (false, false);
    let mut direct: BTreeSet<String> = BTreeSet::new();
    for c in q.conditions.values().filter(|c| c.open() && keep(c)) {
        if c.kind == C::FINISH_STARTER_GATE {
            (t.kill_any, has_kill) = (true, true);
        } else if shoot_type(c.kind) {
            has_kill = true;
            let names: Vec<String> = kill_names(c).collect();
            if names.is_empty() {
                t.kill_any = true;
            }
            for (s, _) in names.iter().filter_map(|n| summoner(n)) {
                t.summoners.insert(s.to_owned());
            }
            direct.extend(names.iter().cloned());
            t.kill.extend(names);
        } else if collect_type(c.kind) {
            match (c.kind, ore_of(c)) {
                (C::CARGO, _) => {
                    t.boxes.insert(CARGO.into());
                    ship_loot = true;
                }
                (C::COLLECT_BONUS_BOX, _) => {
                    t.boxes.insert(BONUS.into());
                }
                (_, Some(ore)) => {
                    if ore_field(&ore).is_some() {
                        t.fields.insert(ore);
                    } else if let Some(npcs) = ore_npcs(&ore) {
                        t.kill.extend(npcs.iter().map(|n| n.to_lowercase()));
                        has_kill = true;
                        t.boxes.insert(CARGO.into());
                    } else if ORE_FROM_ANY_NPC.contains(&ore.to_lowercase().as_str()) {
                        ship_loot = true;
                        t.boxes.insert(CARGO.into());
                    } else {
                        t.unmapped.push(format!("{:?} {ore}", c.kind));
                    }
                }
                _ => t.unmapped.push(format!("{:?}", c.kind)),
            }
        }
    }
    // With something to kill, the ore fields are left.
    if !has_kill {
        for ore in &t.fields {
            let name = (ORE_NAMES.iter())
                .find(|n| n.eq_ignore_ascii_case(ore))
                .map_or_else(|| ore.clone(), |n| (*n).to_owned());
            t.boxes.insert(name);
        }
    }
    // Summoners shot too, unless wanted for themselves anyway.
    t.summoners.retain(|s| !direct.contains(s));
    t.kill.extend(t.summoners.iter().cloned());
    t.from_table = ship_loot && t.kill.is_empty() && !t.kill_any;
    t
}

/// The NPC ids a kill or damage condition names: a damage condition's first match is the damage
/// type (0 any, 1 lasers, 2 rockets…), and no NPC is 0 (`["1", "54", "0"]`: lasers on the Ice
/// Meteoroid).
fn npc_ids(c: &QuestCondition) -> impl Iterator<Item = &String> {
    let skip = usize::from(npc_damage(c.kind));
    (c.matches.iter().skip(skip)).filter(|id| id.trim() != "0")
}

/// The NPCs a kill condition names, bare (none: any).
pub(super) fn kill_names(c: &QuestCondition) -> impl Iterator<Item = String> {
    npc_ids(c)
        .filter_map(|id| NPC_NAMES.get(id))
        .map(|n| bare(n))
}

/// A push mission: in the field with players to kill.
pub fn pushable(q: &Quest) -> bool {
    in_field(q) && (q.conditions.values()).any(|c| c.open() && player_kill(c.kind))
}

/// A quest this module can work: no players to kill, and a trip to make ([`route`]) or, in the
/// field, something to go for.
pub fn workable(q: &Quest) -> bool {
    !(q.conditions.values()).any(|c| c.open() && player_kill(c.kind))
        && (!route(q, 0).is_empty() || (in_field(q) && targets(q).any()))
}

/// The maps a quest's open travel conditions want, in order: each "visit a map type" (`2` is the
/// company's x-2), then, with nothing to shoot or collect, a map to be on that's no other
/// condition's (stay on x-4, say). A time limit is met by going first, the shortest way.
pub fn route(q: &Quest, faction: i32) -> Vec<u32> {
    let map = |c: &QuestCondition| -> Option<u32> {
        let m = c.matches.first()?.trim().parse().ok()?;
        Some(faction_map(m, faction))
    };
    let mut out: Vec<u32> = (q.conditions.values())
        .filter(|c| c.open() && c.kind == C::VISIT_MAP_TYPE)
        .filter_map(map)
        .collect();
    if !targets(q).any() {
        let children: BTreeSet<i32> = (q.conditions.values())
            .flat_map(|c| c.children.iter().copied())
            .collect();
        out.extend(
            (q.conditions.values())
                .filter(|c| c.open() && !children.contains(&c.id))
                .filter(|c| matches!(c.kind, C::ON_MAP | C::MAP | C::VISIT_MAP))
                .filter_map(map),
        );
    }
    out
}

/// A quest's type (`QuestType`): an event's.
pub const EVENT: i16 = 5;

/// The event quests on offer: listed, can be taken, not held.
pub fn events_on_offer(world: &World) -> impl Iterator<Item = i32> + '_ {
    (world.quest_list.iter())
        .filter(|(id, s)| s.kind == EVENT && s.status == 1 && !world.quests.contains_key(id))
        .map(|(&id, _)| id)
}

/// The event quests on offer worth taking: what they ask known, and every map they name one travel
/// reaches (not a gate's, as the Birthday Gate's Fiesta maps).
pub fn events_to_take(world: &World) -> impl Iterator<Item = i32> + '_ {
    events_on_offer(world).filter(|id| world.quest_infos.get(id).is_some_and(travelable))
}

/// Every map a quest names (to be on, to visit) is one of the maps worked on.
fn travelable(q: &Quest) -> bool {
    (q.conditions.values())
        .filter(|c| matches!(c.kind, C::ON_MAP | C::MAP | C::MAP_DIVERSE | C::VISIT_MAP))
        .flat_map(|c| c.matches.iter())
        .filter_map(|m| m.trim().parse::<u32>().ok())
        .all(|m| candidates().any(|c| c == m))
}

/// The map an open kill or collect condition names (its "on map" child), lowest condition first.
pub fn mission_map(q: &Quest) -> Option<u32> {
    (q.conditions.values())
        .filter(|c| c.open() && (shoot_type(c.kind) || collect_type(c.kind)))
        .find_map(|c| condition_map(q, c))
}

/// The map a condition's "on map" child names.
pub(super) fn condition_map(q: &Quest, c: &QuestCondition) -> Option<u32> {
    (c.children.iter().filter_map(|id| q.conditions.get(id)))
        .find(|s| s.kind == C::ON_MAP)
        .and_then(|s| s.matches.first()?.trim().parse().ok())
}

/// An NPC's name without its decoration: `-=[ Lordakia ]=-` is `lordakia`, as `\\ Attend IX //` is
/// `attend ix` and `( UberSibelon )` is `ubersibelon`.
pub fn bare(name: &str) -> String {
    plain(name).to_lowercase()
}

/// An NPC's name without its decoration, its case kept: `-=[ Lordakia ]=-` is `Lordakia`. The Uber
/// NPCs' round brackets around the whole name are a decoration too (`( UberKristallin ) ζ *`).
fn plain(name: &str) -> String {
    let name = name.trim().trim_end_matches(" *");
    let inner = match (name.find(['[', '{']), name.rfind([']', '}'])) {
        (Some(a), Some(b)) if a < b => &name[a + 1..b],
        _ => match name.rfind(')') {
            Some(b) if name.starts_with('(') && b > 0 => &name[1..b],
            _ => name,
        },
    };
    let ends = |c: char| !c.is_alphanumeric() && !matches!(c, '(' | ')');
    inner.trim_matches(ends).to_owned()
}

/// The maps a work map is picked from: x-1 to x-8 and x-BL, 4-1 to 4-5, 5-1 to 5-3.
fn candidates() -> impl Iterator<Item = u32> {
    (1..=29).chain(91..=93).chain(BL_MAPS)
}

/// The nearest of the candidate maps `has`: fewest jumps, the enemy's last.
fn best_map(
    world: &World,
    atlas: &Atlas,
    allowed: &dyn Fn(u32) -> bool,
    has: &dyn Fn(u32) -> bool,
) -> Option<u32> {
    let from = world.map_id?;
    let faction = world.faction();
    candidates()
        .filter(|&m| has(m) && (m == from || allowed(m)))
        .filter_map(|m| {
            let jumps = if m == from {
                0
            } else {
                atlas.jumps_through(from, m, allowed)?
            };
            let enemy = (1..=3).contains(&faction) && company_of(m).is_some_and(|c| c != faction);
            Some((jumps + if enemy { ENEMY_MAP } else { 0 }, m))
        })
        .min()
        .map(|(_, m)| m)
}

/// Where a condition can be done: any map, or these (none known: looked for).
#[derive(Clone, Debug, PartialEq)]
enum Places {
    Any,
    Maps(BTreeSet<u32>),
}

impl Places {
    fn has(&self, map: u32) -> bool {
        match self {
            Places::Any => true,
            Places::Maps(maps) => maps.contains(&map),
        }
    }
}

/// An open condition of a quest held, to do in space: where; `named` when the quest (or the
/// working map, respected) says the map, not the NPC lists.
#[derive(Clone, Debug, PartialEq)]
struct Need {
    quest: i32,
    condition: i32,
    places: Places,
    named: bool,
}

/// Bonus boxes lie about on the x-N maps; an ore on its fields, where it lies thickest if it
/// has such maps.
fn spots(kind: &str, m: u32) -> bool {
    let on = |f: &[u32]| f.contains(&m) || slot_of(m).is_some_and(|n| f.contains(&n)) && m < 91;
    match kind {
        BONUS => slot_of(m).is_some(),
        ore => rich_maps(ore).or_else(|| ore_field(ore)).is_some_and(on),
    }
}

/// An open condition of the quest can be done on `map`: the map it names, else its NPCs spawn
/// or were seen there, or its boxes lie there.
pub fn has_work_on(q: &Quest, map: u32, profile: &Profile) -> bool {
    needs(q, profile, None)
        .iter()
        .any(|n| matches!(&n.places, Places::Maps(maps) if maps.contains(&map)))
}

/// What a quest's open conditions need, each where it can be done: its "on map" child's map,
/// else the working map when `pinned`, else anywhere (any NPC, the NPC table's cargo), else the
/// maps its NPCs were seen or spawn on and its boxes lie on.
fn needs(q: &Quest, profile: &Profile, pinned: Option<u32>) -> Vec<Need> {
    let wanted = |c: &&QuestCondition| {
        c.open() && (shoot_type(c.kind) || collect_type(c.kind) || c.kind == C::FINISH_STARTER_GATE)
    };
    let need = |places, named, c: &QuestCondition| Need {
        quest: q.id,
        condition: c.id,
        places,
        named,
    };
    let mut out = Vec::new();
    for c in q.conditions.values().filter(wanted) {
        let t = targets_of(q, &|x| x.id == c.id);
        if !t.any() {
            continue;
        }
        if let Some(m) = condition_map(q, c).or(pinned) {
            out.push(need(Places::Maps(BTreeSet::from([m])), true, c));
            continue;
        }
        if t.kill_any || t.from_table {
            out.push(need(Places::Any, false, c));
            continue;
        }
        let mut maps: BTreeSet<u32> = (profile.npc_killer.npcs.iter())
            .filter(|(key, _)| t.kill.contains(&bare(key)))
            .flat_map(|(_, row)| row.maps.iter().copied())
            .collect();
        maps.extend(t.kill.iter().flat_map(|name| spawns(name)));
        for b in t
            .boxes
            .iter()
            .filter(|b| *b == BONUS || ore_field(b).is_some())
        {
            maps.extend(candidates().filter(|&m| spots(b, m)));
        }
        out.push(need(Places::Maps(maps), false, c));
    }
    out
}

/// An enemy company's map.
fn enemy(world: &World, m: u32) -> bool {
    let faction = world.faction();
    (1..=3).contains(&faction) && company_of(m).is_some_and(|c| c != faction)
}

/// Whether a need can be done on the map the ship is on: on another company's map, or off the
/// maps it may pick, only when it names the map.
fn here_ok(n: &Need, world: &World, fits: &dyn Fn(u32) -> bool) -> bool {
    world
        .map_id
        .is_some_and(|here| n.places.has(here) && (n.named || (!enemy(world, here) && fits(here))))
}

/// The map where the most needs can be done: the company's own (and the neutral ones) first, then
/// the most, then the fewest jumps. A map a need names counts even without a way there known;
/// others only when `allowed` (the levels) and `fits` (the maps it may pick).
fn busiest(
    needs: &[Need],
    world: &World,
    atlas: &Atlas,
    allowed: &dyn Fn(u32) -> bool,
    fits: &dyn Fn(u32) -> bool,
) -> Option<u32> {
    let from = world.map_id?;
    let named: BTreeSet<u32> = (needs.iter().filter(|n| n.named))
        .flat_map(|n| match &n.places {
            Places::Maps(maps) => maps.clone(),
            Places::Any => BTreeSet::new(),
        })
        .collect();
    let maps: BTreeSet<u32> = candidates().chain(named.iter().copied()).collect();
    maps.into_iter()
        .filter_map(|m| {
            let count = (needs.iter())
                .filter(|n| n.places.has(m) && (n.named || (fits(m) && (m == from || allowed(m)))))
                .count();
            if count == 0 {
                return None;
            }
            let jumps = match atlas.jumps_through(from, m, allowed) {
                _ if m == from => 0,
                Some(j) => j,
                None if named.contains(&m) => usize::MAX / 2,
                None => return None,
            };
            Some(((enemy(world, m), std::cmp::Reverse(count), jumps, m), m))
        })
        .min()
        .map(|(_, m)| m)
}

/// Cargo boxes by the NPC table: with no NPC marked to kill there (a fresh profile's), any NPC,
/// as every one drops them.
fn for_table(mut t: Targets, profile: &Profile) -> Targets {
    if t.from_table && !profile.npc_killer.npcs.values().any(|r| r.kill) {
        t.kill_any = true;
    }
    t
}

/// The rows Kill & Collect works the quest with: the quest's NPCs killed (only those, unless
/// the table's wanted too); any NPC (the starter gate's, say) with `kill_any`.
fn quest_rows(t: Targets, respect_npc_table: bool) -> RowFn {
    Box::new(move |_, ship, table| {
        let mut row = table.cloned().unwrap_or_default();
        if !respect_npc_table {
            row.kill = match table {
                Some(r) => {
                    let key = npc_key(&ship.name);
                    t.kill_any || t.kill.contains(&bare(&key)) || (t.from_table && r.kill)
                }
                None => ship.npc && (t.kill_any || t.kill.contains(&bare(&ship.name))),
            };
        }
        // A summoner after what it brings out (Icy before their Ice Meteoroid).
        if t.summoners.contains(&bare(&ship.name)) {
            row.priority += SUMMONER_PRIORITY;
        }
        row
    })
}

/// The quest's boxes collected on top of the box table.
fn quest_boxes(t: Targets) -> BoxFn {
    Box::new(move |_, kind, table| {
        if t.boxes.contains(kind) {
            Some(forced(table))
        } else {
            table.copied()
        }
    })
}

/// Only the NPCs named Saturn killed (Use Saturn NPCs).
fn saturn_rows(_: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    let saturn = |name: &str| name.to_lowercase().contains("saturn");
    let mut row = table.cloned().unwrap_or_default();
    row.kill = match table {
        Some(_) => saturn(&npc_key(&ship.name)),
        None => ship.npc && saturn(&ship.name),
    };
    row
}

/// A condition in words: `Kill Saimon`, `Collect Prometium`, `On 2-3`.
pub fn describe(c: &QuestCondition) -> String {
    let names = |f: &dyn Fn(&String) -> String| -> String {
        c.matches.iter().map(f).collect::<Vec<_>>().join(", ")
    };
    let npcs = |f: &dyn Fn(&String) -> String| -> String {
        npc_ids(c).map(f).collect::<Vec<_>>().join(", ")
    };
    let npc = |m: &String| {
        NPC_NAMES
            .get(m)
            .cloned()
            .unwrap_or_else(|| format!("NPC #{m}"))
    };
    let ore_name = |m: &String| ore(m).map_or_else(|| m.clone(), str::to_owned);
    let loot = |m: &String| fmt::capital(m.strip_prefix("resource_ore_").unwrap_or(m));
    let map = |m: &String| m.parse().map_or_else(|_| m.clone(), map_name);
    let with = |verb: &str, what: String| {
        if what.is_empty() {
            verb.to_owned()
        } else {
            format!("{verb} {what}")
        }
    };
    match c.kind {
        C::KILL_NPC | C::KILL_NPCS => with("Kill", names(&npc)),
        C::KILL | C::KILL_ANY if c.matches.is_empty() => "Kill any NPC".into(),
        C::KILL | C::KILL_ANY => with("Kill", names(&npc)),
        C::KILL_PLAYER | C::KILL_PLAYERS => "Kill players".into(),
        C::DAMAGE | C::DEAL_DAMAGE | C::DAMAGE_NPCS => with("Damage", npcs(&npc)),
        C::COLLECT => with("Collect", names(&ore_name)),
        C::COLLECT_LOOT => with("Collect", names(&loot)),
        C::COLLECT_BONUS_BOX => "Collect bonus boxes".into(),
        C::CARGO => "Collect cargo boxes".into(),
        C::SELL_ORE => with("Sell", names(&ore_name)),
        C::ON_MAP | C::MAP | C::MAP_DIVERSE => with("On", names(&map)),
        C::VISIT_MAP => with("Visit", names(&map)),
        C::AVOID_DEATH => "Don't die".into(),
        C::AVOID_DAMAGE => "Take no damage".into(),
        C::VISIT_QUEST_GIVER => "Back to the quest giver".into(),
        _ => fmt::capital(&format!("{:?}", c.kind).replace('_', " ").to_lowercase()),
    }
}

/// The urgent quest as the UI shows it: running (its progress) or on offer.
pub fn urgent_view(world: &World, now: Ms) -> Option<QuestView> {
    let u = world.urgent.as_ref().filter(|u| u.live(now))?;
    let q = world.quests.get(&u.quest.id).unwrap_or(&u.quest);
    let mut view = views_of(world, q);
    view.kind = "Urgent".into();
    view.status = if u.running(now) {
        "running"
    } else {
        "available"
    }
    .into();
    Some(view)
}

/// One quest for the UI, its list entry's level if listed.
fn views_of(world: &World, q: &Quest) -> QuestView {
    let slim = world.quest_list.get(&q.id);
    QuestView {
        id: q.id,
        kind: String::new(),
        name: String::new(),
        min_level: slim.map_or(0, |s| s.min_level),
        status: "running".into(),
        selected: world.quest_privileged == Some(q.id),
        workable: workable(q),
        conditions: conditions_view(q, world.faction()),
    }
}

/// A quest's conditions for the UI (time limits in words, a map type as the company's map).
pub fn conditions_view(q: &Quest, faction: i32) -> Vec<QuestConditionView> {
    let map_type = |c: &QuestCondition| -> Option<String> {
        let m: u32 = c.matches.first()?.trim().parse().ok()?;
        (faction > 0).then(|| format!("Visit {}", map_name(faction_map(m, faction))))
    };
    (q.conditions.values())
        .filter(|c| c.kind != C::QUESTCASE)
        .map(|c| match c.kind {
            C::TIMER | C::HASTE | C::COUNTDOWN | C::REAL_TIME_HASTE => QuestConditionView {
                what: match c.goal / 1000 {
                    0 => "Time limit".into(),
                    s if s % 60 == 0 => format!("Within {} min", s / 60),
                    s => format!("Within {s} s"),
                },
                progress: 0,
                goal: 0,
                done: c.completed,
            },
            _ => QuestConditionView {
                what: (c.kind == C::VISIT_MAP_TYPE)
                    .then(|| map_type(c))
                    .flatten()
                    .unwrap_or_else(|| describe(c)),
                progress: c.progress,
                goal: c.goal,
                done: c.completed,
            },
        })
        .collect()
}

/// The quests for the UI: those running (their progress), then the list's.
pub fn views(world: &World) -> Vec<QuestView> {
    const TYPES: [&str; 11] = [
        "Other",
        "Starter",
        "Mission",
        "Daily",
        "Challenge",
        "Event",
        "Weekly",
        "Battle pass",
        "Urgent",
        "Season pass",
        "Free period",
    ];
    const STATUS: [&str; 5] = ["locked", "available", "running", "completed", "disabled"];
    let conditions = |q| conditions_view(q, world.faction());
    let kind = |k: i16| TYPES.get(k as usize).unwrap_or(&"Other").to_string();
    let running = (world.quests.values()).map(|q| QuestView {
        kind: kind(q.kind),
        ..views_of(world, q)
    });
    let listed = (world.quest_list.iter())
        // Those that can be taken: locked and done ones are hundreds, of no use here.
        .filter(|(id, s)| !world.quests.contains_key(id) && s.status == 1)
        .map(|(&id, s)| QuestView {
            id,
            kind: kind(s.kind),
            name: String::new(),
            min_level: s.min_level,
            status: STATUS
                .get(s.status as usize)
                .unwrap_or(&"locked")
                .to_string(),
            selected: false,
            workable: world.quest_infos.get(&id).is_some_and(workable),
            conditions: world.quest_infos.get(&id).map_or_else(Vec::new, conditions),
        });
    running.chain(listed).collect()
}

/// An owner's say over the Quest page, read in place of it (Train Builder's stages, Daily
/// Quests): its NPC table, push and working map settings, the maps it may pick (none: any),
/// whether the P.E.T. locates the NPCs no map spawns regularly, and no quest taken at the giver.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestHost {
    pub respect_npc_table: bool,
    pub push: PushQuestSettings,
    pub respect_working_map: bool,
    pub working_map: Option<u32>,
    pub maps: Vec<u32>,
    pub pet_locator: bool,
}

/// The Quest page as worked.
struct Page<'a> {
    respect_npc_table: bool,
    push: &'a PushQuestSettings,
    respect_working_map: bool,
    working_map: Option<u32>,
    maps: &'a [u32],
    take: &'a [i32],
    only_taken: bool,
    take_events: bool,
}

/// The owner's say, else the profile's.
fn page<'a>(host: &'a Option<QuestHost>, profile: &'a Profile) -> Page<'a> {
    match host {
        Some(h) => Page {
            respect_npc_table: h.respect_npc_table,
            push: &h.push,
            respect_working_map: h.respect_working_map,
            working_map: h.working_map,
            maps: &h.maps,
            take: &[],
            only_taken: false,
            take_events: false,
        },
        None => Page {
            respect_npc_table: profile.quest.respect_npc_table,
            push: &profile.quest.push,
            respect_working_map: profile.quest.respect_working_map,
            working_map: profile.working_map,
            maps: &profile.quest.maps,
            take: &profile.quest.take,
            only_taken: profile.quest.only_taken,
            take_events: profile.quest.take_events,
        },
    }
}

/// The quests worked and what each still needs: `2001: Lordakia 3/10`.
fn line(quests: &[&Quest]) -> String {
    let brief = |c: &QuestCondition| {
        let what = if shoot_type(c.kind) && npc_ids(c).next().is_some() {
            let names: Vec<String> = npc_ids(c)
                .map(|m| {
                    NPC_NAMES
                        .get(m)
                        .map_or_else(|| format!("NPC #{m}"), |n| plain(n))
                })
                .collect();
            names.join(", ")
        } else {
            describe(c)
        };
        format!("{what} {}/{}", c.progress, c.goal)
    };
    (quests.iter())
        .map(|q| {
            let open: Vec<String> = (q.conditions.values())
                .filter(|c| c.open() && (shoot_type(c.kind) || collect_type(c.kind)))
                .map(brief)
                .collect();
            format!("{}: {}", q.id, open.join(", "))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub struct QuestModule {
    farm: KillCollect,
    /// The quest led with: selected in the HUD, its push mission worked.
    quest: Option<i32>,
    picked_at: Option<Ms>,
    work_map: Option<u32>,
    targets: Targets,
    /// The farm holds the rows for `targets`, built with this Respect NPC table (again when
    /// either changes).
    farmed: Option<bool>,
    /// Selection asks for the quest led with: when last, how many; the quests never selected.
    select: (Option<Ms>, u32),
    unselected: BTreeSet<i32>,
    /// What's been said, so it's said once: the quests left alone, the work, nothing to do.
    left_alone: BTreeSet<i32>,
    said: String,
    said_none: bool,
    /// The quests worked and what each still needs, for the status.
    line: Option<String>,
    /// Looking for NPCs on a map (since when there), the maps tried, the NPCs looked for.
    exploring: Option<(u32, Option<Ms>)>,
    explored: BTreeSet<u32>,
    explored_for: BTreeSet<String>,
    /// On which map since when none of the NPCs to kill was seen; maps found empty, until when.
    unseen: Option<(u32, Ms)>,
    empty: BTreeMap<u32, Ms>,
    visited_at: Option<Ms>,
    /// The event quests held when last looked; one gone (done or failed) has the giver looked at
    /// again (`revisit`) for the chain's next, or to take it anew.
    events_held: BTreeSet<i32>,
    revisit: bool,
    /// Event quests on offer a visit was made for: one still on offer after (the server didn't
    /// hand it out) is no reason for another visit, only taken on the next look.
    events_tried: BTreeSet<i32>,
    /// Event quests held it can't work, cancelled (when last asked): the game holds one event
    /// quest at a time, so such a one keeps the chain's next from being taken.
    cancelled: BTreeMap<i32, Ms>,
    /// Only these quests (the Urgent quest, a Train Builder step): no other worked, none selected
    /// in the HUD (unless `track`), none taken at the giver.
    pub only: Option<BTreeSet<i32>>,
    /// The quests in `only` are selected in the HUD as the profile's own are (Daily Quests'
    /// Mission Control missions: only the selected one counts a kill).
    pub track: bool,
    /// A quest worked though not held (a pass's mission, always running): never selected.
    pub direct: Option<Quest>,
    /// Other quests whose NPCs and boxes on the map worked are gone for too (Daily Quests' other
    /// missions of the period).
    pub also: Vec<Quest>,
    pub host: Option<QuestHost>,
    /// Its NPCs are on no map it may go to (looked through them all).
    nowhere: bool,
    /// Push quests: the killer for players; the push map and since when; when last shooting;
    /// the player shot at.
    killer: NpcKiller,
    push_map: Option<(u32, Ms)>,
    last_shot: Ms,
    push_target: Option<i32>,
}

impl QuestModule {
    /// The lead quest's NPCs still to shoot, by id.
    fn lead_npc_ids(&self, world: &World) -> Vec<i32> {
        let Some(q) = self.quest.and_then(|id| self.find(world, id)) else {
            return Vec::new();
        };
        (q.conditions.values())
            .filter(|c| c.open() && shoot_type(c.kind))
            .flat_map(npc_ids)
            .filter_map(|id| id.trim().parse().ok())
            .collect()
    }

    /// The lead quest's NPCs to shoot while none of them is in sight, for a follower's P.E.T.
    pub fn wanted(&self, world: &World) -> Vec<i32> {
        let kill = &self.targets.kill;
        let seen = (world.ships.values()).any(|s| s.npc && kill.contains(&bare(&s.name)));
        if seen {
            return Vec::new();
        }
        self.lead_npc_ids(world)
    }

    pub fn new(seed: u64) -> Self {
        Self {
            farm: KillCollect::new(seed),
            quest: None,
            picked_at: None,
            work_map: None,
            targets: Targets::default(),
            farmed: None,
            host: None,
            track: false,
            direct: None,
            also: Vec::new(),
            nowhere: false,
            select: (None, 0),
            unselected: BTreeSet::new(),
            left_alone: BTreeSet::new(),
            said: String::new(),
            said_none: false,
            line: None,
            exploring: None,
            explored: BTreeSet::new(),
            explored_for: BTreeSet::new(),
            unseen: None,
            empty: BTreeMap::new(),
            visited_at: None,
            events_held: BTreeSet::new(),
            revisit: true,
            events_tried: BTreeSet::new(),
            cancelled: BTreeMap::new(),
            only: None,
            killer: NpcKiller::new(seed.rotate_left(3)),
            push_map: None,
            last_shot: 0,
            push_target: None,
        }
    }

    /// The quest led with (selected in the HUD).
    pub fn lead(&self) -> Option<i32> {
        self.quest
    }

    /// What's gone for now: the NPCs and boxes of the quests progressed.
    pub fn targets(&self) -> &Targets {
        &self.targets
    }

    /// The map it's working the quests on, while it's there (none: travelling, a trip, idle).
    pub fn farming_map(&self, world: &World) -> Option<u32> {
        let field = !self.targets.kill.is_empty()
            || self.targets.kill_any
            || !self.targets.boxes.is_empty()
            || self.targets.from_table;
        self.work_map.filter(|&m| field && world.map_id == Some(m))
    }

    /// The quest's NPCs are on no map it may go to: every one looked through.
    pub fn nowhere_to_work(&self) -> bool {
        self.nowhere
    }

    /// The quests worked and what each still needs (`2001: Lordakia 3/10`), once picked.
    pub fn line(&self) -> Option<&str> {
        self.line.as_deref()
    }

    /// The quests held, and the one worked though not held.
    fn all<'a>(&'a self, world: &'a World) -> impl Iterator<Item = &'a Quest> {
        let direct = self.direct.as_ref().map(|d| d.id);
        (world.quests.values())
            .filter(move |q| Some(q.id) != direct)
            .chain(self.direct.iter())
    }

    /// The quest `id`: the one worked though not held, else a held one.
    fn find<'a>(&'a self, world: &'a World, id: i32) -> Option<&'a Quest> {
        (self.direct.as_ref().filter(|d| d.id == id)).or_else(|| world.quests.get(&id))
    }

    /// The targets now; the farm's rows go with a change.
    fn retarget(&mut self, t: Targets) {
        if self.targets != t {
            (self.targets, self.farmed) = (t, None);
        }
    }

    /// None of the NPCs to kill seen on this map for [`SEARCH_STAY`]: it counts as empty for
    /// [`EMPTY_FOR`]. One seen starts the wait afresh, as does another map.
    fn note_unseen(&mut self, world: &World, now: Ms) {
        let Some(here) = world.map_id else {
            return;
        };
        let kill = &self.targets.kill;
        let pinged = (world.locator).is_some_and(|(_, _, at)| now.saturating_sub(at) < PING_FRESH)
            || fleet_locator::fresh_ping(world, &self.lead_npc_ids(world)).is_some();
        let seen = pinged || (world.ships.values()).any(|s| s.npc && kill.contains(&bare(&s.name)));
        match self.unseen {
            _ if kill.is_empty() || seen => self.unseen = Some((here, now)),
            Some((map, since)) if map == here => {
                if now >= since + SEARCH_STAY {
                    tracing::info!("quest: no {kill:?} seen on {} in 3 min", map_name(here));
                    self.empty.insert(here, now + EMPTY_FOR);
                    (self.unseen, self.picked_at) = (Some((here, now)), None);
                }
            }
            _ => self.unseen = Some((here, now)),
        }
    }

    /// The maps found empty are left out of a need's spawn maps, while others are left.
    fn skip_empty(&mut self, all: &mut [Need], now: Ms) {
        self.empty.retain(|_, until| now < *until);
        for n in all.iter_mut().filter(|n| !n.named) {
            if let Places::Maps(maps) = &mut n.places {
                let left: BTreeSet<u32> = (maps.iter().copied())
                    .filter(|m| !self.empty.contains_key(m))
                    .collect();
                if !left.is_empty() {
                    *maps = left;
                }
            }
        }
    }

    /// No map known to have these NPCs: the nearest not tried, a while on each (the NPC table
    /// learns where they are, and the quests go there then).
    fn explore(
        &mut self,
        kill: &BTreeSet<String>,
        world: &World,
        atlas: &Atlas,
        allowed: &dyn Fn(u32) -> bool,
        now: Ms,
    ) -> Option<u32> {
        if kill.is_empty() {
            return None;
        }
        // Other NPCs: looked for anew.
        if self.explored_for != *kill {
            self.explored_for = kill.clone();
            (self.exploring, self.explored) = (None, BTreeSet::new());
        }
        if let Some((map, since)) = self.exploring {
            if world.map_id != Some(map) {
                return Some(map);
            }
            let since = since.unwrap_or(now);
            self.exploring = Some((map, Some(since)));
            if now < since + EXPLORE_STAY {
                return Some(map);
            }
            self.explored.insert(map);
            self.exploring = None;
        }
        // Not the Blacklight maps nor another company's: event NPCs are looked for at home.
        let tried = &self.explored;
        let open = |m: u32| !tried.contains(&m) && !BL_MAPS.contains(&m) && !enemy(world, m);
        let next = best_map(world, atlas, allowed, &open)?;
        tracing::info!("quest: looking for {kill:?} on {}", map_name(next));
        self.exploring = Some((next, None));
        Some(next)
    }

    /// The push quests' map (`t(cfg, current)`): the current one if it's to visit, else the
    /// first; the next one once nothing was shot on it for the rotation time.
    fn push_map(&mut self, world: &World, profile: &Profile, now: Ms) -> Option<u32> {
        let p = page(&self.host, profile).push;
        let first = *p.maps.first()?;
        let current = self.push_map.filter(|(m, _)| p.maps.contains(m));
        let (map, chosen) = current.unwrap_or_else(|| {
            let here = world.map_id.filter(|m| p.maps.contains(m)).unwrap_or(first);
            (here, now)
        });
        self.push_map = Some((map, chosen));
        let quiet = mins(p.rotate_after_min);
        if p.rotate_after_min > 0 && p.maps.len() > 1 && now >= chosen.max(self.last_shot) + quiet {
            let i = p.maps.iter().position(|&m| m == map).unwrap_or(0);
            let next = p.maps[(i + 1) % p.maps.len()];
            tracing::info!(
                "quest: nothing shot on {} for {} min: the push missions move to {}",
                map_name(map),
                p.rotate_after_min,
                map_name(next)
            );
            self.push_map = Some((next, now));
            return Some(next);
        }
        Some(map)
    }

    /// A push mission: the nearest enemy player without PvP protection (of the tag, if one's set)
    /// attacked; none, Saturn NPCs if so set; else waiting.
    fn push(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        if world.attacking.is_some() {
            self.last_shot = now;
        }
        let p = page(&self.host, profile).push;
        let here = hero.motion.at(now);
        let tag = p.players_tag.as_ref();
        let tagged = |id: i32| tag.is_none() || pvp::tagged(profile, id, tag);
        // A mission worked though not held (Daily Quests') is done on Saturn NPCs only.
        let players = self.direct.is_none();
        let target = (world.ships.values())
            .filter(|_| players)
            .filter(|s| {
                !s.npc
                    && s.user_id != hero.user_id
                    && s.faction != hero.faction
                    && s.clan_friend != Some(true)
                    && !world.has_modifier(s.user_id, PVP_PROTECTION)
                    && tagged(s.user_id)
            })
            .nearest(here, |s| s.motion.at(now));
        if let Some(t) = target {
            if self.push_target != Some(t.user_id) {
                self.push_target = Some(t.user_id);
                tracing::info!("quest: push mission: shooting {} ({})", t.name, t.user_id);
            }
            self.killer.aim(Some(t.user_id));
            orders.stop_firing = false;
            let areas = obstacles(world, profile);
            (self.killer).fight(world, profile, &areas, now, Fight::Orbit, orders);
            return;
        }
        self.push_target = None;
        if p.use_saturn_npcs {
            self.farm.host(Some(Box::new(saturn_rows)), None);
            self.farmed = None;
            self.farm.tick(world, profile, now, orders);
        }
    }

    /// The quests it works, of those `keep` passes: those with something to do in space (with
    /// `push`, the push missions too); one with nothing is said to be left alone, once.
    fn held(&mut self, world: &World, push: bool, keep: &dyn Fn(&Quest) -> bool) -> Vec<Quest> {
        let only = self.only.as_ref();
        let mine = |q: &&Quest| only.is_none_or(|o| o.contains(&q.id)) && keep(q);
        let mine: Vec<Quest> = self.all(world).filter(mine).cloned().collect();
        let mut out = Vec::new();
        for q in mine {
            if workable(&q) || (push && pushable(&q)) {
                out.push(q);
            } else if self.left_alone.insert(q.id) {
                let players = (q.conditions.values()).any(|c| c.open() && player_kill(c.kind));
                let why = if players { " (kill players)" } else { "" };
                tracing::info!(
                    "quest: mission {} has nothing to work{why}: left alone",
                    q.id
                );
            }
        }
        out
    }

    /// An event quest held before and gone now (done or failed): the giver is looked at again.
    fn note_events(&mut self, world: &World) {
        let held: BTreeSet<i32> = (world.quests.values())
            .filter(|q| q.kind == EVENT)
            .map(|q| q.id)
            .collect();
        if self.events_held.iter().any(|id| !held.contains(id)) {
            self.revisit = true;
            self.events_tried.clear();
        }
        self.events_held = held;
    }

    /// A visit to the giver due now, for these quests: the page's to take that are on offer (or
    /// not known not to be), with "Take event quests" the event quests on offer, or a look for
    /// new ones (at the start, or an event quest over: a minute after the last visit, not 15).
    fn giver_due(&self, world: &World, profile: &Profile, now: Ms) -> Option<Vec<i32>> {
        let p = page(&self.host, profile);
        // An event quest held: its chain's next comes once it's over (no look at a start).
        // (One it can't work, on a gate's maps, is no chain: its timer may never run.)
        let chain = (world.quests.values()).any(|q| q.kind == EVENT && travelable(q));
        let looking = p.take_events && self.revisit && !chain;
        // None held and nothing to work: a look every 15 min for the chain's next (one may come
        // on offer later, or the list came too late on the last visit).
        let idle = p.take_events && !chain && self.quest.is_none();
        let every = if looking { REVISIT_EVERY } else { VISIT_EVERY };
        let looking = looking || idle;
        if self.only.is_some()
            || world.quest_slots.is_some_and(|n| n <= 0)
            || !due(self.visited_at, every, now)
        {
            return None;
        }
        // The whole list seen (at a giver): one not in it isn't on offer to this account.
        let whole = world.quest_list.len() > world.quests.len();
        let mut wanted: Vec<i32> = (p.take.iter())
            .filter(|id| {
                !world.quests.contains_key(id)
                    && match world.quest_list.get(id) {
                        Some(q) => q.status == 1,
                        None => !whole,
                    }
            })
            .copied()
            .collect();
        if p.take_events {
            let events: Vec<i32> = events_to_take(world)
                .filter(|id| !wanted.contains(id) && !self.events_tried.contains(id))
                .collect();
            wanted.extend(events);
        }
        (!wanted.is_empty() || looking).then_some(wanted)
    }

    /// Whether a held quest is worked: with "Only work the quests to take", one to take or (with
    /// "Take event quests") an event's.
    fn kept(profile: &Profile, host: &Option<QuestHost>, q: &Quest) -> bool {
        let p = page(host, profile);
        !p.only_taken
            || p.take.contains(&q.id)
            || (p.take_events && q.kind == EVENT && travelable(q))
    }

    /// The quest to lead with, of `ids`: the HUD's, else the one led with, else the lowest; one
    /// that can be selected before one that can't.
    fn pick(&self, world: &World, ids: &BTreeSet<i32>) -> Option<i32> {
        let ok = |id: &i32| ids.contains(id) && !self.unselected.contains(id);
        (world.quest_privileged.filter(|id| ids.contains(id)))
            .or(self.quest.filter(ok))
            .or_else(|| ids.iter().copied().find(ok))
            .or_else(|| ids.first().copied())
    }

    /// Leading with `lead` now: a new one is said, and selected afresh.
    fn lead_with(&mut self, world: &World, lead: Option<i32>) {
        if lead != self.quest {
            self.select = (None, 0);
            let said = lead.and_then(|id| self.find(world, id)).map(|q| {
                let conditions: Vec<String> = (q.conditions.values())
                    .map(|c| {
                        let state = if c.completed { "done" } else { "pending" };
                        format!("{:?}{:?}({state})", c.kind, c.matches)
                    })
                    .collect();
                format!("{} - conditions: {}", q.id, conditions.join(", "))
            });
            if let Some(said) = said {
                tracing::info!("quest: leading with mission {said}");
                self.said_none = false;
            }
        }
        self.quest = lead;
    }
}

impl Module for QuestModule {
    fn wanted_npcs(&self, world: &World) -> Vec<i32> {
        self.wanted(world)
    }

    /// The quests worked (looked at every half second) and the map: this one while any of them
    /// can be done here, else the one where the most can, else one looked through for NPCs no
    /// map is known for, else the working map. With none, a push mission, on its map.
    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        self.note_events(world);
        self.note_unseen(world, now);
        let settings = page(&self.host, profile);
        let respect_working_map = settings.respect_working_map;
        let base = (respect_working_map)
            .then_some(settings.working_map)
            .flatten()
            .or(world.map_id);
        // Quests to take first: the module's tick (here) sends the ship to the giver.
        if self.giver_due(world, profile, now).is_some() {
            return world.map_id.or(base);
        }
        if !due(self.picked_at, PICK_EVERY, now) {
            return self.work_map.or(base);
        }
        self.picked_at = Some(now);
        let push = settings.push.enabled;
        let fit_maps = settings.maps.to_vec();
        let host = self.host.clone();
        let held = self.held(world, push, &|q| Self::kept(profile, &host, q));
        // A trip first (a time limit runs): the next map to visit.
        let faction = world.faction();
        let trip = (held.iter()).find_map(|q| Some((q.id, *route(q, faction).first()?)));
        if let Some((id, map)) = trip {
            self.lead_with(world, Some(id));
            self.retarget(Targets::default());
            self.line = Some(format!("{id}: to {}", map_name(map)));
            self.work_map = Some(map);
            let said = format!("quest {id}: to {}", map_name(map));
            if self.said != said {
                tracing::info!("quest: {said}");
                self.said = said;
            }
            return self.work_map;
        }
        let field: Vec<&Quest> = held.iter().filter(|q| workable(q)).collect();
        if field.is_empty() {
            self.line = None;
            let ids = held.iter().map(|q| q.id).collect();
            let lead = self.pick(world, &ids);
            self.lead_with(world, lead);
            let Some(q) = lead.and_then(|id| held.iter().find(|q| q.id == id)) else {
                if !self.said_none {
                    self.said_none = true;
                    tracing::info!("quest: no mission left to work: waiting at a portal");
                }
                self.retarget(Targets::default());
                self.work_map = None;
                return base;
            };
            self.retarget(targets(q));
            self.work_map = self
                .push_map(world, profile, now)
                .or(mission_map(q))
                .or(base);
            return self.work_map;
        }
        let (faction, level) = world.hero.as_ref().map_or((0, 0), |h| (h.faction, h.level));
        let allowed = |m: u32| {
            !profile.travel.respect_map_levels
                || level == 0
                || level >= levels::required(m, faction, &BTreeMap::new())
        };
        let fits = |m: u32| fit_maps.is_empty() || fit_maps.contains(&m);
        let pinned = respect_working_map.then_some(base).flatten();
        let mut all: Vec<Need> = (field.iter())
            .flat_map(|q| needs(q, profile, pinned))
            .collect();
        self.skip_empty(&mut all, now);
        // NPCs no map is known for.
        let lost: BTreeSet<String> = (all.iter())
            .filter(|n| n.places == Places::Maps(BTreeSet::new()))
            .filter_map(|n| {
                let q = field.iter().find(|q| q.id == n.quest)?;
                Some(targets_of(q, &|c| c.id == n.condition).kill)
            })
            .flatten()
            .collect();
        let here = (world.map_id).filter(|_| all.iter().any(|n| here_ok(n, world, &fits)));
        let found = here.or_else(|| busiest(&all, world, atlas, &allowed, &fits));
        let explored = found.is_none() && !respect_working_map && !lost.is_empty();
        let looked = explored
            .then(|| self.explore(&lost, world, atlas, &|m| allowed(m) && fits(m), now))
            .flatten();
        self.nowhere = explored && looked.is_none();
        self.work_map = found.or(looked).or(base);
        // Worked: what can be done here, else on the map flown to, else everything.
        let on = |m: Option<u32>| -> Vec<&Need> {
            m.map_or_else(Vec::new, |m| {
                all.iter().filter(|n| n.places.has(m)).collect()
            })
        };
        let mut worked = on(here);
        if worked.is_empty() {
            worked = on(self.work_map);
        }
        if worked.is_empty() {
            worked = all.iter().collect();
        }
        // Only the quest selected in the HUD counts a kill (seen live: five held, one moved), so
        // only the lead's conditions here are gone for; holding several saves the giver trips.
        let ids: BTreeSet<i32> = worked.iter().map(|n| n.quest).collect();
        let lead = self.pick(world, &ids);
        self.lead_with(world, lead);
        let mut t = Targets::default();
        if let Some(q) = field.iter().find(|q| Some(q.id) == lead) {
            let mine: BTreeSet<i32> = (worked.iter())
                .filter(|n| n.quest == q.id)
                .map(|n| n.condition)
                .collect();
            t.merge(targets_of(q, &|c| mine.contains(&c.id)));
        }
        // The other quests' NPCs and boxes on this map, gone for on the way.
        if let Some(m) = self.work_map {
            for q in self.also.iter().filter(|q| has_work_on(q, m, profile)) {
                let more = targets(q);
                t.kill.extend(more.kill);
                t.boxes.extend(more.boxes);
            }
        }
        self.retarget(t);
        self.line = Some(line(&field));
        let said = format!(
            "working {ids:?}: kill {:?}{}, collect {:?}, on {:?}",
            self.targets.kill,
            if self.targets.kill_any { " or any" } else { "" },
            self.targets.boxes,
            self.work_map
        );
        if self.said != said {
            tracing::info!("quest: {said}");
            self.said = said;
        }
        self.work_map
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        // An event quest held that can't be worked (on a gate's maps): given up, as the game
        // holds one event quest at a time and the chain's next can't be taken meanwhile.
        if page(&self.host, profile).take_events && self.only.is_none() {
            let stuck = (world.quests.values()).find(|q| q.kind == EVENT && !travelable(q));
            if let Some(q) = stuck
                && due(self.cancelled.get(&q.id).copied(), CANCEL_AGAIN, now)
            {
                tracing::info!(
                    "quest: cancelling event quest {}: its maps can't be reached",
                    q.id
                );
                self.cancelled.insert(q.id, now);
                orders.request(requests::cancel_quest(q.id));
            }
        }
        // Quests to take that may be on offer, and room for them: to the quest giver.
        self.note_events(world);
        if let Some(wanted) = self.giver_due(world, profile, now) {
            (self.visited_at, self.revisit) = (Some(now), false);
            self.events_tried.extend(events_on_offer(world));
            if wanted.is_empty() {
                tracing::info!("quest: to the quest giver for event quests");
            } else {
                tracing::info!("quest: to the quest giver to take {wanted:?}");
            }
            orders.visit_quest_giver = true;
            return;
        }
        let Some(id) = self.quest else {
            // Nothing to work: by the nearest portal, one safety would flee through when the map
            // has one (an event's or another company's portal is no way out: a ship parked at one
            // on 5-1 against OpenOrbit died), else any.
            let Some(here) = world.hero_at(now) else {
                return;
            };
            let nearest = |all: Vec<(i32, i32)>| (all.into_iter()).nearest(here, |&p| p);
            let portal = nearest(safety::escape_portals(world))
                .or_else(|| nearest(world.portals.values().map(|p| (p.x, p.y)).collect()));
            if let Some(p) = portal.filter(|p| distance(here, *p) > PORTAL_NEAR) {
                orders.move_to = Some(p);
            }
            return;
        };
        // The quest led with selected in the HUD: only the selected quest counts a kill.
        if world.quest_privileged == Some(id) {
            self.select = (None, 0);
        } else if (self.only.is_none() || self.track)
            && self.direct.as_ref().is_none_or(|d| d.id != id)
            && !self.unselected.contains(&id)
        {
            let (at, tries) = self.select;
            if due(at, SELECT_GAP, now) {
                if tries >= SELECT_TRIES {
                    tracing::info!("quest: mission {id} not selected after {tries} asks: left so");
                    self.unselected.insert(id);
                    self.picked_at = None;
                } else {
                    self.select = (Some(now), tries + 1);
                    orders.request(requests::track_quest(id));
                }
            }
        }
        let pushing =
            page(&self.host, profile).push.enabled && self.find(world, id).is_some_and(pushable);
        if pushing {
            return self.push(world, profile, now, orders);
        }
        let respect = page(&self.host, profile).respect_npc_table;
        if self.farmed != Some(respect) {
            let t = &for_table(self.targets.clone(), profile);
            let rows = quest_rows(t.clone(), respect);
            self.farm.host(Some(rows), Some(quest_boxes(t.clone())));
            self.farmed = Some(respect);
        }
        // Ore only: searched for where it lies on the map.
        let t = &self.targets;
        let spots = match world.map_id {
            Some(m) if t.kill.is_empty() && !t.kill_any && !t.from_table => (t.boxes.iter())
                .flat_map(|b| ore_zones(b, m).iter().copied())
                .collect(),
            _ => Vec::new(),
        };
        self.farm.search(spots);
        self.farm.tick(world, profile, now, orders);
        // Located by the P.E.T. (its own, else a follower's for it) and none in sight: to where
        // it points.
        let ping = (world.locator)
            .filter(|&(_, _, at)| now.saturating_sub(at) < PING_FRESH)
            .filter(|_| self.pet_locate(world, profile).is_some())
            .map(|(x, y, _)| (x, y))
            .or_else(|| fleet_locator::fresh_ping(world, &self.lead_npc_ids(world)));
        if let Some((x, y)) = ping {
            let kill = &self.targets.kill;
            let seen = (world.ships.values()).any(|s| s.npc && kill.contains(&bare(&s.name)));
            if !seen {
                orders.move_to = Some((x, y));
            }
        }
    }

    /// With "Locate event NPCs with P.E.T." (its own page's, or the owner's say), the lead quest's
    /// NPC no map spawns regularly (an event's): for the Enemy Locator.
    fn pet_locate(&self, world: &World, profile: &Profile) -> Option<i32> {
        let on = (self.host.as_ref()).map_or(profile.quest.pet_locator, |h| h.pet_locator);
        if !on {
            return None;
        }
        let q = self.find(world, self.quest?)?;
        // One only a summoner brings out (Icy): that summoner (the Ice Meteoroid) found instead.
        (q.conditions.values())
            .filter(|c| c.open() && shoot_type(c.kind))
            .flat_map(npc_ids)
            .filter_map(|id| Some((id, NPC_NAMES.get(id)?)))
            .filter(|(_, name)| !regular(name))
            .find_map(|(id, name)| match summoner(&bare(name)) {
                Some((_, by)) => Some(by),
                None => id.trim().parse().ok(),
            })
    }

    fn status(&self, profile: &Profile) -> Option<String> {
        let id = self.quest.filter(|_| profile.quest.show_status)?;
        Some(match &self.line {
            Some(line) => format!("Quests {line}"),
            None => format!("Quest {id}"),
        })
    }

    /// A new connection: the quests (and the maps tried) kept, looked at again at once.
    fn joined(&mut self) {
        // Not a look at the giver again: a jump to a map on another game server joins too.
        self.picked_at = None;
        self.select = (None, 0);
        if let Some((map, _)) = self.exploring {
            self.exploring = Some((map, None));
        }
    }
}

/// The ores as the client's quest texts named them (December 2026), for tests. Every test sets
/// the same, so tests running at once don't mind.
#[cfg(test)]
pub fn client_ores() {
    let names = "Prometium Terbium Endurium Xenomit Prometid Duranium Promerium";
    set_ores(&(1..).zip(names.split(' ').map(str::to_owned)).collect());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ores_go_by_the_client_quest_texts_ids() {
        client_ores();
        assert_eq!(ore("1"), Some("Prometium"));
        assert_eq!(ore("2"), Some("Terbium"));
        assert_eq!(ore("3"), Some("Endurium"));
        assert_eq!(ore("7"), Some("Promerium"));
        assert_eq!(ore("11"), None);
        // Those the texts don't name.
        assert_eq!(ore("15"), Some("Palladium"));
        assert_eq!(ore("42"), Some("Osmium"));
        assert_eq!(ore_type("2"), Some(2));
        assert_eq!(ore_type("3"), Some(1));
        assert_eq!(ore_type("42"), Some(28));
        assert_eq!(
            describe(&condition(1, C::SELL_ORE, &["5"], vec![])),
            "Sell Prometid"
        );
    }

    #[test]
    fn loot_names_from_the_server_are_capitalized_whatever_they_hold() {
        let loot = |m| describe(&condition(1, C::COLLECT_LOOT, &[m], vec![]));
        assert_eq!(loot("resource_ore_xenomit"), "Collect Xenomit");
        assert_eq!(loot("éclat"), "Collect Éclat");
        assert_eq!(loot("resource_ore_"), "Collect");
    }

    fn condition(id: i32, kind: C, matches: &[&str], children: Vec<i32>) -> QuestCondition {
        QuestCondition {
            id,
            kind,
            matches: matches.iter().map(|m| (*m).to_owned()).collect(),
            goal: 10,
            progress: 0,
            active: true,
            completed: false,
            children,
        }
    }

    fn quest(conditions: Vec<QuestCondition>) -> Quest {
        Quest {
            id: 7,
            kind: 2,
            conditions: conditions.into_iter().map(|c| (c.id, c)).collect(),
            ..Quest::default()
        }
    }

    #[test]
    fn finishing_the_starter_gate_is_worked_by_killing_anything() {
        let q = quest(vec![
            condition(1, C::FINISH_STARTER_GATE, &[], vec![]),
            condition(2, C::VISIT_QUEST_GIVER, &["HOME"], vec![]),
        ]);
        assert!(targets(&q).kill_any);
        assert!(workable(&q));
    }

    #[test]
    fn a_kill_quest_names_its_npcs_and_map() {
        // Kill 10 Lordakia (npc 2) on 1-2.
        let q = quest(vec![
            condition(1, C::KILL_NPC, &["2"], vec![2]),
            condition(2, C::ON_MAP, &["2"], vec![]),
        ]);
        let t = targets(&q);
        assert!(t.kill.contains("lordakia") && !t.kill_any);
        assert!(workable(&q));
        assert_eq!(mission_map(&q), Some(2));
        assert_eq!(bare("-=[ Lordakia ]=-"), "lordakia");
        assert_eq!(bare("..::{ Boss Lordakia }::.."), "boss lordakia");
        assert_eq!(bare("\\\\ Attend IX //"), "attend ix");
        // The Uber NPCs' round brackets: their missions name them bare (116005: UberSibelon).
        assert_eq!(bare("( UberSibelon )"), "ubersibelon");
        assert_eq!(bare("( UberKristallin ) ζ *"), "uberkristallin");
        // game.xml's names, decorated or not, are matched bare: Missile Storm (407), Attend IX
        // (176) where it spawns.
        let t = targets(&quest(vec![condition(
            1,
            C::KILL_NPC,
            &["407", "176"],
            vec![],
        )]));
        assert!(t.kill.contains("missile-storm") && t.kill.contains("attend ix"));
        let spawns = |name| Vec::from_iter(spawns(name));
        assert_eq!(spawns("attend ix"), [306, 307, 308]);
        // Saimons on x-3 and x-4 of every company, Battlerays on 5-3, from the client.
        assert_eq!(spawns("saimon"), [3, 4, 7, 8, 11, 12]);
        assert_eq!(spawns("battleray"), [93]);
        // Ubers and bosses on 4-5 only the client lists; Blighted Kristallin only the hand table.
        assert_eq!(spawns("uber battleray"), [29]);
        assert!(spawns("boss saimon").contains(&29));
        assert_eq!(spawns("blighted kristallin"), [18, 22, 26]);
        assert_eq!(spawns("kristallin")[..3], [18, 19, 22]);
    }

    #[test]
    fn collect_quests_go_for_boxes_and_ore() {
        client_ores();
        // Prometium lies about: collected unless there's a kill to do too.
        let q = quest(vec![condition(1, C::COLLECT, &["1"], vec![])]);
        assert!(targets(&q).boxes.contains("Prometium"));
        let q = quest(vec![
            condition(1, C::COLLECT, &["1"], vec![]),
            condition(3, C::KILL_NPC, &["2"], vec![]),
        ]);
        assert!(!targets(&q).boxes.contains("Prometium"));
        // Mucosum drops from Lordakias: killed, their cargo collected.
        let q = quest(vec![condition(
            1,
            C::COLLECT_LOOT,
            &["resource_ore_mucosum"],
            vec![],
        )]);
        let t = targets(&q);
        assert!(t.kill.contains("lordakia") && t.boxes.contains(CARGO));
        // Cargo boxes: the table's NPCs, any with none marked to kill.
        let q = quest(vec![condition(1, C::CARGO, &[], vec![])]);
        assert!(targets(&q).from_table);
        let mut profile = Profile::default();
        profile
            .npc_killer
            .npcs
            .insert("-=[ Streuner ]=-".into(), NpcRow::default());
        assert!(for_table(targets(&q), &profile).kill_any);
        profile
            .npc_killer
            .npcs
            .get_mut("-=[ Streuner ]=-")
            .unwrap()
            .kill = true;
        assert!(!for_table(targets(&q), &profile).kill_any);
        // Players to kill: not this module's.
        let q = quest(vec![condition(1, C::KILL_PLAYERS, &[], vec![])]);
        assert!(!workable(&q));
    }

    #[test]
    fn only_a_quest_with_nothing_to_work_is_left_alone() {
        let mut world = World::default();
        let kill = quest(vec![condition(1, C::KILL_NPC, &["2"], vec![])]);
        let players = Quest {
            id: 8,
            ..quest(vec![condition(1, C::KILL_PLAYERS, &[], vec![])])
        };
        world.quests = BTreeMap::from([(7, kill), (8, players.clone())]);
        let mut module = QuestModule::new(1);
        let ids = |held: Vec<Quest>| held.iter().map(|q| q.id).collect::<Vec<_>>();
        module.only = Some(BTreeSet::from([8]));
        assert!(module.held(&world, false, &|_| true).is_empty());
        assert_eq!(module.left_alone, BTreeSet::from([8]));
        // A push mission, when those are worked.
        assert_eq!(ids(module.held(&world, true, &|_| true)), [8]);
        module.only = None;
        world.quests.insert(9, Quest { id: 9, ..players });
        assert_eq!(ids(module.held(&world, false, &|_| true)), [7]);
        assert!(module.left_alone.contains(&9));
    }

    /// On this map (of MMO), level 20.
    fn world_on(map: i32) -> World {
        use orbiter_protocol::{Message, ShipInitializationCommand};
        let mut w = World::default();
        let init = ShipInitializationCommand {
            userId: 7,
            mapId: map,
            factionId: 1,
            level: 20,
            ..Default::default()
        };
        w.apply(&Message::ShipInitializationCommand(init), 0);
        w
    }

    /// Kill this NPC (by `game.xml` id), on this map if one.
    fn kill(id: i32, npc: &str, map: Option<&str>) -> Quest {
        let mut conditions = vec![condition(1, C::KILL_NPC, &[npc], vec![])];
        if let Some(map) = map {
            conditions[0].children = vec![2];
            conditions.push(condition(2, C::ON_MAP, &[map], vec![]));
        }
        Quest {
            id,
            ..quest(conditions)
        }
    }

    fn done(q: &mut Quest) {
        q.conditions.get_mut(&1).unwrap().completed = true;
    }

    #[test]
    fn every_quest_held_is_worked_on_the_map_it_can_be_done_on() {
        // On 1-3: Lordakias (2) and Saimons (6) are here, Streuners (1) wanted on 1-1.
        let mut world = world_on(3);
        world.quests = BTreeMap::from([
            (7, kill(7, "2", None)),
            (8, kill(8, "6", None)),
            (9, kill(9, "1", Some("1"))),
        ]);
        world.quest_privileged = Some(8);
        let (profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(3));
        // Only the HUD's quest counts a kill: its Saimons are gone for, led with, nothing to
        // select.
        let t = module.targets();
        assert_eq!(Vec::from_iter(t.kill.clone()), ["saimon"]);
        assert_eq!(module.lead(), Some(8));
        assert_eq!(
            module.line.as_deref(),
            Some("7: Lordakia 0/10 · 8: Saimon 0/10 · 9: Streuner 0/10")
        );
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert!(orders.requests.is_empty());
        // That one done: the Lordakias here next, selecting their quest.
        done(world.quests.get_mut(&8).unwrap());
        assert_eq!(module.travel(&world, &profile, &atlas, 600), Some(3));
        assert_eq!(Vec::from_iter(module.targets().kill.clone()), ["lordakia"]);
        assert_eq!(module.lead(), Some(7));
        // Those done: off to 1-1 for the Streuners, selecting that one.
        done(world.quests.get_mut(&7).unwrap());
        done(world.quests.get_mut(&8).unwrap());
        assert_eq!(module.travel(&world, &profile, &atlas, 1200), Some(1));
        assert_eq!(Vec::from_iter(module.targets().kill.clone()), ["streuner"]);
        assert_eq!(module.lead(), Some(9));
        let mut orders = Orders::default();
        module.tick(&world, &profile, 1200, &mut orders);
        assert_eq!(orders.requests, [requests::track_quest(9)]);
    }

    #[test]
    fn with_nothing_to_do_here_it_moves_where_the_most_can_be_done() {
        let (profile, atlas) = (Profile::default(), Atlas::known());
        // On 1-1, Lordakias (x-2 to x-5) and Saimons (x-3, x-4): 1-3 and 1-4 have both, 1-3 is
        // nearer.
        let mut world = world_on(1);
        world.quests = BTreeMap::from([(7, kill(7, "2", None)), (8, kill(8, "6", None))]);
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(3));
        // Mordons on 1-4 named too: 1-4 has all three.
        world.quests.insert(9, kill(9, "4", Some("4")));
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(4));
        // Streuners named on 1-2: it has two to do (they and the Lordakias) as 1-3 has, and is
        // nearer.
        world.quests.remove(&9);
        world.quests.insert(9, kill(9, "1", Some("2")));
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(2));
        // Kept to the maps the owner allows: 1-2 for the Lordakias.
        let mut module = QuestModule::new(1);
        module.host = Some(QuestHost {
            maps: vec![1, 2],
            ..QuestHost::default()
        });
        world.quests.remove(&9);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(2));
        assert_eq!(Vec::from_iter(module.targets().kill.clone()), ["lordakia"]);
        // On another company's map with them: back to the own.
        let mut world = world_on(7);
        world.quests = BTreeMap::from([(7, kill(7, "2", None))]);
        let mut module = QuestModule::new(1);
        let map = module.travel(&world, &profile, &atlas, 0);
        assert!(map.is_some_and(|m| (2..=4).contains(&m)), "{map:?}");
    }

    #[test]
    fn with_only_the_quests_to_take_another_held_one_is_left() {
        // On 1-3: Lordakias (7) and Saimons (8) held, only 8 to take.
        let mut world = world_on(3);
        world.quests = BTreeMap::from([(7, kill(7, "2", None)), (8, kill(8, "6", None))]);
        let atlas = Atlas::known();
        let mut profile = Profile::default();
        profile.quest.take = vec![8];
        profile.quest.only_taken = true;
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(3));
        assert_eq!(module.lead(), Some(8));
        // 8 done: 7 isn't worked, nothing is.
        done(world.quests.get_mut(&8).unwrap());
        module.travel(&world, &profile, &atlas, 600);
        assert_eq!(module.lead(), None);
        // Off, as before: 7 is.
        profile.quest.only_taken = false;
        module.travel(&world, &profile, &atlas, 1200);
        assert_eq!(module.lead(), Some(7));
    }

    #[test]
    fn a_quest_to_take_goes_before_the_held_ones() {
        // Seen live: a held mission on 3-BL was flown to first, the quest to take never taken.
        let mut world = world_on(1);
        world.quests = BTreeMap::from([(117050, kill(117050, "177", Some("306")))]);
        let atlas = Atlas::known();
        let mut profile = Profile::default();
        profile.quest.take = vec![506587];
        let mut module = QuestModule::new(1);
        // It stays for its tick, which sends it to the giver.
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(1));
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert!(orders.visit_quest_giver);
        // Visited, not on offer then: the held one meanwhile.
        assert_eq!(module.travel(&world, &profile, &atlas, 600), Some(306));
    }

    /// Visit x-2, x-3 and x-4 within 3 minutes (the winter chain's first).
    fn trip(id: i32) -> Quest {
        let mut haste = condition(4, C::HASTE, &[], vec![]);
        haste.goal = 180_000;
        Quest {
            id,
            kind: EVENT,
            ..quest(vec![
                condition(1, C::VISIT_MAP_TYPE, &["2"], vec![]),
                condition(2, C::VISIT_MAP_TYPE, &["3"], vec![]),
                condition(3, C::VISIT_MAP_TYPE, &["4"], vec![]),
                haste,
            ])
        }
    }

    #[test]
    fn map_types_to_visit_are_flown_in_order_on_the_companys_maps() {
        let q = trip(506587);
        assert!(workable(&q));
        assert_eq!(route(&q, 1), [2, 3, 4]);
        assert_eq!(route(&q, 3), [10, 11, 12]);
        let shown = Vec::from_iter(conditions_view(&q, 3).into_iter().map(|c| c.what));
        assert_eq!(
            shown,
            ["Visit 3-2", "Visit 3-3", "Visit 3-4", "Within 3 min"]
        );
        // On 1-1 with a kill quest held too: the trip first, x-2, then x-3.
        let mut world = world_on(1);
        world.quests = BTreeMap::from([(7, kill(7, "2", None)), (506587, q)]);
        let (profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(2));
        assert_eq!(module.lead(), Some(506587));
        assert!(!module.targets().any());
        let first = world.quests.get_mut(&506587).unwrap();
        first.conditions.get_mut(&1).unwrap().completed = true;
        assert_eq!(module.travel(&world, &profile, &atlas, 600), Some(3));
        // A map to be on, nothing to shoot: that map, once the visits are done.
        let stay = quest(vec![
            condition(1, C::VISIT_MAP_TYPE, &["4"], vec![]),
            condition(2, C::ON_MAP, &["4"], vec![]),
        ]);
        assert_eq!(route(&stay, 1), [4, 4]);
        // An "on map" a kill asks for is the kill's, not a trip.
        assert!(route(&kill(9, "2", Some("2")), 1).is_empty());
    }

    #[test]
    fn event_quests_on_offer_are_taken_and_the_chain_followed() {
        use crate::game::world::QuestSlim;
        let mut world = world_on(1);
        let slim = |kind| QuestSlim {
            kind,
            min_level: 6,
            status: 1,
        };
        world.quest_list = BTreeMap::from([(506587, slim(EVENT)), (101001, slim(2))]);
        assert_eq!(Vec::from_iter(events_on_offer(&world)), [506587]);
        let atlas = Atlas::known();
        let mut profile = Profile::default();
        // Off: nothing taken.
        let mut module = QuestModule::new(1);
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert!(!orders.visit_quest_giver);
        // On: to the giver for it.
        profile.quest.take_events = true;
        let mut orders = Orders::default();
        module.tick(&world, &profile, 0, &mut orders);
        assert!(orders.visit_quest_giver);
        // Taken; done a while later: the giver again a minute after the last visit, not 15.
        world.quests.insert(506587, trip(506587));
        world.quest_list.remove(&506587);
        module.travel(&world, &profile, &atlas, 1000);
        world.quests.remove(&506587);
        assert_eq!(module.travel(&world, &profile, &atlas, 30_000), Some(1));
        let mut orders = Orders::default();
        module.tick(&world, &profile, 30_000, &mut orders);
        assert!(!orders.visit_quest_giver);
        let mut orders = Orders::default();
        module.tick(&world, &profile, 60_000, &mut orders);
        assert!(orders.visit_quest_giver);
        // Nothing new there: no more visits but every 15 min.
        let mut orders = Orders::default();
        module.tick(&world, &profile, 200_000, &mut orders);
        assert!(!orders.visit_quest_giver);
        let mut orders = Orders::default();
        module.tick(&world, &profile, 960_001, &mut orders);
        assert!(orders.visit_quest_giver);
    }

    #[test]
    fn only_event_quests_on_maps_travel_reaches_are_taken() {
        use crate::game::world::QuestSlim;
        let mut world = world_on(1);
        let slim = QuestSlim {
            kind: EVENT,
            min_level: 6,
            status: 1,
        };
        world.quest_list = BTreeMap::from([(506950, slim.clone()), (516597, slim)]);
        // Not known yet what they ask: none taken.
        assert_eq!(events_to_take(&world).count(), 0);
        // The Birthday Gate's: Streuners on Fiesta II (495), a gate's map. The chain's: x-4.
        world
            .quest_infos
            .insert(506950, kill(506950, "1", Some("495")));
        let mut chain = trip(516597);
        chain.conditions.retain(|&id, _| id == 3);
        world.quest_infos.insert(516597, chain);
        assert_eq!(Vec::from_iter(events_to_take(&world)), [516597]);
        // Held anyway (taken before): no chain going on, so the giver is still looked at.
        let mut held = world.clone();
        held.quests.insert(506950, {
            let mut q = world.quest_infos[&506950].clone();
            q.kind = EVENT;
            q
        });
        held.quest_list.clear();
        let mut looks = QuestModule::new(1);
        let mut on = Profile::default();
        on.quest.take_events = true;
        let mut orders = Orders::default();
        looks.tick(&held, &on, 0, &mut orders);
        assert!(orders.visit_quest_giver);
        // …and it's cancelled (the game holds one event quest at a time), once a minute at most.
        let cancels = |orders: &Orders| {
            (orders.requests.iter())
                .filter(|m| matches!(m, orbiter_protocol::Message::QuestCancelRequest(r) if r.questId == 506950))
                .count()
        };
        assert_eq!(cancels(&orders), 1);
        let mut orders = Orders::default();
        looks.tick(&held, &on, 30_000, &mut orders);
        assert_eq!(cancels(&orders), 0);
        // …and it's left alone, not led with.
        let mut profile = Profile::default();
        (profile.quest.take_events, profile.quest.only_taken) = (true, true);
        let mut birthday = world.quest_infos[&506950].clone();
        birthday.kind = EVENT;
        assert!(!QuestModule::kept(&profile, &None, &birthday));
        assert!(QuestModule::kept(
            &profile,
            &None,
            &world.quest_infos[&516597]
        ));
    }

    #[test]
    fn an_event_quest_the_server_wont_hand_out_isnt_visited_for_again() {
        use crate::game::world::QuestSlim;
        let mut world = world_on(1);
        let slim = QuestSlim {
            kind: EVENT,
            min_level: 6,
            status: 1,
        };
        world.quest_list = BTreeMap::from([(506950, slim)]);
        let mut profile = Profile::default();
        profile.quest.take_events = true;
        let mut module = QuestModule::new(1);
        let visits = |module: &mut QuestModule, world: &World, now| {
            let mut orders = Orders::default();
            module.tick(world, &profile, now, &mut orders);
            orders.visit_quest_giver
        };
        assert!(visits(&mut module, &world, 0));
        // Working a quest meanwhile (idle, it'd look every 15 min anyway).
        world.quests.insert(9, kill(9, "1", None));
        module.quest = Some(9);
        // Still on offer after the visit: not visited for again, 15 min on or later.
        assert!(!visits(&mut module, &world, 1_000_000));
        assert!(!visits(&mut module, &world, 3_000_000));
        // Started afresh (the offer not known yet) with an event quest held: no look.
        let mut fresh = QuestModule::new(1);
        let mut restarted = world_on(1);
        restarted.quests.insert(506587, trip(506587));
        assert!(!visits(&mut fresh, &restarted, 3_050_000));
        // A held event quest over: a look again a minute on, the refused one tried there too.
        world.quests.insert(506587, trip(506587));
        assert!(!visits(&mut module, &world, 3_100_000));
        world.quests.remove(&506587);
        assert!(visits(&mut module, &world, 3_200_000));
    }

    #[test]
    fn damage_to_named_npcs_is_done_by_shooting_them() {
        // Laser damage (1) to the Ice Meteoroid (54), the winter chain's: not to Streuners (1).
        let mut c = condition(1, C::DAMAGE_NPCS, &["1", "54", "0"], vec![]);
        c.goal = 70_000;
        let q = quest(vec![c.clone()]);
        assert_eq!(Vec::from_iter(targets(&q).kill), ["ice meteoroid"]);
        assert!(workable(&q));
        assert_eq!(describe(&c), "Damage Ice Meteoroid");
        assert_eq!(line(&[&q]), "7: Ice Meteoroid 0/70000");
        // Found on x-3 to x-8 and 4-4, 4-5 (3-3 is 11, 3-8 is 28), and no regular NPC.
        let maps = spawns("ice meteoroid");
        assert!(maps.contains(&11) && maps.contains(&28) && maps.contains(&29));
        assert!(!maps.contains(&10) && !regular("<=< Ice Meteoroid >=>"));
    }

    #[test]
    fn a_spawn_map_with_none_of_its_npcs_seen_is_left_for_the_next() {
        // On 1-3 (an Ice Meteoroid map, x-3 to x-8), a damage quest on them.
        let mut world = world_on(3);
        let mut c = condition(1, C::DAMAGE_NPCS, &["1", "54", "0"], vec![]);
        c.goal = 600_000;
        world.quests = BTreeMap::from([(
            7,
            Quest {
                id: 7,
                ..quest(vec![c])
            },
        )]);
        let (profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(3));
        // One seen at 2 min: the wait starts afresh; none for 3 min after: off to 1-4.
        crate::game::testing::npc(&mut world, 50, "<=< Ice Meteoroid >=>", (1000, 1000));
        assert_eq!(module.travel(&world, &profile, &atlas, 120_000), Some(3));
        world.ships.clear();
        assert_eq!(module.travel(&world, &profile, &atlas, 290_000), Some(3));
        assert_eq!(module.travel(&world, &profile, &atlas, 301_000), Some(4));
    }

    #[test]
    fn icy_are_brought_out_of_ice_meteoroids_and_shot_first() {
        // Kill Icy (56): only an Ice Meteoroid (54) shot brings them out.
        let q = kill(7, "56", None);
        let t = targets(&q);
        assert_eq!(Vec::from_iter(t.kill.clone()), ["ice meteoroid", "icy"]);
        assert_eq!(Vec::from_iter(t.summoners.clone()), ["ice meteoroid"]);
        // The meteoroid after the Icy, by priority.
        let rows = quest_rows(t, false);
        let profile = Profile::default();
        let mut seen = world_on(3);
        crate::game::testing::npc(&mut seen, 1, "<=< Icy >=>", (100, 100));
        crate::game::testing::npc(&mut seen, 2, "<=< Ice Meteoroid >=>", (200, 200));
        let row = |name: &str| {
            let ship = (seen.ships.values()).find(|s| s.name == name).unwrap();
            rows(&profile, ship, None)
        };
        let (icy, meteoroid) = (row("<=< Icy >=>"), row("<=< Ice Meteoroid >=>"));
        // More apart than the NPC killer's bonus for its current target (20 at most), so a
        // wounded meteoroid being shot doesn't keep it from the Icy.
        assert!(icy.kill && meteoroid.kill && meteoroid.priority - icy.priority > 20);
        // A damage quest on the meteoroid too: it's wanted for itself, no summoner.
        let mut d = condition(1, C::DAMAGE_NPCS, &["1", "54", "0"], vec![]);
        d.goal = 600_000;
        let mut both = targets(&q);
        both.merge(targets(&Quest {
            id: 8,
            ..quest(vec![d])
        }));
        assert!(both.summoners.is_empty() && both.kill.contains("ice meteoroid"));
        // The P.E.T. looks for the meteoroid.
        let mut world = world_on(3);
        world.quests = BTreeMap::from([(7, q)]);
        let mut profile = Profile::default();
        profile.quest.pet_locator = true;
        let mut module = QuestModule::new(1);
        module.quest = Some(7);
        assert_eq!(module.pet_locate(&world, &profile), Some(54));
    }

    #[test]
    fn quests_are_worked_only_on_the_maps_to_work_on() {
        // On 1-3, an Ice Meteoroid map; only 1-4 ticked: there.
        let mut world = world_on(3);
        let mut c = condition(1, C::DAMAGE_NPCS, &["1", "54", "0"], vec![]);
        c.goal = 600_000;
        world.quests = BTreeMap::from([(
            7,
            Quest {
                id: 7,
                ..quest(vec![c])
            },
        )]);
        let (mut profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(3));
        profile.quest.maps = vec![4];
        let mut module = QuestModule::new(1);
        assert_eq!(module.travel(&world, &profile, &atlas, 0), Some(4));
    }

    #[test]
    fn an_event_npc_is_located_with_the_pet_and_flown_to() {
        let mut world = world_on(3);
        let mut c = condition(1, C::DAMAGE_NPCS, &["1", "54", "0"], vec![]);
        c.goal = 600_000;
        world.quests = BTreeMap::from([
            (
                7,
                Quest {
                    id: 7,
                    ..quest(vec![c])
                },
            ),
            (8, kill(8, "1", None)),
        ]);
        let (mut profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        module.travel(&world, &profile, &atlas, 0);
        assert_eq!(module.lead(), Some(7));
        // Off: not located. On: the Ice Meteoroid (54), no Streuner (a regular NPC).
        assert_eq!(module.pet_locate(&world, &profile), None);
        profile.quest.pet_locator = true;
        assert_eq!(module.pet_locate(&world, &profile), Some(54));
        module.quest = Some(8);
        assert_eq!(module.pet_locate(&world, &profile), None);
        module.quest = Some(7);
        // A ping, none in sight: there.
        world.locator = Some((5000, 6000, 900));
        let mut orders = Orders::default();
        module.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.move_to, Some((5000, 6000)));
    }

    #[test]
    fn a_followers_ping_is_flown_to_and_what_it_hunts_is_posted() {
        use crate::game::behaviours::fleet_locator::{Ping, post_wanted};
        use crate::game::hub::testing::who;
        use crate::game::hub::{Hub, Notes, Stamp};
        // Hunting Mordons (4) on 1-3, none in sight: wanted.
        let mut world = world_on(3);
        world.quests = BTreeMap::from([(8, kill(8, "4", None))]);
        let (profile, atlas) = (Profile::default(), Atlas::known());
        let mut module = QuestModule::new(1);
        module.travel(&world, &profile, &atlas, 0);
        module.tick(&world, &profile, 0, &mut Orders::default());
        assert_eq!(module.wanted(&world), vec![4]);
        // A follower's ping of a Mordon on this map: there.
        let mut hub = Hub::default();
        let mut notes = Notes::default();
        post_wanted(module.wanted(&world), &mut notes);
        hub.exchange(&who("h", "de2", 7, 3), notes, Stamp(0));
        let mut notes = Notes::default();
        notes.tell(Ping {
            npc: 4,
            at: (5000, 6000),
        });
        hub.exchange(&who("f", "de2", 8, 3), notes, Stamp(500));
        world.hub = hub.exchange(&who("h", "de2", 7, 3), Notes::default(), Stamp(1000));
        let mut orders = Orders::default();
        module.tick(&world, &profile, 1000, &mut orders);
        assert_eq!(orders.move_to, Some((5000, 6000)));
    }

    #[test]
    fn npcs_no_map_is_known_for_are_looked_for_on_the_companys_maps_only() {
        // On 1-1, every candidate tried but 2-1 (another company's) and 1-BL.
        let world = world_on(1);
        let atlas = Atlas::known();
        let kill = BTreeSet::from(["icy".to_owned()]);
        let mut module = QuestModule::new(1);
        module.explored_for = kill.clone();
        module.explored = candidates().filter(|m| ![5, 306].contains(m)).collect();
        assert_eq!(module.explore(&kill, &world, &atlas, &|_| true, 0), None);
        // 1-2 untried: there.
        module.explored.remove(&2);
        assert_eq!(module.explore(&kill, &world, &atlas, &|_| true, 0), Some(2));
    }

    #[test]
    fn push_missions_rotate_their_maps_when_nothing_is_shot() {
        let q = quest(vec![condition(1, C::KILL_PLAYERS, &[], vec![])]);
        assert!(pushable(&q) && !workable(&q));
        let mut profile = Profile::default();
        profile.quest.push.maps = vec![5, 6, 7];
        let mut module = QuestModule::new(1);
        let world = World::default();
        // Not on one of them: the first; nothing shot for 5 min: the next, wrapping round.
        assert_eq!(module.push_map(&world, &profile, 0), Some(5));
        assert_eq!(module.push_map(&world, &profile, 200_000), Some(5));
        assert_eq!(module.push_map(&world, &profile, 300_000), Some(6));
        module.last_shot = 500_000;
        assert_eq!(module.push_map(&world, &profile, 700_000), Some(6));
        assert_eq!(module.push_map(&world, &profile, 800_000), Some(7));
        assert_eq!(module.push_map(&world, &profile, 1_100_000), Some(5));
    }

    #[test]
    fn ore_is_looked_for_where_it_lies_thickest() {
        client_ores();
        // Prometium: the x-2, not the x-1; Endurium the x-3 and x-4; Palladium its fields.
        assert!(spots("Prometium", 2) && spots("Prometium", 6) && !spots("Prometium", 1));
        assert!(spots("Endurium", 3) && !spots("Endurium", 2));
        assert!(spots("Palladium", 93));
        let q = quest(vec![condition(1, C::COLLECT, &["1"], vec![])]);
        let profile = Profile::default();
        assert!(has_work_on(&q, 2, &profile) && !has_work_on(&q, 1, &profile));
        // Where on the map: by its name, else its number.
        assert_eq!(ore_zones("Prometium", 1), [[4000, 500, 8500, 4500]]);
        assert_eq!(ore_zones("prometium", 10), [[6500, 2500, 9500, 5500]]);
        assert_eq!(ore_zones("Endurium", 7).len(), 2);
        assert!(ore_zones("Prometium", 3).is_empty() && ore_zones("Mucosum", 2).is_empty());
    }
}
