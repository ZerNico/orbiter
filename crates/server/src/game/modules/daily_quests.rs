//! Daily Quests: works the Season Pass's, the Return Battle Pass's (while its missions are
//! current) and Mission Control's daily, weekly and season (one-off) missions, one at a time with
//! the Quest module (kills, collecting, the trips they start with), selling ore for those that
//! want it through the Ore Seller (mining Prometium, Endurium or Terbium first when the hold has
//! too little).
//!
//! The mission worked: the one already worked while it can be done on the map it's working (or
//! it's selling), else the lowest period (daily, weekly, season), one with work on that map first,
//! then the one furthest along; the other missions of its period are worked on the way where they
//! can be. Mission Control is visited once a day (and for a weekly while none is held, or to take
//! one the server failed again) to take its daily and weekly missions it can work that pay a
//! reward ticked; one weekly a visit. A pass's daily or weekly mission it can't do (players to
//! kill or damage, an ore upgrade) is rerolled, a free reroll first, the Season Pass's for
//! uridium up to the day's number set. "Use mines" missions get an ACM-01 every half minute while
//! flying (alone with none other left, mining Prometium on the x-2), "kill players" ones are done
//! on Saturn NPCs if so set. With the hold full, ore and cargo missions wait. A mission it can't
//! get on with (mines or Saturn NPCs never counted, its NPCs on no map it may go to) is left for
//! the day. With nothing workable it waits at a portal; Auto Rotation reads that as done for the
//! day.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::{ConditionType as C, Message, QuestDefinitionModule, QuestType};

use super::QuestModule;
use super::gate::Daily;
use super::quest::{
    QuestHost, describe, has_work_on, ore_type, quest_ore_id, targets, title, workable,
};
use crate::api::{DailyQuestRewards, DailyQuestsSettings, Profile, PushQuestSettings};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::company::{BL_MAPS, company_map};
use crate::game::geometry::distance;
use crate::game::requests;
use crate::game::world::{Ms, ORE_NAMES, Quest, QuestCondition, World, due, map_name};
use crate::game::{events, levels};

/// Its gate key, for Auto Rotation.
pub const KEY: &str = "daily_quests";
const NAME: &str = "Daily Quests";
/// A Mission Control visit not done in this long is given up for the day.
const VISIT_GIVE_UP: Ms = 300_000;
/// After opening the giver, its list awaited this long; between two asks of it, this long.
const LIST_WAIT: Ms = 1500;
const GIVER_SEND_GAP: Ms = 800;
/// A mission's details asked for, awaited this long, then passed over.
const INFO_WAIT: Ms = 5000;
/// The quest giver opened from this near (else flown to), as the Quest module's visits.
const GIVER_RANGE: f64 = 100.0;
/// The Return Battle Pass's missions asked for when this old; again this often (soon after a
/// view, for the pass's id).
const PASS_REFRESH: Ms = 120_000;
const PASS_FOLLOW_UP: Ms = 3000;
/// How long the Return Battle Pass's missions count as current.
const PASS_CURRENT: Ms = 600_000;
/// The bar item that shows the Return Battle Pass.
const PASS_BUTTON: &str = "recallBattlePass";
/// Two rerolls this far apart at least.
const REROLL_GAP: Ms = 5000;
/// A mission whose ore isn't sold now is passed over this long.
const SALE_RETRY: Ms = 1_800_000;
/// The hold counts as full with this little free.
const FULL_HOLD: i32 = 5;
/// A failed Mission Control mission taken again this many times a day.
const MAX_RETRIES_A_DAY: u32 = 3;
/// `QuestType`s: Mission Control's daily and weekly missions.
const DAILY: i16 = QuestType::DAILY as i16;
const WEEKLY: i16 = QuestType::WEEKLY as i16;
/// `OreType`s: Prometium, Endurium, Terbium (mined to sell), Palladium (sold on 5-2).
const PROMETIUM: i32 = 0;
const ENDURIUM: i32 = 1;
const TERBIUM: i32 = 2;
const PALLADIUM: i32 = 8;
/// The ores a mission selling "any ore" may sell, in the order a tie goes by: not Seprom,
/// Promerium or Osmium, which only a mission naming them sells.
const ANY_ORE: [i32; 7] = [PROMETIUM, ENDURIUM, TERBIUM, 4, 5, 3, PALLADIUM];
/// The x-N maps with a quest giver, nearest first on a tie.
const GIVER_SLOTS: [u32; 4] = [1, 4, 5, 8];
/// The PvP maps (4-1 to 4-5): no mission is finished first for being worked there.
const PVP_MAPS: [u32; 5] = [13, 14, 15, 16, 29];
/// The hold full this long: ore and cargo missions wait.
const HOLD_FULL_FOR: Ms = 10_000;
/// A mine laid this often at most, only flying with this far still to go, never with a player
/// this near or this near a portal; after this many uncounted, the mission is left for the day.
const MINE: &str = "ammunition_mine_acm-01";
const MINE_GAP: Ms = 30_000;
const MINE_CLEARANCE: f64 = 600.0;
const MINE_PLAYER_CLEARANCE: f64 = 1000.0;
const MINE_PORTAL_CLEARANCE: f64 = 1000.0;
const MINES_UNCOUNTED: u32 = 12;
/// Where Saturn NPCs are: 4-1 to 4-5 and the x-BL maps; hunted this long with no kill counted,
/// the mission is left for the day (time counted in ticks this close).
const SATURN_MAPS: [u32; 8] = [13, 14, 15, 16, 29, 306, 307, 308];
const HUNT_GIVE_UP: Ms = 3_600_000;
const HUNT_TICK: Ms = 5000;

/// The Season Pass rerolls paid for on a UTC day, kept for the account across restarts.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaidRerolls {
    pub day: i64,
    pub count: u32,
}

/// Where a mission comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    SeasonPass,
    ReturnBattlePass,
    MissionControl,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::SeasonPass => "Season Pass",
            Self::ReturnBattlePass => "Return Battle Pass",
            Self::MissionControl => "Mission Control",
        }
    }
}

/// A mission's period, in the order they're worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Period {
    Daily,
    Weekly,
    /// The Season Pass's season missions, the Return Battle Pass's one-off ones.
    Season,
}

impl Period {
    fn name(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Season => "season",
        }
    }
}

/// A pass's mission: its status (`…MissionStatusType`: 0 and 1 running, 2 locked, 3 to 5
/// completed) and when its period began (the Return Battle Pass's, for its reroll).
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub status: i32,
    pub period_start: i64,
}

impl Pass {
    /// Running: not completed, not locked (the paid pass's).
    fn open(&self) -> bool {
        matches!(self.status, 0 | 1)
    }
}

/// A mission it may work.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub quest: Quest,
    pub source: Source,
    pub period: Period,
    /// A pass's (none: Mission Control's).
    pub pass: Option<Pass>,
}

impl Candidate {
    /// `Season Pass Kill 20 Streuners (123) daily`, `Mission Control Mission 456 weekly`.
    fn label(&self) -> String {
        let name = match &self.pass {
            Some(_) => format!("{} ({})", pass_label(&self.quest), self.quest.id),
            None => named(self.quest.id),
        };
        let period = match (self.source, self.period) {
            (Source::ReturnBattlePass, Period::Season) => "one-off",
            (_, p) => p.name(),
        };
        format!("{} {name} {period}", self.source.name())
    }
}

/// A quest's title, else `Mission 123`.
fn named(id: i32) -> String {
    title(id).unwrap_or_else(|| format!("Mission {id}"))
}

/// A pass mission's title, else what its open conditions ask.
fn pass_label(q: &Quest) -> String {
    title(q.id).unwrap_or_else(|| {
        let open: Vec<String> = (q.conditions.values())
            .filter(|c| c.open())
            .map(describe)
            .collect();
        format!("Mission: {}", open.join(", "))
    })
}

/// What the ship does for it now.
#[derive(Clone, Debug, PartialEq)]
enum Plan {
    /// Where it is (a reroll, a sale asked).
    Stay,
    /// To Mission Control (its map once picked).
    Visit,
    /// This quest by the Quest module; selected in the HUD (Mission Control's).
    Work { quest: Quest, track: bool },
    /// Nothing to work: the Quest module waits at a portal.
    Idle,
}

/// A Mission Control visit under way.
#[derive(Default)]
struct Visit {
    started: Option<Ms>,
    map: Option<u32>,
    opened: Option<Ms>,
    last_send: Option<Ms>,
    info_asked: BTreeMap<i32, Ms>,
    accept_sent: BTreeSet<i32>,
    passed_over: BTreeSet<i32>,
    weekly_taken: bool,
}

/// A mission's sale, as it stands.
#[derive(Clone, Debug, PartialEq)]
enum Sale {
    /// Not now, why.
    Pass(String),
    /// This ore (`OreType`) sold, this much aboard.
    Sell(i32, i64),
    /// This ore mined first (the quests' id for it), this much aboard.
    Mine(i32, i32, i64),
}

pub struct DailyQuests {
    work: QuestModule,
    status: String,
    plan: Plan,
    /// What the Quest module was set to work by `travel` (`Some(None)`: nothing).
    worked: Option<Option<i32>>,
    /// The mission worked.
    current: Option<i32>,
    visit: Visit,
    /// The UTC day Mission Control was last visited; one with no weekly taken.
    visited_day: Option<i64>,
    no_weekly_day: Option<i64>,
    /// Mission Control's daily and weekly missions held when last looked; a failed one is taken
    /// again (how often today).
    held: BTreeSet<i32>,
    retries: BTreeMap<i32, u32>,
    retries_day: Option<i64>,
    retry_due: bool,
    /// The Return Battle Pass's missions asked for, when; that ask a view (its id not known).
    pass_asked: Option<Ms>,
    pass_view_asked: bool,
    /// The last Return Battle Pass request number sent.
    request_id: i32,
    /// The last reroll, the missions rerolled, and each pass period's free rerolls left when one
    /// was spent (spent until the server says another number).
    last_reroll: Option<Ms>,
    rerolled: BTreeSet<i32>,
    spent: BTreeMap<(Source, Period), i32>,
    /// Missions whose sale wasn't done, since when; the sale asked of the Ore Seller (the ore,
    /// how much was aboard).
    sale_blocked: BTreeMap<i32, Ms>,
    sell_asked: Option<(i32, i64)>,
    /// For Auto Rotation: nothing left to work today; done is done until the daily reset.
    complete: bool,
    resets_daily: bool,
    /// Missions left alone for the UTC day.
    left_today: BTreeMap<i32, i64>,
    /// The hold full since; ore and cargo missions waiting for room.
    full_since: Option<Ms>,
    held_by_hold: bool,
    /// The last mine laid; the mission and progress the mines were laid for, how many since.
    mine_at: Option<Ms>,
    mines_for: Option<(i32, i64)>,
    mines_laid: u32,
    /// The Saturn hunt: the mission and kills counted, the time hunted since, the last tick.
    hunt: Option<(i32, i64)>,
    hunted: Ms,
    hunt_tick: Option<Ms>,
    /// Saturn NPCs on these maps for the mission worked (none: no hunt).
    saturn: Option<Vec<u32>>,
    /// The paid rerolls as counted here (none: the account's kept ones), and to keep.
    paid: Option<PaidRerolls>,
    paid_to_save: Option<PaidRerolls>,
}

