//! The Train Builder: levels a fresh account, one stage at a time (two or more enabled: none runs).
//!
//! - 0 - 7 levels: the starter quests, taken at the home quest giver one by one and worked by what
//!   their first open condition asks: an item on the slot bar, a map visited, kills and boxes (by
//!   the Quest module; marked NPCs flown to), ore sold, a map asset visited, the starter gate (map
//!   223) cleared, a clan applied to, a Skylab upgrade waited for, back to the giver. Then the
//!   follow-ups (105003, 105005, 105007); with nothing on offer, anything killed on the home x-3.
//!   At level 7 it stops at the giver, if so set.
//! - 7 - 17 levels: mission 101001, then four batches of missions, each taken at its mission center
//!   (a quest giver on x-4, x-8, x-5) and worked step by step on its map, the kill-players ones as
//!   push quests; at the end, it waits at the x-8 center. With no mission it can take or work
//!   (locked below the level it needs, or not on offer), easy NPC-kill quests from the home giver
//!   fill the gap: as many as there are free slots, taken in one visit, worked all at once, handed
//!   in together; else anything killed on the home x-3. The missions come back once the level is
//!   reached or the list offers them; short of slots for them, the kill quests it took are
//!   finished when nearly done and cancelled otherwise.
//! - Prometheus quests: 117041 to 117050, each taken at the x-8 center and worked on the x-BL,
//!   ore upgrades in the lab included; Safe mode backs off to a portal while shooting.
//! - Afterwards: the Quest module on the missions the account holds, on its own map and push
//!   settings.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::ConditionType as C;

use super::KillCollect;
use super::QuestModule;
use super::collect::with_boxes;
use super::npc_killer::RowFn;
use super::quest::{
    self, QuestHost, bare, condition_map, conditions_view, kill_names, kill_type, mission_map,
    ore_type, pushable, spawns, targets,
};
use crate::api::{NpcRow, Profile, PushQuestSettings, TrainBuilderSettings};
use crate::game::atlas::Atlas;
use crate::game::bot::{FleetAsk, LabOrder, Module, Orders};
use crate::game::company::{company_map, home_map, slot_of};
use crate::game::geometry::{Nearest, distance};
use crate::game::levels;
use crate::game::requests;
use crate::game::said::Said;
use crate::game::world::{Clan, Ms, ORE_NAMES, Quest, QuestCondition, Ship, World, due, map_name};

/// The starter gate's map.
const STARTER_GATE_MAP: u32 = 223;
const TARGET_LEVEL: u32 = 7;
/// The map number levelled on with nothing on offer.
const HUNT_SLOT: u32 = 3;
/// The quests after the starter chain.
const FOLLOW_UPS: [i32; 3] = [105003, 105005, 105007];
/// The quest list's types (`QuestType`) and states (`AcceptabilityType`).
const STARTER: i16 = 1;
const AVAILABLE: i16 = 1;
const COMPLETED: i16 = 3;
/// Accepts, selections and cancels: this far apart, given up after so many.
const RESEND: Ms = 5000;
const ACCEPT_GAP: Ms = 2000;
const MAX_ACCEPTS: u32 = 5;
const MAX_SELECTS: u32 = 3;
const MAX_CANCELS: u32 = 3;
/// A gap kill quest this near done (kills left, on the map the ship is on) is finished before
/// the missions, not cancelled.
const NEARLY_DONE: i64 = 2;
/// A visit to a giver asked again after this long (the crew's visit over, not in range).
const VISIT_AGAIN: Ms = 20_000;
/// The list at a giver awaited this long before it's read as having nothing on offer.
const LIST_WAIT: Ms = 10_000;
/// What the quests on offer ask (the crew's visit asks one a second) awaited this long at most:
/// a giver offers some 200, and they're kept for the run, so it's waited out once.
const INFOS_WAIT: Ms = 300_000;
/// After joining, the missions held are awaited this long before anything is planned: they come
/// just after the ship, and a held mission read as missing sends the ship to take it.
const QUESTS_WAIT: Ms = 3000;
/// A running quest without conditions forgotten after this long.
const TREE_GIVE_UP: Ms = 30_000;
/// The Ore Seller asked again after this long.
const SALE_AGAIN: Ms = 60_000;
/// Near a point flown to (a map asset, a mark, a portal).
const NEAR: f64 = 150.0;
/// The level the third and fourth batches need, the end's.
const BATCH_C_LEVEL: u32 = 16;
const FINAL_LEVEL: u32 = 17;
const MISSION_101001: i32 = 101001;
/// The last wave, done before waiting at the x-8 center.
const FINAL_WAVE: [i32; 3] = [116006, 116007, 116008];
/// The status lines shown at most.
const STATUS_LINES: usize = 8;
/// Safe mode: steps toward the portal this long apart and this long; the NPC kept this near while
/// backing off; parked this near the portal; a correction this long (guesses).
const SAFE_STEP_GAP: Ms = 600;
const SAFE_STEP: f64 = 150.0;
const SAFE_KEEP: f64 = 600.0;
const SAFE_ADJUST: f64 = 100.0;
const SAFE_OUT_OF_RANGE: f64 = 650.0;

/// Where a step's mission is worked.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Where {
    /// The company's x-N (9: x-BL).
    Slot(u32),
    Map(u32),
    /// Where the ship is (the push missions: the Push quests' maps).
    Stay,
}

/// One mission of a batch, worked on its map; while it has an open kill of this NPC (or on this
/// map) only, else the next step for it.
#[derive(Debug)]
struct Step {
    quest: i32,
    at: Where,
    while_killing: Option<&'static str>,
    counter_map: Option<u32>,
}

const fn step(quest: i32, at: Where) -> Step {
    Step {
        quest,
        at,
        while_killing: None,
        counter_map: None,
    }
}

/// Missions taken together at a mission center (the company's x-N), from this level.
#[derive(Debug)]
struct Batch {
    quests: &'static [i32],
    center: u32,
    level: u32,
    steps: &'static [Step],
}

/// The 7 - 17 levels' batches.
const BATCHES_7_17: [Batch; 4] = [
    Batch {
        quests: &[114001, 114002, 114007, 114008, 114016],
        center: 4,
        level: 0,
        steps: &[
            step(114008, Where::Slot(4)),
            step(114001, Where::Slot(5)),
            step(114002, Where::Slot(7)),
            step(114007, Where::Slot(7)),
            step(114016, Where::Slot(6)),
        ],
    },
    Batch {
        quests: &[115001, 115007, 115003, 115005, 115006],
        center: 8,
        level: 0,
        steps: &[
            step(115001, Where::Slot(5)),
            step(115007, Where::Slot(6)),
            step(115003, Where::Stay),
            step(115005, Where::Stay),
            step(115006, Where::Stay),
        ],
    },
    Batch {
        quests: &[116001, 116004, 116010, 116024, 116005],
        center: 5,
        level: BATCH_C_LEVEL,
        steps: &[
            step(116010, Where::Slot(6)),
            step(116001, Where::Slot(7)),
            Step {
                while_killing: Some("kristallon"),
                ..step(116024, Where::Slot(7))
            },
            step(116024, Where::Slot(5)),
            step(116005, Where::Map(29)),
            step(116004, Where::Map(29)),
        ],
    },
    Batch {
        quests: &[116002, 116003, 116006, 116007, 116008],
        center: 5,
        level: BATCH_C_LEVEL,
        steps: &[
            step(116002, Where::Map(29)),
            step(116003, Where::Map(29)),
            step(116006, Where::Map(91)),
            Step {
                counter_map: Some(91),
                ..step(116007, Where::Map(91))
            },
            step(116007, Where::Map(92)),
            step(116008, Where::Map(92)),
        ],
    },
];

/// The Prometheus chain: one mission each, at the x-8 center, on the x-BL.
const PROMETHEUS: [i32; 10] = [
    117041, 117042, 117043, 117044, 117045, 117046, 117047, 117048, 117049, 117050,
];

/// The stage the settings choose.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Neither,
    Conflict,
    Levels0To7,
    Levels7To17,
    Prometheus,
    Afterwards,
}

fn choose(s: &TrainBuilderSettings) -> Choice {
    let on = [
        (s.levels_0_7.enabled, Choice::Levels0To7),
        (s.levels_7_17.enabled, Choice::Levels7To17),
        (s.prometheus.enabled, Choice::Prometheus),
        (s.afterwards.enabled, Choice::Afterwards),
    ];
    let mut chosen = on.iter().filter(|(enabled, _)| *enabled).map(|(_, c)| *c);
    match (chosen.next(), chosen.next()) {
        (None, _) => Choice::Neither,
        (Some(c), None) => c,
        _ => Choice::Conflict,
    }
}

/// What a starter quest asks for first: the first open condition of these kinds, in this order.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    SlotBar,
    Travel,
    Field,
    Sell,
    Asset,
    StarterGate,
    Clan,
    Skylab,
    Giver,
    Unknown,
}

/// Kills, collecting and damage, and using ore: worked in space (`I(ConditionType)`).
fn field_kind(k: C) -> bool {
    quest::field_kind(k) || k == C::USE_ORE_UPDATE
}

/// Conditions that ask nothing themselves: timers, the map they're on, staying alive.
fn passive(k: C) -> bool {
    matches!(
        k,
        C::QUESTCASE
            | C::ON_MAP
            | C::MAP
            | C::MAP_DIVERSE
            | C::TIMER
            | C::HASTE
            | C::COUNTDOWN
            | C::REAL_TIME_HASTE
            | C::AVOID_DEATH
            | C::AVOID_DAMAGE
            | C::VISIT_QUEST_GIVER
            | C::LEVEL
    )
}

fn phase_of(q: &Quest) -> Phase {
    let open: Vec<C> = (q.conditions.values().filter(|c| c.open()))
        .map(|c| c.kind)
        .collect();
    let has = |f: &dyn Fn(C) -> bool| open.iter().any(|&k| f(k));
    if has(&|k| k == C::PUT_ITEM_IN_SLOT_BAR) {
        Phase::SlotBar
    } else if has(&|k| k == C::VISIT_MAP_TYPE) {
        Phase::Travel
    } else if has(&field_kind) {
        Phase::Field
    } else if has(&|k| k == C::SELL_ORE) {
        Phase::Sell
    } else if has(&|k| k == C::VISIT_MAP_ASSET) {
        Phase::Asset
    } else if has(&|k| k == C::FINISH_STARTER_GATE) {
        Phase::StarterGate
    } else if has(&|k| k == C::IN_CLAN) {
        Phase::Clan
    } else if has(&|k| k == C::UPDATE_SKYLAB_TO_LEVEL) {
        Phase::Skylab
    } else if has(&|k| !passive(k)) {
        Phase::Unknown
    } else {
        Phase::Giver
    }
}

/// A map of the account's company: a lower map (1 to 12) as its own company's.
pub(super) fn faction_map(map: u32, faction: i32) -> u32 {
    (slot_of(map).filter(|_| map <= 12))
        .and_then(|n| company_map(n, faction))
        .unwrap_or(map)
}

/// The company's x-N: x-1 to x-8, 9 the x-BL.
fn slot_map(slot: u32, faction: i32) -> Option<u32> {
    company_map(slot, faction).filter(|_| (1..=9).contains(&slot))
}

/// The step that's on for a quest now: the first of its steps whose counter is still open.
fn step_on<'a>(steps: &'a [Step], q: &Quest) -> Option<&'a Step> {
    steps.iter().filter(|s| s.quest == q.id).find(|s| {
        let counter = |c: &QuestCondition| {
            let named = (s.while_killing).is_none_or(|name| kill_names(c).any(|n| n == name));
            let on_map = s.counter_map.is_none_or(|m| condition_map(q, c) == Some(m));
            c.open() && kill_type(c.kind) && named && on_map
        };
        (s.while_killing.is_none() && s.counter_map.is_none()) || q.conditions.values().any(counter)
    })
}