impl DailyQuests {
    pub fn new(seed: u64) -> Self {
        Self {
            work: QuestModule::new(seed),
            status: "starting".into(),
            plan: Plan::Stay,
            worked: None,
            current: None,
            visit: Visit::default(),
            visited_day: None,
            no_weekly_day: None,
            held: BTreeSet::new(),
            retries: BTreeMap::new(),
            retries_day: None,
            retry_due: false,
            pass_asked: None,
            pass_view_asked: false,
            request_id: 0,
            last_reroll: None,
            rerolled: BTreeSet::new(),
            spent: BTreeMap::new(),
            sale_blocked: BTreeMap::new(),
            sell_asked: None,
            complete: false,
            resets_daily: true,
            left_today: BTreeMap::new(),
            full_since: None,
            held_by_hold: false,
            mine_at: None,
            mines_for: None,
            mines_laid: 0,
            hunt: None,
            hunted: 0,
            hunt_tick: None,
            saturn: None,
            paid: None,
            paid_to_save: None,
        }
    }

    fn log(what: &str) {
        tracing::info!("daily quests: {what}");
    }

    /// The tick, `day` the UTC day: its work, then its day as it stands.
    fn turn(&mut self, world: &World, profile: &Profile, day: i64, now: Ms, orders: &mut Orders) {
        self.step(world, profile, day, now, orders);
        self.note_day(&profile.daily_quests, world, day, now);
    }

    /// The tick's work.
    fn step(&mut self, world: &World, profile: &Profile, day: i64, now: Ms, orders: &mut Orders) {
        let s = &profile.daily_quests;
        self.saturn = None;
        self.work.also.clear();
        if s.mission_control {
            self.note_failures(world, day);
        }
        self.ask_return_pass(s, world, now, orders);
        let visiting = self.visit_tick(s, world, day, now, orders);
        let all = candidates(world, s, now);
        if visiting {
            return;
        }
        if s.reroll_unworkable && self.reroll(s, &all, world, day, now, orders) {
            self.plan = Plan::Stay;
            return;
        }
        let full = self.note_hold(world, now);
        let open = self.workable_now(all, day, now, full);
        let mine = mine_mission(&open, s, world).cloned();
        if let Some(m) = &mine
            && !self.lay(m, world, now, orders)
        {
            self.left_today.insert(m.quest.id, day);
        }
        // A mission with work on the map being worked (not a PvP one) is finished first.
        let farming = (self.work.farming_map(world)).filter(|m| !PVP_MAPS.contains(m));
        let here = |q: &Quest| farming.is_some_and(|m| has_work_on(q, m, profile));
        let Some(c) = choose(&open, s, self.current, &here) else {
            if let Some(m) = mine.filter(|m| !self.left(m.quest.id, day)) {
                self.current = None;
                let stand_in = quest_ore_id(PROMETIUM).map_or_else(Quest::default, mining);
                self.work_on(stand_in, false, world, profile, now, orders);
                self.status = format!("{} - laying mines", m.label());
                return;
            }
            if self.current.take().is_some() {
                Self::log("No mission left to work");
            }
            self.plan = Plan::Idle;
            self.status = format!("nothing left to work - {}", why_idle(&open));
            if self.worked == Some(None) {
                self.work.tick(world, profile, now, orders);
            }
            return;
        };
        let c = c.clone();
        if self.current != Some(c.quest.id) {
            self.current = Some(c.quest.id);
            Self::log(&format!("Working {}", c.label()));
        }
        if sale_phase(&c.quest) {
            return self.sell(&c, world, profile, now, orders);
        }
        if wants_player_kills(&c.quest) {
            let Some(maps) = self.saturn_maps(&c, world, profile, now) else {
                self.left_today.insert(c.quest.id, day);
                return;
            };
            self.saturn = Some(maps);
        }
        self.work.also = others(&open, s, &c);
        let track = c.source == Source::MissionControl;
        self.work_on(c.quest.clone(), track, world, profile, now, orders);
        let doing = match (&self.saturn, world.map_id) {
            (Some(_), Some(m)) => format!("killing Saturn NPCs on {}", map_name(m)),
            _ => self.work.line().unwrap_or("working").to_owned(),
        };
        self.status = format!("{} - {doing}", c.label());
        if self.work.nowhere_to_work() {
            self.left_today.insert(c.quest.id, day);
            Self::log(&format!(
                "{} left for today: its NPCs are on no map this account can go to",
                c.label()
            ));
        }
    }

    /// Left alone for the day.
    fn left(&self, id: i32, day: i64) -> bool {
        self.left_today.get(&id) == Some(&day)
    }

    /// The missions that may be worked now: not left for the day, no sale passed over, and with
    /// the hold `full` none that only fills it.
    fn workable_now(&self, all: Vec<Candidate>, day: i64, now: Ms, full: bool) -> Vec<Candidate> {
        (all.into_iter())
            .filter(|c| !self.left(c.quest.id, day) && !self.blocked(c.quest.id, now))
            .filter(|c| !(full && needs_hold(&c.quest)))
            .collect()
    }

    /// The hold full (5 free at most) for 10 s, no sale under way: said once.
    fn note_hold(&mut self, world: &World, now: Ms) -> bool {
        let hold = (world.hero.as_ref()).filter(|h| h.cargo_max > 0);
        let full_now = hold.is_some_and(|h| h.cargo_max - h.cargo <= FULL_HOLD);
        if !full_now || self.sell_asked.is_some() {
            self.full_since = None;
        } else if self.full_since.is_none() {
            self.full_since = Some(now);
        }
        let full = self.full_since.is_some_and(|at| now >= at + HOLD_FULL_FOR);
        if full
            && !self.held_by_hold
            && let Some(h) = hold
        {
            Self::log(&format!(
                "The hold is full ({}/{}): ore and cargo missions wait until there is room",
                h.cargo, h.cargo_max
            ));
        }
        self.held_by_hold = full;
        full
    }

    /// A mine laid for a "use mines" mission: every 30 s, flying with 600 still to go, not on the
    /// company's x-1, in a peace area, near a portal or a player. `false`: 12 laid and none
    /// counted, the mission's left for the day.
    fn lay(&mut self, c: &Candidate, world: &World, now: Ms, orders: &mut Orders) -> bool {
        if !due(self.mine_at, MINE_GAP, now) {
            return true;
        }
        let Some(hero) = &world.hero else { return true };
        let here = hero.motion.at(now);
        let home = company_map(1, hero.faction);
        let near_portal =
            (world.portals.values()).any(|p| distance(here, (p.x, p.y)) < MINE_PORTAL_CLEARANCE);
        if world.map_id.is_none() || world.map_id == home || hero.in_peace_area || near_portal {
            return true;
        }
        if !hero.motion.moving(now) || distance(here, hero.motion.to) < MINE_CLEARANCE {
            return true;
        }
        let player_near = (world.ships.values()).any(|s| {
            !s.npc
                && s.user_id != hero.user_id
                && distance(here, s.motion.at(now)) < MINE_PLAYER_CLEARANCE
        });
        if player_near {
            return true;
        }
        let Some(cond) = mine_condition(&c.quest) else {
            return true;
        };
        let id = c.quest.id;
        if self.mines_for != Some((id, cond.progress)) {
            self.mines_for = Some((id, cond.progress));
            self.mines_laid = 0;
        }
        if self.mines_laid >= MINES_UNCOUNTED {
            Self::log(&format!(
                "{} left for today: {} mines laid and none counted",
                c.label(),
                self.mines_laid
            ));
            return false;
        }
        if !world.ready(MINE) {
            return true;
        }
        orders.use_items.push(MINE.into());
        self.mine_at = Some(now);
        self.mines_laid += 1;
        Self::log(&format!(
            "Mine laid for {} ({}/{})",
            c.label(),
            cond.progress,
            cond.goal
        ));
        true
    }

    /// The Saturn maps a "kill players" mission is hunted on: its own maps among 4-1 to 4-5 and
    /// the x-BL ones (only the company's x-BL if it names none), those the account may go to.
    /// None: no such map, or an hour hunted with no kill counted (the mission's left for the day).
    fn saturn_maps(
        &mut self,
        c: &Candidate,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Option<Vec<u32>> {
        let id = c.quest.id;
        let kills: i64 = (c.quest.conditions.values())
            .filter(|c| matches!(c.kind, C::KILL_PLAYER | C::KILL_PLAYERS))
            .map(|c| c.progress)
            .sum();
        if self.hunt != Some((id, kills)) {
            (self.hunt, self.hunted) = (Some((id, kills)), 0);
        }
        if let Some(last) = self.hunt_tick
            && now.saturating_sub(last) < HUNT_TICK
        {
            self.hunted += now - last;
        }
        self.hunt_tick = Some(now);
        let mut maps = saturn_maps(&c.quest);
        let any = maps == SATURN_MAPS;
        let (faction, level) = world.hero.as_ref().map_or((0, 0), |h| (h.faction, h.level));
        let own_bl = crate::game::company::bl_map(faction);
        maps.retain(|&m| {
            let foreign_bl = any && BL_MAPS.contains(&m) && Some(m) != own_bl;
            let allowed = !profile.travel.respect_map_levels
                || level == 0
                || level >= levels::required(m, faction, &BTreeMap::new());
            !foreign_bl && allowed
        });
        if maps.is_empty() || self.hunted >= HUNT_GIVE_UP {
            self.hunted = 0;
            let why = if maps.is_empty() {
                "this account can go to no Saturn map it counts on"
            } else {
                "an hour of hunting Saturn NPCs and none counted"
            };
            Self::log(&format!("{} left for today: {why}", c.label()));
            return None;
        }
        Some(maps)
    }

    /// The Quest module on `quest` (it travels in `travel`, from the next tick if it's new).
    fn work_on(
        &mut self,
        quest: Quest,
        track: bool,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) {
        let id = quest.id;
        self.plan = Plan::Work { quest, track };
        if self.worked == Some(Some(id)) {
            self.work.tick(world, profile, now, orders);
        }
    }

    /// Mission Control's daily and weekly missions held: one gone that the server failed is
    /// taken again at Mission Control, up to 3 times a day.
    fn note_failures(&mut self, world: &World, day: i64) {
        let held: BTreeSet<i32> = (world.quests.values())
            .filter(|q| matches!(q.kind, DAILY | WEEKLY))
            .map(|q| q.id)
            .collect();
        if held == self.held {
            return;
        }
        if self.retries_day != Some(day) {
            self.retries.clear();
            self.retries_day = Some(day);
        }
        for &id in self.held.difference(&held) {
            if !world.failed_quests.contains(&id) {
                continue;
            }
            let n = self.retries.entry(id).or_default();
            *n += 1;
            if *n <= MAX_RETRIES_A_DAY {
                self.retry_due = true;
                Self::log(&format!(
                    "Mission {} failed - taking it again at Mission Control ({n}/{MAX_RETRIES_A_DAY})",
                    named(id)
                ));
            }
        }
        self.held = held;
    }

    /// The Return Battle Pass's missions asked for while its item shows on the bar, every 2 min
    /// (3 s after a view that gave the pass's id).
    fn ask_return_pass(
        &mut self,
        s: &DailyQuestsSettings,
        world: &World,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !s.return_battle_pass || world.features.get(PASS_BUTTON) != Some(&true) {
            return;
        }
        let last = &world.event_pages.last;
        let received = last
            .RecallBattlePassMissionInfoCommand
            .as_ref()
            .map(|(_, at)| *at);
        if received.is_some_and(|at| now.saturating_sub(at) < PASS_REFRESH) {
            return;
        }
        let knows = events::recall_special_id(world).is_some();
        let wait = if self.pass_view_asked && knows {
            PASS_FOLLOW_UP
        } else {
            PASS_REFRESH
        };
        if !due(self.pass_asked, wait, now) {
            return;
        }
        let id = self.next_request(world);
        orders.request(events::recall_missions_message(world, id));
        self.pass_asked = Some(now);
        self.pass_view_asked = !knows;
    }

    /// The next Return Battle Pass request number: past the server's and ours.
    fn next_request(&mut self, world: &World) -> i32 {
        self.request_id = self.request_id.max(events::recall_request_id(world) - 1) + 1;
        self.request_id
    }

    /// Mission Control visited now: on, and a failed mission to take again, the day's visit
    /// not made yet (daily or weekly missions on), or (weekly on) none held and the day's visit
    /// took one.
    fn visit_due(&self, s: &DailyQuestsSettings, world: &World, day: i64) -> bool {
        if !s.mission_control {
            return false;
        }
        if self.retry_due {
            return true;
        }
        if (s.daily || s.weekly) && self.visited_day != Some(day) {
            return true;
        }
        s.weekly && self.no_weekly_day != Some(day) && !holds_weekly(world)
    }

    /// A Mission Control visit's step; `true` while it has the ship.
    fn visit_tick(
        &mut self,
        s: &DailyQuestsSettings,
        world: &World,
        day: i64,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if !self.visit_due(s, world, day) {
            return false;
        }
        let since = *self.visit.started.get_or_insert(now);
        if now > since + VISIT_GIVE_UP {
            self.visit_done("gave up after 5 min", day);
            return false;
        }
        self.plan = Plan::Visit;
        if !(1..=3).contains(&world.faction()) {
            self.status = "waiting for the company to be known".into();
            return true;
        }
        let Some(map) = self.visit.map else {
            self.status = "travelling for Mission Control".into();
            return true;
        };
        if world.map_id != Some(map) {
            self.visit.opened = None;
            self.status = format!("travelling to {} for Mission Control", map_name(map));
            return true;
        }
        let giver =
            (world.stations.iter()).find(|(_, s)| s.kind == "questgiver" && (s.x, s.y) != (0, 0));
        let Some((&giver, at)) = giver else {
            self.status = "looking for the quest giver".into();
            return true;
        };
        let away = world
            .hero_at(now)
            .map_or(0.0, |h| distance(h, (at.x, at.y)));
        if !world.quest_givers.contains(&giver) && away > GIVER_RANGE {
            self.visit.opened = None;
            self.status = "flying to the quest giver".into();
            orders.move_to = Some((at.x, at.y));
            return true;
        }
        let Some(opened) = self.visit.opened else {
            orders.quest_giver = Some(giver);
            orders.request(requests::quest_list());
            self.visit.opened = Some(now);
            self.status = "opening Mission Control".into();
            return true;
        };
        if now < opened + LIST_WAIT || !due(self.visit.last_send, GIVER_SEND_GAP, now) {
            return true;
        }
        // Its list (the offers) not come since it was opened: waited for (the visit's 5 min).
        if world.quest_list_at.is_none_or(|at| at < opened) {
            self.status = "waiting for Mission Control's list".into();
            return true;
        }
        match self.offer(s, world, now) {
            Offer::Wait => true,
            Offer::Ask(id) => {
                orders.request(requests::quest_info(id));
                self.visit.info_asked.insert(id, now);
                self.visit.last_send = Some(now);
                self.status = format!("reading mission {}", named(id));
                true
            }
            Offer::Take(id, period) => {
                orders.request(Message::QuestAcceptRequest(
                    orbiter_protocol::QuestAcceptRequest { questId: id },
                ));
                orders.request(Message::QuestGiverApproachedRequest(
                    orbiter_protocol::QuestGiverApproachedRequest {
                        questGiverId: giver,
                    },
                ));
                orders.request(requests::quest_list());
                self.visit.accept_sent.insert(id);
                self.visit.weekly_taken |= period == Period::Weekly;
                self.visit.last_send = Some(now);
                Self::log(&format!(
                    "Accepted Mission Control {} {}",
                    period.name(),
                    named(id)
                ));
                self.status = format!("accepted mission {}", named(id));
                true
            }
            Offer::Done => {
                let taken = self.visit.accept_sent.len();
                self.visit_done(&format!("{taken} accepted"), day);
                orders.request(Message::QuestGiverWindowClosedRequest(
                    orbiter_protocol::QuestGiverWindowClosedRequest { questGiverId: 0 },
                ));
                false
            }
        }
    }

    /// At Mission Control: the next mission on offer to read or take, of the periods on (one
    /// weekly a visit, none while one's held), not held, that it works and pays a reward ticked.
    fn offer(&mut self, s: &DailyQuestsSettings, world: &World, now: Ms) -> Offer {
        for (&id, slim) in &world.quest_list {
            let period = match slim.kind {
                DAILY => Period::Daily,
                WEEKLY => Period::Weekly,
                _ => continue,
            };
            if slim.status != 1 || !period_on(period, s) {
                continue;
            }
            if period == Period::Weekly && (self.visit.weekly_taken || holds_weekly(world)) {
                continue;
            }
            if self.visit.accept_sent.contains(&id)
                || self.visit.passed_over.contains(&id)
                || world.quests.contains_key(&id)
            {
                continue;
            }
            let Some(q) = world
                .quest_infos
                .get(&id)
                .filter(|q| !q.conditions.is_empty())
            else {
                match self.visit.info_asked.get(&id).copied() {
                    None => return Offer::Ask(id),
                    Some(at) if now < at + INFO_WAIT => return Offer::Wait,
                    Some(_) => {
                        self.visit.passed_over.insert(id);
                        continue;
                    }
                }
            };
            if !works_kinds(q, s) || !pays_wanted(q, &s.tasks.rewards) {
                self.visit.passed_over.insert(id);
                continue;
            }
            return Offer::Take(id, period);
        }
        Offer::Done
    }

    /// The visit over (`why`): the day's made; with no weekly taken, none looked for again today.
    fn visit_done(&mut self, why: &str, day: i64) {
        Self::log(&format!("Mission Control visit done: {why}"));
        self.visited_day = Some(day);
        self.retry_due = false;
        if !self.visit.weekly_taken {
            self.no_weekly_day = Some(day);
        }
        self.visit = Visit::default();
    }

    /// A pass's daily or weekly mission it can't do (players, an ore upgrade) rerolled: a free
    /// reroll, else (the Season Pass's) one paid in uridium while the day's number allows; one at
    /// a time, 5 s apart, each mission once.
    fn reroll(
        &mut self,
        s: &DailyQuestsSettings,
        all: &[Candidate],
        world: &World,
        day: i64,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if !due(self.last_reroll, REROLL_GAP, now) {
            return false;
        }
        let Some((c, message, left, uridium)) = self.next_reroll(s, all, world, day) else {
            return false;
        };
        orders.request(message);
        self.rerolled.insert(c.quest.id);
        self.last_reroll = Some(now);
        self.spent.insert((c.source, c.period), left);
        let how = if uridium > 0 {
            let count = self.paid_today(world, day) + 1;
            let paid = PaidRerolls { day, count };
            (self.paid, self.paid_to_save) = (Some(paid), Some(paid));
            format!(
                "{uridium} uridium, {count}/{} today",
                s.uridium_rerolls_a_day
            )
        } else {
            "free".to_owned()
        };
        Self::log(&format!("Rerolled ({how}) {}", c.label()));
        self.status = format!("rerolled {}", c.label());
        true
    }

    /// The reroll to send: the first mission with a free one, else the first the Season Pass
    /// rerolls for uridium; with its request, the free rerolls left it's spent from, its uridium.
    fn next_reroll(
        &mut self,
        s: &DailyQuestsSettings,
        all: &[Candidate],
        world: &World,
        day: i64,
    ) -> Option<(Candidate, Message, i32, i32)> {
        let mut paid = None;
        for c in all {
            let Some(pass) = &c.pass else { continue };
            if c.period == Period::Season
                || !period_on(c.period, s)
                || self.rerolled.contains(&c.quest.id)
                || !reroll_worthy(&c.quest)
                || (wants_player_kills(&c.quest) && works_kinds(&c.quest, s))
            {
                continue;
            }
            if let Some((message, left)) = self.free_reroll(c, pass, world) {
                return Some((c.clone(), message, left, 0));
            }
            let cost = self.paid_cost(c, pass, world);
            if paid.is_none() && cost > 0 && self.may_pay(s, world, cost, day) {
                let message =
                    Message::SeasonPassRefreshRequest(orbiter_protocol::SeasonPassRefreshRequest {
                        costType: orbiter_protocol::CostType::URIDIUM,
                        questId: c.quest.id,
                    });
                paid = Some((c.clone(), message, 0, cost));
            }
        }
        paid
    }

    /// What a Season Pass reroll of an open daily or weekly mission costs once no free one is
    /// left (0: none to pay for).
    fn paid_cost(&self, c: &Candidate, pass: &Pass, world: &World) -> i32 {
        if c.source != Source::SeasonPass || !pass.open() {
            return 0;
        }
        let Some(r) = &world.event_pages.season_rerolls else {
            return 0;
        };
        match c.period {
            Period::Daily => r.nextDailyUridium.max(0),
            Period::Weekly => r.nextWeeklyUridium.max(0),
            Period::Season => 0,
        }
    }

    /// A reroll for `cost` uridium allowed: the day's number not reached, the uridium there.
    fn may_pay(&self, s: &DailyQuestsSettings, world: &World, cost: i32, day: i64) -> bool {
        let uridium = world.hero.as_ref().map_or(0, |h| h.uridium);
        s.uridium_rerolls_a_day > 0
            && uridium >= i64::from(cost)
            && self.paid_today(world, day) < s.uridium_rerolls_a_day
    }

    /// The Season Pass rerolls paid for today.
    fn paid_today(&self, world: &World, day: i64) -> u32 {
        let paid = self.paid.unwrap_or(world.paid_rerolls);
        if paid.day == day { paid.count } else { 0 }
    }

    /// The free reroll of a pass's open daily or weekly mission, while one's left (none spent
    /// since the server said how many), and the rerolls left it's spent from.
    fn free_reroll(&mut self, c: &Candidate, pass: &Pass, world: &World) -> Option<(Message, i32)> {
        if !pass.open() {
            return None;
        }
        let unspent = |left: i32| left > 0 && self.spent.get(&(c.source, c.period)) != Some(&left);
        match c.source {
            Source::SeasonPass => {
                let r = world.event_pages.season_rerolls.as_ref()?;
                let left = match c.period {
                    Period::Daily => r.dailyLeft,
                    Period::Weekly => r.weeklyLeft,
                    Period::Season => return None,
                };
                unspent(left).then(|| {
                    let message = Message::SeasonPassRefreshRequest(
                        orbiter_protocol::SeasonPassRefreshRequest {
                            costType: orbiter_protocol::CostType::FREE_CHANCE,
                            questId: c.quest.id,
                        },
                    );
                    (message, left)
                })
            }
            Source::ReturnBattlePass => {
                let (info, _) = world
                    .event_pages
                    .last
                    .RecallBattlePassMissionInfoCommand
                    .as_ref()?;
                let special = events::recall_special_id(world)?;
                let r = info.refreshInfo.as_deref()?;
                let (left, next, sequence) = match c.period {
                    Period::Daily => (r.dailyLeft, r.nextDailyUridium, r.dailySequence),
                    Period::Weekly => (r.weeklyLeft, r.nextWeeklyUridium, r.weeklySequence),
                    Period::Season => return None,
                };
                // Free only: the next reroll's uridium price says it isn't.
                if next >= 0 || !unspent(left) {
                    return None;
                }
                let message = Message::RecallBattlePassMissionRefreshRequest(
                    orbiter_protocol::RecallBattlePassMissionRefreshRequest {
                        requestId: self.next_request(world),
                        specialId: special,
                        questId: c.quest.id,
                        periodStart: pass.period_start,
                        refreshSequence: sequence,
                        useUridium: false,
                        maxUridium: 0,
                    },
                );
                Some((message, left))
            }
            Source::MissionControl => None,
        }
    }

    /// Its sale passed over for 30 min.
    fn blocked(&self, id: i32, now: Ms) -> bool {
        (self.sale_blocked.get(&id)).is_some_and(|&at| now.saturating_sub(at) < SALE_RETRY)
    }

    /// A mission's ore sold through the Ore Seller: the ore it names, or (any ore) the one the
    /// hold has most of; what's aboard sold once it's enough, the hold full, or it can't be mined;
    /// else mined first. The sale asked: its outcome looked at once the trip is over.
    fn sell(
        &mut self,
        c: &Candidate,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) {
        let id = c.quest.id;
        if let Some((ore, had)) = self.sell_asked.take() {
            self.plan = Plan::Stay;
            if amount(world, ore) >= had {
                self.pass_over(
                    id,
                    now,
                    &format!("the Ore Seller sold no {}", ore_name(ore)),
                );
            }
            return;
        }
        match sale(&c.quest, world, profile.ore_seller.enabled) {
            Sale::Pass(why) => {
                self.plan = Plan::Stay;
                self.pass_over(id, now, &why);
            }
            Sale::Sell(ore, have) => {
                self.plan = Plan::Stay;
                orders.sell_for_quest = Some(ore);
                self.sell_asked = Some((ore, have));
                let name = ore_name(ore);
                Self::log(&format!("{}: selling {have} {name}", c.label()));
                self.status = format!("{} - asking the Ore Seller to sell {name}", c.label());
            }
            Sale::Mine(ore, quest_ore, have) => {
                self.work_on(mining(quest_ore), false, world, profile, now, orders);
                let name = ore_name(ore);
                self.status = format!("{} - mining {name} to sell ({have} in the hold)", c.label());
            }
        }
    }

    /// A mission's sale not done now (`why`): passed over for 30 min.
    fn pass_over(&mut self, id: i32, now: Ms, why: &str) {
        self.sale_blocked.insert(id, now);
        Self::log(&format!("Mission {}: not selling now - {why}", named(id)));
        self.status = format!("mission {} passed over: {why}", named(id));
    }

    /// For Auto Rotation: done for the day once no visit is due, a pass's missions are known and
    /// none is left to work; a sale passed over lately is looked at again later.
    fn note_day(&mut self, s: &DailyQuestsSettings, world: &World, day: i64, now: Ms) {
        let known = !world.event_pages.season_missions.is_empty() || return_current(world, now);
        let all = candidates(world, s, now);
        let reroll = s.reroll_unworkable
            && due(self.last_reroll, REROLL_GAP, now)
            && self.next_reroll(s, &all, world, day).is_some();
        let open = self.workable_now(all, day, now, self.held_by_hold);
        self.complete = !self.visit_due(s, world, day)
            && known
            && !reroll
            && choose(&open, s, None, &|_| false).is_none()
            && mine_mission(&open, s, world).is_none();
        self.resets_daily = !self.held_by_hold
            && (self.sale_blocked.values()).all(|&at| now.saturating_sub(at) >= SALE_RETRY);
    }

    /// The Quest module set for the plan, as `travel` runs it.
    fn set_work(&mut self, s: &DailyQuestsSettings) -> Option<i32> {
        let push = match &self.saturn {
            Some(maps) => PushQuestSettings {
                enabled: true,
                use_saturn_npcs: true,
                maps: maps.clone(),
                rotate_after_min: 0,
                players_tag: None,
            },
            None => PushQuestSettings::default(),
        };
        self.work.host = Some(QuestHost {
            pet_locator: s.use_pet_locator,
            push,
            ..QuestHost::default()
        });
        let (quest, track) = match &self.plan {
            Plan::Work { quest, track } => (Some(quest.clone()), *track),
            _ => (None, false),
        };
        let id = quest.as_ref().map(|q| q.id);
        self.work.only = Some(id.into_iter().collect());
        self.work.track = track;
        // Mission Control's is held, the world's; a pass's (or the mining) is worked as it is.
        self.work.direct = quest.filter(|_| !track);
        id
    }
}

/// A step at Mission Control's offers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Offer {
    /// A mission's details awaited.
    Wait,
    /// This one's details asked for.
    Ask(i32),
    /// This one taken.
    Take(i32, Period),
    /// Nothing more to take.
    Done,
}