/// What the module does now, worked out ahead of each tick.
#[derive(Debug, Clone, PartialEq)]
enum Plan {
    /// Nothing; why.
    Idle(String),
    /// At the quest giver of this map: taking or selecting a quest, or only there.
    Giver {
        map: u32,
        take: Option<i32>,
    },
    /// A quest worked by the Quest module, on this map (its own if none); selected first.
    Work {
        quest: i32,
        map: Option<u32>,
        select: bool,
    },
    /// The gap's kill quests, worked all at once by the Quest module on the maps it picks.
    Fill {
        quests: Vec<i32>,
    },
    /// An ore upgrade in the lab: slot (0 lasers, 1 rockets), `OreType`.
    Upgrade {
        quest: i32,
        slot: usize,
        ore: i32,
    },
    SlotBar {
        bar: String,
        item: String,
    },
    /// On this map (at this point).
    Fly {
        map: u32,
        to: Option<(i32, i32)>,
    },
    Sell(i32),
    /// Into the starter gate through this portal on the home map.
    Gate {
        map: u32,
        portal: (i32, i32),
    },
    Clan,
    /// Anything killed on this map (the NPC table's only: `table`).
    Grind {
        map: u32,
        table: bool,
    },
    /// The Quest module on the missions held (Afterwards).
    Afterwards,
    /// Level 7: stopped at the home giver.
    Stop,
}

pub struct TrainBuilder {
    work: QuestModule,
    afterwards: QuestModule,
    grind: KillCollect,
    plan: Plan,
    said: Said,
    status: Option<String>,
    /// Quests: done, skipped, when one without conditions was first seen.
    done: BTreeSet<i32>,
    skipped: BTreeSet<i32>,
    treeless: BTreeMap<i32, Ms>,
    /// Quests not taken after every accept, by the level then: tried again at another level,
    /// once the list offers them, or once a quest held is done (a slot freed).
    unavailable: BTreeMap<i32, u32>,
    /// The level each quest the list last showed locked needs. The full list comes only at a
    /// giver and each map is a new connection (a new world): without this, off the giver a
    /// locked mission reads as one to take, and the ship flies back to its center.
    locked: BTreeMap<i32, u32>,
    /// How many quests were held at the last plan.
    held: usize,
    /// The 7 - 17 gap: what it says it's doing; the kill quests it took (only these are ever
    /// cancelled); the level the home giver's offers were last read in full at.
    gap: Option<String>,
    fillers: BTreeSet<i32>,
    /// Gap kill quests to cancel (room for the missions) and why; the cancels sent: when last, how
    /// many.
    cancel: BTreeSet<i32>,
    cancel_why: String,
    cancels: BTreeMap<i32, (Ms, u32)>,
    infos_read_at: Option<u32>,
    /// The kill quests the home giver last offered: off the giver (each map a new connection,
    /// a new world) the list has the running quests only, and these would read as none.
    offers: BTreeSet<i32>,
    /// Accepts sent: the quest, the last, how many.
    accepts: (i32, Ms, u32),
    /// Selections asked: the quest, the last, how many.
    selects: (i32, Ms, u32),
    /// Joined (the first tick of this connection); a visit to a giver last asked; in a giver's
    /// range since.
    joined_at: Option<Ms>,
    visit_asked: Option<Ms>,
    at_giver_since: Option<Ms>,
    approached: Option<Ms>,
    /// The level the giver's list was last read at (nothing on offer then).
    list_read_at: Option<u32>,
    /// The last slot bar, ore upgrade, sale sent: for what, when.
    slot_sent: Option<(String, Ms)>,
    lab_sent: Option<(i32, Ms)>,
    sale_asked: Option<Ms>,
    /// The clan: looked up, applied to (or given up on).
    clan_searched: bool,
    clan_done: bool,
    stopped: bool,
    /// Safe mode: backing off from (the NPC), parked; the last step.
    safe_npc: Option<i32>,
    safe_parked: bool,
    safe_step_at: Ms,
}

impl TrainBuilder {
    pub fn new(seed: u64) -> Self {
        Self {
            work: QuestModule::new(seed),
            afterwards: QuestModule::new(seed.rotate_left(7)),
            grind: KillCollect::new(seed.rotate_left(13)),
            plan: Plan::Idle(String::new()),
            said: Said::default(),
            status: None,
            done: BTreeSet::new(),
            skipped: BTreeSet::new(),
            treeless: BTreeMap::new(),
            unavailable: BTreeMap::new(),
            locked: BTreeMap::new(),
            held: 0,
            gap: None,
            fillers: BTreeSet::new(),
            cancel: BTreeSet::new(),
            cancel_why: String::new(),
            cancels: BTreeMap::new(),
            infos_read_at: None,
            offers: BTreeSet::new(),
            accepts: (0, 0, 0),
            selects: (0, 0, 0),
            joined_at: None,
            visit_asked: None,
            at_giver_since: None,
            approached: None,
            list_read_at: None,
            slot_sent: None,
            lab_sent: None,
            sale_asked: None,
            clan_searched: false,
            clan_done: false,
            stopped: false,
            safe_npc: None,
            safe_parked: false,
            safe_step_at: 0,
        }
    }

    fn say(&mut self, what: String) {
        self.said.say("train builder", &what);
    }

    /// Done: completed on this connection, shown completed at a giver, or latched.
    fn is_done(&mut self, world: &World, id: i32) -> bool {
        let listed = world
            .quest_list
            .get(&id)
            .is_some_and(|q| q.status == COMPLETED);
        // A mission of a later batch held: this one's done (the list, with what's completed, is
        // only read at a giver, and a map is a new connection).
        let later = stage(id).is_some_and(|at| {
            (world.quests.keys().filter_map(|&q| stage(q))).any(|held| held > at)
        });
        if listed || later || world.completed_quests.contains(&id) {
            self.done.insert(id);
        }
        self.done.contains(&id)
    }

    /// The Quest page a stage's quest is worked with: the stage's NPC table and push settings.
    fn quest_host(profile: &Profile, choice: Choice) -> QuestHost {
        let s = &profile.train_builder;
        let (mut respect_working_map, mut working_map) =
            (profile.quest.respect_working_map, profile.working_map);
        let (respect, push) = match choice {
            Choice::Levels7To17 => (s.levels_7_17.respect_npc_table, s.levels_7_17.push.clone()),
            Choice::Prometheus => (s.prometheus.respect_npc_table, PushQuestSettings::default()),
            Choice::Afterwards => {
                working_map = s.afterwards.working_map;
                respect_working_map = working_map.is_some();
                (s.afterwards.respect_npc_table, s.afterwards.push.clone())
            }
            _ => (false, PushQuestSettings::default()),
        };
        QuestHost {
            respect_npc_table: respect,
            push: PushQuestSettings {
                enabled: true,
                ..push
            },
            respect_working_map,
            working_map,
            maps: Vec::new(),
            pet_locator: false,
        }
    }

    /// The plan for the stage chosen.
    fn plan(&mut self, world: &World, profile: &Profile, now: Ms) -> Plan {
        let Some(hero) = &world.hero else {
            return Plan::Idle("waiting for the ship".into());
        };
        self.gap = None;
        self.cancel.clear();
        self.fillers
            .retain(|id| !world.completed_quests.contains(id));
        // A quest held is done: its slot is free for those it couldn't take.
        if world.quests.len() < self.held {
            self.unavailable.clear();
        }
        self.held = world.quests.len();
        for (&id, q) in &world.quest_list {
            match u32::try_from(q.min_level) {
                Ok(min) if q.status != AVAILABLE && q.status != COMPLETED => {
                    self.locked.insert(id, min);
                }
                _ => {
                    self.locked.remove(&id);
                }
            }
        }
        match choose(&profile.train_builder) {
            Choice::Neither => Plan::Idle("no Train Builder stage is enabled".into()),
            Choice::Conflict => Plan::Idle(
                "more than one levelling stage is enabled - turn off all but one, only one \
                 levelling stage can run at a time"
                    .into(),
            ),
            Choice::Levels0To7 => self.starter(world, profile, hero.level, hero.faction, now),
            Choice::Levels7To17 => self.missions(world, profile, hero.level, hero.faction),
            Choice::Prometheus => self.prometheus(world, hero.level, hero.faction),
            Choice::Afterwards => Plan::Afterwards,
        }
    }

    /// 0 - 7 levels.
    fn starter(
        &mut self,
        world: &World,
        profile: &Profile,
        level: u32,
        faction: i32,
        now: Ms,
    ) -> Plan {
        let s = &profile.train_builder.levels_0_7;
        let Some(home) = home_map(faction) else {
            return Plan::Idle("the ship has no company".into());
        };
        if level >= TARGET_LEVEL && s.stop_at_level_7 {
            return if self.stopped || world.map_id == Some(home) && !world.quest_givers.is_empty() {
                Plan::Stop
            } else {
                Plan::Giver {
                    map: home,
                    take: None,
                }
            };
        }
        // The quest worked: the lowest starter running, else a follow-up.
        let running = |q: &&Quest| !self.skipped.contains(&q.id);
        let starter = (world.quests.values().filter(running))
            .filter(|q| q.kind == STARTER)
            .map(|q| q.id)
            .min()
            .or_else(|| (FOLLOW_UPS.iter().copied()).find(|id| world.quests.contains_key(id)))
            .filter(|id| !self.skipped.contains(id));
        if let Some(id) = starter
            && let Some(q) = world.quests.get(&id)
        {
            return self.starter_phase(world, profile, q, home, faction, now);
        }
        // To take: the lowest starter on offer, else a follow-up.
        let offered = |id: &i32| {
            !self.gone(world, *id, level)
                && world
                    .quest_list
                    .get(id)
                    .is_some_and(|q| q.status == AVAILABLE)
        };
        let offer = (world.quest_list.iter())
            .filter(|(id, q)| q.kind == STARTER && offered(id))
            .map(|(&id, _)| id)
            .min()
            .or_else(|| FOLLOW_UPS.iter().copied().find(|id| offered(id)));
        if let Some(id) = offer {
            return Plan::Giver {
                map: home,
                take: Some(id),
            };
        }
        // Nothing on offer at this level yet: the list read once at the giver, then levelling.
        if self.list_read_at != Some(level) {
            return Plan::Giver {
                map: home,
                take: None,
            };
        }
        let hunt = slot_map(HUNT_SLOT, faction).unwrap_or(home);
        Plan::Grind {
            map: hunt,
            table: false,
        }
    }