/// The missions known that it may work: the passes' running ones (the Return Battle Pass's while
/// current), Mission Control's daily and weekly ones held.
fn candidates(world: &World, s: &DailyQuestsSettings, now: Ms) -> Vec<Candidate> {
    let mut out = Vec::new();
    let states = &world.condition_states;
    if s.season_pass {
        for m in &world.event_pages.season_missions {
            let Some(def) = m.questDefinitionModule.as_deref() else {
                continue;
            };
            let status = (m.missionStatus.as_ref()).map_or(0, |st| st.r#type as i32);
            let pass = Pass {
                status,
                period_start: 0,
            };
            if pass.open() {
                out.push(Candidate {
                    quest: Quest::of_mission(def, states),
                    source: Source::SeasonPass,
                    period: season_period(def),
                    pass: Some(pass),
                });
            }
        }
    }
    if s.return_battle_pass && return_current(world, now) {
        let info = world
            .event_pages
            .last
            .RecallBattlePassMissionInfoCommand
            .as_ref();
        for m in info
            .into_iter()
            .flat_map(|(i, _)| i.missionItems.iter().flatten())
        {
            let Some(def) = m.questDefinitionModule.as_deref() else {
                continue;
            };
            let status = (m.missionStatus.as_ref()).map_or(0, |st| st.r#type as i32);
            let pass = Pass {
                status,
                period_start: m.periodStart,
            };
            let period = match m.period as i32 {
                0 => Period::Daily,
                1 => Period::Weekly,
                _ => Period::Season,
            };
            if pass.open() {
                out.push(Candidate {
                    quest: Quest::of_mission(def, states),
                    source: Source::ReturnBattlePass,
                    period,
                    pass: Some(pass),
                });
            }
        }
    }
    if s.mission_control {
        for q in world.quests.values() {
            let period = match q.kind {
                DAILY => Period::Daily,
                WEEKLY => Period::Weekly,
                _ => continue,
            };
            out.push(Candidate {
                quest: q.clone(),
                source: Source::MissionControl,
                period,
                pass: None,
            });
        }
    }
    out
}

/// A Season Pass mission's period, by its quest's type.
fn season_period(def: &QuestDefinitionModule) -> Period {
    match (def.types.iter().flatten()).next().map(|t| t.r#type) {
        Some(QuestType::DAILY) => Period::Daily,
        Some(QuestType::WEEKLY) => Period::Weekly,
        _ => Period::Season,
    }
}

/// The Return Battle Pass's missions came in the last 10 min.
fn return_current(world: &World, now: Ms) -> bool {
    let info = world
        .event_pages
        .last
        .RecallBattlePassMissionInfoCommand
        .as_ref();
    info.is_some_and(|(_, at)| now.saturating_sub(*at) < PASS_CURRENT)
}

/// A Mission Control weekly mission held.
fn holds_weekly(world: &World) -> bool {
    world.quests.values().any(|q| q.kind == WEEKLY)
}

fn period_on(period: Period, s: &DailyQuestsSettings) -> bool {
    match period {
        Period::Daily => s.daily,
        Period::Weekly => s.weekly,
        Period::Season => s.season,
    }
}

/// The mission to work: the one worked while it's selling or has work `here` (on the map being
/// worked), else the lowest period, one with work here first, then the furthest along (the first
/// of equals); the one worked kept rather than one with no work here either.
pub fn choose<'a>(
    all: &'a [Candidate],
    s: &DailyQuestsSettings,
    current: Option<i32>,
    here: &dyn Fn(&Quest) -> bool,
) -> Option<&'a Candidate> {
    let ok: Vec<&Candidate> = all.iter().filter(|c| eligible(c, s)).collect();
    let worked = ok.iter().copied().find(|c| Some(c.quest.id) == current);
    if let Some(c) = worked
        && (sale_phase(&c.quest) || here(&c.quest))
    {
        return Some(c);
    }
    let best = ok.into_iter().min_by(|a, b| {
        (a.period.cmp(&b.period))
            .then(here(&b.quest).cmp(&here(&a.quest)))
            .then(
                progress(&b.quest)
                    .partial_cmp(&progress(&a.quest))
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    match (worked, best) {
        (Some(c), Some(b)) if !here(&b.quest) => Some(c),
        (_, b) => b,
    }
}

/// The other missions of its period it may work, gone for on the way.
fn others(all: &[Candidate], s: &DailyQuestsSettings, chosen: &Candidate) -> Vec<Quest> {
    (all.iter())
        .filter(|c| c.quest.id != chosen.quest.id && c.period == chosen.period && eligible(c, s))
        .map(|c| c.quest.clone())
        .collect()
}

/// The "use mines" mission to lay mines for: with "Use mines" and ACM-01 mines aboard, the
/// lowest period's open one (Mission Control's paying a reward ticked).
fn mine_mission<'a>(
    all: &'a [Candidate],
    s: &DailyQuestsSettings,
    world: &World,
) -> Option<&'a Candidate> {
    let stock = world.menu.get(MINE).map_or(0, |i| i.count);
    if !s.tasks.using_mines || stock <= 0 {
        return None;
    }
    (all.iter())
        .filter(|c| {
            period_on(c.period, s)
                && !c.quest.done()
                && (c.source != Source::MissionControl || pays_wanted(&c.quest, &s.tasks.rewards))
                && mine_condition(&c.quest).is_some()
        })
        .min_by_key(|c| c.period)
}

/// Its open "use mines" condition (ammunition of kind 3).
fn mine_condition(q: &Quest) -> Option<&QuestCondition> {
    (q.conditions.values()).find(|c| {
        c.open()
            && c.kind == C::AMMUNITION
            && c.matches.first().is_some_and(|m| m.trim() == "3")
            && c.matches.get(1).is_none_or(|m| m.trim() == "0")
    })
}

/// It wants players killed.
fn wants_player_kills(q: &Quest) -> bool {
    (q.conditions.values()).any(|c| c.open() && matches!(c.kind, C::KILL_PLAYER | C::KILL_PLAYERS))
}

/// The Saturn maps its "kill players" conditions may be done on: those their "on map" ones name.
fn saturn_maps(q: &Quest) -> Vec<u32> {
    let mut maps = SATURN_MAPS.to_vec();
    for c in (q.conditions.values())
        .filter(|c| c.open() && matches!(c.kind, C::KILL_PLAYER | C::KILL_PLAYERS))
    {
        for sub in c.children.iter().filter_map(|id| q.conditions.get(id)) {
            if matches!(sub.kind, C::ON_MAP | C::MAP) {
                maps.retain(|m| sub.matches.iter().any(|n| n.trim() == m.to_string()));
            }
        }
    }
    maps
}

/// All it still needs fills the hold: ore to collect, cargo boxes.
fn needs_hold(q: &Quest) -> bool {
    let children: BTreeSet<i32> = (q.conditions.values())
        .flat_map(|c| c.children.iter().copied())
        .collect();
    let open: Vec<&QuestCondition> = (q.conditions.values())
        .filter(|c| c.open() && !children.contains(&c.id))
        .collect();
    let ore = |c: &QuestCondition| match c.kind {
        C::CARGO => true,
        C::COLLECT => c
            .matches
            .first()
            .is_some_and(|m| ore_type(m.trim()).is_some()),
        C::COLLECT_LOOT => c
            .matches
            .first()
            .is_some_and(|m| m.starts_with("resource_ore_")),
        _ => false,
    };
    !open.is_empty() && open.into_iter().all(ore)
}

/// Of a period on; Mission Control's paying a reward ticked; not done, and of a kind it works.
fn eligible(c: &Candidate, s: &DailyQuestsSettings) -> bool {
    period_on(c.period, s)
        && (c.source != Source::MissionControl || pays_wanted(&c.quest, &s.tasks.rewards))
        && !c.quest.done()
        && works_kinds(&c.quest, s)
}

/// How far along: its open condition furthest along, out of 1.
pub fn progress(q: &Quest) -> f64 {
    (q.conditions.values())
        .filter(|c| c.open() && c.goal > 0)
        .map(|c| (c.progress as f64 / c.goal as f64).clamp(0.0, 1.0))
        .fold(0.0, f64::max)
}

/// Of a kind it works, as ticked: selling ore (the ore known, or any), else one the Quest module
/// works with NPCs to kill or boxes to collect.
pub fn works_kinds(q: &Quest, s: &DailyQuestsSettings) -> bool {
    if sale_phase(q) {
        return s.tasks.selling_ore && (sale_ore(q).is_some() || sells_any(q));
    }
    if wants_player_kills(q) {
        return s.tasks.saturn_npcs && !saturn_maps(q).is_empty();
    }
    if !workable(q) {
        return false;
    }
    let t = targets(q);
    let kills = !t.kill.is_empty() || t.kill_any;
    let boxes = !t.boxes.is_empty() || t.from_table;
    (kills && s.tasks.npc_kills) || (boxes && s.tasks.collecting)
}

/// Pays one of the rewards ticked (none ticked: any).
pub fn pays_wanted(q: &Quest, r: &DailyQuestRewards) -> bool {
    if !r.armory_tokens && !r.echo_keys {
        return true;
    }
    (q.rewards.iter()).any(|loot| {
        (r.armory_tokens && loot.contains("armory-token"))
            || (r.echo_keys && loot.starts_with("resource_echo-key"))
    })
}

/// It wants players killed or damaged, or an ore upgrade: worth a free reroll.
pub fn reroll_worthy(q: &Quest) -> bool {
    (q.conditions.values()).any(|c| {
        c.open()
            && matches!(
                c.kind,
                C::KILL_PLAYER
                    | C::KILL_PLAYERS
                    | C::RESTRICT_AMMUNITION_KILL_PLAYER
                    | C::DAMAGE_PLAYERS
                    | C::DAMAGE_ENEMY_PLAYERS
                    | C::USE_ORE_UPDATE
            )
    })
}

/// Selling ore is what's left to do first: no slot bar, map type to visit or field work open,
/// and an ore to sell.
pub fn sale_phase(q: &Quest) -> bool {
    let open: Vec<C> = (q.conditions.values().filter(|c| c.open()))
        .map(|c| c.kind)
        .collect();
    let before = |k: &C| {
        matches!(k, C::PUT_ITEM_IN_SLOT_BAR | C::VISIT_MAP_TYPE) || super::quest::field_kind(*k)
    };
    !open.iter().any(before) && open.contains(&C::SELL_ORE)
}

/// Its open sell condition.
fn sale_condition(q: &Quest) -> Option<&QuestCondition> {
    (q.conditions.values()).find(|c| c.open() && c.kind == C::SELL_ORE)
}

/// The ore (`OreType`) it wants sold, by name.
fn sale_ore(q: &Quest) -> Option<i32> {
    let first = sale_condition(q)?.matches.first()?;
    ore_type(first.trim())
}

/// It wants any ore sold (names none).
fn sells_any(q: &Quest) -> bool {
    sale_condition(q).is_some_and(|c| c.matches.first().is_none_or(|m| m.trim().is_empty()))
}

/// How much is still to sell.
fn sale_left(q: &Quest) -> i64 {
    sale_condition(q).map_or(0, |c| (c.goal - c.progress).max(0))
}

/// How much of an ore is aboard.
fn amount(world: &World, ore: i32) -> i64 {
    world.ores.get(&ore).copied().unwrap_or(0).max(0)
}

fn ore_name(ore: i32) -> &'static str {
    usize::try_from(ore)
        .ok()
        .and_then(|i| ORE_NAMES.get(i))
        .copied()
        .unwrap_or("ore")
}

/// For "any ore": the one aboard most of (Prometium if none).
fn any_ore(world: &World) -> i32 {
    let mut best = (PROMETIUM, 0);
    for ore in ANY_ORE {
        let n = amount(world, ore);
        if n > best.1 {
            best = (ore, n);
        }
    }
    best.0
}

/// Where a mission's sale stands: its ore, the Ore Seller on (`seller`), what's aboard, the hold.
fn sale(q: &Quest, world: &World, seller: bool) -> Sale {
    let ore = sale_ore(q).or_else(|| sells_any(q).then(|| any_ore(world)));
    let Some(ore) = ore else {
        return Sale::Pass("its ore is not known".into());
    };
    if !seller {
        return Sale::Pass("the Ore Seller is off".into());
    }
    let have = amount(world, ore);
    let free = (world.hero.as_ref())
        .filter(|h| h.cargo_max > 0)
        .map(|h| (h.cargo_max - h.cargo).max(0));
    let full = free.is_some_and(|f| f <= FULL_HOLD);
    let mine = matches!(ore, PROMETIUM | ENDURIUM | TERBIUM)
        .then(|| quest_ore_id(ore))
        .flatten();
    if have > 0 && (have >= sale_left(q) || full || mine.is_none()) {
        return Sale::Sell(ore, have);
    }
    match mine {
        None => Sale::Pass(format!("no {} in the hold", ore_name(ore))),
        Some(_) if full => Sale::Pass("the hold is full of other cargo".into()),
        Some(id) => Sale::Mine(ore, id, have),
    }
}

/// A quest to collect an ore (the quests' id for it) without end: Kill & Collect on its fields.
fn mining(quest_ore: i32) -> Quest {
    let id = -quest_ore * 100 - 1;
    let c = QuestCondition {
        id,
        kind: C::COLLECT,
        matches: vec![quest_ore.to_string()],
        goal: i64::from(i32::MAX),
        progress: 0,
        active: true,
        completed: false,
        children: vec![],
    };
    Quest {
        id: -quest_ore,
        conditions: [(id, c)].into(),
        ..Quest::default()
    }
}

/// Why there's nothing to work.
fn why_idle(open: &[Candidate]) -> String {
    match open.len() {
        0 => "no missions known yet".into(),
        n => format!("{n} open, none this module works"),
    }
}