    /// A starter quest by what it asks for first.
    fn starter_phase(
        &mut self,
        world: &World,
        profile: &Profile,
        q: &Quest,
        home: u32,
        faction: i32,
        now: Ms,
    ) -> Plan {
        let s = &profile.train_builder.levels_0_7;
        let hunt = Plan::Grind {
            map: slot_map(HUNT_SLOT, faction).unwrap_or(home),
            table: false,
        };
        if q.conditions.is_empty() {
            let since = *self.treeless.entry(q.id).or_insert(now);
            if now >= since + TREE_GIVE_UP {
                self.say(format!(
                    "Quest {} never sent a condition tree - forgetting it and carrying on",
                    q.id
                ));
                self.skipped.insert(q.id);
            }
            return Plan::Idle(format!(
                "0-7: waiting for quest {} to send its conditions",
                q.id
            ));
        }
        let first = |k: C| q.conditions.values().find(|c| c.open() && c.kind == k);
        let here = world.map_id.unwrap_or(home);
        match phase_of(q) {
            Phase::SlotBar => {
                let c = first(C::PUT_ITEM_IN_SLOT_BAR).expect("the phase's condition");
                match &c.matches[..] {
                    [bar, item, ..] => Plan::SlotBar {
                        bar: bar.clone(),
                        item: item.clone(),
                    },
                    named => {
                        self.say(format!(
                            "Quest {} wants an item on a slot bar but named {named:?} instead \
                             of a bar and an item - not guessing",
                            q.id
                        ));
                        Plan::Giver {
                            map: home,
                            take: None,
                        }
                    }
                }
            }
            Phase::Travel => {
                let c = first(C::VISIT_MAP_TYPE).expect("the phase's condition");
                match c.matches.first().and_then(|m| m.trim().parse().ok()) {
                    Some(map) => Plan::Fly {
                        map: faction_map(map, faction),
                        to: None,
                    },
                    None => {
                        self.say(format!("Quest {} asks to be on map {:?}", q.id, c.matches));
                        Plan::Giver {
                            map: home,
                            take: None,
                        }
                    }
                }
            }
            Phase::Field => self.field(q),
            Phase::Sell => {
                let c = first(C::SELL_ORE).expect("the phase's condition");
                match c.matches.first().and_then(|m| ore_type(m)) {
                    Some(ore) => Plan::Sell(ore),
                    None => {
                        self.say(format!(
                            "Quest {} wants ore {:?} sold, unknown",
                            q.id, c.matches
                        ));
                        Plan::Giver {
                            map: home,
                            take: None,
                        }
                    }
                }
            }
            Phase::Asset => {
                let c = first(C::VISIT_MAP_ASSET).expect("the phase's condition");
                let kind = (c.matches.first())
                    .and_then(|m| m.trim().parse::<i16>().ok())
                    .and_then(|t| orbiter_protocol::AssetType::from_i16(t).ok())
                    .map(|t| format!("{t:?}").to_lowercase());
                // A home station's asset (its hangar, say) without a map named: on the home map.
                let home_asset = kind.as_deref().is_some_and(|k| k.ends_with("_home"));
                let map = condition_map(q, c)
                    .map(|m| faction_map(m, faction))
                    .unwrap_or(if home_asset { home } else { here });
                let Some(kind) = kind else {
                    self.say(format!(
                        "Quest {} wants map asset {:?}, which is not a type this can look up - \
                         parking",
                        q.id, c.matches
                    ));
                    return Plan::Giver {
                        map: home,
                        take: None,
                    };
                };
                let at = (world.map_id == Some(map))
                    .then(|| world.stations.values().find(|s| s.kind == kind))
                    .flatten()
                    .map(|s| (s.x, s.y));
                Plan::Fly { map, to: at }
            }
            Phase::StarterGate => {
                if world.map_id == Some(STARTER_GATE_MAP) {
                    return Plan::Work {
                        quest: q.id,
                        map: Some(STARTER_GATE_MAP),
                        select: false,
                    };
                }
                if world.map_id != Some(home) {
                    return Plan::Fly {
                        map: home,
                        to: None,
                    };
                }
                // The portal no gate of the map's table is at: the starter gate's [guess].
                let atlas = Atlas::known();
                let portal = (world.portals.values())
                    .find(|p| atlas.leads_to(home, p.x, p.y).is_none())
                    .map(|p| (p.x, p.y));
                match portal {
                    Some(portal) => Plan::Gate { map: home, portal },
                    None => {
                        self.say(format!(
                            "Quest {} wants the starter gate (map 223) and no portal to it is on \
                             map {}",
                            q.id,
                            map_name(home)
                        ));
                        Plan::Giver {
                            map: home,
                            take: None,
                        }
                    }
                }
            }
            Phase::Clan => {
                if s.clan_tag.trim().is_empty() {
                    self.say(format!(
                        "Quest {} wants the account in a clan and no clan name or tag is set \
                         (Train Builder > 0 - 7 Levels) - skipping it and carrying on levelling",
                        q.id
                    ));
                    return hunt;
                }
                if self.clan_done { hunt } else { Plan::Clan }
            }
            Phase::Skylab => {
                self.say(format!(
                    "Quest {} waits on a Skylab upgrade - the Skylab Builder task builds it; \
                     levelling meanwhile",
                    q.id
                ));
                hunt
            }
            Phase::Giver => Plan::Giver {
                map: home,
                take: None,
            },
            Phase::Unknown => {
                let open: Vec<String> = (q.conditions.values().filter(|c| c.open()))
                    .map(|c| format!("{:?}", c.kind))
                    .collect();
                self.say(format!(
                    "Quest {} has a condition this stage does not handle - parking at the giver \
                     until it is mapped. {}",
                    q.id,
                    open.join(", ")
                ));
                Plan::Giver {
                    map: home,
                    take: None,
                }
            }
        }
    }

    /// Kills and boxes; an ore upgrade once the kills are done.
    fn field(&mut self, q: &Quest) -> Plan {
        let killing = (q.conditions.values())
            .any(|c| c.open() && field_kind(c.kind) && c.kind != C::USE_ORE_UPDATE);
        let upgrade = (q.conditions.values()).find(|c| c.open() && c.kind == C::USE_ORE_UPDATE);
        if !killing && let Some(c) = upgrade {
            let slot = (c.matches.iter()).find_map(|m| {
                if m.eq_ignore_ascii_case("LASER") {
                    Some(0)
                } else if m.eq_ignore_ascii_case("ROCKET") {
                    Some(1)
                } else {
                    None
                }
            });
            let ore = (c.matches.iter())
                .find_map(|m| ORE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(m)))
                .and_then(|i| i32::try_from(i).ok());
            let (Some(slot), Some(ore)) = (slot, ore) else {
                self.say(format!(
                    "Mission {} wants an ore upgrade {:?} that no capture has shown - not \
                     applying it",
                    q.id, c.matches
                ));
                return Plan::Idle(format!("mission {}: an ore upgrade it can't do", q.id));
            };
            return Plan::Upgrade {
                quest: q.id,
                slot,
                ore,
            };
        }
        Plan::Work {
            quest: q.id,
            map: None,
            select: false,
        }
    }

    /// Gone for now: skipped, not taken at this level (unless the list offers it now), or
    /// locked below the level the list says it needs.
    fn gone(&self, world: &World, id: i32, level: u32) -> bool {
        let listed = world.quest_list.get(&id);
        let offered = listed.is_some_and(|q| q.status == AVAILABLE);
        self.skipped.contains(&id)
            || (self.unavailable.get(&id) == Some(&level) && !offered)
            || self.need(world, id, level).is_some()
    }

    /// The home giver's offers read in full at `level`: the kill quests on offer kept.
    fn read_offers(&mut self, world: &World, level: u32) {
        self.infos_read_at = Some(level);
        self.offers = (world.quest_list.iter())
            .filter(|(id, q)| q.status == AVAILABLE && !mission(**id))
            .map(|(&id, _)| id)
            .collect();
    }

    /// The level a quest not held needs, when the list has it (or last had it) locked above
    /// `level`.
    fn need(&self, world: &World, id: i32, level: u32) -> Option<u32> {
        let min = *self.locked.get(&id)?;
        (!world.quests.contains_key(&id) && min > level).then_some(min)
    }

    /// 7 - 17 levels. A mission it can neither take nor work (locked, not on offer) waits; with
    /// nothing else, the gap filler runs until one can.
    fn missions(&mut self, world: &World, profile: &Profile, level: u32, faction: i32) -> Plan {
        let slot = |n: u32| slot_map(n, faction);
        let (Some(x3), Some(x4), Some(x8)) = (slot(3), slot(4), slot(8)) else {
            return Plan::Idle("the ship has no company".into());
        };
        // Whether a mission waits (not on offer, passed over).
        let mut waited = false;
        if !self.is_done(world, MISSION_101001) && !self.skipped.contains(&MISSION_101001) {
            if world.quests.contains_key(&MISSION_101001) {
                return Plan::Work {
                    quest: MISSION_101001,
                    map: Some(x3),
                    select: true,
                };
            }
            if !self.gone(world, MISSION_101001, level) {
                let take = Plan::Giver {
                    map: x4,
                    take: Some(MISSION_101001),
                };
                return self.room(world, profile, level, faction, 1, take);
            }
            // Locked below a level: the gap until then. Not on offer: passed over, as before.
            waited = true;
            if let Some(n) = self.need(world, MISSION_101001, level) {
                return self.gap(world, profile, level, faction, Some(n));
            }
        }
        // The kill-players missions only with Push quests on: else passed over, taken or held.
        let push = profile.train_builder.levels_7_17.push.enabled;
        for batch in &BATCHES_7_17 {
            let open: Vec<i32> = (batch.quests.iter().copied())
                .filter(|&id| !self.is_done(world, id) && !self.skipped.contains(&id))
                .filter(|&id| push || !push_mission(batch, id))
                .collect();
            if open.is_empty() {
                continue;
            }
            if level < batch.level {
                return self.gap(world, profile, level, faction, Some(batch.level));
            }
            let Some(center) = slot(batch.center) else {
                break;
            };
            let running = |id: &&i32| world.quests.contains_key(*id);
            // Taken first, all of those it can; then worked step by step.
            let takeable = (open.iter())
                .find(|id| !running(id) && !self.gone(world, **id, level))
                .copied();
            if let Some(id) = takeable {
                let needed = (open.iter())
                    .filter(|id| !running(id) && !self.gone(world, **id, level))
                    .count();
                let take = Plan::Giver {
                    map: center,
                    take: Some(id),
                };
                return self.room(world, profile, level, faction, needed, take);
            }
            for q in (batch.steps.iter())
                .filter(|s| open.contains(&s.quest))
                .filter_map(|s| world.quests.get(&s.quest))
            {
                if let Some(s) = step_on(batch.steps, q) {
                    let map = match s.at {
                        Where::Slot(n) => slot(n),
                        Where::Map(m) => Some(m),
                        Where::Stay => None,
                    };
                    return Plan::Work {
                        quest: q.id,
                        map,
                        select: true,
                    };
                }
            }
            // Running, but no step for it now: worked where its conditions say.
            if let Some(&id) = open.iter().find(running) {
                return Plan::Work {
                    quest: id,
                    map: None,
                    select: true,
                };
            }
            // None of them can be taken now: the gap while one is locked below a level (the
            // order kept), else the next batch.
            waited = true;
            let needs = (open.iter()).filter_map(|&id| self.need(world, id, level));
            let needs = needs.min();
            if needs.is_some() {
                return self.gap(world, profile, level, faction, needs);
            }
        }
        let last_done = FINAL_WAVE.iter().all(|&id| self.done.contains(&id));
        if last_done && level >= FINAL_LEVEL {
            self.say("7-17: waiting at the x-8 mission center for the next instructions".into());
            return Plan::Giver {
                map: x8,
                take: None,
            };
        }
        if waited || level < FINAL_LEVEL {
            let at = (level < FINAL_LEVEL).then_some(FINAL_LEVEL);
            return self.gap(world, profile, level, faction, at);
        }
        Plan::Grind {
            map: world.map_id.unwrap_or(x8),
            table: true,
        }
    }

    /// The 7 - 17 gap (once 101001 is done and the next missions need a higher level): a kill quest
    /// held worked, else one taken at the home giver once its offers are read, else anything killed
    /// on the home x-3. `missions` comes back to the missions on each plan, so one on offer again
    /// (the level reached, the list changed) wins at once.
    fn gap(
        &mut self,
        world: &World,
        profile: &Profile,
        level: u32,
        faction: i32,
        need: Option<u32>,
    ) -> Plan {
        let why = match need {
            Some(n) => format!("7-17: no mission until level {n}"),
            None => "7-17: no mission on offer".into(),
        };
        let (plan, doing) = self.filler(world, profile, level, faction);
        let said = format!("{why}, {doing}");
        self.say(said.clone());
        self.gap = Some(said);
        plan
    }

    /// What fills the gap, and its words: the easy kill quests held worked all at once; once none
    /// is left to work, those done handed in and the free slots filled in the same visit; at the
    /// home giver anyway, the same.
    fn filler(
        &mut self,
        world: &World,
        profile: &Profile,
        level: u32,
        faction: i32,
    ) -> (Plan, String) {
        let (Some(home), Some(x3)) = (home_map(faction), slot_map(HUNT_SLOT, faction)) else {
            return (Plan::Idle(String::new()), "the ship has no company".into());
        };
        // Taken: no longer on offer (one not on offer after all is `unavailable`).
        self.offers.retain(|id| !world.quests.contains_key(id));
        let easy = |q: &Quest| filler_map(q, profile, level, faction);
        // The kill quests held (taken here or by hand) and their maps; those taken here done.
        let held: BTreeMap<i32, u32> = (world.quests.values())
            .filter(|q| !mission(q.id) && !self.skipped.contains(&q.id))
            .filter_map(|q| Some((q.id, easy(q)?)))
            .collect();
        let done: Vec<i32> = (world.quests.values())
            .filter(|q| self.fillers.contains(&q.id) && handed_in(q))
            .map(|q| q.id)
            .collect();
        let giver = |take| Plan::Giver { map: home, take };
        let hand_in = |done: &[i32]| (giver(None), format!("handing in kill quests {done:?}"));
        let read = self.infos_read_at == Some(level);
        let at_home = world.map_id == Some(home) && !world.quest_givers.is_empty();
        if at_home && read {
            if !done.is_empty() {
                return hand_in(&done);
            }
            if let Some(id) = self.offer(world, profile, &held, level, faction) {
                self.fillers.insert(id);
                return (giver(Some(id)), format!("taking kill quest {id}"));
            }
        }
        if !held.is_empty() {
            let quests: Vec<i32> = held.keys().copied().collect();
            let words = format!("working kill quests {quests:?}");
            return (Plan::Fill { quests }, words);
        }
        if !done.is_empty() {
            return hand_in(&done);
        }
        if !read {
            return (giver(None), "reading the kill quests on offer".into());
        }
        if let Some(id) = self.offer(world, profile, &held, level, faction) {
            self.fillers.insert(id);
            return (giver(Some(id)), format!("taking kill quest {id}"));
        }
        let table = profile.train_builder.levels_7_17.respect_npc_table;
        (
            Plan::Grind { map: x3, table },
            format!("no kill quest, killing NPCs on {}", map_name(x3)),
        )
    }

    /// The next kill quest to take while there's a free slot: on a map one held is on first (worked
    /// together), then the easiest (the lowest map).
    fn offer(
        &self,
        world: &World,
        profile: &Profile,
        held: &BTreeMap<i32, u32>,
        level: u32,
        faction: i32,
    ) -> Option<i32> {
        if world.quest_slots.is_some_and(|n| n <= 0) {
            return None;
        }
        let live = (world.quest_list.iter())
            .filter(|(_, q)| q.status == AVAILABLE)
            .map(|(&id, _)| id);
        (self.offers.iter().copied().chain(live))
            .filter(|id| {
                // The list read here and now has the last word.
                let listed = world.quest_list.get(id);
                listed.is_none_or(|q| q.status == AVAILABLE)
                    && !mission(*id)
                    && !world.quests.contains_key(id)
                    && !world.completed_quests.contains(id)
                    && !self.gone(world, *id, level)
                    // Not taken after every accept: not again at this level, listed or not.
                    && self.unavailable.get(id) != Some(&level)
            })
            .filter_map(|id| {
                let map = filler_map(world.quest_infos.get(&id)?, profile, level, faction)?;
                let apart = !held.values().any(|&m| m == map);
                Some((apart, map, id))
            })
            .min()
            .map(|(_, _, id)| id)
    }

    /// Room for `needed` missions before `take`: with too few free slots, the gap's kill quests it
    /// took (never a mission or one taken by hand) are finished and handed in when nearly done
    /// (their kills done, or two or fewer left on this map) and cancelled otherwise; `take` once
    /// none is left, or the slots are enough.
    fn room(
        &mut self,
        world: &World,
        profile: &Profile,
        level: u32,
        faction: i32,
        needed: usize,
        take: Plan,
    ) -> Plan {
        let free = (world.quest_slots).map_or(needed, |n| usize::try_from(n).unwrap_or(0));
        let ours: Vec<&Quest> = (world.quests.values())
            .filter(|q| self.fillers.contains(&q.id) && !mission(q.id))
            .collect();
        if free >= needed || ours.is_empty() {
            return take;
        }
        let Some(home) = home_map(faction) else {
            return take;
        };
        let nearly = |q: &Quest| {
            let left: i64 = (q.conditions.values())
                .filter(|c| c.open() && kill_type(c.kind))
                .map(|c| (c.goal - c.progress).max(0))
                .sum();
            let here = filler_map(q, profile, level, faction) == world.map_id;
            handed_in(q) || (left <= NEARLY_DONE && here)
        };
        let (keep, cancel): (Vec<&Quest>, Vec<&Quest>) = ours.into_iter().partition(|q| nearly(q));
        let missions = match &take {
            Plan::Giver { take: Some(id), .. } => format!("mission {id}"),
            _ => "the missions".into(),
        };
        self.cancel = cancel.iter().map(|q| q.id).collect();
        self.cancel_why = format!(
            "{missions} can be taken and {free} of {needed} slots are free: cancelling kill \
             quests {:?} taken to fill the gap",
            self.cancel
        );
        let working: Vec<i32> = (keep.iter())
            .filter(|q| !handed_in(q))
            .map(|q| q.id)
            .collect();
        let gap = if working.is_empty() && keep.is_empty() {
            Plan::Idle(format!(
                "making room for {missions}: cancelling kill quests"
            ))
        } else if working.is_empty() {
            Plan::Giver {
                map: home,
                take: None,
            }
        } else {
            Plan::Fill { quests: working }
        };
        let kept: Vec<i32> = keep.iter().map(|q| q.id).collect();
        let said = format!(
            "7-17: making room for {missions}: finishing kill quests {kept:?}, cancelling {:?}",
            self.cancel
        );
        self.say(said.clone());
        self.gap = Some(said);
        gap
    }

    /// The gap's kill quests to cancel, cancelled (paced, given up after a few: then no longer
    /// counted as its own, so the missions are taken anyway).
    fn cancel_fillers(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let gone: Vec<i32> = (self.cancels.keys())
            .filter(|id| !world.quests.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            self.cancels.remove(&id);
            if self.fillers.remove(&id) {
                self.say(format!("kill quest {id} cancelled"));
            }
        }
        let cancel: Vec<i32> = (self.cancel.iter())
            // Never a mission, never one it didn't take.
            .filter(|id| {
                !mission(**id) && world.quests.contains_key(id) && self.fillers.contains(id)
            })
            .copied()
            .collect();
        for id in cancel {
            let (last, tries) = self.cancels.get(&id).copied().unwrap_or((0, 0));
            if tries > 0 && now < last + RESEND {
                continue;
            }
            if tries >= MAX_CANCELS {
                self.say(format!(
                    "kill quest {id} still held after {tries} QuestCancelRequests: keeping it"
                ));
                self.fillers.remove(&id);
                self.cancels.remove(&id);
                continue;
            }
            if tries == 0 {
                let why = self.cancel_why.clone();
                self.say(why);
            }
            self.say(format!("Sent QuestCancelRequest for kill quest {id}"));
            orders.request(requests::cancel_quest(id));
            self.cancels.insert(id, (now, tries + 1));
        }
    }

    /// Prometheus quests: one at a time, taken at the x-8 center, worked on the x-BL.
    fn prometheus(&mut self, world: &World, level: u32, faction: i32) -> Plan {
        let (Some(x8), Some(bl)) = (slot_map(8, faction), slot_map(9, faction)) else {
            return Plan::Idle("the ship has no company".into());
        };
        let next = (PROMETHEUS.iter().copied())
            .find(|&id| !self.is_done(world, id) && !self.gone(world, id, level));
        let Some(id) = next else {
            return Plan::Idle("Prometheus: all ten missions done".into());
        };
        if let Some(plan) = take_at(world, id, x8) {
            return plan;
        }
        match world.quests.get(&id) {
            Some(q)
                if q.conditions
                    .values()
                    .any(|c| c.open() && c.kind == C::USE_ORE_UPDATE) =>
            {
                match self.field(q) {
                    Plan::Work { .. } => Plan::Work {
                        quest: id,
                        map: Some(bl),
                        select: true,
                    },
                    plan => plan,
                }
            }
            _ => Plan::Work {
                quest: id,
                map: Some(bl),
                select: true,
            },
        }
    }

    /// The marked NPC to fly to (`action_npc_mark_*`): the nearest live one.
    fn mark(world: &World, here: (i32, i32), now: Ms) -> Option<(i32, i32)> {
        (world.minimap_marks.iter())
            .filter(|(uid, (_, _, until))| uid.starts_with("action_npc_mark_") && now < *until)
            .map(|(_, &(x, y, _))| (x, y))
            .nearest(here, |&p| p)
    }

    /// At a giver: taking a quest, paced, given up after so many; the list read.
    fn at_giver(&mut self, world: &World, take: Option<i32>, now: Ms, orders: &mut Orders) {
        let since = *self.at_giver_since.get_or_insert(now);
        let level = world.hero.as_ref().map_or(0, |h| h.level);
        let Some(id) = take else {
            if now >= since + LIST_WAIT {
                self.list_read_at = Some(level);
                // Read in full once what every quest on offer asks is known.
                let infos = (world.quest_list.iter())
                    .all(|(id, q)| q.status != AVAILABLE || world.quest_infos.contains_key(id));
                if infos || now >= since + INFOS_WAIT {
                    self.read_offers(world, level);
                }
            }
            // A quest to hand in: the giver approached again (the crew's visit approaches it
            // once, and not at all when the ship was in its range already).
            let hand_in = (world.quests.values().flat_map(|q| q.conditions.values()))
                .any(|c| c.open() && c.kind == C::VISIT_QUEST_GIVER);
            if hand_in && due(self.approached, RESEND, now) {
                self.approached = Some(now);
                orders.quest_giver = world.quest_givers.first().copied();
            }
            return;
        };
        if world.quests.contains_key(&id) {
            return;
        }
        let (quest, last, tries) = self.accepts;
        let tries = if quest == id { tries } else { 0 };
        if tries >= MAX_ACCEPTS {
            // Not on offer here and now: tried again at another level, or once offered.
            self.say(format!(
                "quest {id} still not running after {tries} QuestAcceptRequests: leaving it \
                 until the next level"
            ));
            self.unavailable.insert(id, level);
            self.accepts = (0, 0, 0);
            return;
        }
        // Another quest's accept 2 s after the last; the same again after 5 s.
        let gap = match (quest == id, tries) {
            (false, _) => ACCEPT_GAP,
            (true, 0) => 0,
            _ => ACCEPT_GAP.max(RESEND),
        };
        if quest == 0 || now >= last + gap {
            self.say(format!("Sent QuestAcceptRequest for quest {id}"));
            for m in requests::accept_quest(id) {
                orders.request(m);
            }
            self.accepts = (id, now, tries + 1);
        }
    }

    /// Selected in the HUD first (three asks, then skipped).
    fn selected(&mut self, world: &World, id: i32, now: Ms, orders: &mut Orders) -> bool {
        if world.quest_privileged == Some(id) {
            return true;
        }
        let (quest, last, tries) = self.selects;
        let tries = if quest == id { tries } else { 0 };
        if quest == id && now < last + RESEND {
            return false;
        }
        if tries >= MAX_SELECTS {
            self.say(format!(
                "Mission {id} was not selected after {MAX_SELECTS} requests - skipping it"
            ));
            self.skipped.insert(id);
            return false;
        }
        self.say(format!("selecting mission {id} as the active mission"));
        orders.request(requests::track_quest(id));
        self.selects = (id, now, tries + 1);
        false
    }

    /// Safe mode (Prometheus): once shooting, back off to the nearest portal still shooting;
    /// parked there, a step away when hit, a step closer when out of range.
    fn safe_mode(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let target = world
            .attacking
            .and_then(|id| world.ships.get(&id).map(|s| (id, s)));
        let Some((id, npc)) = target.filter(|(_, s)| s.npc) else {
            (self.safe_npc, self.safe_parked) = (None, false);
            return;
        };
        if self.safe_npc != Some(id) {
            (self.safe_npc, self.safe_parked) = (Some(id), false);
            self.say(format!("Safe mode: shooting {}", npc.name));
        }
        if now < self.safe_step_at + SAFE_STEP_GAP {
            orders.move_to = None;
            return;
        }
        let at = npc.motion.at(now);
        let portal = world.nearest_portal(here);
        let Some(portal) = portal else { return };
        let toward = |from: (i32, i32), to: (i32, i32), by: f64| {
            let d = distance(from, to).max(1.0);
            let k = (by / d).min(1.0);
            (
                (f64::from(from.0) + f64::from(to.0 - from.0) * k) as i32,
                (f64::from(from.1) + f64::from(to.1 - from.1) * k) as i32,
            )
        };
        let to_portal = distance(here, portal);
        let gap = distance(here, at);
        let hit = world.under_fire();
        let step = if !self.safe_parked && to_portal > NEAR {
            // Backing off, the NPC kept in range.
            (gap < SAFE_KEEP).then(|| toward(here, portal, SAFE_STEP))
        } else {
            if !self.safe_parked {
                self.safe_parked = true;
                self.say(format!(
                    "Safe mode: parked at the portal, {} in range",
                    npc.name
                ));
            }
            if hit {
                Some(toward(here, at, -SAFE_ADJUST))
            } else if gap > SAFE_OUT_OF_RANGE {
                Some(toward(here, at, SAFE_ADJUST))
            } else {
                None
            }
        };
        orders.move_to = step;
        if step.is_some() {
            self.safe_step_at = now;
        }
    }

    /// The Quest module on the gap's kill quests, on the maps they're taken for.
    fn fill_host(&mut self, world: &World, profile: &Profile, choice: Choice, quests: &[i32]) {
        let (level, faction) = world.hero.as_ref().map_or((0, 0), |h| (h.level, h.faction));
        self.work.host = Some(QuestHost {
            maps: low_maps(level, faction),
            ..Self::quest_host(profile, choice)
        });
        self.work.only = Some(quests.iter().copied().collect());
    }

    /// Kills and boxes by the Quest module: a marked NPC flown to first, when none of its targets
    /// is in sight.
    fn field_tick(
        &mut self,
        world: &World,
        profile: &Profile,
        choice: Choice,
        now: Ms,
        orders: &mut Orders,
    ) {
        let here = world.hero_at(now);
        let targets = self.work.targets();
        let in_sight = (world.ships.values())
            .any(|s| s.npc && (targets.kill_any || targets.kill.contains(&bare(&s.name))));
        let mark = here.and_then(|h| Self::mark(world, h, now));
        if let (Some(mark), false, None) = (mark, in_sight, world.attacking) {
            let quest = self
                .work
                .lead()
                .map_or_else(String::new, |q| format!(" for quest {q}"));
            self.say(format!(
                "Flying to a marked NPC at ({}, {}){quest}",
                mark.0, mark.1
            ));
            orders.move_to = Some(mark);
        } else {
            self.work.tick(world, profile, now, orders);
            if choice == Choice::Prometheus && profile.train_builder.prometheus.safe_mode {
                self.safe_mode(world, now, orders);
            }
        }
    }

    /// The running missions' objectives, a line each, at most eight.
    fn quest_lines(world: &World) -> Vec<String> {
        (world.quests.values())
            .flat_map(|q| {
                conditions_view(q, world.faction())
                    .into_iter()
                    .filter(|c| c.goal > 0)
                    .map(move |c| {
                        let state = if c.done {
                            " (done)".to_owned()
                        } else {
                            format!(" {}/{}", c.progress, c.goal)
                        };
                        format!("Quest {}: {}{state}", q.id, c.what)
                    })
            })
            .take(STATUS_LINES)
            .collect()
    }
}