/// The nearest company map with a quest giver (x-1, x-4, x-5, x-8), fewest jumps; x-1 with no
/// way known.
fn giver_map(world: &World, profile: &Profile, atlas: &Atlas) -> Option<u32> {
    let faction = world.faction();
    let home = company_map(1, faction)?;
    let Some(from) = world.map_id else {
        return Some(home);
    };
    let level = world.hero.as_ref().map_or(0, |h| h.level);
    let allowed = |m: u32| {
        !profile.travel.respect_map_levels
            || level == 0
            || level >= levels::required(m, faction, &BTreeMap::new())
    };
    let best = (GIVER_SLOTS.iter())
        .filter_map(|&slot| company_map(slot, faction))
        .filter_map(|m| {
            let jumps = if m == from {
                0
            } else {
                atlas.jumps_through(from, m, allowed)?
            };
            Some((jumps, m))
        })
        .min_by_key(|&(jumps, _)| jumps);
    Some(best.map_or(home, |(_, m)| m))
}

/// The UTC day.
fn utc_day() -> i64 {
    chrono::Utc::now().timestamp().div_euclid(86_400)
}

impl Module for DailyQuests {
    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        match self.plan {
            Plan::Stay => world.map_id,
            Plan::Visit => {
                if self.visit.map.is_none() && (1..=3).contains(&world.faction()) {
                    self.visit.map = giver_map(world, profile, atlas);
                }
                self.visit.map.or(world.map_id)
            }
            Plan::Work { .. } | Plan::Idle => {
                let id = self.set_work(&profile.daily_quests);
                self.worked = Some(id);
                self.work.travel(world, profile, atlas, now)
            }
        }
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        self.turn(world, profile, utc_day(), now, orders);
        if !matches!(self.plan, Plan::Work { .. } | Plan::Idle) {
            self.worked = None;
        }
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        Some(self.status.clone())
    }

    fn joined(&mut self) {
        self.work.joined();
        // The connection's clock starts again: what's timed by it starts afresh.
        let (map, started) = (self.visit.map, self.visit.started.map(|_| 0));
        self.visit = Visit {
            map,
            started,
            weekly_taken: self.visit.weekly_taken,
            accept_sent: std::mem::take(&mut self.visit.accept_sent),
            ..Visit::default()
        };
        (self.pass_asked, self.last_reroll, self.sell_asked) = (None, None, None);
        (self.mine_at, self.hunt_tick, self.full_since) = (None, None, None);
        self.sale_blocked.clear();
    }

    fn paid_rerolls(&mut self) -> Option<PaidRerolls> {
        self.paid_to_save.take()
    }

    fn daily(&self, _world: &World) -> Option<Daily> {
        Some(Daily {
            name: NAME,
            key: KEY,
            complete: self.complete,
            mid_run: false,
            resets_daily: self.resets_daily,
        })
    }

    fn pet_locate(&self, world: &World, profile: &Profile) -> Option<i32> {
        self.work.pet_locate(world, profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DailyQuestTasks;
    use crate::game::testing::{hero, with_hero};
    use crate::game::world::{QuestSlim, Station};
    use orbiter_protocol as p;

    const DAY: i64 = 20_000;

    fn condition(id: i32, kind: C, matches: &[&str], goal: i64, progress: i64) -> QuestCondition {
        QuestCondition {
            id,
            kind,
            matches: matches.iter().map(|m| (*m).to_owned()).collect(),
            goal,
            progress,
            active: true,
            completed: false,
            children: vec![],
        }
    }

    fn quest(id: i32, kind: i16, conditions: Vec<QuestCondition>) -> Quest {
        Quest {
            id,
            kind,
            conditions: conditions.into_iter().map(|c| (c.id, c)).collect(),
            ..Quest::default()
        }
    }

    /// Kill Lordakias (NPC 2).
    fn kills(id: i32, kind: i16, progress: i64) -> Quest {
        quest(
            id,
            kind,
            vec![condition(1, C::KILL_NPC, &["2"], 10, progress)],
        )
    }

    fn players(id: i32, kind: i16) -> Quest {
        quest(id, kind, vec![condition(1, C::KILL_PLAYERS, &[], 5, 0)])
    }

    fn candidate(quest: Quest, source: Source, period: Period) -> Candidate {
        let pass = (source != Source::MissionControl).then_some(Pass {
            status: 0,
            period_start: 77,
        });
        Candidate {
            quest,
            source,
            period,
            pass,
        }
    }

    /// A pass mission's definition: its type, one condition of NPC 2, no state.
    fn definition(id: i32, kind: QuestType, condition: C) -> p::QuestDefinitionModule {
        let c = p::QuestConditionModule {
            id: id * 10,
            r#type: condition,
            matches: vec!["2".into()],
            targetValue: 10,
            mandatory: true,
            ..Default::default()
        };
        p::QuestDefinitionModule {
            id,
            types: vec![Some(Box::new(p::QuestTypeModule { r#type: kind }))],
            rootCase: Some(Box::new(p::QuestCaseModule {
                modifier: vec![Some(Box::new(p::QuestElementModule {
                    condition: Some(Box::new(c)),
                    questCase: None,
                }))],
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    /// The Season Pass's missions `(id, type, condition)` and its free rerolls left.
    fn season(world: &mut World, missions: &[(i32, QuestType, C)], rerolls: (i32, i32)) {
        let items = (missions.iter())
            .map(|&(id, kind, c)| {
                Some(Box::new(p::SeasonPassMissionModule {
                    questDefinitionModule: Some(Box::new(definition(id, kind, c))),
                    missionStatus: None,
                }))
            })
            .collect();
        let info = p::SeasonPassMissionInfoCommand {
            missionItems: items,
            refreshInfo: Some(Box::new(p::RefreshQuestInfo {
                dailyLeft: rerolls.0,
                weeklyLeft: rerolls.1,
                ..Default::default()
            })),
            missionInfoType: p::SeasonPassMissionInfoCommandMissionInfoType::REPLACE,
        };
        world.apply(&Message::SeasonPassMissionInfoCommand(info), 0);
    }

    /// Mission Control off: the passes only.
    fn passes_only() -> Profile {
        let mut profile = Profile::default();
        profile.daily_quests.mission_control = false;
        profile
    }

    #[test]
    fn the_mission_worked_stays_else_the_lowest_period_furthest_along() {
        let s = DailyQuestsSettings::default();
        let all = vec![
            candidate(kills(1, 0, 9), Source::SeasonPass, Period::Weekly),
            candidate(kills(2, 0, 2), Source::SeasonPass, Period::Daily),
            candidate(kills(3, 0, 5), Source::ReturnBattlePass, Period::Daily),
            candidate(kills(4, 0, 9), Source::SeasonPass, Period::Season),
        ];
        let id = |c: Option<&Candidate>| c.map(|c| c.quest.id);
        assert_eq!(id(choose(&all, &s, None, &|_| false)), Some(3));
        assert_eq!(id(choose(&all, &s, Some(1), &|_| false)), Some(1));
        // The one worked done: the next.
        let mut done = all.clone();
        done[0].quest.conditions.get_mut(&1).unwrap().completed = true;
        assert_eq!(id(choose(&done, &s, Some(1), &|_| false)), Some(3));
        // Daily missions off.
        let weekly = DailyQuestsSettings {
            daily: false,
            ..s.clone()
        };
        assert_eq!(id(choose(&all, &weekly, None, &|_| false)), Some(1));
        // Players to kill: not one it works.
        let pvp = vec![candidate(players(5, 0), Source::SeasonPass, Period::Daily)];
        assert_eq!(id(choose(&pvp, &s, None, &|_| false)), None);
    }

    #[test]
    fn kinds_and_rewards_are_worked_as_ticked() {
        let mut s = DailyQuestsSettings::default();
        let kill = kills(1, DAILY, 0);
        let boxes = quest(
            2,
            DAILY,
            vec![condition(1, C::COLLECT_BONUS_BOX, &[], 5, 0)],
        );
        assert!(works_kinds(&kill, &s) && works_kinds(&boxes, &s));
        s.tasks.npc_kills = false;
        assert!(!works_kinds(&kill, &s) && works_kinds(&boxes, &s));
        s.tasks.collecting = false;
        assert!(!works_kinds(&boxes, &s));
        // Rewards: none ticked takes any; ticked, one paying it.
        let mut armory = kill.clone();
        armory.rewards = vec!["currency_armory-token".into()];
        let r = &mut s.tasks.rewards;
        assert!(pays_wanted(&kill, r));
        r.armory_tokens = true;
        assert!(pays_wanted(&armory, r) && !pays_wanted(&kill, r));
        r.armory_tokens = false;
        r.echo_keys = true;
        assert!(!pays_wanted(&armory, r));
        armory.rewards.push("resource_echo-key_blue".into());
        assert!(pays_wanted(&armory, r));
        // Mission Control's only: a pass's mission pays what it pays.
        let s = DailyQuestsSettings {
            tasks: DailyQuestTasks {
                rewards: DailyQuestRewards {
                    armory_tokens: true,
                    echo_keys: false,
                },
                ..DailyQuestTasks::default()
            },
            ..DailyQuestsSettings::default()
        };
        let mc = candidate(kills(1, DAILY, 0), Source::MissionControl, Period::Daily);
        let pass = candidate(kills(2, 0, 0), Source::SeasonPass, Period::Daily);
        assert!(!eligible(&mc, &s) && eligible(&pass, &s));
    }

    #[test]
    fn season_missions_are_read_with_the_progress_said_since() {
        let mut world = World::default();
        season(
            &mut world,
            &[
                (11, QuestType::DAILY, C::KILL_NPC),
                (12, QuestType::SEASONPASS, C::KILL_NPC),
            ],
            (1, 1),
        );
        world.condition_states.insert(110, (4, true, false));
        let s = DailyQuestsSettings::default();
        let all = candidates(&world, &s, 0);
        let periods: Vec<(i32, Period)> = all.iter().map(|c| (c.quest.id, c.period)).collect();
        assert_eq!(periods, [(11, Period::Daily), (12, Period::Season)]);
        // No state: open; the update's progress over it.
        assert_eq!(all[0].quest.conditions[&110].progress, 4);
        assert!(all[1].quest.conditions[&120].open());
        let off = DailyQuestsSettings {
            season_pass: false,
            ..s
        };
        assert!(candidates(&world, &off, 0).is_empty());
    }

    #[test]
    fn a_pass_mission_with_players_is_rerolled_free_once() {
        let mut world = World::default();
        season(
            &mut world,
            &[
                (11, QuestType::DAILY, C::KILL_PLAYERS),
                (12, QuestType::SEASONPASS, C::KILL_PLAYERS),
                (13, QuestType::WEEKLY, C::KILL_NPC),
            ],
            (1, 0),
        );
        let profile = passes_only();
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert_eq!(
            orders.requests,
            [Message::SeasonPassRefreshRequest(
                p::SeasonPassRefreshRequest {
                    costType: p::CostType::FREE_CHANCE,
                    questId: 11,
                }
            )]
        );
        assert!(
            module.status.starts_with("rerolled Season Pass "),
            "{}",
            module.status
        );
        // Not again (the season one never): the weekly kill worked.
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 10_000, &mut orders);
        assert!(orders.requests.is_empty());
        assert_eq!(module.current, Some(13));
        // No free reroll left: none.
        let mut module = DailyQuests::new(1);
        world.event_pages.season_rerolls = Some(p::RefreshQuestInfo {
            weeklyLeft: 3,
            ..Default::default()
        });
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert!(orders.requests.is_empty());
    }

    #[test]
    fn a_return_pass_reroll_is_free_only() {
        let mut world = World::default();
        let item = p::RecallBattlePassMissionModule {
            questDefinitionModule: Some(Box::new(definition(
                21,
                QuestType::DAILY,
                C::KILL_PLAYERS,
            ))),
            periodStart: 1234,
            period: p::Period::DAILY,
            ..Default::default()
        };
        let mut info = p::RecallBattlePassMissionInfoCommand {
            specialId: 9,
            requestId: 4,
            missionItems: vec![Some(Box::new(item))],
            refreshInfo: Some(Box::new(p::RecallBattlePassMissionRefreshInfo {
                dailyLeft: 1,
                nextDailyUridium: 500,
                dailySequence: 3,
                ..Default::default()
            })),
            ..Default::default()
        };
        world.apply(
            &Message::RecallBattlePassMissionInfoCommand(info.clone()),
            0,
        );
        let profile = passes_only();
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 1000, &mut orders);
        assert!(orders.requests.is_empty(), "costs uridium");
        info.refreshInfo.as_mut().unwrap().nextDailyUridium = -1;
        world.apply(&Message::RecallBattlePassMissionInfoCommand(info), 0);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 1000, &mut orders);
        assert_eq!(
            orders.requests,
            [Message::RecallBattlePassMissionRefreshRequest(
                p::RecallBattlePassMissionRefreshRequest {
                    requestId: 5,
                    specialId: 9,
                    questId: 21,
                    periodStart: 1234,
                    refreshSequence: 3,
                    useUridium: false,
                    maxUridium: 0,
                }
            )]
        );
        // Not current any more (10 min on): left alone.
        assert!(candidates(&world, &profile.daily_quests, 600_000).is_empty());
    }

    #[test]
    fn ore_is_sold_when_aboard_else_mined_first() {
        super::super::quest::client_ores();
        let mut world = with_hero(hero(1));
        world.hero.as_mut().unwrap().cargo_max = 1000;
        // Sell 50 Prometium (the quests' ore 1).
        let q = quest(5, 0, vec![condition(1, C::SELL_ORE, &["1"], 50, 0)]);
        assert!(sale_phase(&q));
        let off = Sale::Pass("the Ore Seller is off".into());
        assert_eq!(sale(&q, &world, false), off);
        assert_eq!(sale(&q, &world, true), Sale::Mine(PROMETIUM, 1, 0));
        world.ores.insert(PROMETIUM, 20);
        assert_eq!(sale(&q, &world, true), Sale::Mine(PROMETIUM, 1, 20));
        world.ores.insert(PROMETIUM, 60);
        assert_eq!(sale(&q, &world, true), Sale::Sell(PROMETIUM, 60));
        // The hold full: what's aboard.
        world.ores.insert(PROMETIUM, 20);
        world.hero.as_mut().unwrap().cargo = 998;
        assert_eq!(sale(&q, &world, true), Sale::Sell(PROMETIUM, 20));
        // A refined ore isn't mined.
        let promerium = quest(6, 0, vec![condition(1, C::SELL_ORE, &["7"], 5, 0)]);
        let none = Sale::Pass("no Promerium in the hold".into());
        assert_eq!(sale(&promerium, &world, true), none);
        // Any ore: the one aboard most of, never Seprom.
        let any = quest(7, 0, vec![condition(1, C::SELL_ORE, &[], 5, 0)]);
        world.ores.insert(7, 500);
        world.ores.insert(ENDURIUM, 30);
        assert_eq!(sale(&any, &world, true), Sale::Sell(ENDURIUM, 30));
        // Collecting comes first.
        let both = quest(
            8,
            0,
            vec![
                condition(1, C::COLLECT, &["1"], 5, 0),
                condition(2, C::SELL_ORE, &["1"], 5, 0),
            ],
        );
        assert!(!sale_phase(&both));
    }

    #[test]
    fn a_sale_that_sold_nothing_is_passed_over_for_30_min() {
        super::super::quest::client_ores();
        let mut world = with_hero(hero(1));
        world.ores.insert(PROMETIUM, 60);
        let sell = quest(5, DAILY, vec![condition(1, C::SELL_ORE, &["1"], 50, 0)]);
        world.quests.insert(5, sell);
        let mut profile = Profile::default();
        profile.ore_seller.enabled = true;
        let mut module = DailyQuests::new(1);
        // Mission Control visited today already.
        (module.visited_day, module.no_weekly_day) = (Some(DAY), Some(DAY));
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert_eq!(orders.sell_for_quest, Some(PROMETIUM));
        // Back from the trip with as much aboard.
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 60_000, &mut orders);
        assert!(module.blocked(5, 60_000) && !module.resets_daily);
        assert_eq!(
            module.status,
            "mission Mission 5 passed over: the Ore Seller sold no Prometium"
        );
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 70_000, &mut orders);
        assert_eq!(orders.sell_for_quest, None);
        assert_eq!(module.plan, Plan::Idle);
        assert!(!module.blocked(5, 60_000 + SALE_RETRY));
    }

    /// On 1-1 by its quest giver, the giver's list holding these `(id, type)`.
    fn at_giver(offers: &[(i32, i16)]) -> World {
        let mut world = with_hero(hero(1));
        let giver = Station {
            kind: "questgiver".into(),
            available: true,
            instant_repairs: None,
            name: String::new(),
            faction: 1,
            clan_id: 0,
            clan_friend: None,
            x: 1000,
            y: 1000,
        };
        world.stations.insert(50, giver);
        world.quest_givers.insert(50);
        world.quest_list_at = Some(1000);
        for &(id, kind) in offers {
            let slim = QuestSlim {
                kind,
                min_level: 1,
                status: 1,
            };
            world.quest_list.insert(id, slim);
        }
        world
    }

    #[test]
    fn mission_control_is_visited_daily_for_what_it_can_work() {
        let mut world = at_giver(&[(1, DAILY), (2, DAILY), (3, WEEKLY), (4, WEEKLY), (5, 2)]);
        world.quest_infos.insert(1, kills(1, DAILY, 0));
        world.quest_infos.insert(2, players(2, DAILY));
        world.quest_infos.insert(3, kills(3, WEEKLY, 0));
        world.quest_infos.insert(4, kills(4, WEEKLY, 0));
        let profile = Profile::default();
        let mut module = DailyQuests::new(1);
        let tick = |module: &mut DailyQuests, now: Ms| {
            let mut orders = Orders::default();
            module.turn(&world, &profile, DAY, now, &mut orders);
            orders
        };
        // Its map picked by `travel`.
        assert_eq!(tick(&mut module, 0).quest_giver, None);
        assert_eq!(module.plan, Plan::Visit);
        module.visit.map = Some(1);
        assert_eq!(tick(&mut module, 100).quest_giver, Some(50));
        let accepted = |o: &Orders| {
            (o.requests.iter())
                .filter_map(|m| match m {
                    Message::QuestAcceptRequest(a) => Some(a.questId),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // The daily it works, then one weekly; the players one passed over.
        assert_eq!(accepted(&tick(&mut module, 1700)), [1]);
        assert_eq!(accepted(&tick(&mut module, 2600)), [3]);
        let done = tick(&mut module, 3500);
        // Taken: held.
        world.quests.insert(1, kills(1, DAILY, 0));
        world.quests.insert(3, kills(3, WEEKLY, 0));
        let closed = |m: &Message| matches!(m, Message::QuestGiverWindowClosedRequest(_));
        assert!(done.requests.iter().any(closed));
        assert_eq!(module.visited_day, Some(DAY));
        assert!(!module.visit_due(&profile.daily_quests, &world, DAY));
        // A new day: again.
        assert!(module.visit_due(&profile.daily_quests, &world, DAY + 1));
    }

    #[test]
    fn a_missions_details_are_read_before_it_is_taken() {
        let world = at_giver(&[(1, DAILY)]);
        let s = DailyQuestsSettings::default();
        let mut module = DailyQuests::new(1);
        assert_eq!(module.offer(&s, &world, 0), Offer::Ask(1));
        module.visit.info_asked.insert(1, 0);
        assert_eq!(module.offer(&s, &world, 1000), Offer::Wait);
        // No answer in 5 s: passed over.
        assert_eq!(module.offer(&s, &world, 5000), Offer::Done);
    }

    #[test]
    fn a_failed_mission_is_taken_again_three_times_a_day() {
        let mut world = World::default();
        let mut module = DailyQuests::new(1);
        for n in 1..=4 {
            world.quests.insert(1, kills(1, DAILY, 0));
            module.note_failures(&world, DAY);
            world.quests.remove(&1);
            world.failed_quests.insert(1);
            module.retry_due = false;
            module.note_failures(&world, DAY);
            assert_eq!(module.retry_due, n <= 3, "failure {n}");
        }
        // Done, not failed: not again.
        let mut world = World::default();
        world.quests.insert(2, kills(2, DAILY, 0));
        module.note_failures(&world, DAY);
        world.quests.remove(&2);
        module.retry_due = false;
        module.note_failures(&world, DAY);
        assert!(!module.retry_due);
    }

    #[test]
    fn with_nothing_left_it_is_done_for_the_day() {
        let mut world = World::default();
        season(
            &mut world,
            &[(11, QuestType::DAILY, C::KILL_PLAYERS)],
            (0, 0),
        );
        let profile = passes_only();
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert_eq!(module.plan, Plan::Idle);
        let why = "nothing left to work - 1 open, none this module works";
        assert_eq!(module.status, why);
        let daily = module.daily(&world).unwrap();
        assert!(daily.complete && daily.resets_daily && daily.key == "daily_quests");
        // A visit to Mission Control due: not done yet.
        let mut module = DailyQuests::new(1);
        module.turn(&world, &Profile::default(), DAY, 0, &mut orders);
        assert!(!module.daily(&world).unwrap().complete);
    }

    #[test]
    fn a_pass_mission_is_worked_by_the_quest_module_unselected() {
        let mut world = with_hero(hero(1));
        season(&mut world, &[(11, QuestType::DAILY, C::KILL_NPC)], (0, 0));
        let profile = passes_only();
        let atlas = Atlas::known();
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert!(matches!(&module.plan, Plan::Work { quest, track: false } if quest.id == 11));
        module.travel(&world, &profile, &atlas, 100);
        assert_eq!(module.worked, Some(Some(11)));
        assert_eq!(module.work.lead(), Some(11));
        assert!(module.work.targets().kill.contains("lordakia"));
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 200, &mut orders);
        // Not selected in the HUD: a pass's mission isn't held.
        let select = |m: &Message| matches!(m, Message::QuestPrivilegeRequest(_));
        assert!(!orders.requests.iter().any(select));
        assert!(
            module.status.starts_with("Season Pass "),
            "{}",
            module.status
        );
    }

    /// A season mission whose condition is `matches` of `kind`, as the server defines it.
    fn mission_of(id: i32, kind: QuestType, c: C, matches: &[&str]) -> p::SeasonPassMissionModule {
        let mut def = definition(id, kind, c);
        let root = def.rootCase.as_mut().unwrap();
        let cond = root.modifier[0]
            .as_mut()
            .unwrap()
            .condition
            .as_mut()
            .unwrap();
        cond.matches = matches.iter().map(|m| (*m).to_owned()).collect();
        p::SeasonPassMissionModule {
            questDefinitionModule: Some(Box::new(def)),
            missionStatus: None,
        }
    }

    /// The Season Pass's missions as given.
    fn season_of(world: &mut World, missions: Vec<p::SeasonPassMissionModule>) {
        let info = p::SeasonPassMissionInfoCommand {
            missionItems: missions.into_iter().map(|m| Some(Box::new(m))).collect(),
            refreshInfo: None,
            missionInfoType: p::SeasonPassMissionInfoCommandMissionInfoType::REPLACE,
        };
        world.apply(&Message::SeasonPassMissionInfoCommand(info), 0);
    }

    #[test]
    fn a_mission_with_work_on_the_map_worked_is_finished_first() {
        let s = DailyQuestsSettings::default();
        let all = vec![
            candidate(kills(1, 0, 9), Source::SeasonPass, Period::Daily),
            candidate(kills(2, 0, 2), Source::SeasonPass, Period::Daily),
            candidate(kills(3, 0, 0), Source::SeasonPass, Period::Weekly),
        ];
        let id = |c: Option<&Candidate>| c.map(|c| c.quest.id);
        let here = |q: &Quest| q.id != 1;
        // Of the dailies, the one with work here, though less far along.
        assert_eq!(id(choose(&all, &s, None, &here)), Some(2));
        // The one worked kept while it has work here (a weekly over a daily), or none has.
        assert_eq!(id(choose(&all, &s, Some(3), &here)), Some(3));
        assert_eq!(id(choose(&all, &s, Some(1), &|_| false)), Some(1));
        // The one worked has none here: one that has takes over.
        assert_eq!(id(choose(&all, &s, Some(1), &here)), Some(2));
        // The others of its period are gone for on the way.
        let others: Vec<i32> = others(&all, &s, &all[0]).iter().map(|q| q.id).collect();
        assert_eq!(others, [2]);
    }

    #[test]
    fn a_pass_mission_the_game_says_is_done_is_done() {
        let mut world = World::default();
        season(&mut world, &[(11, QuestType::DAILY, C::KILL_NPC)], (0, 0));
        let s = DailyQuestsSettings::default();
        assert_eq!(candidates(&world, &s, 0).len(), 1);
        let done = p::QuestCompletedCommand {
            id: 11,
            ..Default::default()
        };
        world.apply(&Message::QuestCompletedCommand(done), 0);
        assert!(candidates(&world, &s, 0).is_empty());
    }

    #[test]
    fn a_season_reroll_is_paid_for_only_as_often_as_set() {
        let mut world = with_hero(hero(1));
        world.hero.as_mut().unwrap().uridium = 1000;
        season(
            &mut world,
            &[
                (11, QuestType::DAILY, C::KILL_PLAYERS),
                (12, QuestType::DAILY, C::DAMAGE_PLAYERS),
            ],
            (0, 0),
        );
        world.event_pages.season_rerolls = Some(p::RefreshQuestInfo {
            nextDailyUridium: 300,
            ..Default::default()
        });
        let paid = |id: i32| {
            Message::SeasonPassRefreshRequest(p::SeasonPassRefreshRequest {
                costType: p::CostType::URIDIUM,
                questId: id,
            })
        };
        let mut profile = passes_only();
        let turn = |module: &mut DailyQuests, world: &World, profile: &Profile, day, now| {
            let mut orders = Orders::default();
            module.turn(world, profile, day, now, &mut orders);
            orders.requests
        };
        // 0 a day: never.
        let mut module = DailyQuests::new(1);
        assert!(turn(&mut module, &world, &profile, DAY, 0).is_empty());
        // 1 a day: once, kept for the account.
        profile.daily_quests.uridium_rerolls_a_day = 1;
        let mut module = DailyQuests::new(1);
        assert_eq!(turn(&mut module, &world, &profile, DAY, 0), [paid(11)]);
        let kept = module.paid_rerolls();
        assert_eq!(kept, Some(PaidRerolls { day: DAY, count: 1 }));
        assert!(turn(&mut module, &world, &profile, DAY, 10_000).is_empty());
        // After a restart the kept count holds; a new day, another.
        world.paid_rerolls = kept.unwrap();
        let mut module = DailyQuests::new(1);
        assert!(turn(&mut module, &world, &profile, DAY, 0).is_empty());
        assert_eq!(turn(&mut module, &world, &profile, DAY + 1, 0), [paid(11)]);
        // Not with too little uridium.
        world.hero.as_mut().unwrap().uridium = 200;
        let mut module = DailyQuests::new(1);
        assert!(turn(&mut module, &world, &profile, DAY + 2, 0).is_empty());
    }

    #[test]
    fn mines_are_laid_flying_and_never_counted_the_mission_is_left_for_the_day() {
        super::super::quest::client_ores();
        let mut world = with_hero(hero(2));
        let item = crate::game::world::MenuItem {
            available: true,
            activatable: true,
            count: 50,
            ..Default::default()
        };
        world.menu.insert(MINE.into(), item);
        let h = world.hero.as_mut().unwrap();
        h.motion.to = (20_000, 1000);
        h.motion.duration = 10_000_000;
        season_of(
            &mut world,
            vec![mission_of(11, QuestType::DAILY, C::AMMUNITION, &["3", "0"])],
        );
        let profile = passes_only();
        let mut module = DailyQuests::new(1);
        let mut laid = 0;
        for n in 0..=MINES_UNCOUNTED {
            let mut orders = Orders::default();
            module.turn(&world, &profile, DAY, Ms::from(n) * MINE_GAP, &mut orders);
            laid += orders.use_items.len();
            if n == 0 {
                // Nothing else to do: mining Prometium meanwhile.
                assert!(
                    module.status.ends_with(" - laying mines"),
                    "{}",
                    module.status
                );
                assert!(matches!(&module.plan, Plan::Work { quest, .. } if quest.id == -1));
            }
        }
        assert_eq!(laid, MINES_UNCOUNTED as usize);
        assert!(module.left(11, DAY));
        assert_eq!(module.plan, Plan::Idle);
        assert!(module.daily(&world).unwrap().complete);
        // Not on the company's x-1.
        let mut module = DailyQuests::new(1);
        world.map_id = Some(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert!(orders.use_items.is_empty());
    }

    #[test]
    fn players_to_kill_are_done_on_saturn_npcs_if_so_set() {
        let mut players = players(5, DAILY);
        let mut s = DailyQuestsSettings::default();
        assert!(!works_kinds(&players, &s));
        s.tasks.saturn_npcs = true;
        assert!(works_kinds(&players, &s));
        assert_eq!(saturn_maps(&players), SATURN_MAPS);
        // An "on map" of its own narrows them.
        players.conditions.get_mut(&1).unwrap().children = vec![2];
        players
            .conditions
            .insert(2, condition(2, C::ON_MAP, &["14"], 0, 0));
        assert_eq!(saturn_maps(&players), [14]);
        // Worked, not rerolled: on the Saturn maps, the company's own x-BL only.
        let mut world = with_hero(hero(1));
        season(
            &mut world,
            &[(11, QuestType::DAILY, C::KILL_PLAYERS)],
            (1, 1),
        );
        let mut profile = passes_only();
        profile.daily_quests.tasks.saturn_npcs = true;
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert!(orders.requests.is_empty());
        assert_eq!(module.saturn, Some(vec![13, 14, 15, 16, 29, 306]));
        module.travel(&world, &profile, &Atlas::known(), 100);
        let push = &module.work.host.as_ref().unwrap().push;
        assert!(push.enabled && push.use_saturn_npcs && push.maps.contains(&306));
        // An hour hunted with no kill: left for the day.
        for n in 1..=(HUNT_GIVE_UP / 4000 + 1) {
            let mut orders = Orders::default();
            module.turn(&world, &profile, DAY, n * 4000, &mut orders);
        }
        assert!(module.left(11, DAY));
    }

    #[test]
    fn with_the_hold_full_ore_missions_wait() {
        super::super::quest::client_ores();
        let mut world = with_hero(hero(2));
        let h = world.hero.as_mut().unwrap();
        (h.cargo_max, h.cargo) = (100, 98);
        season_of(
            &mut world,
            vec![mission_of(11, QuestType::DAILY, C::COLLECT, &["1"])],
        );
        let profile = passes_only();
        let mut module = DailyQuests::new(1);
        let mut orders = Orders::default();
        module.turn(&world, &profile, DAY, 0, &mut orders);
        assert!(matches!(&module.plan, Plan::Work { quest, .. } if quest.id == 11));
        module.turn(&world, &profile, DAY, HOLD_FULL_FOR, &mut orders);
        assert_eq!(module.plan, Plan::Idle);
        assert!(!module.daily(&world).unwrap().resets_daily);
        // Room again.
        world.hero.as_mut().unwrap().cargo = 10;
        module.turn(&world, &profile, DAY, HOLD_FULL_FOR + 1000, &mut orders);
        assert!(matches!(&module.plan, Plan::Work { quest, .. } if quest.id == 11));
    }
}