/// Rows killing every regular NPC in sight (levelling without the NPC table): an event's, as the
/// Icys, is left to the table's row.
fn kill_any(_: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    let mut row = table.cloned().unwrap_or_default();
    row.kill |= ship.npc && quest::regular(&ship.name);
    row
}

/// Taking `id` at the center on `map`, unless it's running.
fn take_at(world: &World, id: i32, map: u32) -> Option<Plan> {
    (!world.quests.contains_key(&id)).then_some(Plan::Giver {
        map,
        take: Some(id),
    })
}

/// Where a 7 - 17 mission comes in the order: 101001 first, then each batch.
fn stage(id: i32) -> Option<usize> {
    if id == MISSION_101001 {
        return Some(0);
    }
    (BATCHES_7_17.iter())
        .position(|b| b.quests.contains(&id))
        .map(|i| i + 1)
}

/// A batch's kill-players mission: worked where the ship is, as a push quest.
fn push_mission(batch: &Batch, id: i32) -> bool {
    (batch.steps.iter()).any(|s| s.quest == id && s.at == Where::Stay)
}

/// One of the stage's own missions (101001, the batches, Prometheus): never a gap filler.
fn mission(id: i32) -> bool {
    id == MISSION_101001
        || BATCHES_7_17.iter().any(|b| b.quests.contains(&id))
        || PROMETHEUS.contains(&id)
}

/// A gap filler: a quest that asks only NPC kills (on a map, back at the giver), of NPCs on the
/// company's x-1 to x-4 the hero may enter, in the NPC table when the stage respects it. Its map:
/// the one it names, else the lowest that has them all (any NPC: the x-3).
fn filler_map(q: &Quest, profile: &Profile, level: u32, faction: i32) -> Option<u32> {
    let open: Vec<C> = (q.conditions.values().filter(|c| c.open()))
        .map(|c| c.kind)
        .collect();
    let fine = |k: &C| {
        kill_type(*k)
            || matches!(
                k,
                C::QUESTCASE | C::ON_MAP | C::LEVEL | C::VISIT_QUEST_GIVER
            )
    };
    if !open.iter().any(|&k| kill_type(k)) || !open.iter().all(fine) {
        return None;
    }
    let t = targets(q);
    if !t.boxes.is_empty() || !t.unmapped.is_empty() || t.from_table {
        return None;
    }
    if profile.train_builder.levels_7_17.respect_npc_table {
        let table = &profile.npc_killer.npcs;
        let listed = |n: &String| (table.iter()).any(|(key, row)| row.kill && bare(key) == *n);
        if !t.kill.iter().all(listed) {
            return None;
        }
    }
    let low = low_maps(level, faction);
    match mission_map(q) {
        Some(m) => low.contains(&m).then_some(m),
        None if t.kill.is_empty() => slot_map(HUNT_SLOT, faction).filter(|m| low.contains(m)),
        None => {
            let maps: Vec<BTreeSet<u32>> = t.kill.iter().map(|n| spawns(n)).collect();
            low.into_iter()
                .find(|m| maps.iter().all(|on| on.contains(m)))
        }
    }
}

/// The company's x-1 to x-4 the hero may enter: where the gap's kill quests are worked.
fn low_maps(level: u32, faction: i32) -> Vec<u32> {
    (1..=4)
        .filter_map(|n| slot_map(n, faction))
        .filter(|&m| level >= levels::required(m, faction, &BTreeMap::new()))
        .collect()
}

/// Its kills done, only the way back to the giver open.
fn handed_in(q: &Quest) -> bool {
    let open: Vec<C> = (q.conditions.values().filter(|c| c.open()))
        .map(|c| c.kind)
        .collect();
    open.contains(&C::VISIT_QUEST_GIVER) && !open.iter().any(|&k| kill_type(k))
}

impl Module for TrainBuilder {
    /// While working a mission: what its quest worker hunts and sees none of.
    fn wanted_npcs(&self, world: &World) -> Vec<i32> {
        match self.plan {
            Plan::Work { .. } => self.work.wanted(world),
            _ => Vec::new(),
        }
    }

    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        let joined = *self.joined_at.get_or_insert(now);
        let plan = if now < joined + QUESTS_WAIT {
            Plan::Idle("reading the missions held".into())
        } else {
            self.plan(world, profile, now)
        };
        if plan != self.plan {
            tracing::debug!("train builder: {plan:?}");
        }
        self.plan = plan;
        let choice = choose(&profile.train_builder);
        match &self.plan {
            Plan::Idle(_)
            | Plan::Upgrade { .. }
            | Plan::SlotBar { .. }
            | Plan::Clan
            | Plan::Sell(_)
            | Plan::Stop => world.map_id,
            Plan::Fill { quests } => {
                let quests = quests.clone();
                self.fill_host(world, profile, choice, &quests);
                self.work.travel(world, profile, atlas, now)
            }
            Plan::Giver { map, .. } | Plan::Fly { map, .. } | Plan::Gate { map, .. } => {
                // The crew's visit flies to a giver; here only once in its range.
                if matches!(self.plan, Plan::Giver { .. }) && world.quest_givers.is_empty() {
                    world.map_id
                } else {
                    Some(*map)
                }
            }
            Plan::Grind { map, .. } => Some(*map),
            Plan::Work { quest, map, .. } => {
                self.work.host = Some(Self::quest_host(profile, choice));
                self.work.only = Some(BTreeSet::from([*quest]));
                let own = self.work.travel(world, profile, atlas, now);
                // The push missions: the Push quests' maps (the Quest module's), else here.
                let push = world.quests.get(quest).is_some_and(pushable);
                if push { own } else { map.or(own) }
            }
            Plan::Afterwards => {
                self.afterwards.host = Some(Self::quest_host(profile, choice));
                self.afterwards.travel(world, profile, atlas, now)
            }
        }
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let choice = choose(&profile.train_builder);
        let lines = if profile.train_builder.show_quest_status {
            Self::quest_lines(world)
        } else {
            Vec::new()
        };
        let plan = self.plan.clone();
        self.cancel_fillers(world, now, orders);
        if !matches!(plan, Plan::Giver { .. }) {
            self.at_giver_since = None;
        }
        let what: String = match &plan {
            Plan::Idle(why) => why.clone(),
            Plan::Giver { map, take } => {
                let in_range = world.map_id == Some(*map) && !world.quest_givers.is_empty();
                if in_range {
                    self.at_giver(world, *take, now, orders);
                } else if due(self.visit_asked, VISIT_AGAIN, now) {
                    self.visit_asked = Some(now);
                    orders.visit_quest_giver = true;
                    orders.quest_giver_map = Some(*map);
                    orders.quest_giver_for = *take;
                }
                match take {
                    Some(id) => format!("accepting quest {id} at the {} giver", map_name(*map)),
                    None if in_range => "at the quest giver".into(),
                    None => format!("flying to the quest giver on {}", map_name(*map)),
                }
            }
            Plan::Work { quest, select, .. } => {
                if *select && !self.selected(world, *quest, now, orders) {
                    format!("selecting mission {quest}")
                } else {
                    self.work.host = Some(Self::quest_host(profile, choice));
                    self.work.only = Some(BTreeSet::from([*quest]));
                    self.field_tick(world, profile, choice, now, orders);
                    format!("working quest {quest}")
                }
            }
            Plan::Fill { quests } => {
                self.fill_host(world, profile, choice, quests);
                // The quest led with selected (a few asks, none skipped for it: the others' kills
                // count meanwhile).
                if let Some(lead) = self.work.lead()
                    && world.quest_privileged != Some(lead)
                {
                    let (quest, last, tries) = self.selects;
                    let tries = if quest == lead { tries } else { 0 };
                    if tries < MAX_SELECTS && (quest != lead || now >= last + RESEND) {
                        orders.request(requests::track_quest(lead));
                        self.selects = (lead, now, tries + 1);
                    }
                }
                self.field_tick(world, profile, choice, now, orders);
                format!("working kill quests {quests:?}")
            }
            Plan::Upgrade { quest, slot, ore } => {
                let held = world.ores.get(ore).copied().unwrap_or(0);
                if held > 0 {
                    if self
                        .lab_sent
                        .is_none_or(|(q, at)| q != *quest || now >= at + RESEND)
                    {
                        self.lab_sent = Some((*quest, now));
                        let name = ORE_NAMES.get(*ore as usize).unwrap_or(&"ore");
                        self.say(format!(
                            "Mission {quest}: upgrading the {} with 1 {name}",
                            if *slot == 0 { "lasers" } else { "rockets" }
                        ));
                        orders.lab = Some(LabOrder::AskAndTopUp {
                            slot: *slot,
                            ore: *ore,
                            units: 1,
                        });
                    }
                    format!("quest {quest}: kills done, waiting for the ore upgrade to count")
                } else {
                    // None aboard: a cargo box picked up for it, fighting by the NPC table.
                    self.grind.host(None, Some(with_boxes(&["FROM_SHIP"])));
                    self.grind.tick(world, profile, now, orders);
                    format!("quest {quest}: kills done, picking up a cargo box for the ore upgrade")
                }
            }
            Plan::SlotBar { bar, item } => {
                let key = format!("{bar}/{item}");
                if (self.slot_sent.as_ref()).is_none_or(|(k, at)| *k != key || now >= at + RESEND) {
                    self.say(format!("Put {item} on {bar}"));
                    self.slot_sent = Some((key, now));
                    orders.request(requests::slot_bar(bar.clone(), item.clone()));
                }
                format!("setting the slot bar: {item}")
            }
            Plan::Fly { map, to } => {
                if let Some(to) = to {
                    let here = world.hero_at(now);
                    if here.is_some_and(|h| distance(h, *to) > NEAR) {
                        orders.move_to = Some(*to);
                    }
                }
                format!("flying to {}", map_name(*map))
            }
            Plan::Sell(ore) => {
                if due(self.sale_asked, SALE_AGAIN, now) {
                    self.sale_asked = Some(now);
                    orders.sell_for_quest = Some(*ore);
                }
                format!(
                    "selling ore {} at the ore trade",
                    ORE_NAMES.get(*ore as usize).unwrap_or(&"?")
                )
            }
            Plan::Gate { portal, .. } => {
                let here = world.hero_at(now);
                let at = *portal;
                if here.is_some_and(|h| distance(h, at) > NEAR) {
                    orders.move_to = Some(*portal);
                } else {
                    self.say(format!(
                        "Entering the starter gate through portal at ({}, {})",
                        portal.0, portal.1
                    ));
                    orders.jump = true;
                }
                "entering the starter gate".into()
            }
            Plan::Clan => {
                let s = &profile.train_builder.levels_0_7;
                let tag = s.clan_tag.trim();
                if !self.clan_searched {
                    self.say(format!("Searching for clan \"{tag}\""));
                    orders.request(requests::search_clan(tag.to_owned()));
                    self.clan_searched = true;
                } else if let Some((lookup, clans)) = &world.clan_search
                    && lookup.eq_ignore_ascii_case(tag)
                {
                    match exact_clan(clans, tag) {
                        Some(&(id, ref t, _)) => {
                            self.say(format!("Applied to clan {id} [{t}]"));
                            orders.request(requests::apply_clan(id));
                        }
                        None => self.say(format!(
                            "no clan named or tagged exactly \"{tag}\" - not applying; levelling"
                        )),
                    }
                    self.clan_done = true;
                }
                "applying to the clan".into()
            }
            Plan::Grind { map, table } => {
                self.grind
                    .host((!table).then(|| Box::new(kill_any) as RowFn), None);
                self.grind.tick(world, profile, now, orders);
                format!("levelling on {}", map_name(*map))
            }
            Plan::Afterwards => {
                self.afterwards.host = Some(Self::quest_host(profile, choice));
                self.afterwards.tick(world, profile, now, orders);
                "Afterwards: working the missions held".into()
            }
            Plan::Stop => {
                if !self.stopped {
                    self.stopped = true;
                    self.say(
                        "Reached level 7 - stopping at the quest panel. This account needs you to \
                         take it from here."
                            .into(),
                    );
                    orders.ask.push(FleetAsk::Pause(
                        "Level 7 reached - bot stopped, log in and take over".into(),
                    ));
                }
                "0-7: LEVEL 7 REACHED - stopped at the quest panel, take over from here".into()
            }
        };
        // The 7 - 17 gap says why and what fills it.
        let what = self.gap.clone().unwrap_or(what);
        let mut status = vec![what];
        let level = world.hero.as_ref().map_or(0, |h| h.level);
        if profile.train_builder.show_level && level > 0 {
            status.push(format!("Level {level}"));
        }
        status.extend(lines);
        self.status = Some(status.join(" · "));
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        self.status.clone()
    }

    fn joined(&mut self) {
        self.work.joined();
        self.afterwards.joined();
        self.joined_at = None;
        self.visit_asked = None;
        self.at_giver_since = None;
        self.selects = (0, 0, 0);
        self.accepts = (0, 0, 0);
        self.treeless.clear();
        (self.safe_npc, self.safe_parked) = (None, false);
    }
}

/// The clan a search found whose tag or name is exactly `tag` (any case).
fn exact_clan<'a>(clans: &'a [Clan], tag: &str) -> Option<&'a Clan> {
    (clans.iter()).find(|(_, t, n)| t.eq_ignore_ascii_case(tag) || n.eq_ignore_ascii_case(tag))
}

/// One account's "Apply to clan" (the Train Builder's button): searched for the clan, applied to
/// it, or done with the outcome's words.
#[derive(Debug, Clone, PartialEq)]
pub enum ClanApply {
    Searching,
    Applied(i32, String),
    Done(String),
}

/// How long the whole batch may take, and how often it looks.
pub const CLAN_APPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(12_000);
pub const CLAN_APPLY_POLL: std::time::Duration = std::time::Duration::from_millis(250);

impl ClanApply {
    /// Where an account starts: done if it can't apply; otherwise searching, its last search
    /// and application forgotten so their answers are this one's.
    pub fn start(world: &mut World) -> Self {
        match &world.hero {
            None => Self::Done("not in game yet".into()),
            Some(hero) if hero.clan_id != 0 => Self::Done("already in a clan".into()),
            Some(_) => {
                world.clan_search = None;
                world.clan_applied = None;
                Self::Searching
            }
        }
    }

    /// The next step from what the world heard: the clan id to apply to, once found.
    pub fn step(&mut self, world: &World, tag: &str) -> Option<i32> {
        match self {
            Self::Searching => {
                let (lookup, clans) = world.clan_search.as_ref()?;
                if !lookup.eq_ignore_ascii_case(tag) {
                    return None;
                }
                match exact_clan(clans, tag) {
                    Some((id, t, _)) => {
                        *self = Self::Applied(*id, t.clone());
                        Some(*id)
                    }
                    None => {
                        *self = Self::Done("clan not found".into());
                        None
                    }
                }
            }
            Self::Applied(id, t) => {
                match world.clan_applied {
                    Some((applied, true)) if applied == *id => {
                        *self = Self::Done(format!("applied to [{t}]"));
                    }
                    Some((applied, false)) if applied == *id => {
                        *self = Self::Done(format!("refused by [{t}]"));
                    }
                    _ => {}
                }
                None
            }
            Self::Done(_) => None,
        }
    }

    /// The outcome's words when the time is up.
    pub fn outcome(self) -> String {
        match self {
            Self::Searching => "no search answer".into(),
            Self::Applied(_, t) => format!("sent to [{t}]"),
            Self::Done(words) => words,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::world::QuestCondition;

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

    fn quest(id: i32, conditions: Vec<QuestCondition>) -> Quest {
        Quest {
            id,
            kind: STARTER,
            conditions: conditions.into_iter().map(|c| (c.id, c)).collect(),
            ..Quest::default()
        }
    }

    #[test]
    fn apply_to_clan_searches_then_applies_to_the_exact_match() {
        let mut w = World::default();
        assert_eq!(ClanApply::start(&mut w).outcome(), "not in game yet");
        w.apply(
            &orbiter_protocol::Message::ShipInitializationCommand(
                orbiter_protocol::ShipInitializationCommand::default(),
            ),
            0,
        );
        w.hero.as_mut().unwrap().clan_id = 9;
        assert_eq!(ClanApply::start(&mut w).outcome(), "already in a clan");
        w.hero.as_mut().unwrap().clan_id = 0;
        w.clan_search = Some(("old".into(), vec![]));
        let mut a = ClanApply::start(&mut w);
        assert_eq!(
            (a.clone(), w.clan_search.clone()),
            (ClanApply::Searching, None)
        );
        assert_eq!(a.step(&w, "ABC"), None);
        // Another lookup's answer isn't this one's.
        w.clan_search = Some(("x".into(), vec![(1, "ABC".into(), "a".into())]));
        assert_eq!(a.step(&w, "ABC"), None);
        w.clan_search = Some((
            "abc".into(),
            vec![
                (1, "ABCD".into(), "x".into()),
                (2, "Q".into(), "abc".into()),
            ],
        ));
        assert_eq!(a.step(&w, "ABC"), Some(2));
        assert_eq!(a.step(&w, "ABC"), None);
        assert_eq!(a.clone().outcome(), "sent to [Q]");
        w.clan_applied = Some((2, true));
        a.step(&w, "ABC");
        assert_eq!(a.outcome(), "applied to [Q]");
    }

    #[test]
    fn apply_to_clan_says_when_nothing_matches_or_answers() {
        let mut w = World::default();
        w.apply(
            &orbiter_protocol::Message::ShipInitializationCommand(
                orbiter_protocol::ShipInitializationCommand::default(),
            ),
            0,
        );
        let mut a = ClanApply::start(&mut w);
        assert_eq!(a.clone().outcome(), "no search answer");
        w.clan_search = Some(("abc".into(), vec![(1, "ABCD".into(), "x".into())]));
        assert_eq!(a.step(&w, "abc"), None);
        assert_eq!(a.outcome(), "clan not found");
    }

    #[test]
    fn one_stage_at_a_time() {
        let mut s = TrainBuilderSettings::default();
        assert_eq!(choose(&s), Choice::Neither);
        s.levels_7_17.enabled = true;
        assert_eq!(choose(&s), Choice::Levels7To17);
        s.levels_0_7.enabled = true;
        assert_eq!(choose(&s), Choice::Conflict);
        // The defaults: stop at 7, show the quests.
        assert!(s.levels_0_7.stop_at_level_7 && s.show_quest_status);
    }

    #[test]
    fn company_maps() {
        // 1-2 for VRU is 3-2; the x-N slots: x-4, x-5, x-8, x-BL.
        assert_eq!(faction_map(2, 3), 10);
        assert_eq!(faction_map(29, 2), 29);
        assert_eq!(slot_map(4, 1), Some(4));
        assert_eq!(slot_map(5, 2), Some(21));
        assert_eq!(slot_map(8, 3), Some(28));
        assert_eq!(slot_map(9, 2), Some(307));
        assert_eq!(slot_map(3, 0), None);
    }

    #[test]
    fn the_first_open_condition_of_a_kind_decides_the_phase() {
        let q = quest(
            1,
            vec![
                condition(1, C::KILL_NPC, &["2"], vec![]),
                condition(
                    2,
                    C::PUT_ITEM_IN_SLOT_BAR,
                    &["standardSlotBar", "ammunition_laser_lcb-10"],
                    vec![],
                ),
            ],
        );
        assert_eq!(phase_of(&q), Phase::SlotBar);
        let q = quest(
            1,
            vec![
                condition(1, C::KILL_NPC, &["2"], vec![]),
                condition(2, C::SELL_ORE, &["1"], vec![]),
            ],
        );
        assert_eq!(phase_of(&q), Phase::Field);
        let q = quest(1, vec![condition(1, C::FINISH_STARTER_GATE, &[], vec![])]);
        assert_eq!(phase_of(&q), Phase::StarterGate);
        let q = quest(1, vec![condition(1, C::IN_CLAN, &[], vec![])]);
        assert_eq!(phase_of(&q), Phase::Clan);
        let q = quest(1, vec![condition(1, C::VISIT_QUEST_GIVER, &[], vec![])]);
        assert_eq!(phase_of(&q), Phase::Giver);
        let q = quest(1, vec![condition(1, C::BEACON_TAKEOVER, &[], vec![])]);
        assert_eq!(phase_of(&q), Phase::Unknown);
        let mut done = condition(1, C::PUT_ITEM_IN_SLOT_BAR, &["a", "b"], vec![]);
        done.completed = true;
        let q = quest(
            1,
            vec![done, condition(2, C::UPDATE_SKYLAB_TO_LEVEL, &[], vec![])],
        );
        assert_eq!(phase_of(&q), Phase::Skylab);
    }

    #[test]
    fn a_step_holds_while_its_counter_is_open() {
        let steps = &BATCHES_7_17[3].steps;
        // 116007: on 5-1 while its 5-1 kills are open, then on 5-2.
        let mut q = quest(
            116007,
            vec![
                condition(1, C::KILL_NPC, &["79"], vec![2]),
                condition(2, C::ON_MAP, &["91"], vec![]),
                condition(3, C::KILL_NPC, &["79"], vec![4]),
                condition(4, C::ON_MAP, &["92"], vec![]),
            ],
        );
        assert_eq!(step_on(steps, &q).map(|s| s.at), Some(Where::Map(91)));
        q.conditions.get_mut(&1).unwrap().completed = true;
        assert_eq!(step_on(steps, &q).map(|s| s.at), Some(Where::Map(92)));
    }

    fn world(level: u32) -> World {
        use orbiter_protocol::{Message, ShipInitializationCommand};
        let mut w = World::default();
        let init = ShipInitializationCommand {
            userId: 7,
            mapId: 1,
            factionId: 1,
            level: level as i32,
            ..Default::default()
        };
        w.apply(&Message::ShipInitializationCommand(init), 0);
        w
    }

    fn profile_0_7() -> Profile {
        let mut p = Profile::default();
        p.train_builder.levels_0_7.enabled = true;
        p
    }

    #[test]
    fn a_home_station_asset_without_a_map_is_visited_on_the_home_map() {
        let mut train = TrainBuilder::new(1);
        let mut w = world(3);
        w.map_id = Some(2);
        // Quest 20008's last step: the home hangar (asset type 48), no map named.
        let q = quest(
            20008,
            vec![condition(1, C::VISIT_MAP_ASSET, &["48"], vec![])],
        );
        w.quests.insert(q.id, q);
        assert_eq!(
            train.plan(&w, &profile_0_7(), 0),
            Plan::Fly { map: 1, to: None }
        );
    }

    #[test]
    fn starters_are_taken_lowest_first_then_levelled_after() {
        let mut train = TrainBuilder::new(1);
        let mut w = world(2);
        let slim = |kind, status| crate::game::world::QuestSlim {
            kind,
            min_level: 1,
            status,
        };
        w.quest_list.insert(20012, slim(STARTER, AVAILABLE));
        w.quest_list.insert(5, slim(STARTER, AVAILABLE));
        w.quest_list.insert(105003, slim(2, AVAILABLE));
        let p = profile_0_7();
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 1,
                take: Some(5)
            }
        );
        w.quest_list.clear();
        w.quest_list.insert(105003, slim(2, AVAILABLE));
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 1,
                take: Some(105003)
            }
        );
        // Nothing on offer: the list read once at this level, then the home x-3.
        w.quest_list.clear();
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        train.list_read_at = Some(2);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Grind {
                map: 3,
                table: false
            }
        );
        // Level 7: stopped at the giver.
        let w = world(7);
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
    }

    #[test]
    fn a_held_mission_is_awaited_after_joining_not_taken_again() {
        // Live: the plan read no missions on the first tick (they came 50 ms after the ship),
        // and the ship went off to take 101001 at x-4 though it held it.
        let mut train = TrainBuilder::new(1);
        let mut p = Profile::default();
        p.train_builder.levels_7_17.enabled = true;
        let mut w = world(8);
        let atlas = Atlas::default();
        assert_eq!(train.travel(&w, &p, &atlas, 100), Some(1));
        let mut orders = Orders::default();
        train.tick(&w, &p, 100, &mut orders);
        assert!(!orders.visit_quest_giver);
        w.quests
            .insert(MISSION_101001, quest(MISSION_101001, vec![]));
        assert_eq!(train.travel(&w, &p, &atlas, 3100), Some(3));
        assert!(matches!(
            train.plan,
            Plan::Work {
                quest: MISSION_101001,
                ..
            }
        ));
        // A new connection waits again.
        train.joined();
        assert_eq!(train.travel(&w, &p, &atlas, 9000), Some(1));
    }

    #[test]
    fn missions_go_by_batch_and_step() {
        let mut train = TrainBuilder::new(1);
        let mut p = Profile::default();
        p.train_builder.levels_7_17.enabled = true;
        let mut w = world(8);
        // 101001 first: taken at x-4, worked on x-3.
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(MISSION_101001)
            }
        );
        w.quests
            .insert(MISSION_101001, quest(MISSION_101001, vec![]));
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Work {
                quest: MISSION_101001,
                map: Some(3),
                select: true
            }
        );
        w.quests.clear();
        w.completed_quests.insert(MISSION_101001);
        // The first batch, all taken at x-4, then 114008 on x-4 first.
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114001)
            }
        );
        for &id in BATCHES_7_17[0].quests {
            w.quests.insert(
                id,
                quest(id, vec![condition(1, C::KILL_NPC, &["2"], vec![])]),
            );
        }
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Work {
                quest: 114008,
                map: Some(4),
                select: true
            }
        );
        // All five done: the second batch at x-8.
        for &id in BATCHES_7_17[0].quests {
            w.quests.remove(&id);
            w.completed_quests.insert(id);
        }
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 20,
                take: Some(115001)
            }
        );
    }

    #[test]
    fn prometheus_goes_mission_by_mission_on_the_bl() {
        let mut train = TrainBuilder::new(1);
        let mut p = Profile::default();
        p.train_builder.prometheus.enabled = true;
        let mut w = world(17);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 20,
                take: Some(117041)
            }
        );
        w.quests.insert(
            117041,
            quest(
                117041,
                vec![
                    condition(1, C::KILL_NPC, &["2"], vec![]),
                    condition(2, C::USE_ORE_UPDATE, &["LASER", "PROMERIUM"], vec![]),
                ],
            ),
        );
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Work {
                quest: 117041,
                map: Some(306),
                select: true
            }
        );
        w.quests
            .get_mut(&117041)
            .unwrap()
            .conditions
            .get_mut(&1)
            .unwrap()
            .completed = true;
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Upgrade {
                quest: 117041,
                slot: 0,
                ore: 6
            }
        );
    }

    #[test]
    fn the_upgrade_box_pickup_keeps_to_the_npc_table_after_a_grind() {
        let mut w = World::default();
        crate::game::testing::npc(&mut w, 9, "-=[ Streuner ]=-", (100, 100));
        let p = Profile::default();
        let streuner = |train: &TrainBuilder| train.grind.row(&p, &w.ships[&9]).kill;
        let mut train = TrainBuilder::new(1);
        train.plan = Plan::Grind {
            map: 1,
            table: false,
        };
        train.tick(&w, &p, 0, &mut Orders::default());
        assert!(streuner(&train));
        train.plan = Plan::Upgrade {
            quest: 117041,
            slot: 0,
            ore: 6,
        };
        train.tick(&w, &p, 0, &mut Orders::default());
        assert!(!streuner(&train));
    }

    #[test]
    fn grinding_without_the_table_leaves_event_npcs_unless_their_row_kills() {
        let mut w = World::default();
        let npcs = [
            (1, "-=[ Saimon ]=-"),
            (2, "..::{ Boss Mordon }::.."),
            (3, "<=< Icy >=>"),
            (4, "<=< Ice Meteoroid >=>"),
            (5, "<=< Skoll's Icy >=>"),
        ];
        for (id, name) in npcs {
            crate::game::testing::npc(&mut w, id, name, (100, 100));
        }
        let mut p = Profile::default();
        let mut train = TrainBuilder::new(1);
        train.plan = Plan::Grind {
            map: 11,
            table: false,
        };
        let kills = |train: &TrainBuilder, p: &Profile| {
            (1..=5)
                .filter(|id| train.grind.row(p, &w.ships[id]).kill)
                .collect::<Vec<_>>()
        };
        train.tick(&w, &p, 0, &mut Orders::default());
        assert_eq!(kills(&train, &p), [1, 2]);
        // A row the user ticked is fought.
        p.npc_killer.npcs.insert(
            "<=< Icy >=>".into(),
            NpcRow {
                kill: true,
                ..NpcRow::default()
            },
        );
        assert_eq!(kills(&train, &p), [1, 2, 3]);
    }

    fn slim(min_level: i32, status: i16) -> crate::game::world::QuestSlim {
        crate::game::world::QuestSlim {
            kind: 2,
            min_level,
            status,
        }
    }

    fn profile_7_17() -> Profile {
        let mut p = Profile::default();
        p.train_builder.levels_7_17.enabled = true;
        p
    }

    /// Kill these NPCs (by `game.xml` id), on this map if one.
    fn kill_quest(id: i32, npcs: &[&str], map: Option<&str>) -> Quest {
        let mut conditions = vec![condition(1, C::KILL_NPC, npcs, vec![])];
        if let Some(map) = map {
            conditions[0].children = vec![2];
            conditions.push(condition(2, C::ON_MAP, &[map], vec![]));
        }
        Quest {
            kind: 2,
            ..quest(id, conditions)
        }
    }

    #[test]
    fn the_7_17_gap_works_kill_quests_until_a_mission_is_on_offer() {
        // 101001 done, the first batch locked until level 10, at level 8.
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(8);
        w.completed_quests.insert(MISSION_101001);
        for &id in BATCHES_7_17[0].quests {
            w.quest_list.insert(id, slim(10, 0));
        }
        // The home giver's offers read first.
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        assert_eq!(
            train.gap.as_deref(),
            Some("7-17: no mission until level 10, reading the kill quests on offer")
        );
        // On offer: Lordakias on 1-2, Kristallins (x-6 and up, too hard), players, ore.
        let offers = [
            (2001, kill_quest(2001, &["2"], Some("2"))),
            (2002, kill_quest(2002, &["9"], None)),
            (
                2003,
                quest(2003, vec![condition(1, C::KILL_PLAYERS, &[], vec![])]),
            ),
            (
                2004,
                quest(2004, vec![condition(1, C::COLLECT, &["1"], vec![])]),
            ),
        ];
        for (id, q) in offers {
            w.quest_list.insert(id, slim(1, AVAILABLE));
            w.quest_infos.insert(id, q);
        }
        train.read_offers(&w, 8);
        // On another map (a new connection: the list has only what runs, the definitions are
        // carried over): the offer is still known.
        let mut away = world(8);
        away.completed_quests.insert(MISSION_101001);
        away.quest_infos = w.quest_infos.clone();
        assert_eq!(
            train.plan(&away, &p, 0),
            Plan::Giver {
                map: 1,
                take: Some(2001)
            }
        );
        // Still on the way to the giver: the same one, not the next.
        assert_eq!(
            train.plan(&away, &p, 0),
            Plan::Giver {
                map: 1,
                take: Some(2001)
            }
        );
        train.fillers.clear();
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 1,
                take: Some(2001)
            }
        );
        // Taken (away from the giver): worked by the Quest module.
        w.quests.insert(2001, kill_quest(2001, &["2"], Some("2")));
        assert_eq!(train.plan(&w, &p, 0), Plan::Fill { quests: vec![2001] });
        assert_eq!(
            train.gap.as_deref(),
            Some("7-17: no mission until level 10, working kill quests [2001]")
        );
        // Its kills done, back to the giver to hand it in.
        let q = w.quests.get_mut(&2001).unwrap();
        q.conditions.get_mut(&1).unwrap().completed = true;
        q.conditions
            .insert(3, condition(3, C::VISIT_QUEST_GIVER, &[], vec![]));
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        // Done, nothing easy on offer: anything killed on the home x-3.
        w.quests.clear();
        w.quest_list.remove(&2001);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Grind {
                map: 3,
                table: false
            }
        );
        assert_eq!(
            train.gap.as_deref(),
            Some("7-17: no mission until level 10, no kill quest, killing NPCs on 1-3")
        );
        // Level 10: the missions again, at once.
        let mut w10 = world(10);
        w10.completed_quests.insert(MISSION_101001);
        w10.quest_list = w.quest_list.clone();
        for &id in BATCHES_7_17[0].quests {
            w10.quest_list.insert(id, slim(10, AVAILABLE));
        }
        assert_eq!(
            train.plan(&w10, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114001)
            }
        );
        assert_eq!(train.gap, None);
    }

    #[test]
    fn the_7_17_gap_fills_a_locked_101001_and_the_level_16_batches() {
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(8);
        w.quest_list.insert(MISSION_101001, slim(9, 0));
        train.infos_read_at = Some(8);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Grind {
                map: 3,
                table: false
            }
        );
        assert!(
            train
                .gap
                .as_deref()
                .unwrap()
                .starts_with("7-17: no mission until level 9")
        );
        // The first two batches done: the third needs level 16.
        w.completed_quests.insert(MISSION_101001);
        for &id in (BATCHES_7_17[..2].iter()).flat_map(|b| b.quests) {
            w.completed_quests.insert(id);
        }
        train.plan(&w, &p, 0);
        assert!(
            train
                .gap
                .as_deref()
                .unwrap()
                .starts_with("7-17: no mission until level 16")
        );
    }

    #[test]
    fn a_later_batch_held_is_worked_without_reading_the_list_first() {
        // A new map, no list read: the third batch held says 101001 and the first two are done.
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(16);
        for &id in BATCHES_7_17[2].quests {
            w.quests.insert(id, kill_quest(id, &["2"], None));
        }
        assert!(matches!(
            train.plan(&w, &p, 0),
            Plan::Work { quest: 116010, .. }
        ));
    }

    #[test]
    fn the_kill_players_missions_are_passed_over_without_push_quests() {
        // Level 16, the second batch done but its three kill-players missions, one held.
        let mut train = TrainBuilder::new(1);
        let mut p = profile_7_17();
        let mut w = world(16);
        w.completed_quests.insert(MISSION_101001);
        for &id in BATCHES_7_17[0].quests.iter().chain(&[115001, 115007]) {
            w.completed_quests.insert(id);
        }
        let players = quest(115003, vec![condition(1, C::KILL_PLAYERS, &[], vec![])]);
        w.quests.insert(players.id, players);
        // On to the third batch at the x-5 center.
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 17,
                take: Some(116001)
            }
        );
        // With Push quests on, the second batch first: the other two taken at the x-8 center.
        p.train_builder.levels_7_17.push.enabled = true;
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 20,
                take: Some(115005)
            }
        );
    }

    #[test]
    fn a_locked_batch_stays_locked_on_the_next_connection() {
        // Level 13, 101001 done: the x-4 giver lists the first batch locked until level 14.
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(13);
        w.quest_list.insert(MISSION_101001, slim(0, COMPLETED));
        for &id in BATCHES_7_17[0].quests {
            w.quest_list.insert(id, slim(14, 2));
        }
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        // Off to the home giver, the next map is a new connection: no list until a giver. Still
        // the gap, not back to the x-4 center for 114001.
        let w = world(13);
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        assert_eq!(
            train.gap.as_deref(),
            Some("7-17: no mission until level 14, reading the kill quests on offer")
        );
        // Level 14: the batch at once.
        assert_eq!(
            train.plan(&world(14), &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114001)
            }
        );
    }

    #[test]
    fn a_mission_not_taken_is_tried_again_at_the_next_level() {
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(8);
        let mut orders = Orders::default();
        for i in 0..MAX_ACCEPTS {
            train.at_giver(&w, Some(MISSION_101001), Ms::from(i) * RESEND, &mut orders);
        }
        train.at_giver(&w, Some(MISSION_101001), 100_000, &mut orders);
        assert_eq!(train.unavailable.get(&MISSION_101001), Some(&8));
        // Passed over at this level, as before: the first batch.
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114001)
            }
        );
        // On offer after all, or the next level: taken again.
        w.quest_list.insert(MISSION_101001, slim(1, AVAILABLE));
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(MISSION_101001)
            }
        );
        w.quest_list.clear();
        let w9 = world(9);
        assert_eq!(
            train.plan(&w9, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(MISSION_101001)
            }
        );
    }

    #[test]
    fn kill_quests_fill_the_gap_only_when_easy() {
        let p = profile_7_17();
        // Lordakias: the lowest own map they're on; any NPC: the x-3; Kristallins: none low.
        let lordakia = filler_map(&kill_quest(1, &["2"], None), &p, 8, 1);
        assert!(lordakia.is_some_and(|m| (1..=4).contains(&m)));
        assert_eq!(filler_map(&kill_quest(1, &[], None), &p, 8, 2), Some(7));
        assert_eq!(filler_map(&kill_quest(1, &["9"], None), &p, 8, 1), None);
        // Another company's map, or a map above the level: not one.
        assert_eq!(
            filler_map(&kill_quest(1, &["2"], Some("7")), &p, 8, 1),
            None
        );
        assert_eq!(
            filler_map(&kill_quest(1, &["2"], Some("4")), &p, 2, 1),
            None
        );
        // With the NPC table respected, only NPCs it kills.
        let mut respect = p.clone();
        respect.train_builder.levels_7_17.respect_npc_table = true;
        assert_eq!(
            filler_map(&kill_quest(1, &["2"], None), &respect, 8, 1),
            None
        );
        respect.npc_killer.npcs.insert(
            "-=[ Lordakia ]=-".into(),
            NpcRow {
                kill: true,
                ..NpcRow::default()
            },
        );
        assert_eq!(
            filler_map(&kill_quest(1, &["2"], None), &respect, 8, 1),
            lordakia
        );
        // A mission of the stage is never one.
        assert!(mission(114001) && mission(117050) && !mission(2001));
    }

    /// At the home giver (1-1), level 9, 101001 done and the first batch locked until 14, the
    /// offers read.
    fn at_home_giver(train: &mut TrainBuilder) -> World {
        let mut w = world(9);
        w.quest_givers = BTreeSet::from([1]);
        w.completed_quests.insert(MISSION_101001);
        for &id in BATCHES_7_17[0].quests {
            w.quest_list.insert(id, slim(14, 0));
        }
        train.infos_read_at = Some(9);
        w
    }

    fn offer(w: &mut World, q: Quest) {
        w.quest_list.insert(q.id, slim(1, AVAILABLE));
        w.quest_infos.insert(q.id, q);
    }

    /// Taken: held, a slot less.
    fn take(w: &mut World, q: Quest) {
        w.quest_list.remove(&q.id);
        w.quests.insert(q.id, q);
        w.quest_slots = w.quest_slots.map(|n| n - 1);
    }

    #[test]
    fn the_gap_takes_kill_quests_for_every_free_slot_in_one_visit() {
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = at_home_giver(&mut train);
        w.quest_slots = Some(3);
        // Lordakias (2) on 1-3, Streuners (1) and Lordakias on 1-2, Saimons (6) on 1-3.
        let quests = [
            kill_quest(2001, &["2"], Some("3")),
            kill_quest(2002, &["1"], Some("2")),
            kill_quest(2003, &["2"], Some("2")),
            kill_quest(2004, &["6"], Some("3")),
        ];
        for q in &quests {
            offer(&mut w, q.clone());
        }
        // The easiest first (1-2), then those on its map, then the next map's.
        let took = |plan| match plan {
            Plan::Giver { map: 1, take } => take,
            other => panic!("{other:?}"),
        };
        assert_eq!(took(train.plan(&w, &p, 0)), Some(2002));
        take(&mut w, quests[1].clone());
        assert_eq!(took(train.plan(&w, &p, 0)), Some(2003));
        take(&mut w, quests[2].clone());
        assert_eq!(took(train.plan(&w, &p, 0)), Some(2001));
        take(&mut w, quests[0].clone());
        // No slot left: all three worked at once.
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Fill {
                quests: vec![2001, 2002, 2003]
            }
        );
        // Away, two done and one still to work: worked first; then both handed in together.
        w.quest_givers.clear();
        w.map_id = Some(2);
        for id in [2002, 2003] {
            let q = w.quests.get_mut(&id).unwrap();
            q.conditions.get_mut(&1).unwrap().completed = true;
            q.conditions
                .insert(3, condition(3, C::VISIT_QUEST_GIVER, &[], vec![]));
        }
        assert_eq!(train.plan(&w, &p, 0), Plan::Fill { quests: vec![2001] });
        let q = w.quests.get_mut(&2001).unwrap();
        q.conditions.get_mut(&1).unwrap().completed = true;
        q.conditions
            .insert(3, condition(3, C::VISIT_QUEST_GIVER, &[], vec![]));
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        assert_eq!(
            train.gap.as_deref(),
            Some("7-17: no mission until level 14, handing in kill quests [2001, 2002, 2003]")
        );
        // At the giver: handed in, then the free slots filled again (2004 left on offer).
        w.map_id = Some(1);
        w.quest_givers = BTreeSet::from([1]);
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        for id in [2001, 2002, 2003] {
            w.quests.remove(&id);
            w.completed_quests.insert(id);
        }
        w.quest_slots = Some(3);
        assert_eq!(took(train.plan(&w, &p, 0)), Some(2004));
    }

    #[test]
    fn short_of_slots_for_a_batch_the_gap_quests_are_finished_or_cancelled() {
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = at_home_giver(&mut train);
        // Level 14: the first batch on offer, five slots wanted, two free.
        for &id in BATCHES_7_17[0].quests {
            w.quest_list.insert(id, slim(14, AVAILABLE));
        }
        w.hero.as_mut().unwrap().level = 14;
        w.quest_givers.clear();
        w.map_id = Some(2);
        w.quest_slots = Some(2);
        // Taken here: 2001 one kill short on 1-2 (here), 2002 far off. 2003 taken by hand.
        let mut nearly = kill_quest(2001, &["2"], Some("2"));
        nearly.conditions.get_mut(&1).unwrap().progress = 9;
        w.quests.insert(2001, nearly);
        w.quests.insert(2002, kill_quest(2002, &["2"], Some("3")));
        w.quests.insert(2003, kill_quest(2003, &["1"], Some("2")));
        train.fillers = BTreeSet::from([2001, 2002]);
        train.plan = train.plan(&w, &p, 0);
        assert_eq!(train.plan, Plan::Fill { quests: vec![2001] });
        assert_eq!(train.cancel, BTreeSet::from([2002]));
        // Only 2002 cancelled, once until the resend.
        let mut orders = Orders::default();
        train.tick(&w, &p, 0, &mut orders);
        assert_eq!(orders.requests, [requests::cancel_quest(2002)]);
        let mut orders = Orders::default();
        train.tick(&w, &p, 1000, &mut orders);
        assert!(orders.requests.is_empty());
        // Cancelled: no longer its own.
        w.quests.remove(&2002);
        w.quest_slots = Some(3);
        train.plan = train.plan(&w, &p, 2000);
        train.tick(&w, &p, 2000, &mut Orders::default());
        assert!(!train.fillers.contains(&2002));
        // 2001's kills done: handed in at the home giver first.
        let q = w.quests.get_mut(&2001).unwrap();
        q.conditions.get_mut(&1).unwrap().completed = true;
        q.conditions
            .insert(3, condition(3, C::VISIT_QUEST_GIVER, &[], vec![]));
        assert_eq!(train.plan(&w, &p, 0), Plan::Giver { map: 1, take: None });
        // Handed in: the batch, though 2003 (by hand) still holds a slot.
        w.quests.remove(&2001);
        w.completed_quests.insert(2001);
        w.quest_slots = Some(4);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114001)
            }
        );
        assert!(train.cancel.is_empty());
        let mut orders = Orders::default();
        train.tick(&w, &p, 9000, &mut orders);
        assert!(!orders.requests.contains(&requests::cancel_quest(2003)));
    }

    #[test]
    fn a_mission_or_a_quest_taken_by_hand_is_never_cancelled() {
        let mut train = TrainBuilder::new(1);
        let p = profile_7_17();
        let mut w = world(8);
        // No slot free: a held batch mission and a quest taken by hand. The rest of the batch
        // to take.
        w.quest_slots = Some(0);
        w.quests
            .insert(114001, kill_quest(114001, &["2"], Some("4")));
        w.quests.insert(2003, kill_quest(2003, &["1"], Some("2")));
        // Even if once listed as its own, a mission isn't one.
        train.fillers = BTreeSet::from([114001]);
        assert_eq!(
            train.plan(&w, &p, 0),
            Plan::Giver {
                map: 4,
                take: Some(114002)
            }
        );
        assert!(train.cancel.is_empty());
        let mut orders = Orders::default();
        train.cancel = BTreeSet::from([114001, 2003]);
        train.cancel_fillers(&w, 0, &mut orders);
        assert!(orders.requests.is_empty());
    }
}
