//! The accounts, saved in `accounts.json`, and their runtime state. Every change is broadcast
//! as an [`Event`] to all connected UIs, each socket picking what it's sent (`feed`).
//!
//! Connecting signs in to DarkOrbit (`login`) in a background task and ends Online with a game
//! session. Starting the bot only changes the status until the bot exists.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::AbortOnDrop;
use crate::api::{
    AccountGroup, AccountInput, AccountOptions, AccountRotation, AccountStatus, AccountView,
    ApiError, Brush, Call, ClanOutcome, FleetEvent, FleetNpc, FleetShip, GameDetails, GameSummary,
    GameView, GateAvailability, HangarView, LoadoutTemplate, LoginInput, LoginView, ModuleKind,
    NamedProfile, NamedRotationPlan, NamedSchedule, Pact, Profile, ProxyInput, QuestView, Recovery,
    Reply, RotationPlan, RotationView, Schedule, Server, SessionView, ShipCommand, ShipKind,
    StatsSummary, StatsView,
};
use crate::captcha::{self, Captcha, ManualSolver};
use crate::clock::unix_ms;
use crate::game::modules::{collect, npc_killer};
use crate::game::{self, Problem};
use crate::login::{self, Dosid, GameSession};
use crate::nana::{self, NanaSettings};
use crate::proxy::{self, Proxy};
use crate::schedule;
use crate::store::{DataDir, random_bytes};
use crate::usernames::{self, Ask};

mod accounts;
mod backup_set;
mod bulk;
mod connection;
mod files;
mod ingame;
mod loadouts;
mod pacts;
mod profiles;
mod schedules;
mod sign_in;

use connection::{GameEvents, REPAIR_BOT};
use sign_in::{SignIn, saved_dosid, sign_in};

const FILE: &str = "accounts.json";
/// The bot profiles, which accounts share by name.
const PROFILES_FILE: &str = "profiles.json";
const SCHEDULES_FILE: &str = "schedules.json";
/// Auto Rotation's plans, which accounts share by name.
const ROTATION_PLANS_FILE: &str = "rotation_plans.json";
const LOADOUTS_FILE: &str = "loadouts.json";
/// Each account's gates: when they're out.
const GATES_FILE: &str = "gate_availability.json";
/// A website call (a voucher, a name looked up, a hangar switch's step) is given up after this.
const WEB_CALL_TIMEOUT: Duration = Duration::from_secs(45);
/// A Test button (the captcha key, the proxy) waits this long for its answer.
const TEST_TIMEOUT: Duration = Duration::from_secs(15);
/// What a call needing the game answers without a connection.
const NOT_IN_GAME: &str = "The account isn't in the game";
/// A relog waits this long between logging out and in.
const RELOG_PAUSE: Duration = Duration::from_secs(5);
/// Where the jump gates lead, as learned (see [`game::atlas`]).
const ATLAS_FILE: &str = "portals.json";
/// Every quest the accounts were shown, by id (see [`Fleet::learn_quests`]).
const QUESTS_FILE: &str = "quests.json";
/// The quests' titles and the ores' ids, from the game's quest texts (see [`login::quest_text`]).
const QUEST_TEXT_FILE: &str = "quest_text.json";
/// The captcha solver's settings, for every account (see [`captcha`]).
const CAPTCHA_FILE: &str = "captcha.json";
/// NaNaClient's settings, for every account (see [`nana`]).
const NANA_FILE: &str = "nana.json";
/// The account groups, in their order.
const GROUPS_FILE: &str = "account_groups.json";
/// The holds that end on their own at a time (Anti Push, honor lost), so a restart keeps them.
const HOLDS_FILE: &str = "holds.json";
/// Each account's session stats (see [`StatsFile`]), so a restart goes on with them.
const STATS_FILE: &str = "stats.json";
/// The stats are saved this often, if they changed.
const SAVE_STATS_EVERY: Duration = Duration::from_secs(60);
/// The files the game client downloads at runtime are fetched at start and again this often
/// (a conditional GET, so mostly a 304); a failed fetch keeps the cached copy and is tried
/// again after [`REFETCH_RETRY`], doubling up to this.
const REFETCH_EVERY: Duration = Duration::from_secs(3600);
const REFETCH_RETRY: Duration = Duration::from_secs(300);

type QuestText = login::Fetched<login::QuestText>;
/// The profile every account starts with, made on the first start.
const DEFAULT_PROFILE: &str = "default";

/// Reads the hub across game servers (see [`game::hub::Hub::everywhere`]). Only the fleet
/// manager makes one, for the UI: bot logic stays on its own game server.
pub struct Fleetwide(());

#[cfg(test)]
impl Fleetwide {
    pub fn for_tests() -> Self {
        Self(())
    }
}

pub struct Fleet {
    data: DataDir,
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
    sign_in: SignIn,
    captcha: Arc<Captcha>,
    /// Numbers each game connection and NaNaClient window, so a late callback from an old one is
    /// ignored.
    connections: AtomicU64,
    nana: Mutex<NanaSettings>,
    /// On the user's computer: NaNaClient's window can open (see `Config::desktop`).
    desktop: bool,
    /// Each account's game window viewer, kept from connection to connection so an open
    /// NaNaClient goes on with the next one; made once NaNaClient is set up.
    viewers: Mutex<HashMap<String, Arc<game::viewer::Viewer>>>,
    /// When the fleet started: the hub's clock (see [`game::hub::Stamp`]).
    epoch: Instant,
}

/// A change for the UIs.
#[derive(Clone)]
pub enum Event {
    Fleet(Box<FleetEvent>),
    Account(Arc<AccountUpdate>),
    /// The accounts' ids, in their order, after one went or they were reordered.
    Order(Vec<String>),
}

/// An account as it is now: its summary, and its game and stats in full for the UIs watching it.
pub struct AccountUpdate {
    pub view: AccountView,
    pub game: Option<GameView>,
    pub details: Option<GameDetails>,
    pub stats: Option<StatsView>,
}

/// What a UI starts with: the snapshot (the accounts in summary), each account in full, and
/// every change after them.
pub struct Subscription {
    pub snapshot: FleetEvent,
    pub accounts: Vec<Arc<AccountUpdate>>,
    pub events: broadcast::Receiver<Event>,
}

/// NaNaClient open on an account: closed (killed) when dropped.
struct Window {
    number: u64,
    _kill: tokio::sync::oneshot::Sender<()>,
    _relay: nana::Relay,
}

struct State {
    accounts: Vec<Account>,
    /// The account groups, in their order.
    groups: Vec<AccountGroup>,
    profiles: BTreeMap<String, Profile>,
    /// Each profile's revision (see `NamedProfile::revision`).
    profile_revisions: BTreeMap<String, u64>,
    /// Where the jump gates lead, learned by every account's jumps.
    atlas: Arc<game::atlas::Atlas>,
    /// The quests seen, by id: what they ask for, as far as known; their titles.
    quests: BTreeMap<i32, QuestView>,
    quest_text: QuestText,
    live: HashMap<String, Live>,
    /// Each account's session stats (and runtime), shared with its live state: kept over
    /// logouts, hangar switches, reconnects and restarts (see [`StatsFile`]), until reset or the
    /// account is removed.
    stats: HashMap<String, Arc<Mutex<game::stats::Stats>>>,
    /// Accounts held offline: no connecting until released. Only the timed ones that let the
    /// account back on their own are saved (see [`HoldsFile`]).
    holds: HashMap<String, Hold>,
    /// A hangar switch that failed, by account.
    switch_failed: HashMap<String, SwitchFailed>,
    /// The !primetime / !farming each account was last given, until it no longer holds. In
    /// memory only.
    commands: HashMap<String, ShipCommand>,
    /// The schedules, by name, shared by every account.
    schedules: BTreeMap<String, Schedule>,
    /// The hour each scheduled account last had applied: its brush, or `None` for a gap.
    /// Missing: nothing applied yet (just started).
    scheduled: HashMap<String, Option<Brush>>,
    /// Auto Rotation's plans, by name, shared by every account.
    rotation_plans: BTreeMap<String, RotationPlan>,
    /// The loadout templates, shared by every account; their names differ.
    loadouts: Vec<LoadoutTemplate>,
    /// Each account's gates, by account id.
    gates: BTreeMap<String, GateAvailability>,
    /// Username Updater's state, by profile name. In memory only.
    usernames: HashMap<String, usernames::Updater>,
    /// What the accounts share on each game server (see [`game::hub`]). In memory only.
    hub: game::hub::Hub,
    /// When each group to be formed once was asked for, by its leader's account. In memory only.
    pact_since: HashMap<String, Instant>,
    /// NaNaClient open, by account.
    windows: HashMap<String, Window>,
}

/// A hangar switch failed: not asked for again by the bot `until` then (see
/// [`sign_in::SWITCH_BACKOFF`]), and how many failed in a row.
struct SwitchFailed {
    until: Instant,
    count: u32,
}

/// Why an account is held offline, until when (`None`: until released), whether its bot runs
/// again then, and whether it's let go as soon as its logout ends (a stuck relog, or released
/// while logging out).
struct Hold {
    why: HoldWhy,
    until: Option<Instant>,
    resume: bool,
    back: bool,
}

enum HoldWhy {
    /// Misc › Disconnect account is on.
    Account,
    /// Misc › Disconnect if honor lost.
    Honor,
    /// The scheduler: an off hour, with "When off: fly to safety and log out".
    Schedule,
    /// The stuck detector: logged out, to log back in shortly.
    Relog,
    /// Anti Push: logged out for a while, or until started again.
    AntiPush,
    /// Logged out to fly the ship in `target`, `here`: where the
    /// ship stands, no flight to safety first. Once out, the switch's task, stopped when the
    /// hold goes.
    Hangar {
        target: i64,
        here: bool,
        switching: Option<AbortOnDrop>,
    },
}

impl HoldWhy {
    fn say(&self) -> &'static str {
        match self {
            Self::Account => "Disconnect account is on in the profile",
            Self::Honor => "Honor lost: staying disconnected for a while",
            Self::Schedule => "Off hours of its schedule",
            Self::Relog => "Stuck: logging out and back in",
            Self::AntiPush => "Anti-push logged it out",
            Self::Hangar { .. } => "Switching hangar",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ProfilesFile {
    profiles: BTreeMap<String, Profile>,
}

#[derive(Serialize, Deserialize)]
struct GroupsFile {
    groups: Vec<AccountGroup>,
}

#[derive(Serialize, Deserialize)]
struct SchedulesFile {
    schedules: BTreeMap<String, Schedule>,
}

#[derive(Serialize, Deserialize)]
struct RotationPlansFile {
    plans: BTreeMap<String, RotationPlan>,
}

/// The saved holds, by account: why, the wall clock time they end, whether the bot runs again.
#[derive(Serialize, Deserialize, Default)]
struct HoldsFile {
    accounts: BTreeMap<String, SavedHold>,
}

#[derive(Serialize, Deserialize)]
struct SavedHold {
    why: SavedWhy,
    until_ms: i64,
    resume: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum SavedWhy {
    AntiPush,
    Honor,
}

/// The saved session stats, by account: written every [`SAVE_STATS_EVERY`] if they changed, at
/// a reset or removal, and when the app stops.
#[derive(Serialize, Deserialize, Default, PartialEq)]
struct StatsFile {
    accounts: BTreeMap<String, game::stats::Stats>,
}

#[derive(Serialize, Deserialize)]
struct GatesFile {
    accounts: BTreeMap<String, GateAvailability>,
}

#[derive(Serialize, Deserialize)]
struct LoadoutsFile {
    loadouts: Vec<LoadoutTemplate>,
}

/// The library's template by name, else the stock one.
fn find_loadout<'a>(loadouts: &'a [LoadoutTemplate], name: &str) -> Option<&'a LoadoutTemplate> {
    (loadouts.iter())
        .chain(game::behaviours::auto_loadout::stock())
        .find(|t| t.name == name)
}

/// An account's runtime state; missing means offline with nothing to report.
#[derive(Default)]
struct Live {
    status: Status,
    problem: Option<String>,
    session: Option<(String, GameSession)>,
    /// The sign-in running while connecting.
    task: Option<AbortOnDrop>,
    /// The game connection, once the sign-in has a session.
    connection: Option<Connection>,
    /// The hero, while in the game, and what only the settings show of it.
    game: Option<GameView>,
    details: Option<GameDetails>,
    /// The bot runs: it ticks while the account is in the game. Apart from the connection's
    /// status, so it goes on through a reconnect.
    running: bool,
    /// Since when the connection is lost and joined again, until the ship is back.
    lost_since: Option<Instant>,
    /// Tries to join again so far, and how many of them the login refused.
    reconnects: u32,
    refusals: u32,
    /// A server restart was announced: joining again goes slowly until then.
    restart_hold: Option<Instant>,
    /// The honor last seen, once not zero (the baseline).
    honor: Option<i64>,
    /// The bot's task while it runs.
    bot: Option<AbortOnDrop>,
    /// The faction to log in with: the ship's after a jump to another server, 0 otherwise.
    faction: i32,
    /// The account's clock, from its first connection: a later one after a jump to another
    /// server goes on with it, so the bot's times stay in order.
    clock: Option<Instant>,
    /// The account's session stats, from [`State::stats`].
    stats: Arc<Mutex<game::stats::Stats>>,
    /// The profile the Event Config Changer switched to, over the account's own (not saved),
    /// until the schedule moves on.
    profile_override: Option<String>,
    /// The module a gate's "no attempts" action runs instead of the profile's (not saved),
    /// while the gate's out and the module given up is the one configured.
    module_override: Option<game::gates::Instead>,
    /// Auto Rotation's target, over that (not saved), and what it's doing.
    rotation: Option<game::behaviours::rotation::Target>,
    rotation_status: Option<RotationView>,
    /// The schedule's hour waiting for a gate run or the module (said once).
    deferred: Option<Option<Brush>>,
    /// What was asked for by hand and isn't done, from a connection gone to the next one.
    carried: game::world::Carried,
}

impl Live {
    /// The account's own profile and module again, not one an event or a gate switched to.
    fn reset_overrides(&mut self) {
        self.profile_override = None;
        self.module_override = None;
    }

    /// The bot stops; the account stays as it is.
    fn stop_bot(&mut self) {
        self.running = false;
        self.rotation_status = None;
        self.bot = None;
        // A Dock & switch asked for goes with the bot.
        self.carried.dock_switch = None;
        if let Some(c) = &self.connection {
            c.events.world().dock_switch = None;
        }
    }

    /// The connection goes; the next one (another map's server, or the same joined again) goes
    /// on with what was asked for by hand.
    fn drop_connection(&mut self) {
        if let Some(c) = self.connection.take() {
            self.carried = c.events.world().carried();
        }
    }

    /// The connection goes, offline: nothing asked for by hand outlives it.
    fn close_connection(&mut self) {
        self.connection = None;
        self.carried = game::world::Carried::default();
    }
}

/// A running game connection, closed when dropped.
struct Connection {
    number: u64,
    _task: AbortOnDrop,
    /// Its world and its way to the server, which the fleet and the bot use too.
    events: Arc<GameEvents>,
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Status {
    #[default]
    Offline,
    Connecting,
    Online,
    LoggingOut,
}

/// A lost connection is joined again after this…
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// …doubling after each failed try up to this…
const RECONNECT_MAX_DELAY: Duration = Duration::from_secs(60);
/// …give or take up to this (about ±2000 ms).
const RECONNECT_JITTER_MS: u64 = 2000;
/// Down this long (maintenance, the server unreachable), it tries only now and then…
const RECONNECT_SLOW_AFTER: Duration = Duration::from_secs(600);
/// …every this…
const RECONNECT_SLOW_DELAY: Duration = Duration::from_secs(300);
/// …give or take this (±30000 ms).
const RECONNECT_SLOW_JITTER_MS: u64 = 30_000;
/// A restart announced, joining again waits this long, by the tries so far…
const RESTART_SCHEDULE: [u64; 5] = [120, 120, 180, 240, 300];
/// …until this long after the restart.
const RESTART_HOLD: Duration = Duration::from_secs(1800);
/// A login refused this many times in a row needs the user.
const MAX_RECONNECT_REFUSALS: u32 = 3;

#[derive(Serialize, Deserialize)]
struct AccountsFile {
    accounts: Vec<Account>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Account {
    id: String,
    name: String,
    #[serde(default)]
    server: Option<Server>,
    login: Login,
    #[serde(default)]
    options: AccountOptions,
    /// The profile its bot runs with.
    profile: String,
    /// Its Auto Rotation: the plan it follows, and its ships.
    #[serde(default)]
    rotation: AccountRotation,
    /// Everything for it goes through this (Route via proxy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy: Option<Proxy>,
    /// Route via proxy turned off, the proxy kept for later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    proxy_off: bool,
    /// Its account group's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    /// The last session of a password login, reused until it expires so it logs in less often.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<SavedSession>,
    /// The in-game group it forms or keeps together, leading it (see `pacts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pact: Option<Pact>,
}

impl Account {
    /// The proxy its connections go through: its own, unless Route via proxy is off.
    fn route(&self) -> Option<Proxy> {
        self.proxy.clone().filter(|_| !self.proxy_off)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "type")]
pub(crate) enum Login {
    Password { username: String, password: String },
    Sid { sid: String },
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct SavedSession {
    server: String,
    dosid: String,
}

impl From<&Dosid> for SavedSession {
    fn from(d: &Dosid) -> Self {
        Self {
            server: d.server.clone(),
            dosid: d.dosid.clone(),
        }
    }
}

impl Fleet {
    /// `manual`: the app's captcha window, if it can open one; `desktop`: on the user's computer.
    pub fn open(
        data: DataDir,
        manual: Option<Arc<dyn ManualSolver>>,
        desktop: bool,
    ) -> io::Result<Self> {
        Self::open_with(data, |args| Box::pin(sign_in(args)), manual, desktop)
    }

    fn open_with(
        data: DataDir,
        sign_in: SignIn,
        manual: Option<Arc<dyn ManualSolver>>,
        desktop: bool,
    ) -> io::Result<Self> {
        let mut file: AccountsFile =
            (data.read_json(FILE)?).unwrap_or(AccountsFile { accounts: vec![] });
        // A group to be formed once doesn't outlast the app; one kept together does.
        for account in &mut file.accounts {
            account.pact = account.pact.take().filter(|p| p.keep);
        }
        let loadouts = (data.read_json::<LoadoutsFile>(LOADOUTS_FILE)?)
            .map(|f| f.loadouts)
            .unwrap_or_default();
        let profiles = (data.read_json::<ProfilesFile>(PROFILES_FILE)?).map_or_else(
            || BTreeMap::from([(DEFAULT_PROFILE.to_owned(), Profile::default())]),
            |f| f.profiles,
        );
        let rotation_plans = (data.read_json::<RotationPlansFile>(ROTATION_PLANS_FILE)?)
            .map(|f| f.plans)
            .unwrap_or_default();
        let mut gates = (data.read_json::<GatesFile>(GATES_FILE)?)
            .map(|f| f.accounts)
            .unwrap_or_default();
        // What's over, and the accounts gone, are forgotten.
        let wall = unix_ms();
        gates.retain(|id, g| {
            g.prune(wall);
            file.accounts.iter().any(|a| &a.id == id) && *g != Default::default()
        });
        let groups = (data.read_json::<GroupsFile>(GROUPS_FILE)?)
            .map(|f| f.groups)
            .unwrap_or_default();
        let schedules = (data.read_json::<SchedulesFile>(SCHEDULES_FILE)?)
            .map(|f| f.schedules)
            .unwrap_or_default();
        // The known gate table, with what was learned on top.
        let mut atlas = game::atlas::Atlas::known();
        let learned: game::atlas::Atlas = data.read_json(ATLAS_FILE)?.unwrap_or_default();
        for gate in learned.gates {
            atlas.learn(gate);
        }
        // Not fatal: the quests are learned again at the next quest giver.
        let quests = data.read_or_default(QUESTS_FILE);
        let quest_text: QuestText = data.read_or_default(QUEST_TEXT_FILE);
        // Without, the ores stay unknown until fetched (and tests' fleets leave theirs alone).
        if !quest_text.data.ores.is_empty() {
            game::modules::quest::set_ores(&quest_text.data.ores);
            game::modules::quest::set_titles(&quest_text.data.titles);
        }
        // Not fatal: the defaults until saved again.
        let captcha_settings = data.read_or_default(CAPTCHA_FILE);
        let nana_settings = data.read_or_default(NANA_FILE);
        // Ended while the app was off: let go at launch.
        let now = Instant::now();
        let holds = (data
            .read_or_default::<HoldsFile>(HOLDS_FILE)
            .accounts
            .into_iter())
        .filter(|(id, _)| file.accounts.iter().any(|a| &a.id == id))
        .map(|(id, saved)| {
            let left = u64::try_from(saved.until_ms - wall).unwrap_or(0);
            let why = match saved.why {
                SavedWhy::AntiPush => HoldWhy::AntiPush,
                SavedWhy::Honor => HoldWhy::Honor,
            };
            let hold = Hold {
                why,
                until: Some(now + Duration::from_millis(left)),
                resume: saved.resume,
                back: false,
            };
            (id, hold)
        })
        .collect();
        // Not fatal: the session starts over. The accounts gone are forgotten.
        let stats = (data
            .read_or_default::<StatsFile>(STATS_FILE)
            .accounts
            .into_iter())
        .filter(|(id, _)| file.accounts.iter().any(|a| &a.id == id))
        .map(|(id, stats)| (id, Arc::new(Mutex::new(stats))))
        .collect();
        Ok(Self {
            data,
            state: Mutex::new(State {
                accounts: file.accounts,
                groups,
                profiles,
                profile_revisions: BTreeMap::new(),
                atlas: Arc::new(atlas),
                quests,
                quest_text,
                live: HashMap::new(),
                stats,
                holds,
                switch_failed: HashMap::new(),
                commands: HashMap::new(),
                schedules,
                scheduled: HashMap::new(),
                rotation_plans,
                loadouts,
                gates,
                usernames: HashMap::new(),
                hub: Default::default(),
                pact_since: HashMap::new(),
                windows: HashMap::new(),
            }),
            events: broadcast::channel(256).0,
            sign_in,
            captcha: Arc::new(Captcha::new(manual, captcha_settings)),
            connections: AtomicU64::new(0),
            nana: Mutex::new(nana_settings),
            desktop,
            viewers: Mutex::default(),
            epoch: Instant::now(),
        })
    }

    /// Connects the accounts set to connect on launch, and those whose saved hold ends (now, if
    /// it ended meanwhile). Needs the async runtime.
    pub fn launch(self: &Arc<Self>) {
        let mut state = self.state.lock().unwrap();
        let held: Vec<(String, Instant)> = (state.holds.iter())
            .filter_map(|(id, h)| Some((id.clone(), h.until?)))
            .collect();
        for (id, until) in held {
            self.release_at(&id, until);
        }
        let ids: Vec<String> = state
            .accounts
            .iter()
            .filter(|a| a.options.connect_on_launch && !state.holds.contains_key(&a.id))
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let start = state.find(&id).is_ok_and(|a| a.options.start_on_connect);
            self.connect(&mut state, &id, start);
        }
        drop(state);
        // The game's files fetched now and again every hour, sooner after a failure; weak, as
        // below.
        let fleet = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut retry = REFETCH_RETRY;
            loop {
                let Some(strong) = fleet.upgrade() else {
                    return;
                };
                let wait = if strong.fetch_quest_text().await {
                    retry = REFETCH_RETRY;
                    REFETCH_EVERY
                } else {
                    let wait = retry;
                    retry = (retry * 2).min(REFETCH_EVERY);
                    wait
                };
                drop(strong);
                tokio::time::sleep(wait).await;
            }
        });
        // Username Updater asks the website off the game tick, a call at a time; weak, as below.
        let fleet = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let Some(fleet) = fleet.upgrade() else { return };
                fleet.look_up_names().await;
            }
        });
        // The stats saved every minute, if they changed; weak, as below.
        let fleet = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(SAVE_STATS_EVERY);
            tick.tick().await;
            let mut saved = None;
            loop {
                tick.tick().await;
                let Some(fleet) = fleet.upgrade() else { return };
                let file = fleet.state.lock().unwrap().stats_file();
                if saved.as_ref() != Some(&file) && fleet.data.write_or_warn(STATS_FILE, &file) {
                    saved = Some(file);
                }
            }
        });
        // The scheduler looks every few seconds; weak, so it doesn't keep a closed fleet.
        let fleet = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(schedule::EVERY);
            loop {
                tick.tick().await;
                let Some(fleet) = fleet.upgrade() else { return };
                let mut state = fleet.state.lock().unwrap();
                fleet.follow_schedules(&mut state);
                fleet.watch_paused(&mut state);
            }
        });
    }

    /// The current accounts plus every change after them. Subscribing under the lock means no
    /// change can fall between the snapshot and the first event.
    pub fn subscribe(&self) -> Subscription {
        let state = self.state.lock().unwrap();
        let events = self.events.subscribe();
        let accounts: Vec<_> = (state.accounts.iter())
            .map(|a| Arc::new(state.update(a)))
            .collect();
        let profiles = state.named_profiles();
        let schedules = state.named_schedules();
        Subscription {
            snapshot: FleetEvent::Snapshot {
                profiles,
                schedules,
                rotation_plans: state.named_rotation_plans(),
                quests: state.quests.values().cloned().collect(),
                upgrade_targets: crate::game::behaviours::upgrade::targets(),
                loadouts: state.loadouts.clone(),
                captcha: self.captcha.view(),
                nana: self.nana.lock().unwrap().view(self.desktop),
                groups: state.groups.clone(),
            },
            accounts,
            events,
        }
    }

    /// Sends `event` to the UIs. An error just means no UI is connected.
    fn emit(&self, event: FleetEvent) -> Result<usize, broadcast::error::SendError<Event>> {
        self.events.send(Event::Fleet(Box::new(event)))
    }

    /// NaNaClient's download for this machine (its site's list).
    pub async fn nana_download(&self) -> Result<Reply, ApiError> {
        let (version, url) = nana::download().await.map_err(ApiError::new)?;
        Ok(Reply::NanaDownload { version, url })
    }

    /// Opens NaNaClient on `id`'s session, or closes it; the bot plays on.
    fn watch_game(
        self: &Arc<Self>,
        state: &mut State,
        id: &str,
        open: bool,
    ) -> Result<Reply, ApiError> {
        let account = state.find(id)?.clone();
        if open && !self.desktop {
            return Err(ApiError::new("NaNaClient needs the desktop app"));
        }
        if !open {
            // Dropped, it's killed; the window's task says so.
            state.windows.remove(id);
            self.upserted(state, id);
            return Ok(Reply::WatchGame {});
        }
        if state.windows.contains_key(id) {
            return Ok(Reply::WatchGame {});
        }
        let settings = self.nana.lock().unwrap().clone();
        if settings.path.is_empty() {
            return Err(ApiError::new(
                "Set up NaNaClient under Accounts → NaNaClient… first",
            ));
        }
        let exe = nana::resolve(std::path::Path::new(&settings.path))
            .ok_or_else(|| ApiError::new(format!("NaNaClient not found: {}", settings.path)))?;
        if settings.key.is_empty() {
            return Err(ApiError::new("Save a NANACLIENT key first"));
        }
        let live = state.live.get(id);
        let server = live
            .filter(|l| l.connection.is_some() && l.status != Status::Connecting)
            .and_then(|l| l.session.as_ref())
            .map(|(server, _)| server.clone())
            .ok_or_else(|| {
                ApiError::new("The game window opens once the account is in the game")
            })?;
        let dosid = saved_dosid(&account)
            .ok_or_else(|| ApiError::new("No session on this account: connect it first"))?;
        let viewer = (self.viewers.lock().unwrap().get(id).cloned()).ok_or_else(|| {
            ApiError::new("Connect the account again: the window shows its session from the start")
        })?;
        let relay = nana::relay(viewer, account.route())
            .map_err(|e| ApiError::new(format!("Opening NaNaClient's relay: {e}")))?;
        let args = nana::arguments(&server, &dosid.dosid, &settings.key, &relay);
        let mut child = nana::launch(&exe, &args, id)
            .map_err(|e| ApiError::new(format!("NaNaClient did not start: {e}")))?;
        tracing::info!(
            account = %id,
            "NaNaClient pid {} launched through 127.0.0.1:{}, shown the bot's own connection",
            child.id().unwrap_or(0),
            relay.port
        );
        let number = self.connections.fetch_add(1, Ordering::Relaxed);
        let (kill, killed) = tokio::sync::oneshot::channel::<()>();
        let fleet = Arc::downgrade(self);
        let task_id = id.to_owned();
        tokio::spawn(async move {
            let code = tokio::select! {
                status = child.wait() => status.ok().and_then(|s| s.code()),
                _ = killed => {
                    let _ = child.kill().await;
                    None
                }
            };
            match code {
                Some(code) => tracing::info!(
                    account = %task_id,
                    "NaNaClient closed (exit code {code}); the bot plays on"
                ),
                None => tracing::info!(account = %task_id, "NaNaClient closed; the bot plays on"),
            }
            if let Some(fleet) = fleet.upgrade() {
                fleet.window_closed(&task_id, number);
            }
        });
        state.windows.insert(
            id.to_owned(),
            Window {
                number,
                _kill: kill,
                _relay: relay,
            },
        );
        self.upserted(state, id);
        Ok(Reply::WatchGame {})
    }

    /// NaNaClient `number` on `id` closed.
    fn window_closed(&self, id: &str, number: u64) {
        let mut state = self.state.lock().unwrap();
        if state.windows.get(id).is_some_and(|w| w.number == number) {
            state.windows.remove(id);
            self.upserted(&state, id);
        }
    }

    /// Test key: the balance for `key` (or the saved key) at YesCaptcha or `api_url`.
    pub async fn test_captcha_key(
        &self,
        key: Option<String>,
        api_url: String,
    ) -> Result<Reply, ApiError> {
        let key = key.unwrap_or_else(|| self.captcha.settings().api_key);
        let asked = tokio::time::timeout(TEST_TIMEOUT, captcha::balance(&key, &api_url));
        match asked.await {
            Ok(Ok(balance)) => Ok(Reply::TestCaptchaKey { balance }),
            Ok(Err(why)) => Err(ApiError::new(why)),
            Err(_) => Err(ApiError::new(format!(
                "The solver didn't answer in {} s",
                TEST_TIMEOUT.as_secs()
            ))),
        }
    }

    /// Test (the proxy): a tunnel through it to the account's server (DarkOrbit's front page
    /// without one), timed, then the address the web sees it from.
    /// Without a password, account `id`'s saved one.
    pub async fn test_proxy(
        &self,
        id: Option<String>,
        input: ProxyInput,
    ) -> Result<Reply, ApiError> {
        let (saved, server) = {
            let state = self.state.lock().unwrap();
            let account = id.and_then(|id| state.find(&id).ok().cloned());
            let server = (account.as_ref()).and_then(|a| {
                saved_dosid(a)
                    .map(|d| d.server)
                    .or(a.server.map(|s| s.id().to_owned()))
            });
            (account.and_then(|a| a.proxy), server)
        };
        let proxy = proxy_from(input, saved.as_ref()).map_err(ApiError::new)?;
        let host = format!("{}.darkorbit.com", server.as_deref().unwrap_or("www"));
        let started = Instant::now();
        match tokio::time::timeout(TEST_TIMEOUT, proxy.connect(&host, 443)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return Err(ApiError::new(e.to_string())),
            Err(_) => {
                let secs = TEST_TIMEOUT.as_secs();
                return Err(ApiError::new(format!(
                    "The {proxy} didn't answer in {secs} s"
                )));
            }
        }
        let ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let ip = tokio::time::timeout(TEST_TIMEOUT, proxy::exit_ip(&proxy))
            .await
            .ok()
            .flatten();
        tracing::info!("proxy test: {proxy} reached {host} in {ms} ms, seen as {ip:?}");
        Ok(Reply::TestProxy { ip, ms })
    }

    /// The Train Builder's Apply to clan: every account on the
    /// profile searches for the clan and applies to the exact match, all within 12 s; the
    /// outcome for each.
    pub async fn apply_to_clan(&self, profile: &str) -> Result<Reply, ApiError> {
        use game::modules::train_builder::{CLAN_APPLY_POLL, CLAN_APPLY_TIMEOUT, ClanApply};
        use orbiter_protocol::{ApplyClanRequest, ClanSearchNameTagRequest, Message};
        let (tag, accounts) = {
            let state = self.state.lock().unwrap();
            let settings = state.profiles.get(profile).ok_or_else(no_such)?;
            let tag = settings.train_builder.levels_0_7.clan_tag.trim().to_owned();
            let accounts: Vec<_> = (state.accounts.iter())
                .filter(|a| a.profile == profile)
                .map(|a| {
                    let events = (state.live.get(&a.id))
                        .filter(|l| l.status == Status::Online)
                        .and_then(|l| l.connection.as_ref())
                        .map(|c| Arc::clone(&c.events));
                    (a.name.clone(), events)
                })
                .collect();
            (tag, accounts)
        };
        if tag.is_empty() {
            return Err(ApiError::new(
                "Set the clan name or tag first (Train Builder → 0 - 7 levels → Clan name or tag)",
            ));
        }
        let mut runs: Vec<_> = (accounts.into_iter())
            .map(|(name, events)| {
                let run = match &events {
                    None => ClanApply::Done("not in game yet".into()),
                    Some(events) => {
                        let run = ClanApply::start(&mut events.world());
                        if run == ClanApply::Searching {
                            let lookup = tag.clone();
                            let search = ClanSearchNameTagRequest { lookup };
                            events.send_all([Message::ClanSearchNameTagRequest(search)]);
                        }
                        run
                    }
                };
                (name, events, run)
            })
            .collect();
        let deadline = tokio::time::Instant::now() + CLAN_APPLY_TIMEOUT;
        while tokio::time::Instant::now() < deadline
            && runs
                .iter()
                .any(|(_, _, r)| !matches!(r, ClanApply::Done(_)))
        {
            tokio::time::sleep(CLAN_APPLY_POLL).await;
            for (name, events, run) in &mut runs {
                let Some(events) = events else { continue };
                let apply = run.step(&events.world(), &tag);
                if let Some(clan_id) = apply {
                    tracing::info!(account = %events.id, name = %name, "applying to clan {clan_id}");
                    let message = String::new();
                    let request = ApplyClanRequest {
                        message,
                        clanId: clan_id,
                    };
                    events.send_all([Message::ApplyClanRequest(request)]);
                }
            }
        }
        let outcomes = (runs.into_iter())
            .map(|(account, _, run)| ClanOutcome {
                account,
                outcome: run.outcome(),
            })
            .collect();
        Ok(Reply::ApplyToClan { outcomes })
    }

    pub fn call(self: &Arc<Self>, call: Call) -> Result<Reply, ApiError> {
        let mut state = self.state.lock().unwrap();
        match call {
            Call::CreateAccount { account } => self.create_account(&mut state, account),
            Call::UpdateAccount { id, account } => self.update_account(&mut state, id, account),
            Call::DeleteAccount { id } => self.delete_account(&mut state, id),
            Call::ConnectAccount { id } => self.connect_account(&mut state, id),
            Call::DisconnectAccount { id } => self.disconnect_account(&mut state, id),
            Call::PreviewLoadout { id, template } => self.preview_loadout(&mut state, id, template),
            Call::CaptureLoadout { id } => self.capture_loadout(&mut state, id),
            Call::SwitchHangar { id, hangar } => self.switch_hangar(&mut state, id, hangar),
            Call::StartAccount { id } => self.start_account(&mut state, id),
            Call::StopAccount { id } => self.stop_account(&mut state, id),
            Call::CreateAccountGroup { name, colour } => {
                self.create_account_group(&mut state, &name, &colour)
            }
            Call::UpdateAccountGroup { group } => self.update_account_group(&mut state, group),
            Call::DeleteAccountGroup { id } => self.delete_account_group(&mut state, &id),
            Call::ReorderAccountGroups { ids } => self.reorder_account_groups(&mut state, &ids),
            Call::SetAccountGroup { ids, group } => self.set_account_group(&mut state, &ids, group),
            Call::ReorderAccounts { ids } => self.reorder_accounts(&mut state, ids),
            Call::Bulk { ids, action } => self.bulk(&mut state, &ids, action),
            Call::ResetStats { id } => self.reset_stats(&mut state, id),
            Call::ResetDeaths { id } => self.reset_deaths(&mut state, id),
            Call::ParseCondition { text } => self.parse_condition(text),
            Call::DeathReplays { id } => self.death_replays(&mut state, id),
            Call::Group { id, action } => self.group(&mut state, id, action),
            Call::FormGroup { ids } => self.form_group(&mut state, &ids),
            Call::KeepGroup { id, keep } => self.keep_group(&mut state, &id, keep),
            Call::AddToGroup { id, account } => self.add_to_group(&mut state, &id, &account),
            Call::DisbandGroup { id } => self.disband_group(&mut state, &id),
            Call::RefreshClan { id } => self.refresh_clan(&mut state, id),
            Call::VisitQuestGiver { id } => self.visit_quest_giver(&mut state, id),
            Call::AcceptQuest { id, quest, urgent } => {
                self.accept_quest(&mut state, id, quest, urgent)
            }
            Call::GameWindow { id, window } => self.game_window(&mut state, id, window),
            Call::WindowAction { id, action } => self.window_action(&mut state, id, action),
            Call::MoveHero { id, x, y } => self.move_hero(&mut state, id, x, y),
            Call::MapAction { id, action } => self.map_action(&mut state, id, action),
            Call::SetAccountProfile { id, profile } => {
                self.set_account_profile(&mut state, id, profile)
            }
            Call::CreateProfile { name, from } => self.create_profile(&mut state, name, from),
            Call::RenameProfile { name, to } => self.rename_profile(&mut state, name, to),
            Call::DeleteProfile { name } => self.delete_profile(&mut state, name),
            Call::SaveSchedule { name, schedule } => self.save_schedule(&mut state, name, schedule),
            Call::RenameSchedule { name, to } => self.rename_schedule(&mut state, name, to),
            Call::DeleteSchedule { name } => self.delete_schedule(&mut state, name),
            Call::SaveRotationPlan { name, plan } => {
                self.save_rotation_plan(&mut state, name, plan)
            }
            Call::RenameRotationPlan { name, to } => {
                self.rename_rotation_plan(&mut state, name, to)
            }
            Call::DeleteRotationPlan { name } => self.delete_rotation_plan(&mut state, name),
            Call::SetAccountRotation { id, rotation } => {
                self.set_account_rotation(&mut state, id, rotation)
            }
            Call::ShipCommand { id, mode } => self.ship_command(&mut state, id, mode),
            Call::SetDailyReset { id, reset } => self.set_daily_reset(&mut state, id, reset),
            Call::ResetGateTimer { id, kind } => self.reset_gate_timer(&mut state, id, kind),
            Call::CreateLoadout { template } => self.create_loadout(&mut state, template),
            Call::UpdateLoadout { name, template } => {
                self.update_loadout(&mut state, name, template)
            }
            Call::DeleteLoadout { name } => self.delete_loadout(&mut state, name),
            Call::SaveCaptcha {
                enabled,
                provider,
                api_key,
                api_url,
            } => self.save_captcha(enabled, provider, api_key, api_url),
            Call::SaveNana { path, key } => self.save_nana(path, key),
            Call::WatchGame { id, open } => self.watch_game(&mut state, &id, open),
            // Awaited off the fleet's lock, so `ws::handle` answers them.
            Call::NanaDownload {}
            | Call::TestCaptchaKey { .. }
            | Call::TestProxy { .. }
            | Call::ExportAccounts { .. }
            | Call::ReadBackup { .. }
            | Call::ImportAccounts { .. }
            | Call::ApplyToClan { .. }
            | Call::RefreshPlayerName { .. } => {
                Err(ApiError::new("Not a call for the fleet's lock"))
            }
            // The socket's own, so `ws::handle` answers it.
            Call::Subscribe { .. } => Err(ApiError::new("Not a call for the fleet")),
            Call::EventPages { id } => self.event_pages(&mut state, id),
            Call::EventAction { id, event, action } => {
                self.event_action(&mut state, id, event, action)
            }
            Call::UpdateProfile {
                name,
                profile,
                revision,
            } => {
                let now = state.profile_revisions.get(&name).copied().unwrap_or(0);
                if revision.is_some_and(|r| r != now) {
                    return Err(ApiError::new(format!(
                        "Profile '{name}' was changed elsewhere meanwhile: reload it"
                    )));
                }
                self.update_profile(&mut state, name, profile)
            }
            Call::PatchProfile { name, set } => self.patch_profile(&mut state, name, set),
        }
    }

    /// Starts the bot, connecting first if needed (Start).
    fn start(self: &Arc<Self>, state: &mut State, id: &str) -> Result<(), ApiError> {
        self.captcha.someone_is_here();
        // Started by hand in off hours (until the next hour changes things), or after
        // Anti Push logged it out.
        if let Some(hold) = state.holds.get_mut(id)
            && matches!(
                hold.why,
                HoldWhy::Schedule | HoldWhy::AntiPush | HoldWhy::Relog
            )
        {
            hold.resume = true;
            self.release(state, id);
            return Ok(());
        }
        if let Some(hold) = state.holds.get(id) {
            return Err(ApiError::new(hold.why.say()));
        }
        match state.status_of(id) {
            Status::Offline => self.connect(state, id, true),
            Status::Connecting => state.live_mut(id).running = true,
            Status::Online => {
                self.start_bot(state.live_mut(id), id);
                self.upserted(state, id);
            }
            Status::LoggingOut => state.not_logging_out(id)?,
        }
        Ok(())
    }

    /// Stops the bot; the account stays connected (Stop).
    fn stop(self: &Arc<Self>, state: &mut State, id: &str) {
        // The bot is logging out; stopping it would leave the ship half way.
        if state.status_of(id) == Status::LoggingOut {
            return;
        }
        state.live_mut(id).stop_bot();
        self.upserted(state, id);
    }

    /// Disconnect: in the game, the bot logs out (see
    /// `game::behaviours::logout`): the module stops and the logout takes its place. Asked again
    /// while that runs, or not in the game yet, just closes. Offline by hand: no logging back in
    /// once the logout ends.
    fn disconnect(self: &Arc<Self>, state: &mut State, id: &str) {
        state.drop_back_hold(id);
        if !self.log_out(state, id) {
            self.close(state, id);
        }
    }

    /// Ends everything running for `id` at once, no logout.
    fn close(&self, state: &mut State, id: &str) {
        state.live.remove(id);
        self.upserted(state, id);
    }

    /// Logs `id` out as the client does, if it's in the game (see [`game::behaviours::logout`]).
    fn log_out(self: &Arc<Self>, state: &mut State, id: &str) -> bool {
        if state.status_of(id) != Status::Online {
            return false;
        }
        let live = state.live_mut(id);
        live.status = Status::LoggingOut;
        live.running = false;
        self.spawn_bot(live, id);
        self.upserted(state, id);
        true
    }

    /// Holds `id` offline for `why`, until `until` or released:
    /// logged out if in the game, closed if connecting.
    fn hold(self: &Arc<Self>, state: &mut State, id: &str, why: HoldWhy, until: Option<Instant>) {
        tracing::info!(account = %id, "holding offline: {}", why.say());
        let resume = state.live.get(id).is_some_and(|l| l.running);
        let back = matches!(why, HoldWhy::Relog | HoldWhy::Hangar { .. });
        state.holds.insert(
            id.to_owned(),
            Hold {
                why,
                until,
                resume,
                back,
            },
        );
        if !self.log_out(state, id)
            && state.status_of(id) == Status::Connecting
            && state.live.remove(id).is_some()
        {
            self.upserted(state, id);
        }
        if let Some(until) = until {
            self.release_at(id, until);
        }
        self.save_holds(state);
    }

    /// Writes every account's session stats (the app is stopping); a failure is logged.
    pub fn save_stats(&self) {
        self.write_stats(&self.state.lock().unwrap());
    }

    fn write_stats(&self, state: &State) {
        self.data.write_or_warn(STATS_FILE, &state.stats_file());
    }

    /// Writes the timed holds that let the account back on their own; a failure is logged.
    fn save_holds(&self, state: &State) {
        let (now, wall) = (Instant::now(), unix_ms());
        let accounts = (state.holds.iter())
            .filter_map(|(id, hold)| {
                let why = match hold.why {
                    HoldWhy::AntiPush => SavedWhy::AntiPush,
                    HoldWhy::Honor => SavedWhy::Honor,
                    _ => return None,
                };
                let left = hold
                    .until
                    .filter(|_| !hold.back)?
                    .saturating_duration_since(now);
                let saved = SavedHold {
                    why,
                    until_ms: wall + i64::try_from(left.as_millis()).unwrap_or(i64::MAX / 2),
                    resume: hold.resume,
                };
                Some((id.clone(), saved))
            })
            .collect();
        self.data.write_or_warn(HOLDS_FILE, &HoldsFile { accounts });
    }

    /// Logged out to log back in (the stuck detector's relog, or released meanwhile), however
    /// the logout ended: back in after a 5 s pause.
    fn relog_soon(self: &Arc<Self>, state: &mut State, id: &str) {
        let hangar = state.holds.get(id).and_then(|h| match h.why {
            HoldWhy::Hangar {
                target,
                ref switching,
                ..
            } => Some((target, switching.is_some())),
            _ => None,
        });
        if let Some((target, begun)) = hangar {
            if !begun {
                self.switch_logged_out(state, id, target);
            }
            return;
        }
        if let Some(hold) = state.holds.get_mut(id)
            && hold.back
            && hold.until.is_none()
        {
            let until = Instant::now() + RELOG_PAUSE;
            hold.until = Some(until);
            self.release_at(id, until);
        }
    }

    /// Ends `id`'s hold at `until`, unless it was changed or ended meanwhile.
    fn release_at(self: &Arc<Self>, id: &str, until: Instant) {
        // Weak, so a waiting timer doesn't keep a closed fleet (and its data) around.
        let fleet = Arc::downgrade(self);
        let id = id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep_until(until.into()).await;
            if let Some(fleet) = fleet.upgrade() {
                let mut state = fleet.state.lock().unwrap();
                if state.holds.get(&id).is_some_and(|h| h.until == Some(until)) {
                    fleet.release(&mut state, &id);
                }
            }
        });
    }

    /// What a behaviour asked: a recovery, a pause (as pressing Stop), or a logout held for its
    /// minutes (Anti Push).
    fn asked(self: &Arc<Self>, id: &str, connection: u64, ask: game::bot::FleetAsk) {
        let ask = match ask {
            // It locks for itself.
            game::bot::FleetAsk::Recover(how) => return self.recover(id, connection, how),
            // Whichever connection says so.
            game::bot::FleetAsk::CommandDone(at) => {
                let mut state = self.state.lock().unwrap();
                if state.commands.get(id).is_some_and(|c| c.at == at) {
                    state.commands.remove(id);
                    self.upserted(&state, id);
                }
                return;
            }
            ask => ask,
        };
        let mut guard = self.state.lock().unwrap();
        let state = &mut *guard;
        if !state.is_current(id, connection) {
            return;
        }
        match ask {
            game::bot::FleetAsk::Recover(_) | game::bot::FleetAsk::CommandDone(_) => {
                unreachable!("answered above")
            }
            game::bot::FleetAsk::Pause(why) => {
                tracing::warn!(account = %id, "pausing the bot: {why}");
                let live = state.live_mut(id);
                live.stop_bot();
                live.problem = Some(format!("Paused: {why}"));
                self.upserted(state, id);
            }
            game::bot::FleetAsk::Profile(name) => {
                if !state.profiles.contains_key(&name) {
                    tracing::warn!(account = %id, "no profile '{name}' to switch to");
                    return;
                }
                if state.live.get(id).and_then(|l| l.profile_override.as_ref()) == Some(&name) {
                    return;
                }
                tracing::info!(account = %id, "switching to profile {name}");
                state.live_mut(id).profile_override = Some(name);
                self.upserted(state, id);
            }
            game::bot::FleetAsk::Module(instead) => {
                tracing::info!(
                    account = %id,
                    "running {} instead of {} while {} is out",
                    instead.module.name(),
                    instead.gave_up.name(),
                    instead.gate
                );
                state.live_mut(id).module_override = Some(instead);
                self.upserted(state, id);
            }
            game::bot::FleetAsk::Gate(mark) => {
                let wall = unix_ms();
                let gates = state.gates.entry(id.to_owned()).or_default();
                if gates.apply(&mark, wall) {
                    self.save_gates(state);
                    self.upserted(state, id);
                }
            }
            game::bot::FleetAsk::ProfileBack => {
                if state.live_mut(id).profile_override.take().is_some() {
                    tracing::info!(account = %id, "back off the event's profile: Auto Rotation decides");
                    self.upserted(state, id);
                }
            }
            game::bot::FleetAsk::Rotate(target) => {
                state.live_mut(id).rotation = target;
            }
            game::bot::FleetAsk::RotationStatus(view) => {
                state.live_mut(id).rotation_status = view;
                self.upserted(state, id);
            }
            game::bot::FleetAsk::HangarActivated(hangar) => {
                if let Some((_, session)) = state.live_mut(id).session.as_mut() {
                    for h in &mut session.hangars {
                        h.active = h.id == hangar;
                    }
                }
                tracing::info!(account = %id, "now on hangar {hangar}, switched docked");
                state.switch_failed.remove(id);
                self.upserted(state, id);
            }
            game::bot::FleetAsk::Hangar(target) | game::bot::FleetAsk::HangarHere(target) => {
                let here = matches!(ask, game::bot::FleetAsk::HangarHere(_));
                if (state.switch_failed.get(id)).is_some_and(|f| Instant::now() < f.until) {
                    return;
                }
                if let Err(e) = self.hangar_switch(state, id, target, here) {
                    tracing::warn!(account = %id, "no hangar switch: {}", e.message);
                }
            }
            game::bot::FleetAsk::LogOut { why, minutes } => {
                if state.holds.contains_key(id) {
                    return;
                }
                tracing::warn!(account = %id, "logging out for {minutes} min: {why}");
                let until = (minutes > 0)
                    .then(|| Instant::now() + Duration::from_secs(u64::from(minutes) * 60));
                self.hold(state, id, HoldWhy::AntiPush, until);
            }
        }
    }

    /// A voucher code redeemed on the website (the Vouchers page's Redeem), its outcome
    /// kept in the account's game for the Vouchers window, which, when it went, asks for the
    /// list again.
    fn redeem_voucher(self: &Arc<Self>, id: &str, dosid: Dosid, code: String) {
        use game::windows::{Redeem, RedeemStatus};
        let fleet = Arc::downgrade(self);
        let id = id.to_owned();
        tokio::spawn(async move {
            let answer =
                tokio::time::timeout(WEB_CALL_TIMEOUT, login::redeem_voucher(&dosid, &code)).await;
            let (status, message) = match answer {
                Ok(Ok(answer)) => answer,
                Ok(Err(e)) => (RedeemStatus::Unknown, e.to_string()),
                Err(_) => {
                    let secs = WEB_CALL_TIMEOUT.as_secs();
                    (RedeemStatus::Unknown, format!("no answer in {secs} s"))
                }
            };
            tracing::info!(account = %id, "voucher {code}: {status:?} {message}");
            let Some(fleet) = fleet.upgrade() else {
                return;
            };
            let state = fleet.state.lock().unwrap();
            let Some(events) = (state.live.get(&id))
                .and_then(|l| l.connection.as_ref())
                .map(|c| &c.events)
            else {
                return;
            };
            let at = events.now();
            events.world().seen.redeems.insert(
                0,
                Redeem {
                    code,
                    status,
                    message,
                    at,
                },
            );
            if status == RedeemStatus::Success {
                events.send_all([orbiter_protocol::Message::EvoucherHistoryListRequest(
                    orbiter_protocol::EvoucherHistoryListRequest {},
                )]);
            }
            events.touch();
        });
    }

    /// The stuck detector's recovery: a relog logs out
    /// as ever and back in 5 s after; a reconnect, or a relog where logging out is refused (a
    /// galaxy gate), drops the connection and joins again.
    fn recover(self: &Arc<Self>, id: &str, connection: u64, how: Recovery) {
        let mut state = self.state.lock().unwrap();
        if !state.is_current(id, connection) || state.status_of(id) != Status::Online {
            return;
        }
        let gate = (state.live.get(id))
            .and_then(|l| l.connection.as_ref())
            .and_then(|c| c.events.world().map_id)
            .is_some_and(|map| game::atlas::GG_MAPS.contains(&map));
        if how == Recovery::Relog && !gate && !state.holds.contains_key(id) {
            tracing::warn!(account = %id, "stuck: logging out and back in");
            self.hold(&mut state, id, HoldWhy::Relog, None);
            return;
        }
        tracing::warn!(account = %id, "stuck: joining again");
        state.live_mut(id).drop_connection();
        self.reconnect(
            &mut state,
            id,
            "The ship got stuck: joining again".into(),
            false,
        );
    }

    /// Ends `id`'s hold: offline, it connects again, the bot running if it did; still logging
    /// out, once that ends.
    fn release(self: &Arc<Self>, state: &mut State, id: &str) {
        if state.status_of(id) == Status::LoggingOut
            && let Some(hold) = state.holds.get_mut(id)
        {
            (hold.back, hold.until) = (true, None);
            self.save_holds(state);
            return;
        }
        let Some(hold) = state.holds.remove(id) else {
            return;
        };
        self.save_holds(state);
        tracing::info!(account = %id, "no longer held offline");
        if state.status_of(id) == Status::Offline {
            self.connect(state, id, hold.resume);
        }
    }

    /// The active hangar as the game moved it (a ship activated docked, by hand too): the
    /// session's, so a logout switch to the hangar left isn't taken for done.
    fn watch_hangar(&self, state: &mut State, id: &str) {
        let Some(hangar) = (state.live.get(id))
            .and_then(|l| l.connection.as_ref())
            .and_then(|c| c.events.world().hangar)
        else {
            return;
        };
        let Some((_, session)) = state.live_mut(id).session.as_mut() else {
            return;
        };
        if session.active_hangar() == Some(hangar)
            || !session.hangars.iter().any(|h| h.id == hangar)
        {
            return;
        }
        for h in &mut session.hangars {
            h.active = h.id == hangar;
        }
        tracing::info!(account = %id, "now on hangar {hangar}, switched docked");
        state.switch_failed.remove(id);
    }

    /// Misc › Disconnect if honor lost: the honor fell below zero (a first non-zero value the
    /// baseline, a 0 after another value a glitch).
    fn watch_honor(self: &Arc<Self>, state: &mut State, id: &str) {
        let Some(honor) = (state.live.get(id))
            .and_then(|l| l.connection.as_ref())
            .and_then(|c| c.events.world().hero.as_ref().map(|h| h.honor))
        else {
            return;
        };
        let live = state.live_mut(id);
        let before = live.honor;
        if honor == 0 && before.is_some_and(|b| b != 0) {
            return;
        }
        if honor != 0 || before.is_some() {
            live.honor = Some(honor);
        }
        let lost = before.is_some_and(|b| honor < b) && honor < 0;
        let Some(misc) = state.own_profile(id).map(|p| &p.misc) else {
            return;
        };
        let (off, minutes) = (misc.disconnect_if_honor_lost, misc.stay_disconnected_min);
        if lost && off && !state.holds.contains_key(id) {
            let minutes = u64::from(minutes);
            let until = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes * 60));
            self.hold(state, id, HoldWhy::Honor, until);
        }
    }

    /// The scheduler's tick: each scheduled account whose hour's brush
    /// changed gets it applied. A run hour runs the bot (connecting if the schedule logged it out,
    /// or it's offline); an off hour or a gap pauses it, or logs it out and holds it there with
    /// "When off: fly to safety and log out". Another hold (honor, Disconnect account) wins.
    fn follow_schedules(self: &Arc<Self>, state: &mut State) {
        self.follow_schedules_at(state, schedule::this_hour());
    }

    /// As [`Self::follow_schedules`], at `hour` of the week.
    fn follow_schedules_at(self: &Arc<Self>, state: &mut State, hour: usize) {
        // Accounts whose profile stopped using a schedule are let go: back online if the
        // schedule logged them out.
        let left: Vec<String> = (state.scheduled.keys())
            .filter(|id| !state.find(id).is_ok_and(|a| state.uses_schedule(a)))
            .cloned()
            .collect();
        for id in left {
            state.scheduled.remove(&id);
            if state
                .holds
                .get(&id)
                .is_some_and(|h| matches!(h.why, HoldWhy::Schedule))
            {
                self.release(state, &id);
            }
            self.upserted(state, &id);
        }
        let ids: Vec<String> = (state.accounts.iter())
            .filter(|a| state.uses_schedule(a))
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            let Ok(account) = state.find(&id) else {
                continue;
            };
            let Some(profile) = state.profiles.get(&account.profile) else {
                continue;
            };
            let off_logs_out = profile.scheduler.logout_when_off;
            let Some(schedule) =
                (profile.scheduler.schedule.as_ref()).and_then(|name| state.schedules.get(name))
            else {
                continue;
            };
            let brush = schedule::brush_at(schedule, hour).cloned();
            let same = (state.scheduled.get(&id))
                .is_some_and(|applied| schedule::same_slot(applied.as_ref(), brush.as_ref()));
            let held = (state.holds.get(&id)).is_some_and(|h| !matches!(h.why, HoldWhy::Schedule));
            if same || held {
                continue;
            }
            let label = brush
                .as_ref()
                .map_or_else(|| "a gap".to_owned(), |b| schedule::name(b, profile.module));
            // Not inside a galaxy gate, nor while the module holds the switch (a gate run
            // mid-way, Palladium's sell ship): looked at again at the next tick ("Slot
            // deferred").
            let why = state.live.get(&id).and_then(|live| {
                let world = live.connection.as_ref()?.events.world();
                switch_held(&world, live.running)
            });
            if let Some(why) = why {
                let live = state.live_mut(&id);
                let said = (live.deferred.as_ref())
                    .is_some_and(|d| schedule::same_slot(d.as_ref(), brush.as_ref()));
                if !said {
                    live.deferred = Some(brush.clone());
                    tracing::info!(account = %id, "scheduler: {label} deferred: {why}");
                }
                continue;
            }
            state.live_mut(&id).deferred = None;
            tracing::info!(account = %id, "scheduler: applying {label}");
            let run = brush.as_ref().is_some_and(|b| b.run);
            state.scheduled.insert(id.clone(), brush);
            // The hour's profile and module, not one an event or a gate switched to.
            state.live_mut(&id).reset_overrides();
            if run {
                if let Some(hold) = state.holds.get_mut(&id) {
                    hold.resume = true;
                    self.release(state, &id);
                } else {
                    match state.status_of(&id) {
                        Status::Offline => self.connect(state, &id, true),
                        Status::Connecting => state.live_mut(&id).running = true,
                        Status::Online => self.start_bot(state.live_mut(&id), &id),
                        Status::LoggingOut => {}
                    }
                }
            } else if off_logs_out {
                self.hold(state, &id, HoldWhy::Schedule, None);
            } else if matches!(state.status_of(&id), Status::Online | Status::Connecting) {
                state.live_mut(&id).stop_bot();
            }
            self.upserted(state, &id);
        }
    }

    /// Writes the accounts' gate availability to disk; a failure is logged, not fatal.
    fn save_gates(&self, state: &State) {
        let file = GatesFile {
            accounts: state.gates.clone(),
        };
        let _ = self.write(GATES_FILE, "gates", &file);
    }

    /// Gates learned from a jump: kept for every account, and saved.
    fn learn_gates(&self, gates: Vec<game::atlas::Gate>) {
        let mut state = self.state.lock().unwrap();
        let mut atlas = (*state.atlas).clone();
        let mut news = false;
        for gate in gates {
            news |= atlas.learn(gate);
        }
        if !news {
            return;
        }
        // Not fatal: the gate is learned again on the next jump through it.
        self.data.write_or_warn(ATLAS_FILE, &atlas.learned());
        state.atlas = Arc::new(atlas);
    }

    /// The quest texts fetched again (the game's English ones), unless unchanged; false if
    /// that failed.
    async fn fetch_quest_text(&self) -> bool {
        let cached = (self.state.lock().unwrap().quest_text.validators).clone();
        let fetched = match login::quest_text("en", &cached).await {
            Ok(Some(fetched)) => fetched,
            Ok(None) => return true,
            Err(e) => {
                tracing::warn!("quest texts: {e}");
                return false;
            }
        };
        let text = &fetched.data;
        if text.is_empty() {
            tracing::warn!("quest texts: no titles or ores in the answer, keeping the cached copy");
            return false;
        }
        tracing::info!(
            "quest texts: {} titles, {} ores",
            text.titles.len(),
            text.ores.len()
        );
        game::modules::quest::set_ores(&text.ores);
        game::modules::quest::set_titles(&text.titles);
        let mut state = self.state.lock().unwrap();
        state.quest_text = fetched;
        self.data.write_or_warn(QUEST_TEXT_FILE, &state.quest_text);
        let names = &state.quest_text.data.titles;
        let quests: Vec<QuestView> = (state.quests.values())
            .map(|q| QuestView {
                name: names.get(&q.id).cloned().unwrap_or_default(),
                ..q.clone()
            })
            .collect();
        state.quests = quests.iter().map(|q| (q.id, q.clone())).collect();
        let _ = self.emit(FleetEvent::Quests { quests });
        true
    }

    /// Quests shown to an account kept (its own progress and status left out), saved and
    /// passed to the UI when one is new or what it asks for comes to be known.
    fn learn_quests(&self, state: &mut State, seen: &[QuestView]) {
        let mut news = false;
        for q in seen {
            // Only one new, or one whose details came: what's per account (progress, how
            // far it's done) would make it change on every update.
            let known = state.quests.get(&q.id);
            if known.is_some_and(|k| !k.conditions.is_empty() || q.conditions.is_empty()) {
                continue;
            }
            let mut q = q.clone();
            (q.status, q.selected) = (String::new(), false);
            for c in &mut q.conditions {
                (c.progress, c.done) = (0, false);
            }
            state.quests.insert(q.id, q);
            news = true;
        }
        if !news {
            return;
        }
        // Not fatal: the quests are shown again at the next quest giver.
        self.data.write_or_warn(QUESTS_FILE, &state.quests);
        let _ = self.emit(FleetEvent::Quests {
            quests: state.quests.values().cloned().collect(),
        });
    }

    /// The game connection ended: Offline, with the problem unless it was the logout asked for.
    fn game_ended(self: &Arc<Self>, id: &str, connection: u64, problem: Problem) {
        let mut state = self.state.lock().unwrap();
        if !state.is_current(id, connection) {
            return;
        }
        let live = state.live_mut(id);
        if live.status == Status::Offline {
            return;
        }
        // A jump to another game server: join that map's server with the ship's faction, as the
        // client's `ConnectToMap`; a running bot goes on there.
        if let Problem::ServerChange(map) = problem
            && live.status == Status::Online
        {
            tracing::info!(account = %id, map, "jumped to another game server; joining it");
            let faction = (live.connection.as_ref())
                .and_then(|c| c.events.world().hero.as_ref().map(|h| h.faction))
                .unwrap_or(0);
            live.status = Status::Connecting;
            live.drop_connection();
            live.game = None;
            live.faction = faction;
            // A failed join is a lost connection: tried again, not left offline.
            live.lost_since.get_or_insert_with(Instant::now);
            let task = self.sign_in_task(&state, id, Some(map), Duration::ZERO);
            state.live_mut(id).task = task;
            self.upserted(&state, id);
            return;
        }
        // Lost, not left: joined again; but a kick while the bot doesn't run stays offline.
        let again = match problem {
            Problem::LoggedOut | Problem::Version { .. } => false,
            Problem::Kicked => live.running,
            _ => true,
        };
        // A restart announced: joining again takes it slowly for a while.
        if let Some(seconds) = (live.connection.as_ref()).and_then(|c| c.events.world().restart_in)
        {
            live.restart_hold = Some(Instant::now() + Duration::from_secs(seconds) + RESTART_HOLD);
        }
        // Held offline: no joining again.
        let again = again && !state.holds.contains_key(id);
        let live = state.live_mut(id);
        if again && matches!(live.status, Status::Online | Status::Connecting) {
            tracing::warn!(account = %id, "game connection ended: {problem}; joining again");
            // The game turning the login down counts as a refusal, unless it shuts down.
            let refused = matches!(problem, Problem::Login(status)
                if status != orbiter_protocol::LoginResponseStatus::ShuttingDown);
            self.reconnect(&mut state, id, problem.to_string(), refused);
            return;
        }
        let logged_out = matches!(problem, Problem::LoggedOut);
        if logged_out {
            tracing::info!(account = %id, "logged out");
        } else {
            tracing::warn!(account = %id, "game connection ended: {problem}");
        }
        let held = state.holds.get(id).map(|h| h.why.say().to_owned());
        let live = state.live_mut(id);
        // A paused bot idles until the game kicks it: the pause still says why.
        let paused = (live.problem.as_deref())
            .filter(|p| p.starts_with("Paused: ") && matches!(problem, Problem::Kicked))
            .map(|p| format!("{p}, then kicked for doing nothing"));
        live.status = Status::Offline;
        live.close_connection();
        live.game = None;
        live.problem = held
            .or(paused)
            .or_else(|| (!logged_out).then(|| problem.to_string()));
        // Offline, the bot stops.
        live.stop_bot();
        self.relog_soon(&mut state, id);
        self.upserted(&state, id);
    }

    /// Joins the game again after the connection was lost (`problem`): sooner or later by how
    /// often that failed already, and only now and then
    /// once it's been down a while (maintenance, say); after [`MAX_RECONNECT_REFUSALS`] logins
    /// `refused` in a row the account goes offline with the problem. A running bot stays running.
    fn reconnect(self: &Arc<Self>, state: &mut State, id: &str, problem: String, refused: bool) {
        let live = state.live_mut(id);
        let since = *live.lost_since.get_or_insert_with(Instant::now);
        live.refusals = if refused { live.refusals + 1 } else { 0 };
        if live.refusals >= MAX_RECONNECT_REFUSALS {
            tracing::warn!(account = %id, "the login was refused {MAX_RECONNECT_REFUSALS} times");
            live.status = Status::Offline;
            live.close_connection();
            live.game = None;
            live.task = None;
            live.lost_since = None;
            (live.reconnects, live.refusals) = (0, 0);
            live.problem = Some(problem);
            live.stop_bot();
            self.upserted(state, id);
            return;
        }
        let tries = live.reconnects;
        live.reconnects += 1;
        let (delay, jitter) = if since.elapsed() >= RECONNECT_SLOW_AFTER {
            (RECONNECT_SLOW_DELAY, RECONNECT_SLOW_JITTER_MS)
        } else {
            let delay = RECONNECT_DELAY * 2u32.pow(tries.min(4));
            (delay.min(RECONNECT_MAX_DELAY), RECONNECT_JITTER_MS)
        };
        let restarting = live
            .restart_hold
            .is_some_and(|until| Instant::now() < until);
        let delay = if restarting {
            let wait = RESTART_SCHEDULE[(tries as usize).min(RESTART_SCHEDULE.len() - 1)];
            delay.max(Duration::from_secs(wait))
        } else {
            delay
        };
        let random = u64::from_le_bytes(random_bytes()) % (2 * jitter);
        let delay =
            (delay + Duration::from_millis(random)).saturating_sub(Duration::from_millis(jitter));
        tracing::info!(account = %id, "joining again in {} ms", delay.as_millis());
        live.status = Status::Connecting;
        live.drop_connection();
        live.game = None;
        live.problem = Some(problem);
        let task = self.sign_in_task(state, id, None, delay);
        state.live_mut(id).task = task;
        self.upserted(state, id);
    }

    /// The server didn't answer the logout in time (see [`game::behaviours::logout`]): the connection is
    /// closed instead.
    fn logout_overdue(self: &Arc<Self>, id: &str, connection: u64) {
        let mut state = self.state.lock().unwrap();
        if !state.is_current(id, connection) || state.status_of(id) != Status::LoggingOut {
            return;
        }
        let destroyed = (state.live.get(id))
            .and_then(|l| l.connection.as_ref())
            .is_some_and(|c| c.events.world().death.is_some());
        if destroyed {
            tracing::info!(account = %id, "logging out destroyed: closing the connection");
        } else {
            tracing::warn!(account = %id, "the logout took too long; closing the connection");
        }
        state.live.remove(id);
        self.relog_soon(&mut state, id);
        self.upserted(&state, id);
    }

    /// Writes one of the fleet's files; a failure is logged and told the UI.
    fn write(&self, name: &str, what: &str, body: &impl Serialize) -> Result<(), ApiError> {
        (self.data.write_json(name, body)).map_err(|e| {
            tracing::error!("saving {name}: {e}");
            ApiError::new(format!("Could not save the {what}: {e}"))
        })
    }

    /// Account `id` changed by `edit`, then saved as [`Self::save`].
    fn edit_account(
        &self,
        state: &mut State,
        id: &str,
        edit: impl FnOnce(&mut Account),
    ) -> Result<(), ApiError> {
        let mut accounts = state.accounts.clone();
        edit(
            (accounts.iter_mut())
                .find(|a| a.id == id)
                .ok_or_else(no_such)?,
        );
        self.save(state, accounts)
    }

    /// Writes `accounts` to disk, then makes them current, so a failed write changes nothing.
    fn save(&self, state: &mut State, accounts: Vec<Account>) -> Result<(), ApiError> {
        let file = AccountsFile { accounts };
        self.write(FILE, "accounts", &file)?;
        state.accounts = file.accounts;
        Ok(())
    }

    /// A box type met in the game: every profile's box table gets a row for it, so it can be
    /// chosen. Not collected until it is; a row with no wait takes the bundled table's.
    fn saw_box_type(&self, kind: &str) {
        let mut state = self.state.lock().unwrap();
        if kind.is_empty()
            || state.profiles.values().all(|p| {
                (p.collect.boxes.get(kind))
                    .is_some_and(|row| collect::unseeded_wait(kind, row.wait_ms).is_none())
            })
        {
            return;
        }
        let mut profiles = state.profiles.clone();
        for profile in profiles.values_mut() {
            let row = profile.collect.boxes.entry(kind.to_owned()).or_default();
            if let Some(wait) = collect::unseeded_wait(kind, row.wait_ms) {
                row.wait_ms = wait;
            }
        }
        // Not fatal: the row comes again with the next box of the kind.
        let _ = self.save_profiles(&mut state, profiles);
    }

    /// An NPC seen: a row for it in every profile's NPC table (numbered variants share one,
    /// see [`game::modules::npc_key`]). On `map`, it's noted on the row, for the table's map
    /// filter; a row still at the generic radius takes the bundled table's.
    fn saw_npc(&self, name: &str, map: Option<u32>) {
        let key = game::modules::npc_key(name);
        let mut state = self.state.lock().unwrap();
        let known = |p: &Profile| {
            (p.npc_killer.npcs.get(&key)).is_some_and(|row| {
                map.is_none_or(|m| row.maps.contains(&m))
                    && npc_killer::unseeded_radius(&key, row.radius).is_none()
            })
        };
        if key.is_empty() || state.profiles.values().all(known) {
            return;
        }
        let mut profiles = state.profiles.clone();
        for profile in profiles.values_mut() {
            let row = profile.npc_killer.npcs.entry(key.clone()).or_default();
            if let Some(radius) = npc_killer::unseeded_radius(&key, row.radius) {
                row.radius = radius;
            }
            if let Some(map) = map
                && let Err(at) = row.maps.binary_search(&map)
            {
                row.maps.insert(at, map);
            }
        }
        // Not fatal: the row comes again with the next one.
        let _ = self.save_profiles(&mut state, profiles);
    }

    /// Username Updater: for each profile it's on in, when due, a step with the session of an
    /// account in the game on that profile, its website call made outside
    /// the lock.
    async fn look_up_names(&self) {
        let names: Vec<String> = self
            .state
            .lock()
            .unwrap()
            .profiles
            .keys()
            .cloned()
            .collect();
        for name in names {
            let Some((account, dosid, ask)) = self.username_step(&name) else {
                continue;
            };
            let said = match ask {
                Ask::Name(id) => {
                    let got =
                        tokio::time::timeout(WEB_CALL_TIMEOUT, usernames::user_name(&dosid, id))
                            .await
                            .unwrap_or_else(|_| Err("timed out".into()));
                    self.username_answer(&name, |u, p| u.named(p, id, got))
                }
                Ask::Id(queued) => {
                    let got =
                        tokio::time::timeout(WEB_CALL_TIMEOUT, usernames::user_id(&dosid, &queued))
                            .await
                            .unwrap_or_else(|_| Err("timed out".into()));
                    self.username_answer(&name, |_, p| usernames::identified(p, &queued, got))
                }
            };
            if let Some(said) = said {
                tracing::info!(account = %account, profile = %name, "username updater: {said}");
            }
        }
    }

    /// A kept player's name now: from the fleet's accounts or the ships they see, else the
    /// website, asked with the session of an account in the game (the profile's first). The
    /// name stays as it was when none knows it.
    pub async fn refresh_player_name(&self, profile: &str, player: u32) -> Result<Reply, ApiError> {
        let (known, dosid) = {
            let state = self.state.lock().unwrap();
            if !state.profile(profile)?.players.contains_key(&player) {
                return Err(ApiError::new("The player isn't kept any more"));
            }
            let dosid = (state.accounts.iter())
                .filter(|a| state.status_of(&a.id) == Status::Online)
                .filter_map(|a| Some((a.profile != profile, saved_dosid(a)?)))
                .min_by_key(|(other, _)| *other)
                .map(|(_, dosid)| dosid);
            (state.known_names().remove(&player), dosid)
        };
        let name = match known {
            Some(name) => name,
            None => {
                let dosid = dosid
                    .ok_or_else(|| ApiError::new("No account in the game to ask the website"))?;
                (tokio::time::timeout(WEB_CALL_TIMEOUT, usernames::user_name(&dosid, player)).await)
                    .unwrap_or_else(|_| Err("timed out".into()))
                    .map_err(|why| ApiError::new(format!("The website didn't say: {why}")))?
            }
        };
        let mut state = self.state.lock().unwrap();
        let mut profiles = state.profiles.clone();
        let kept = (profiles.get_mut(profile)).and_then(|p| p.players.get_mut(&player));
        if let Some(kept) = kept {
            kept.username.clone_from(&name);
        }
        self.save_profiles(&mut state, profiles)?;
        Ok(Reply::RefreshPlayerName { name })
    }

    /// Username Updater's step for profile `name`, if it's on, an account on it is in the game
    /// with a session, and it's due: the account's id, its session and what to ask the website.
    fn username_step(&self, name: &str) -> Option<(String, Dosid, Ask)> {
        let mut guard = self.state.lock().unwrap();
        let state = &mut *guard;
        let profile = state.profiles.get(name)?;
        if !profile.tasks.username_updater.enabled {
            return None;
        }
        let (account, dosid) = (state.accounts.iter())
            .filter(|a| a.profile == name && state.status_of(&a.id) == Status::Online)
            .find_map(|a| Some((a.id.clone(), saved_dosid(a)?)))?;
        // The fleet's accounts and the players any of them sees need no call.
        let in_view = state.known_names();
        let updater = state.usernames.entry(name.to_owned()).or_default();
        if !updater.due(profile, Instant::now()) {
            return None;
        }
        let mut changed = profile.clone();
        let (ask, said) = updater.step(&mut changed, &in_view);
        if let Some(said) = said {
            tracing::info!(account = %account, profile = %name, "username updater: {said}");
        }
        if state.profiles.get(name) != Some(&changed) {
            let mut profiles = state.profiles.clone();
            profiles.insert(name.to_owned(), changed);
            // Not fatal: the name is looked up again on the next pass.
            let _ = self.save_profiles(state, profiles);
        }
        Some((account, dosid, ask?))
    }

    /// The website's answer for profile `name`, given to its updater and written to the
    /// profile; what to log. Nothing if the profile went meanwhile.
    fn username_answer(
        &self,
        name: &str,
        answer: impl FnOnce(&mut usernames::Updater, &mut Profile) -> String,
    ) -> Option<String> {
        let mut guard = self.state.lock().unwrap();
        let state = &mut *guard;
        let mut profile = state.profiles.get(name)?.clone();
        let said = answer(
            state.usernames.entry(name.to_owned()).or_default(),
            &mut profile,
        );
        if state.profiles.get(name) != Some(&profile) {
            let mut profiles = state.profiles.clone();
            profiles.insert(name.to_owned(), profile);
            let _ = self.save_profiles(state, profiles);
        }
        Some(said)
    }

    /// Account `id`, no longer saved, forgotten at runtime too.
    fn removed(&self, state: &mut State, id: String) {
        state.live.remove(&id);
        if state.stats.remove(&id).is_some() {
            self.write_stats(state);
        }
        state.hub.remove(&id);
        state.windows.remove(&id);
        self.viewers.lock().unwrap().remove(&id);
        if state.gates.remove(&id).is_some() {
            self.save_gates(state);
        }
        self.remove_files(&id);
        let ids = state.accounts.iter().map(|a| a.id.clone()).collect();
        let _ = self.events.send(Event::Order(ids));
    }

    /// Now, on the hub's clock.
    fn stamp(&self) -> game::hub::Stamp {
        game::hub::Stamp(self.epoch.elapsed().as_millis() as u64)
    }

    fn upserted(&self, state: &State, id: &str) {
        if let Ok(account) = state.find(id) {
            // No receivers just means no UI is connected.
            let _ = (self.events).send(Event::Account(Arc::new(state.update(account))));
        }
    }
}

impl State {
    /// The account's notes to the hub in (see [`game::hub::Hub::exchange`]), the hub as it sees
    /// it out: its session's game server (none without one), its hero and map from its world,
    /// and running while its bot runs in the game.
    fn exchange(
        &mut self,
        id: &str,
        notes: game::hub::Notes,
        now: game::hub::Stamp,
    ) -> game::hub::View {
        let live = self.live.get(id);
        let session = live.and_then(|l| l.session.as_ref());
        let user_id = session.and_then(|(_, s)| s.user_id.parse().ok());
        // The world only to copy its hero's name and map: not held over the exchange.
        let (name, map) = (live.and_then(|l| l.connection.as_ref())).map_or_else(
            || (String::new(), None),
            |c| {
                let world = c.events.world();
                let name = world
                    .hero
                    .as_ref()
                    .map_or_else(String::new, |h| h.name.clone());
                (name, world.map_id)
            },
        );
        let who = game::hub::Who {
            account: id,
            server: session
                .map(|(server, _)| server.as_str())
                .filter(|_| user_id.is_some()),
            user_id: user_id.unwrap_or(0),
            name: &name,
            map,
            running: live.is_some_and(|l| l.running && l.status == Status::Online),
        };
        self.hub.exchange(&who, notes, now)
    }

    /// The profile `account` flies on now, and its name: Auto Rotation's, an event's, the
    /// scheduled hour's or its own, running the module a gate's fallback puts instead.
    fn flown(&self, account: &Account) -> (String, Profile) {
        let live = self.live.get(&account.id);
        resolve(
            live.and_then(|l| l.rotation.as_ref()),
            live.and_then(|l| l.profile_override.as_ref()),
            live.and_then(|l| l.module_override.map(|i| i.module)),
            self.hour(account),
            &account.profile,
            &self.profiles,
        )
    }

    /// The module `account` flies now, as [`Self::flown`] without its profile.
    fn flown_module(&self, account: &Account) -> ModuleKind {
        let live = self.live.get(&account.id);
        let rotation = live.and_then(|l| l.rotation.as_ref());
        let hour = self.hour(account);
        let event = live.and_then(|l| l.profile_override.as_ref());
        let (name, rotated) = resolve_name(rotation, event, hour, &account.profile, &self.profiles);
        let own = self
            .profiles
            .get(&name)
            .map_or_else(ModuleKind::default, |p| p.module);
        let instead = live.and_then(|l| l.module_override.map(|i| i.module));
        resolve_module(own, rotated, rotation, instead, hour)
    }

    /// Account `id`'s own profile, whatever it flies now.
    fn own_profile(&self, id: &str) -> Option<&Profile> {
        (self.find(id).ok()).and_then(|a| self.profiles.get(&a.profile))
    }

    /// The scheduled hour `account` runs, which may run another profile, module or map.
    fn hour(&self, account: &Account) -> Option<&Brush> {
        (self.scheduled.get(&account.id))
            .filter(|_| self.uses_schedule(account))
            .and_then(|b| b.as_ref())
            .filter(|b| b.run)
    }

    /// A gate's fallback module for `id` is let go once its gate opens or another module is
    /// configured (the hour's, the profile's, Auto Rotation's).
    fn lapse_instead(&mut self, id: &str, wall: i64) {
        let Some(live) = self.live.get(id) else {
            return;
        };
        let Some(instead) = live.module_override else {
            return;
        };
        let Ok(account) = self.find(id) else {
            return;
        };
        let (_, configured) = resolve(
            live.rotation.as_ref(),
            live.profile_override.as_ref(),
            None,
            self.hour(account),
            &account.profile,
            &self.profiles,
        );
        let gates = self.gates.get(id).cloned().unwrap_or_default();
        if !instead.live(configured.module, &gates, wall) {
            tracing::info!(
                account = %id,
                "{} no longer instead of {}: back to {}",
                instead.module.name(),
                instead.gave_up.name(),
                configured.module.name()
            );
            self.live_mut(id).module_override = None;
        }
    }

    /// `account`'s profile follows a schedule (one that exists).
    fn uses_schedule(&self, account: &Account) -> bool {
        (self.profiles.get(&account.profile)).is_some_and(|p| {
            p.scheduler.enabled
                && (p.scheduler.schedule.as_ref()).is_some_and(|s| self.schedules.contains_key(s))
        })
    }

    fn named_schedules(&self) -> Vec<NamedSchedule> {
        named(&self.schedules, |name, schedule| NamedSchedule {
            name,
            schedule,
        })
    }

    /// What the scheduler is doing for `account`, while it's on.
    fn scheduler_status(&self, account: &Account) -> Option<String> {
        let profile = (self.profiles.get(&account.profile)).filter(|p| p.scheduler.enabled)?;
        let Some(name) = &profile.scheduler.schedule else {
            return Some("no schedule selected".into());
        };
        let Some(schedule) = self.schedules.get(name) else {
            return Some(format!("schedule '{name}' unavailable"));
        };
        let live = self.live.get(&account.id);
        let now = schedule::Now {
            logged_out: (self.holds.get(&account.id))
                .is_some_and(|h| matches!(h.why, HoldWhy::Schedule)),
            running: live.is_some_and(|l| l.running),
            online: live.is_some_and(|l| l.status == Status::Online),
        };
        Some(schedule::status(
            self.scheduled.get(&account.id),
            schedule,
            schedule::this_hour(),
            profile.module,
            &now,
        ))
    }

    fn named_rotation_plans(&self) -> Vec<NamedRotationPlan> {
        named(&self.rotation_plans, |name, plan| NamedRotationPlan {
            name,
            plan,
        })
    }

    fn named_profiles(&self) -> Vec<NamedProfile> {
        let revision = |name: &str| self.profile_revisions.get(name).copied().unwrap_or(0);
        named(&self.profiles, |name, profile| NamedProfile {
            revision: revision(&name),
            name,
            profile,
        })
    }

    fn profile(&self, name: &str) -> Result<&Profile, ApiError> {
        self.profiles.get(name).ok_or_else(|| no_profile(name))
    }

    /// Account `id`'s game connection, while it's in the game.
    fn connection(&self, id: &str) -> Result<&Connection, ApiError> {
        (self.live.get(id))
            .and_then(|l| l.connection.as_ref())
            .ok_or_else(|| ApiError::new(NOT_IN_GAME))
    }

    /// A hold that lets the account back in (a relog, a hangar switch) dropped: disconnected
    /// by hand, it stays out.
    fn drop_back_hold(&mut self, id: &str) {
        if self.holds.get(id).is_some_and(|h| h.back) {
            self.holds.remove(id);
        }
    }

    /// Not while the account logs out: a hand action would break the logout off.
    fn not_logging_out(&self, id: &str) -> Result<(), ApiError> {
        if self.status_of(id) == Status::LoggingOut {
            return Err(ApiError::new("The account is logging out"));
        }
        Ok(())
    }

    /// The names known without the website, by user id: the players the accounts see, and the
    /// accounts' own heroes.
    fn known_names(&self) -> BTreeMap<u32, String> {
        let games = || self.live.values().filter_map(|l| l.game.as_ref());
        let seen = (games().flat_map(|g| g.ships.values()))
            .filter(|s| s.kind != ShipKind::Npc && !s.name.is_empty())
            .filter_map(|s| Some((u32::try_from(s.id).ok()?, s.name.clone())));
        let heroes = (self.accounts.iter()).filter_map(|a| {
            let name = self.live.get(&a.id)?.game.as_ref()?.hero_name.clone();
            let id = u32::try_from(self.user_id(&a.id)?).ok()?;
            (!name.is_empty()).then_some((id, name))
        });
        seen.chain(heroes).collect()
    }

    fn find(&self, id: &str) -> Result<&Account, ApiError> {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(no_such)
    }

    fn status_of(&self, id: &str) -> Status {
        self.live.get(id).map_or(Status::Offline, |l| l.status)
    }

    /// Whether `connection` is still the account's game connection.
    fn is_current(&self, id: &str, connection: u64) -> bool {
        self.live
            .get(id)
            .and_then(|l| l.connection.as_ref())
            .is_some_and(|c| c.number == connection)
    }

    fn live_mut(&mut self, id: &str) -> &mut Live {
        if !self.live.contains_key(id) {
            let fresh = self.fresh_live(id);
            self.live.insert(id.to_owned(), fresh);
        }
        self.live.get_mut(id).expect("inserted above")
    }

    /// Every account's session stats, as saved.
    fn stats_file(&self) -> StatsFile {
        let accounts = (self.stats.iter())
            .map(|(id, stats)| (id.clone(), stats.lock().unwrap().clone()))
            .collect();
        StatsFile { accounts }
    }

    /// A new live state for `id`, going on with its session stats.
    fn fresh_live(&mut self, id: &str) -> Live {
        let stats = self.stats.entry(id.to_owned()).or_default();
        Live {
            stats: Arc::clone(stats),
            ..Live::default()
        }
    }

    /// The NPCs the other accounts online on `id`'s server and map see, and those accounts, for
    /// its view.
    fn fleet(&self, id: &str, game: &GameView) -> (BTreeMap<i32, FleetNpc>, Vec<FleetShip>) {
        let server = |id: &str| (self.live.get(id)?.session.as_ref()).map(|(s, _)| s.as_str());
        let Some(mine) = server(id) else {
            return Default::default();
        };
        let others = (self.accounts.iter())
            .filter(|a| a.id != id && self.status_of(&a.id) == Status::Online)
            .filter(|a| server(&a.id) == Some(mine))
            .filter_map(|a| Some((a.name.as_str(), self.live.get(&a.id)?.game.as_ref()?)));
        let others: Vec<_> = others.collect();
        (
            fleet_npcs(game, others.iter().copied()),
            fleet_ships(game, others.iter().map(|(_, g)| *g)),
        )
    }

    fn update(&self, account: &Account) -> AccountUpdate {
        let live = self.live.get(&account.id);
        let game = live.and_then(|l| l.game.clone()).map(|mut game| {
            (game.fleet_npcs, game.fleet_ships) = self.fleet(&account.id, &game);
            game
        });
        let details = (live.filter(|l| l.game.is_some())).and_then(|l| l.details.clone());
        let stats = (self.stats.get(&account.id)).map(|s| s.lock().unwrap().view());
        let view = AccountView {
            id: account.id.clone(),
            name: account.name.clone(),
            server: account.server,
            login: match &account.login {
                Login::Password { username, .. } => LoginView::Password {
                    username: username.clone(),
                },
                Login::Sid { .. } => LoginView::Sid {},
            },
            options: account.options,
            proxy: (account.proxy.as_ref()).map(|p| p.view(!account.proxy_off)),
            profile: account.profile.clone(),
            status: match live.map_or(Status::Offline, |l| l.status) {
                Status::Offline => AccountStatus::Offline,
                Status::Connecting => AccountStatus::Connecting,
                Status::Online if live.is_some_and(|l| l.running) => AccountStatus::Running,
                Status::Online => AccountStatus::Online,
                Status::LoggingOut => AccountStatus::LoggingOut,
            },
            problem: live.and_then(|l| l.problem.clone()),
            session: live
                .and_then(|l| l.session.as_ref())
                .map(|(server, s)| SessionView {
                    server: server.clone(),
                    user_id: s.user_id.clone(),
                    map_id: s.map_id,
                    hangars: (s.hangars.iter())
                        .map(|h| HangarView {
                            id: i32::try_from(h.id).unwrap_or(0),
                            slot: h.slot,
                            ship: h.ship.clone(),
                            name: h.name.clone(),
                            active: h.active,
                        })
                        .collect(),
                })
                .map(Box::new),
            game: game.as_ref().map(GameSummary::from),
            running: live.is_some_and(|l| l.running),
            scheduler: self.scheduler_status(account),
            rotation: Box::new(account.rotation.clone()),
            rotation_status: live.and_then(|l| l.rotation_status.clone()).map(Box::new),
            command: self.commands.get(&account.id).copied(),
            gates: Box::new(self.gates.get(&account.id).cloned().unwrap_or_default()),
            stats: stats.as_ref().map(StatsSummary::from),
            watching: self.windows.contains_key(&account.id),
            group: account.group.clone(),
            module: self.flown_module(account),
            pact: account.pact.clone(),
        };
        AccountUpdate {
            view,
            game,
            details,
            stats,
        }
    }
}

/// Whether everyone on `map` shares it: not a gate, where every player has their own copy.
fn shared_map(map: u32) -> bool {
    let name = game::world::map_name(map);
    let mut name = name.bytes();
    name.next().is_some_and(|c| c.is_ascii_digit()) && name.next() == Some(b'-')
}

/// The `others` on `mine`'s map that it doesn't see itself, on shared maps only.
fn fleet_ships<'a>(mine: &GameView, others: impl Iterator<Item = &'a GameView>) -> Vec<FleetShip> {
    if !shared_map(mine.map_id) {
        return Vec::new();
    }
    let seen = |name: &str| mine.ships.values().any(|s| s.name == name);
    (others.filter(|g| g.map_id == mine.map_id && !seen(&g.hero_name)))
        .map(|g| FleetShip {
            name: g.hero_name.clone(),
            x: g.x,
            y: g.y,
            target: g.target.clone(),
            arrives_in: g.arrives_in,
        })
        .collect()
}

/// The NPCs the `others` (by account name) see on `mine`'s map that it doesn't, each once: on
/// shared maps only, as every player has their own copy of a gate.
fn fleet_npcs<'a>(
    mine: &GameView,
    others: impl Iterator<Item = (&'a str, &'a GameView)>,
) -> BTreeMap<i32, FleetNpc> {
    if !shared_map(mine.map_id) {
        return BTreeMap::new();
    }
    let mut npcs = BTreeMap::new();
    for (by, other) in others.filter(|(_, g)| g.map_id == mine.map_id) {
        for ship in other.ships.values() {
            if ship.kind == ShipKind::Npc
                && !mine.ships.contains_key(&ship.id)
                && !npcs.contains_key(&ship.id)
            {
                let npc = FleetNpc {
                    id: ship.id,
                    name: ship.name.clone(),
                    x: ship.x,
                    y: ship.y,
                    target: ship.target.clone(),
                    arrives_in: ship.arrives_in,
                    by: by.to_owned(),
                };
                npcs.insert(ship.id, npc);
            }
        }
    }
    npcs
}

/// Validates `input`. A missing password or sid keeps the `saved` one, if the type didn't
/// change. A new login drops the saved session.
fn account_from(
    id: String,
    input: AccountInput,
    saved: Option<&Account>,
    profiles: &BTreeMap<String, Profile>,
    groups: &[AccountGroup],
) -> Result<Account, ApiError> {
    if !profiles.contains_key(&input.profile) {
        return Err(no_profile(&input.profile));
    }
    let name = input.name.trim();
    if name.is_empty() {
        return Err(ApiError::new("Enter a name"));
    }
    let saved_login = saved.map(|a| &a.login);
    let login = match (input.login, saved_login) {
        (LoginInput::Password { username, .. }, _) if username.trim().is_empty() => {
            return Err(ApiError::new("Enter the username"));
        }
        (
            LoginInput::Password {
                username,
                password: Some(password),
            },
            _,
        ) => Login::Password { username, password },
        (
            LoginInput::Password {
                username,
                password: None,
            },
            Some(Login::Password { password, .. }),
        ) => Login::Password {
            username,
            password: password.clone(),
        },
        (LoginInput::Sid { sid: Some(sid) }, _) => Login::Sid { sid },
        (LoginInput::Sid { sid: None }, Some(Login::Sid { sid })) => {
            Login::Sid { sid: sid.clone() }
        }
        (LoginInput::Password { .. }, _) => return Err(ApiError::new("Enter the password")),
        (LoginInput::Sid { .. }, _) => return Err(ApiError::new("Enter the session id")),
    };
    if matches!(login, Login::Sid { .. }) && input.server.is_none() {
        return Err(ApiError::new(
            "A session id belongs to one server: choose it",
        ));
    }
    // Only a password login saves a session.
    let same_login = saved_login == Some(&login);
    let proxy_off = input.proxy.as_ref().is_some_and(|p| !p.enabled);
    let proxy = match input.proxy {
        Some(p) => {
            Some(proxy_from(p, saved.and_then(|a| a.proxy.as_ref())).map_err(ApiError::new)?)
        }
        None => None,
    };
    if let Some(group) = &input.group
        && !groups.iter().any(|g| &g.id == group)
    {
        return Err(ApiError::new("That group is gone"));
    }
    Ok(Account {
        id,
        name: name.to_owned(),
        server: input.server,
        login,
        options: input.options,
        proxy,
        proxy_off,
        group: input.group,
        profile: input.profile,
        rotation: saved.map(|a| a.rotation.clone()).unwrap_or_default(),
        session: saved.filter(|_| same_login).and_then(|a| a.session.clone()),
        pact: saved.and_then(|a| a.pact.clone()),
    })
}

/// A proxy as typed in; without a password, the `saved` one's (if it has the same username).
fn proxy_from(input: ProxyInput, saved: Option<&Proxy>) -> Result<Proxy, String> {
    let password = match input.password {
        Some(password) => password,
        None => (saved)
            .filter(|s| s.username == input.username.trim())
            .map(|s| s.password.clone())
            .unwrap_or_default(),
    };
    Proxy::new(
        input.kind,
        &input.host,
        input.port,
        &input.username,
        &password,
    )
}

fn default_profile() -> String {
    DEFAULT_PROFILE.to_owned()
}

/// Why the schedule's next hour waits: the ship in a galaxy gate, or the running bot's module
/// holding the switch.
fn switch_held(world: &game::world::World, running: bool) -> Option<String> {
    if world.in_galaxy_gate() {
        return Some("inside gate".to_owned());
    }
    world.holds_switch.clone().filter(|_| running)
}

/// The profile a bot runs on, and its name: Auto Rotation's target first, then the profile the
/// Event Config Changer switched to, then the scheduled hour's, then the account's own. A
/// rotation's profile runs its own module and map (or the target's module); otherwise the
/// hour's module and map go over the profile's; a gate's fallback module (`instead`) over
/// those, and the rotation's module over that.
fn resolve(
    rotation: Option<&game::behaviours::rotation::Target>,
    event: Option<&String>,
    instead: Option<ModuleKind>,
    hour: Option<&Brush>,
    own: &str,
    profiles: &BTreeMap<String, Profile>,
) -> (String, Profile) {
    let (name, rotated) = resolve_name(rotation, event, hour, own, profiles);
    let mut profile = profiles.get(&name).cloned().unwrap_or_default();
    profile.module = resolve_module(profile.module, rotated, rotation, instead, hour);
    if !rotated && let Some(hour) = hour {
        profile.working_map = hour.working_map.or(profile.working_map);
    }
    (name, profile)
}

/// [`resolve`]'s profile name, and whether it's Auto Rotation's.
fn resolve_name(
    rotation: Option<&game::behaviours::rotation::Target>,
    event: Option<&String>,
    hour: Option<&Brush>,
    own: &str,
    profiles: &BTreeMap<String, Profile>,
) -> (String, bool) {
    let known = |p: &String| profiles.contains_key(p);
    let rotated = rotation.and_then(|t| t.profile.clone()).filter(known);
    let is_rotated = rotated.is_some();
    let name = rotated
        .or_else(|| event.cloned().filter(known))
        .or_else(|| hour.and_then(|b| b.profile.clone()).filter(known))
        .unwrap_or_else(|| own.to_owned());
    (name, is_rotated)
}

/// [`resolve`]'s module over the profile's `own`.
fn resolve_module(
    own: ModuleKind,
    rotated: bool,
    rotation: Option<&game::behaviours::rotation::Target>,
    instead: Option<ModuleKind>,
    hour: Option<&Brush>,
) -> ModuleKind {
    let hour = hour.filter(|_| !rotated).and_then(|h| h.module);
    (rotation.and_then(|t| t.module))
        .or(instead)
        .or(hour)
        .unwrap_or(own)
}

/// `name` trimmed, if it's one: not empty, at most `max` characters; `what` says whose.
fn valid_name(name: &str, what: &str, max: usize) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > max {
        return Err(ApiError::new(format!(
            "{what} needs a name of at most {max} characters"
        )));
    }
    Ok(name.to_owned())
}

/// A library by name as the UI lists it, each entry `make` from its name and value.
fn named<T: Clone, N>(map: &BTreeMap<String, T>, make: impl Fn(String, T) -> N) -> Vec<N> {
    (map.iter())
        .map(|(name, value)| make(name.clone(), value.clone()))
        .collect()
}

/// A name another of its kind has.
fn taken(what: &str, name: &str) -> ApiError {
    ApiError::new(format!("A {what} named '{name}' already exists"))
}

fn no_profile(name: &str) -> ApiError {
    ApiError::new(format!("No profile '{name}'"))
}

fn no_such() -> ApiError {
    ApiError::new("No such account")
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;

    use orbiter_protocol::frame::{FrameDecoder, FrameEncoder};
    use orbiter_protocol::{
        LoginResponse, LoginResponseStatus, Message, PROTOCOL_HASH, VersionCommand,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::loadouts::loadout_name;
    use super::schedules::plan_name;
    use super::sign_in::{SignInArgs, SignedIn};
    use super::*;
    use crate::api::{BulkAction, GateSource, MapAction, ProxyKind};
    use crate::login::LoginError;
    use crate::store::TestDir;

    /// A game server on a free port that always lets the account in, for one test connection.
    async fn game_server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut decoder = FrameDecoder::default();
            let mut encoder = FrameEncoder::following();
            let mut zero = [1];
            if socket.read_exact(&mut zero).await.is_err() {
                return;
            }
            loop {
                let message = loop {
                    if let Some(message) = decoder.next_message().ok().flatten() {
                        break message;
                    }
                    if socket.read_buf(decoder.buf_mut()).await.unwrap_or(0) == 0 {
                        return;
                    }
                };
                let replies: Vec<Message> = match message {
                    Message::VersionRequest(_) => vec![Message::VersionCommand(VersionCommand {
                        version: PROTOCOL_HASH.into(),
                        equal: true,
                    })],
                    Message::LoginRequest(_) => vec![
                        Message::LoginResponse(LoginResponse {
                            status: LoginResponseStatus::Success,
                        }),
                        Message::ShipInitializationCommand(Default::default()),
                    ],
                    // The logout button: done at once, in the legacy protocol, as the server says.
                    Message::UIButtonTriggerRequest(r) if r.itemId == "logout" => {
                        vec![Message::LegacyModule(orbiter_protocol::LegacyModule {
                            message: "0|l".into(),
                        })]
                    }
                    _ => Vec::new(),
                };
                for reply in replies {
                    let frame = encoder.frame(&reply);
                    if socket.write_all(&frame).await.is_err() {
                        return;
                    }
                }
            }
        });
        port
    }

    /// Signs in without a network: password "wrong" is rejected, "offline" can't reach the
    /// website, anything else works; a saved
    /// session "old" has expired.
    fn fake(args: SignInArgs) -> Pin<Box<dyn Future<Output = SignedIn> + Send>> {
        let SignInArgs {
            login, saved, map, ..
        } = args;
        Box::pin(async move {
            let session = GameSession {
                instance_id: 0,
                mini_client: true,
                user_id: "42".into(),
                session_id: "s".into(),
                map_id: map.unwrap_or(1),
                map_server: format!("127.0.0.1:{}", game_server().await),
                hangars: Vec::new(),
            };
            // Map 13's server can't be reached.
            if map == Some(13) {
                return Err(LoginError::Network("connection refused".into()));
            }
            if let Some(dosid) = saved.filter(|d| d.dosid != "old") {
                return Ok((dosid, session));
            }
            match login {
                Login::Password { password, .. } if password == "offline" => {
                    Err(LoginError::Network("dns error".into()))
                }
                Login::Password { password, .. } if password == "wrong" => {
                    Err(LoginError::Rejected {
                        code: Some("1".into()),
                    })
                }
                Login::Password { .. } => Ok((
                    Dosid {
                        server: "de2".into(),
                        dosid: "fresh".into(),
                        unity: true,
                        proxy: None,
                    },
                    session,
                )),
                Login::Sid { .. } => Err(LoginError::Expired),
            }
        })
    }

    async fn fleet_at(dir: &std::path::Path) -> Arc<Fleet> {
        // A connection task still holds the old fleet for a moment after it is aborted, and with
        // it the data directory's lock.
        until_some("the data directory to unlock", || {
            let data = DataDir::open(dir).ok()?;
            Fleet::open_with(data, fake, None, false).ok().map(Arc::new)
        })
        .await
    }

    /// `ready`'s answer once it has one, asked every 5 ms for up to 10 s; panics waiting for
    /// `what` after that.
    async fn until_some<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
        for _ in 0..2000 {
            if let Some(answer) = ready() {
                return answer;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("waited 10 s for {what}");
    }

    /// Waits as [`until_some`] for `done`.
    async fn until(what: &str, mut done: impl FnMut() -> bool) {
        until_some(what, || done().then_some(())).await;
    }

    fn password(password: Option<&str>, options: AccountOptions) -> AccountInput {
        AccountInput {
            name: "Main".into(),
            server: None,
            login: LoginInput::Password {
                username: "pilot".into(),
                password: password.map(Into::into),
            },
            options,
            proxy: None,
            profile: DEFAULT_PROFILE.into(),
            group: None,
        }
    }

    fn create(fleet: &Arc<Fleet>, account: AccountInput) -> String {
        match fleet.call(Call::CreateAccount { account }).unwrap() {
            Reply::CreateAccount { id } => id,
            _ => unreachable!(),
        }
    }

    fn view(fleet: &Fleet, id: &str) -> AccountView {
        full(fleet, id).view
    }

    /// The account as a UI watching it sees it.
    fn full(fleet: &Fleet, id: &str) -> AccountUpdate {
        let state = fleet.state.lock().unwrap();
        state.update(state.find(id).unwrap())
    }

    /// The account once it's done connecting or logging out.
    async fn settled(fleet: &Fleet, id: &str) -> AccountView {
        // A logout waits for 3 s of quiet first.
        until_some("the account to settle", || {
            let account = view(fleet, id);
            let busy = matches!(
                account.status,
                AccountStatus::Connecting | AccountStatus::LoggingOut
            );
            (!busy).then_some(account)
        })
        .await
    }

    fn with_proxy(name: &str, user: &str, pass: &str, proxy_pass: &str) -> AccountInput {
        let mut account = password(Some(pass), AccountOptions::default());
        account.name = name.into();
        account.login = LoginInput::Password {
            username: user.into(),
            password: Some(pass.into()),
        };
        account.proxy = Some(ProxyInput {
            kind: ProxyKind::Socks5,
            host: "10.0.0.1".into(),
            port: 1080,
            username: "pu".into(),
            password: Some(proxy_pass.into()),
            enabled: true,
        });
        account
    }

    fn saved(fleet: &Fleet, name: &str) -> Account {
        let state = fleet.state.lock().unwrap();
        (state.accounts.iter().find(|a| a.name == name).cloned()).unwrap()
    }

    #[tokio::test]
    async fn a_backup_restores_its_accounts_on_another_fleet() {
        let (from_dir, to_dir) = (TestDir::new(), TestDir::new());
        let from = fleet_at(&from_dir).await;
        let main = create(&from, with_proxy("Main", "pilot", "pw1", "ppw"));
        let alt = create(&from, with_proxy("Alt", "alt", "pw2", "ppw2"));
        let mut sid = password(None, AccountOptions::default());
        sid.name = "Sid".into();
        sid.server = Some(Server::Int1);
        sid.login = LoginInput::Sid {
            sid: Some("abc".into()),
        };
        let sid = create(&from, sid);
        let ids = vec![main.clone(), alt, sid];
        let short = from.export_accounts(&ids, "short".into(), true).await;
        assert_eq!(short.err().unwrap().message, "Use at least 10 characters");
        let Reply::ExportAccounts { file } =
            (from.export_accounts(&ids, "long enough".into(), false))
                .await
                .unwrap()
        else {
            unreachable!()
        };
        // Sealed: no secret readable in the file.
        assert!(!file.contains("pw1") && !file.contains("pilot"));

        let to = fleet_at(&to_dir).await;
        let wrong = to.read_backup(file.clone(), "not the one".into()).await;
        assert_eq!(wrong.err().unwrap().message, "Wrong password.");
        let Reply::ReadBackup { accounts } = to
            .read_backup(file.clone(), "long enough".into())
            .await
            .unwrap()
        else {
            unreachable!()
        };
        // Password logins only, and no proxy asked for.
        let listed: Vec<_> = accounts
            .iter()
            .map(|a| (a.name.as_str(), a.has_proxy))
            .collect();
        assert_eq!(listed, [("Main", false), ("Alt", false)]);

        let names = vec!["Main".to_owned(), "Alt".to_owned()];
        let reply = (to.import_accounts(file, "long enough".into(), &names, false, true)).await;
        assert!(matches!(
            reply.unwrap(),
            Reply::ImportAccounts {
                accounts: 2,
                proxies: 0
            }
        ));
        let restored = saved(&to, "Main");
        assert!(matches!(
            restored.login,
            Login::Password { ref username, ref password } if username == "pilot" && password == "pw1"
        ));
        assert!(restored.proxy.is_none() && restored.session.is_none());
        assert_ne!(restored.id, main);
    }

    /// Names needn't be unique: two accounts of one name restore as two, not one over the other.
    #[tokio::test]
    async fn accounts_of_the_same_name_restore_as_each() {
        let (from_dir, to_dir) = (TestDir::new(), TestDir::new());
        let from = fleet_at(&from_dir).await;
        let ids = vec![
            create(&from, with_proxy("Main", "one", "pw1", "p")),
            create(&from, with_proxy("Main", "two", "pw2", "p")),
        ];
        let Reply::ExportAccounts { file } =
            (from.export_accounts(&ids, "long enough".into(), false))
                .await
                .unwrap()
        else {
            unreachable!()
        };
        let names = vec!["Main".to_owned()];
        for fleet in [&from, &fleet_at(&to_dir).await] {
            let reply =
                fleet.import_accounts(file.clone(), "long enough".into(), &names, false, false);
            assert!(matches!(
                reply.await.unwrap(),
                Reply::ImportAccounts { accounts: 2, .. }
            ));
            let state = fleet.state.lock().unwrap();
            let mut users: Vec<_> = (state.accounts.iter())
                .map(|a| match &a.login {
                    Login::Password { username, .. } => username.as_str(),
                    Login::Sid { .. } => "",
                })
                .collect();
            users.sort_unstable();
            assert_eq!(users, ["one", "two"]);
        }
    }

    #[tokio::test]
    async fn restoring_adds_or_replaces_and_proxies_only_when_asked() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let main = create(&fleet, with_proxy("Main", "pilot", "old", "local"));
        let other = create(&fleet, with_proxy("Other", "other", "pw", "x"));
        {
            let mut state = fleet.state.lock().unwrap();
            let account = state.accounts.iter_mut().find(|a| a.id == main).unwrap();
            account.session = Some(SavedSession {
                server: "int1".into(),
                dosid: "d".into(),
            });
        }
        let Reply::ExportAccounts { file } =
            (fleet.export_accounts(std::slice::from_ref(&main), "long enough".into(), true))
                .await
                .unwrap()
        else {
            unreachable!()
        };
        // The file's Main has proxy password "local"; change the one here.
        let mut changed = with_proxy("Main", "pilot", "old", "changed");
        changed.proxy.as_mut().unwrap().host = "10.9.9.9".into();
        fleet
            .call(Call::UpdateAccount {
                id: main.clone(),
                account: changed,
            })
            .unwrap();
        let names = vec!["Main".to_owned()];

        // Add, without proxies: Main overwritten in place, its proxy and session kept.
        let add = fleet.import_accounts(file.clone(), "long enough".into(), &names, false, false);
        assert!(matches!(
            add.await.unwrap(),
            Reply::ImportAccounts {
                accounts: 1,
                proxies: 0
            }
        ));
        let kept = saved(&fleet, "Main");
        assert_eq!(kept.id, main);
        assert_eq!(kept.proxy.as_ref().unwrap().host, "10.9.9.9");
        assert!(kept.session.is_some());
        assert!(fleet.state.lock().unwrap().find(&other).is_ok());

        // Replace, with proxies: the file's proxy, and Other gone.
        let replace = fleet.import_accounts(file, "long enough".into(), &names, true, true);
        assert!(matches!(
            replace.await.unwrap(),
            Reply::ImportAccounts {
                accounts: 1,
                proxies: 1
            }
        ));
        let proxy = saved(&fleet, "Main").proxy.unwrap();
        assert_eq!(
            (proxy.host.as_str(), proxy.password.as_str()),
            ("10.0.0.1", "local")
        );
        let state = fleet.state.lock().unwrap();
        assert_eq!(state.accounts.len(), 1);
        assert!(state.find(&other).is_err());
        drop(state);
        drop(fleet);
    }

    #[tokio::test]
    async fn the_proxy_keeps_its_password_and_never_shows_it() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let input = |user: &str, pass: Option<&str>| {
            let mut account = password(Some("pw"), AccountOptions::default());
            account.proxy = Some(ProxyInput {
                kind: ProxyKind::Socks5,
                host: " 10.0.0.1 ".into(),
                port: 1080,
                username: user.into(),
                password: pass.map(Into::into),
                enabled: true,
            });
            account
        };
        let id = create(&fleet, input("u", Some("secret")));
        let saved = |fleet: &Fleet| {
            let state = fleet.state.lock().unwrap();
            state.find(&id).unwrap().proxy.clone().unwrap()
        };
        assert_eq!(saved(&fleet).host, "10.0.0.1");
        let shown = serde_json::to_string(&view(&fleet, &id)).unwrap();
        assert!(shown.contains("\"hasPassword\":true") && !shown.contains("secret"));

        let update = |account| Call::UpdateAccount {
            id: id.clone(),
            account,
        };
        fleet.call(update(input("u", None))).unwrap();
        assert_eq!(saved(&fleet).password, "secret");
        // Another username doesn't get the old one's password.
        fleet.call(update(input("v", None))).unwrap();
        assert_eq!(saved(&fleet).password, "");
        let mut off = input("v", None);
        off.proxy = None;
        fleet.call(update(off)).unwrap();
        assert!(view(&fleet, &id).proxy.is_none());

        let mut bad = input("", Some("secret"));
        bad.proxy.as_mut().unwrap().username = String::new();
        let err = fleet.call(Call::CreateAccount { account: bad }).err();
        assert_eq!(
            err,
            Some(ApiError::new(
                "Enter the proxy's username with its password"
            ))
        );
        drop(fleet);
    }

    #[tokio::test]
    async fn side_logs_go_to_their_own_files_by_account_and_kind() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        fleet.log_side("Pilot One", "game", "Received 1,000 credits");
        fleet.log_side("Pilot One", "deaths", "killed");
        let read = |name| std::fs::read_to_string(dir.join("logs").join(name)).unwrap();
        assert!(read("Pilot_One.game.log").ends_with("UTC] Received 1,000 credits\n"));
        assert!(read("Pilot_One.deaths.log").ends_with("UTC] killed\n"));
    }

    #[tokio::test]
    async fn create_needs_a_password_and_update_keeps_it() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let account = password(None, AccountOptions::default());
        let err = fleet.call(Call::CreateAccount { account }).err();
        assert_eq!(err, Some(ApiError::new("Enter the password")));

        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let account = password(None, AccountOptions::default());
        fleet
            .call(Call::UpdateAccount {
                id: id.clone(),
                account,
            })
            .unwrap();
        let saved = fleet.state.lock().unwrap().find(&id).unwrap().login.clone();
        assert!(matches!(saved, Login::Password { password, .. } if password == "pw"));
    }

    #[tokio::test]
    async fn a_session_id_needs_a_server() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let mut account = AccountInput {
            name: "Alt".into(),
            server: None,
            login: LoginInput::Sid {
                sid: Some("abc".into()),
            },
            options: AccountOptions::default(),
            proxy: None,
            profile: DEFAULT_PROFILE.into(),
            group: None,
        };
        assert!(
            fleet
                .call(Call::CreateAccount {
                    account: account.clone()
                })
                .is_err()
        );
        account.server = Some(Server::De2);
        fleet.call(Call::CreateAccount { account }).unwrap();
    }

    /// The hub follows the fleet's own data: an account is ours on its session's game server
    /// from the sign-in on, its bot's notes go there, and its posts leave once its bot stops.
    #[tokio::test]
    async fn the_hub_follows_the_accounts_session_and_bot() {
        use game::behaviours::shared_danger::Killed;
        use game::hub::{Notes, Post, View, Who};
        #[derive(Clone, PartialEq)]
        struct Marker;
        impl Post for Marker {}
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        let (server, user_id) = {
            let state = fleet.state.lock().unwrap();
            let (server, session) = state.live[&id].session.clone().unwrap();
            (server, session.user_id.parse::<i32>().unwrap())
        };
        let exchange = |account: &str, user_id, notes| -> View {
            let mut state = fleet.state.lock().unwrap();
            let who = Who {
                account,
                server: Some(&server),
                user_id,
                name: account,
                map: None,
                running: true,
            };
            state.hub.exchange(&who, notes, fleet.stamp())
        };
        let probe = || exchange("probe", -1, Notes::default());
        // Ours there from the sign-in, its bot never run.
        assert!(probe().foe(Some(user_id), "anyone").is_none());
        // Stopped in the game, its bot's news still goes to its session's game server.
        let mut notes = Notes::default();
        let foe = probe().foe(None, "Pusher").unwrap();
        notes.tell(Killed { foe, died: 1 });
        assert!(fleet.bot_game(&id, notes).is_none());
        let told: Vec<_> = (probe().on_server().events::<Killed>())
            .map(|e| e.by.account.to_string())
            .collect();
        assert_eq!(told, [id.as_str()]);
        // Running, its posts stay while its bot runs, though an old bot's task ends.
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        let mut notes = Notes::default();
        notes.post(Marker);
        exchange(&id, user_id, notes);
        let marked = || probe().on_server().posts::<Marker>().count() == 1;
        assert!(marked());
        fleet.bot_ended(&id, Some(tokio::spawn(async {}).id()));
        assert!(marked());
        // Stopped: its bot's task ends, and its posts go with it.
        fleet.call(Call::StopAccount { id: id.clone() }).unwrap();
        until("the posts off the hub", || !marked()).await;
        drop(fleet);
    }

    #[tokio::test]
    async fn map_actions_in_the_game_and_a_stopped_bot_ticks_for_a_jump_or_a_flight() {
        use MapAction;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let act = |action| {
            fleet.call(Call::MapAction {
                id: id.clone(),
                action,
            })
        };
        let refused = |action| act(action).err().map(|e| e.message);
        assert_eq!(
            refused(MapAction::StopAttack).as_deref(),
            Some("The account isn't in the game")
        );

        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        until("the hero", || view(&fleet, &id).game.is_some()).await;
        assert!(act(MapAction::StopAttack).is_ok());
        assert_eq!(
            refused(MapAction::Repair).as_deref(),
            Some("No repair bot on the item bar")
        );
        // Not in the first 15 s ("Jump blocked").
        assert_eq!(
            refused(MapAction::Jump { portal: 1 }).as_deref(),
            Some("Jump blocked just after the login")
        );

        // Stopped, the bot plays only while a jump is asked for by hand, and not running.
        let events = {
            let state = fleet.state.lock().unwrap();
            Arc::clone(&state.live[&id].connection.as_ref().unwrap().events)
        };
        assert!(fleet.bot_game(&id, Default::default()).is_none());
        events.world().by_hand = Some(game::manual::ByHand::Jump(1));
        assert!(
            fleet
                .bot_game(&id, Default::default())
                .is_some_and(|g| !g.running)
        );
        // Its tick drops a jump through a gate that isn't there.
        {
            let state = fleet.state.lock().unwrap();
            let live = state.live.get(&id).unwrap();
            assert!(live.bot.is_none() && !live.running);
        }
        fleet.spawn_bot(fleet.state.lock().unwrap().live_mut(&id), &id);
        until("the flight by hand to end", || {
            events.world().by_hand.is_none()
        })
        .await;
        assert_eq!(events.world().by_hand, None);
        assert!(fleet.bot_game(&id, Default::default()).is_none());
        assert_eq!(view(&fleet, &id).status, AccountStatus::Online);
        // A click on the map drops a jump asked for and not yet made.
        events.world().by_hand = Some(game::manual::ByHand::Jump(1));
        let clicked = fleet.call(Call::MoveHero {
            id: id.clone(),
            x: 100,
            y: 100,
        });
        assert!(clicked.is_ok());
        assert_eq!(
            events.world().by_hand,
            Some(game::manual::ByHand::Move((100, 100)))
        );
        // The stopped bot ticks for the flight alone, and idles once the ship is there.
        assert!(
            fleet
                .bot_game(&id, Default::default())
                .is_some_and(|g| !g.running)
        );
        until("the flight by hand to end", || {
            events.world().by_hand.is_none()
        })
        .await;
        assert_eq!(events.world().by_hand, None);
        assert!(fleet.bot_game(&id, Default::default()).is_none());
        let at = full(&fleet, &id).game.map(|g| (g.x, g.y));
        assert_eq!(at, Some((100, 100)));
        drop(fleet);
    }

    #[tokio::test]
    async fn a_dropped_fleet_is_freed_while_an_account_is_in_the_game() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        let weak = Arc::downgrade(&fleet);
        drop(fleet);
        until("the fleet to be freed", || weak.upgrade().is_none()).await;
    }

    #[tokio::test]
    async fn connect_start_stop_disconnect() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let call = |call| fleet.call(call).unwrap();

        call(Call::ConnectAccount { id: id.clone() });
        let account = settled(&fleet, &id).await;
        assert_eq!(
            account.status,
            AccountStatus::Online,
            "{:?}",
            account.problem
        );
        assert_eq!(account.session.unwrap().server, "de2");
        // The ship from the join is the hero the UI shows.
        until("a hero after the join", || view(&fleet, &id).game.is_some()).await;

        call(Call::StartAccount { id: id.clone() });
        assert_eq!(view(&fleet, &id).status, AccountStatus::Running);
        // The bot flies off within a tick or two (the fake ship has no speed, so it's there at
        // once, which shows as a new position); flying by hand meanwhile goes.
        let flown = || full(&fleet, &id).game.is_some_and(|g| (g.x, g.y) != (0, 0));
        until("the bot to move the hero", flown).await;
        let by_hand = fleet.call(Call::MoveHero {
            id: id.clone(),
            x: 1,
            y: 2,
        });
        assert!(by_hand.is_ok());
        assert!(fleet.call(Call::DeleteAccount { id: id.clone() }).is_err());
        assert!(view(&fleet, &id).running);

        // A crash report from a task that isn't the account's bot (an old one) changes nothing;
        // one from its bot stops it, saying so.
        let other = tokio::spawn(async {}).id();
        fleet.bot_crashed(&id, other);
        assert_eq!(view(&fleet, &id).status, AccountStatus::Running);
        let bot = (fleet.state.lock().unwrap().live[&id].bot.as_ref()).and_then(|b| b.id());
        fleet.bot_crashed(&id, bot.unwrap());
        let account = view(&fleet, &id);
        assert_eq!(
            (account.status, account.running),
            (AccountStatus::Online, false)
        );
        assert!(account.problem.is_some());
        call(Call::StartAccount { id: id.clone() });
        assert_eq!(view(&fleet, &id).status, AccountStatus::Running);
        call(Call::StopAccount { id: id.clone() });
        assert_eq!(view(&fleet, &id).status, AccountStatus::Online);
        // Disconnecting logs out as the client does, then the account is offline, no problem.
        call(Call::DisconnectAccount { id: id.clone() });
        assert_eq!(view(&fleet, &id).status, AccountStatus::LoggingOut);
        assert!(
            fleet
                .call(Call::MoveHero {
                    id: id.clone(),
                    x: 1,
                    y: 2
                })
                .is_err()
        );
        let account = settled(&fleet, &id).await;
        assert_eq!(
            (account.status, account.problem),
            (AccountStatus::Offline, None)
        );
        // The session's stats stay after the logout and over the next connect (a hangar switch
        // logs out and in again), until reset.
        let runtime =
            |fleet: &Fleet| (fleet.state.lock().unwrap().stats[&id].lock().unwrap()).runtime;
        let ran = runtime(&fleet);
        assert!(ran > 0, "no runtime from the bot's ticks");
        call(Call::ConnectAccount { id: id.clone() });
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        assert!(runtime(&fleet) >= ran, "the stats went with the logout");
        call(Call::ResetStats { id: id.clone() });
        let reset = game::stats::Stats::default().view();
        assert_eq!(full(&fleet, &id).stats, Some(reset));

        // Asked again while logging out, it closes at once.
        call(Call::DisconnectAccount { id: id.clone() });
        call(Call::DisconnectAccount { id: id.clone() });
        assert_eq!(view(&fleet, &id).status, AccountStatus::Offline);

        // Start from offline connects first.
        call(Call::StartAccount { id: id.clone() });
        let account = settled(&fleet, &id).await;
        assert_eq!(
            account.status,
            AccountStatus::Running,
            "{:?}",
            account.problem
        );
        // The first connection ending late doesn't touch the second.
        fleet.game_ended(&id, 0, Problem::Closed);
        assert_eq!(view(&fleet, &id).status, AccountStatus::Running);
        call(Call::DisconnectAccount { id: id.clone() });
        settled(&fleet, &id).await;
        call(Call::DeleteAccount { id });
    }

    #[tokio::test]
    async fn profiles_are_shared_renamed_and_kept() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let call = |call| fleet.call(call);
        let names = |fleet: &Fleet| -> Vec<String> {
            fleet
                .state
                .lock()
                .unwrap()
                .profiles
                .keys()
                .cloned()
                .collect()
        };
        // There is a default one from the start, and every account begins with it.
        assert_eq!(names(&fleet), [DEFAULT_PROFILE]);
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        assert_eq!(view(&fleet, &id).profile, DEFAULT_PROFILE);

        // A copy keeps the settings; a name is trimmed and taken once.
        let mut wide = Profile::default();
        wide.roaming.sequential = true;
        call(Call::UpdateProfile {
            name: DEFAULT_PROFILE.into(),
            profile: Box::new(wide.clone()),
            revision: None,
        })
        .unwrap();
        call(Call::CreateProfile {
            name: " farm ".into(),
            from: Some(DEFAULT_PROFILE.into()),
        })
        .unwrap();
        assert!(
            call(Call::CreateProfile {
                name: "farm".into(),
                from: None
            })
            .is_err()
        );
        assert!(
            call(Call::CreateProfile {
                name: "  ".into(),
                from: None
            })
            .is_err()
        );
        assert_eq!(fleet.state.lock().unwrap().profiles["farm"], wide);

        // The account follows its profile's new name; a profile in use, or the last, stays.
        call(Call::RenameProfile {
            name: DEFAULT_PROFILE.into(),
            to: "main".into(),
        })
        .unwrap();
        assert_eq!(view(&fleet, &id).profile, "main");
        assert!(
            call(Call::DeleteProfile {
                name: "main".into()
            })
            .is_err()
        );
        call(Call::DeleteProfile {
            name: "farm".into(),
        })
        .unwrap();
        assert!(
            call(Call::DeleteProfile {
                name: "main".into()
            })
            .is_err()
        );
        // An account can't name a profile that isn't there, and is given one that is.
        assert!(
            call(Call::SetAccountProfile {
                id: id.clone(),
                profile: "nowhere".into()
            })
            .is_err()
        );
        call(Call::SetAccountProfile {
            id: id.clone(),
            profile: "main".into(),
        })
        .unwrap();
        let mut input = password(None, AccountOptions::default());
        input.profile = "nowhere".into();
        assert!(
            call(Call::UpdateAccount {
                id: id.clone(),
                account: input
            })
            .is_err()
        );

        // A box type met in the game gets a row in every profile, not collected.
        fleet.saw_box_type("PIRATE_BOOTY");
        let row = fleet.state.lock().unwrap().profiles["main"].collect.boxes["PIRATE_BOOTY"];
        assert!(!row.collect);
        // A save from a copy made before the row came doesn't drop it.
        call(Call::UpdateProfile {
            name: "main".into(),
            profile: Box::new(wide.clone()),
            revision: None,
        })
        .unwrap();
        let boxes = fleet.state.lock().unwrap().profiles["main"]
            .collect
            .boxes
            .clone();
        assert!(boxes.contains_key("PIRATE_BOOTY"));
        wide.collect.boxes.insert("PIRATE_BOOTY".into(), row);

        // All of it is still there after a restart.
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        assert_eq!(names(&fleet), ["main"]);
        assert_eq!(fleet.state.lock().unwrap().profiles["main"], wide);
        assert_eq!(view(&fleet, &id).profile, "main");
    }

    #[tokio::test]
    async fn a_seen_npc_takes_the_bundled_radius_and_a_seen_box_its_wait() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        // A row's radius is the bundled table's (the bundled NPC table), and the
        // numbered variant shares its row; a box type takes its wait the same way.
        fleet.saw_npc("-=[ Devolarium ]=- 7", Some(7));
        fleet.saw_box_type("PIRATE_BOOTY");
        let state = fleet.state.lock().unwrap();
        let profile = &state.profiles[DEFAULT_PROFILE];
        let row = &profile.npc_killer.npcs["-=[ Devolarium ]=- *"];
        assert_eq!((row.radius, row.maps.clone()), (536, vec![7]));
        assert_eq!(profile.collect.boxes["PIRATE_BOOTY"].wait_ms, 5500);
        drop(state);
        // A box type the table doesn't know keeps the default (none).
        fleet.saw_box_type("BONUS_BOX");
        let state = fleet.state.lock().unwrap();
        assert_eq!(
            state.profiles[DEFAULT_PROFILE].collect.boxes["BONUS_BOX"].wait_ms,
            0
        );
    }

    #[tokio::test]
    async fn a_lost_connection_joins_again_but_a_kick_only_while_running() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let number = |fleet: &Fleet| {
            (fleet.state.lock().unwrap().live[&id].connection.as_ref())
                .map(|c| c.number)
                .unwrap()
        };

        // Kicked while the bot runs: joined again in a while, the bot still running.
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        fleet.game_ended(&id, number(&fleet), Problem::Kicked);
        let account = view(&fleet, &id);
        assert_eq!(account.status, AccountStatus::Connecting);
        assert!(account.running && account.problem.is_some());
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();

        // Kicked while only connected: it stays offline, saying so.
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        fleet.game_ended(&id, number(&fleet), Problem::Kicked);
        let account = view(&fleet, &id);
        assert_eq!(account.status, AccountStatus::Offline);
        assert!(account.problem.is_some());

        // Paused, then kicked: offline, still saying why it paused.
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let connection = number(&fleet);
        fleet.asked(
            &id,
            connection,
            game::bot::FleetAsk::Pause("killed 5 times by Bob".into()),
        );
        fleet.game_ended(&id, connection, Problem::Kicked);
        let account = view(&fleet, &id);
        assert_eq!(account.status, AccountStatus::Offline);
        assert_eq!(
            account.problem.as_deref(),
            Some("Paused: killed 5 times by Bob, then kicked for doing nothing")
        );

        // Any other loss is joined again, running or not.
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Online);
        fleet.game_ended(&id, number(&fleet), Problem::Closed);
        assert_eq!(view(&fleet, &id).status, AccountStatus::Connecting);
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn disconnect_account_holds_it_offline_until_turned_off() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let mut profile = Profile::default();
        profile.misc.disconnect_account = true;
        let update = |profile: &Profile| {
            fleet.call(Call::UpdateProfile {
                name: DEFAULT_PROFILE.into(),
                profile: Box::new(profile.clone()),
                revision: None,
            })
        };
        update(&profile).unwrap();
        // It logs out and stays offline, saying why; connecting is refused meanwhile.
        let account = settled(&fleet, &id).await;
        assert_eq!(account.status, AccountStatus::Offline);
        assert!(account.problem.is_some());
        assert!(fleet.call(Call::ConnectAccount { id: id.clone() }).is_err());
        // Turned off: back, the bot running again.
        profile.misc.disconnect_account = false;
        update(&profile).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn the_scheduler_runs_off_hours_log_out_and_a_hand_start_lasts_the_hour() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let mut schedule = Schedule {
            brushes: vec![Brush {
                run: true,
                module: Some(ModuleKind::NpcKiller),
                ..Default::default()
            }],
            ..Schedule::default()
        };
        schedule.week[8] = Some(0);
        fleet
            .call(Call::SaveSchedule {
                name: "week".into(),
                schedule,
            })
            .unwrap();
        let mut profile = Profile::default();
        profile.scheduler.schedule = Some("week".into());
        profile.scheduler.enabled = true;
        let update = |profile: &Profile| {
            fleet
                .call(Call::UpdateProfile {
                    name: DEFAULT_PROFILE.into(),
                    profile: Box::new(profile.clone()),
                    revision: None,
                })
                .unwrap();
        };
        update(&profile);
        let at = |hour| {
            let mut state = fleet.state.lock().unwrap();
            fleet.follow_schedules_at(&mut state, hour);
        };
        // A run hour: connected and running, on its module.
        at(8);
        let account = settled(&fleet, &id).await;
        assert_eq!(account.status, AccountStatus::Running);
        // (The status reads the real clock: only its start is certain here.)
        assert!(account.scheduler.unwrap().starts_with("Running NPC Killer"));
        assert_eq!(
            fleet
                .bot_game(&id, Default::default())
                .map(|g| g.profile.module),
            Some(ModuleKind::NpcKiller)
        );
        // A gap while in a galaxy gate: deferred until the gate is left.
        let map = |m: u32| {
            let state = fleet.state.lock().unwrap();
            let connection = state.live[&id].connection.as_ref().unwrap();
            connection.events.world().map_id = Some(m);
        };
        map(game::atlas::GG_MAPS[0]);
        at(9);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        map(1);
        // A gap: logged out and held there.
        at(9);
        let account = settled(&fleet, &id).await;
        assert_eq!(account.status, AccountStatus::Offline);
        assert!(account.scheduler.unwrap().starts_with("Logged out"));
        // Started by hand meanwhile: it stays on for the hour.
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        at(9);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        // The profile off its schedule: nothing more from it.
        profile.scheduler.enabled = false;
        update(&profile);
        at(10);
        let account = settled(&fleet, &id).await;
        assert_eq!(
            (account.status, account.scheduler),
            (AccountStatus::Running, None)
        );
        // Back on it, logged out in a gap, then the schedule deleted: let go, running again.
        profile.scheduler.enabled = true;
        update(&profile);
        at(9);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Offline);
        fleet
            .call(Call::DeleteSchedule {
                name: "week".into(),
            })
            .unwrap();
        at(9);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[test]
    fn names_count_characters_not_bytes() {
        let cyrillic = "Ж".repeat(60);
        assert_eq!(plan_name(&cyrillic).unwrap(), cyrillic);
        assert_eq!(loadout_name(&cyrillic).unwrap(), cyrillic);
        assert!(plan_name(&"Ж".repeat(61)).is_err());
    }

    #[test]
    fn the_schedules_next_hour_waits_for_a_gate_or_the_modules_hold() {
        let mut world = game::world::World::default();
        assert_eq!(switch_held(&world, true), None);
        world.holds_switch = Some("Palladium is switching to the sell ship".into());
        assert_eq!(
            switch_held(&world, true).as_deref(),
            Some("Palladium is switching to the sell ship")
        );
        // The bot stopped: its module holds nothing.
        assert_eq!(switch_held(&world, false), None);
        world.map_id = Some(game::atlas::GG_MAPS[0]);
        assert_eq!(switch_held(&world, false).as_deref(), Some("inside gate"));
    }

    #[test]
    fn rotation_comes_before_the_event_the_hour_and_the_account() {
        use crate::api::{Brush, ModuleKind};
        use game::behaviours::rotation::Target;
        let mut profiles = BTreeMap::new();
        for (name, module) in [
            ("own", ModuleKind::Collect),
            ("event", ModuleKind::NpcKiller),
            ("hour", ModuleKind::Patrol),
            ("gates", ModuleKind::Palladium),
        ] {
            let profile = Profile {
                module,
                working_map: Some(1),
                ..Profile::default()
            };
            profiles.insert(name.to_owned(), profile);
        }
        let hour = Brush {
            run: true,
            profile: Some("hour".into()),
            module: Some(ModuleKind::Quest),
            working_map: Some(8),
            label: String::new(),
        };
        let target = |profile: Option<&str>, module| Target {
            profile: profile.map(Into::into),
            module,
            hangar: None,
            reason: String::new(),
            rule: None,
            mode: None,
            by_command: false,
        };
        let event = "event".to_owned();
        let at = |rotation: Option<&Target>, event: Option<&String>, hour: Option<&Brush>| {
            let (name, p) = resolve(rotation, event, None, hour, "own", &profiles);
            (name, p.module, p.working_map)
        };
        let gates = target(Some("gates"), Some(ModuleKind::GalaxyGate));
        // The rotation's profile and module, over everything; its profile's own map.
        assert_eq!(
            at(Some(&gates), Some(&event), Some(&hour)),
            ("gates".into(), ModuleKind::GalaxyGate, Some(1))
        );
        // A rotation profile alone runs its own module, not the hour's.
        assert_eq!(
            at(Some(&target(Some("gates"), None)), None, Some(&hour)),
            ("gates".into(), ModuleKind::Palladium, Some(1))
        );
        // Farming with nothing set: the event's, then the hour's, then the account's own.
        let farming = target(None, None);
        assert_eq!(
            at(Some(&farming), Some(&event), Some(&hour)),
            ("event".into(), ModuleKind::Quest, Some(8))
        );
        assert_eq!(
            at(Some(&farming), None, Some(&hour)),
            ("hour".into(), ModuleKind::Quest, Some(8))
        );
        assert_eq!(
            at(None, None, None),
            ("own".into(), ModuleKind::Collect, Some(1))
        );
        // Farming's module, over the hour's; a profile that's gone falls through.
        assert_eq!(
            at(
                Some(&target(Some("gone"), Some(ModuleKind::Follow))),
                None,
                Some(&hour)
            ),
            ("hour".into(), ModuleKind::Follow, Some(8))
        );
        // A gate's fallback module over the hour's, under the rotation's.
        let instead = Some(ModuleKind::KillCollect);
        let module = |rotation| resolve(rotation, None, instead, Some(&hour), "own", &profiles).1;
        assert_eq!(module(None).module, ModuleKind::KillCollect);
        assert_eq!(module(Some(&gates)).module, ModuleKind::GalaxyGate);
    }

    #[tokio::test]
    async fn a_gates_fallback_module_lasts_while_its_gate_is_out_and_its_module_configured() {
        use GateSource;
        use ModuleKind;
        use game::gates::{Instead, unavailable_until};
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let wall = unix_ms();
        let hour = 3600 * 1000;
        let gate = ModuleKind::GalaxyGate;
        let instead = Instead {
            module: ModuleKind::KillCollect,
            gave_up: gate,
            gate: "test_gate",
        };
        let set = |out_until: i64| {
            let mut state = fleet.state.lock().unwrap();
            let mut profiles = state.profiles.clone();
            profiles.get_mut(DEFAULT_PROFILE).unwrap().module = gate;
            profiles.insert("other".into(), Profile::default());
            state.profiles = profiles;
            let mark = unavailable_until("test_gate", out_until, GateSource::NoAttempts, wall);
            state
                .gates
                .entry(id.clone())
                .or_default()
                .apply(&mark, wall);
            state.live_mut(&id).module_override = Some(instead);
        };
        let kept = |at: i64| {
            let mut state = fleet.state.lock().unwrap();
            state.lapse_instead(&id, at);
            state.live[&id].module_override.is_some()
        };
        set(wall + hour);
        assert!(kept(wall));
        // The gate open again.
        assert!(!kept(wall + hour));
        // Another module configured (Auto Rotation's here).
        set(wall + hour);
        fleet.state.lock().unwrap().live_mut(&id).rotation =
            Some(game::behaviours::rotation::Target {
                profile: None,
                module: Some(ModuleKind::Patrol),
                hangar: None,
                reason: String::new(),
                rule: None,
                mode: None,
                by_command: false,
            });
        assert!(!kept(wall));
        fleet.state.lock().unwrap().live_mut(&id).rotation = None;
        // A profile picked by hand.
        set(wall + hour);
        fleet
            .call(Call::SetAccountProfile {
                id: id.clone(),
                profile: "other".into(),
            })
            .unwrap();
        assert!(!kept(wall));
        // Deleted with the account; on the next start, what's over and the accounts gone are
        // forgotten.
        fleet.state.lock().unwrap().live.remove(&id);
        fleet.call(Call::DeleteAccount { id: id.clone() }).unwrap();
        assert!(!fleet.state.lock().unwrap().gates.contains_key(&id));
        let other = create(&fleet, password(Some("pw"), AccountOptions::default()));
        {
            let mut state = fleet.state.lock().unwrap();
            let past = unavailable_until("test_gate", wall - 1, GateSource::NoAttempts, 0);
            let now = unavailable_until("test_gate", wall + hour, GateSource::NoAttempts, 0);
            state.gates.entry("gone".into()).or_default().gates =
                [("test_gate".into(), now.out.unwrap())].into();
            let mine = state.gates.entry(other.clone()).or_default();
            mine.gates = [
                ("old".into(), past.out.unwrap()),
                ("test_gate".into(), now.out.unwrap()),
            ]
            .into();
            fleet.save_gates(&state);
        }
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        let state = fleet.state.lock().unwrap();
        assert_eq!(state.gates.keys().collect::<Vec<_>>(), vec![&other]);
        assert_eq!(
            state.gates[&other].gates.keys().collect::<Vec<_>>(),
            vec!["test_gate"]
        );
    }

    #[tokio::test]
    async fn rotation_plans_are_shared_renamed_and_deleted_with_their_accounts() {
        use crate::api::{AccountRotation, RotationPlan};
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let plan = RotationPlan {
            rules: Vec::new(),
            ..RotationPlan::default()
        };
        let save = |name: &str, plan: RotationPlan| {
            fleet.call(Call::SaveRotationPlan {
                name: name.into(),
                plan,
            })
        };
        save("evenings", plan.clone()).unwrap();
        // Every kind there, in order.
        let saved = fleet.state.lock().unwrap().rotation_plans["evenings"].clone();
        assert_eq!(saved, RotationPlan::default());
        let bad = RotationPlan {
            prime_time_from: "25:00".into(),
            ..plan.clone()
        };
        assert!(save("bad", bad).is_err());
        let rotation = |plan: Option<&str>, running| AccountRotation {
            plan: plan.map(Into::into),
            running,
            ..AccountRotation::default()
        };
        let set = |rotation| {
            fleet.call(Call::SetAccountRotation {
                id: id.clone(),
                rotation,
            })
        };
        assert!(set(rotation(Some("nope"), true)).is_err());
        assert!(set(rotation(None, true)).is_err());
        set(rotation(Some("evenings"), true)).unwrap();
        fleet
            .call(Call::RenameRotationPlan {
                name: "evenings".into(),
                to: "nights".into(),
            })
            .unwrap();
        assert_eq!(*view(&fleet, &id).rotation, rotation(Some("nights"), true));
        // Kept over a restart.
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        assert_eq!(*view(&fleet, &id).rotation, rotation(Some("nights"), true));
        fleet
            .call(Call::DeleteRotationPlan {
                name: "nights".into(),
            })
            .unwrap();
        assert_eq!(*view(&fleet, &id).rotation, rotation(None, false));
    }

    #[tokio::test]
    async fn ship_commands_daily_reset_and_gate_timers_are_the_accounts() {
        use crate::api::{DailyReset, RotationMode, RuleKind};
        use GateSource;
        use game::gates::unavailable_until;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet
            .call(Call::ShipCommand {
                id: id.clone(),
                mode: RotationMode::PrimeTime,
            })
            .unwrap();
        let command = view(&fleet, &id).command.unwrap();
        assert_eq!(command.mode, RotationMode::PrimeTime);
        // Offline: nothing started.
        assert!(!view(&fleet, &id).running);
        let reset = DailyReset {
            hour: 7,
            server: false,
        };
        let set = |reset| {
            fleet.call(Call::SetDailyReset {
                id: id.clone(),
                reset,
            })
        };
        set(reset).unwrap();
        assert!(set(DailyReset { hour: 24, ..reset }).is_err());
        let wall = unix_ms();
        {
            let mut state = fleet.state.lock().unwrap();
            let mark = unavailable_until(
                "vortex_of_terror",
                wall + 3_600_000,
                GateSource::DailyDone,
                wall,
            );
            state.gates.get_mut(&id).unwrap().apply(&mark, wall);
        }
        assert!(
            view(&fleet, &id)
                .gates
                .gates
                .contains_key("vortex_of_terror")
        );
        let reset_timer = |kind| {
            fleet.call(Call::ResetGateTimer {
                id: id.clone(),
                kind,
            })
        };
        assert!(reset_timer(RuleKind::NpcEvent).is_err());
        reset_timer(RuleKind::VortexOfTerror).unwrap();
        // Kept over a restart: the reset hour; the command isn't.
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        let gates = view(&fleet, &id).gates;
        assert_eq!(gates.daily_reset, reset);
        assert!(gates.gates.is_empty());
        assert_eq!(view(&fleet, &id).command, None);
    }

    #[tokio::test]
    async fn a_profile_renamed_is_followed_by_plans_and_ships_and_kept_while_named() {
        use crate::api::{AccountRotation, ModeTarget, RotationPlan};
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let call = |call| fleet.call(call);
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        for name in ["event", "spare"] {
            call(Call::CreateProfile {
                name: name.into(),
                from: None,
            })
            .unwrap();
        }
        let mut plan = RotationPlan::default();
        (plan.default_profile, plan.rules[2].profile) =
            (Some("event".into()), Some("event".into()));
        call(Call::SaveRotationPlan {
            name: "plan".into(),
            plan,
        })
        .unwrap();
        let ship = |profile: &str| ModeTarget {
            hangar: Some(7),
            profile: Some(profile.into()),
        };
        call(Call::SetAccountRotation {
            id: id.clone(),
            rotation: AccountRotation {
                farming: ship("event"),
                ..AccountRotation::default()
            },
        })
        .unwrap();
        call(Call::RenameProfile {
            name: "event".into(),
            to: "npc".into(),
        })
        .unwrap();
        let plan = fleet.state.lock().unwrap().rotation_plans["plan"].clone();
        assert_eq!(
            (
                plan.default_profile.as_deref(),
                plan.rules[2].profile.as_deref()
            ),
            (Some("npc"), Some("npc"))
        );
        assert_eq!(view(&fleet, &id).rotation.farming, ship("npc"));
        // Named by a plan or a ship: changed there first.
        let delete = |name: &str| call(Call::DeleteProfile { name: name.into() });
        call(Call::DeleteRotationPlan {
            name: "plan".into(),
        })
        .unwrap();
        assert!(
            delete("npc")
                .err()
                .unwrap()
                .message
                .contains("Auto Rotation ships")
        );
        call(Call::SetAccountRotation {
            id: id.clone(),
            rotation: AccountRotation::default(),
        })
        .unwrap();
        delete("npc").unwrap();
        let plan = RotationPlan {
            prime_time_profile: Some("spare".into()),
            ..RotationPlan::default()
        };
        call(Call::SaveRotationPlan {
            name: "other".into(),
            plan,
        })
        .unwrap();
        assert!(delete("spare").err().unwrap().message.contains("other"));
    }

    #[tokio::test]
    async fn a_profile_renamed_is_followed_by_schedule_brushes_and_kept_while_brushed() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let call = |call| fleet.call(call);
        call(Call::CreateProfile {
            name: "event".into(),
            from: None,
        })
        .unwrap();
        let schedule = Schedule {
            brushes: vec![Brush {
                run: true,
                profile: Some("event".into()),
                ..Default::default()
            }],
            ..Schedule::default()
        };
        call(Call::SaveSchedule {
            name: "week".into(),
            schedule,
        })
        .unwrap();
        call(Call::RenameProfile {
            name: "event".into(),
            to: "npc".into(),
        })
        .unwrap();
        let brush = || fleet.state.lock().unwrap().schedules["week"].brushes[0].clone();
        assert_eq!(brush().profile.as_deref(), Some("npc"));
        let delete = || call(Call::DeleteProfile { name: "npc".into() });
        assert!(delete().err().unwrap().message.contains("Schedule week"));
        call(Call::DeleteSchedule {
            name: "week".into(),
        })
        .unwrap();
        delete().unwrap();
    }

    #[tokio::test]
    async fn sign_in_lines_are_kept_under_the_account_id() {
        crate::replay::keep_lines_in_tests();
        let since = Instant::now();
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let lines = crate::replay::log_since(&id, since);
        assert!(lines.iter().any(|l| l.contains("signed in")), "{lines:?}");
    }

    #[tokio::test]
    async fn a_deleted_account_takes_its_files_with_it() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let other = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let data = fleet.data.path().to_owned();
        let files = |id: &str| {
            [
                format!("ranges/{id}.json"),
                format!("bl_times/{id}.json"),
                format!("clan_payouts/{id}.json"),
                format!("backups/{id}/any/1.json"),
                format!("recordings/{id}-1712.rec"),
                format!("recordings/{id}-death-1712.log"),
            ]
        };
        for file in files(&id).iter().chain(&files(&other)) {
            let path = data.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        fleet.call(Call::DeleteAccount { id: id.clone() }).unwrap();
        for file in files(&id) {
            assert!(!data.join(&file).exists(), "{file}");
        }
        assert!(!data.join(format!("backups/{id}")).exists());
        for file in files(&other) {
            assert!(data.join(&file).exists(), "{file}");
        }
    }

    #[tokio::test]
    async fn schedules_and_plans_rename_to_themselves_and_delete_only_what_is_there() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let call = |call| fleet.call(call);
        call(Call::SaveSchedule {
            name: "week".into(),
            schedule: Schedule::default(),
        })
        .unwrap();
        call(Call::SaveRotationPlan {
            name: "plan".into(),
            plan: RotationPlan::default(),
        })
        .unwrap();
        call(Call::RenameSchedule {
            name: "week".into(),
            to: "week".into(),
        })
        .unwrap();
        call(Call::RenameRotationPlan {
            name: "plan".into(),
            to: " plan ".into(),
        })
        .unwrap();
        let state = || fleet.state.lock().unwrap();
        assert!(state().schedules.contains_key("week"));
        assert!(state().rotation_plans.contains_key("plan"));
        let missing = |reply: Result<Reply, ApiError>| reply.err().unwrap().message;
        assert_eq!(
            missing(call(Call::DeleteSchedule {
                name: "gone".into()
            })),
            "No such schedule"
        );
        assert_eq!(
            missing(call(Call::DeleteRotationPlan {
                name: "gone".into()
            })),
            "No such plan"
        );
    }

    #[tokio::test]
    async fn a_jump_to_another_server_rejoins_with_the_bot_running() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let connection = |fleet: &Fleet| {
            (fleet.state.lock().unwrap().live[&id].connection.as_ref())
                .map(|c| (c.number, c.events.started))
                .unwrap()
        };
        let (number, clock) = connection(&fleet);

        fleet.game_ended(&id, number, Problem::ServerChange(5));
        let account = view(&fleet, &id);
        assert_eq!(
            (account.status, account.problem),
            (AccountStatus::Connecting, None)
        );
        // Rejoining, the bot still runs: the UI offers to stop it.
        assert!(account.running);
        let account = settled(&fleet, &id).await;
        assert_eq!(
            account.status,
            AccountStatus::Running,
            "{:?}",
            account.problem
        );
        assert_eq!(account.session.unwrap().map_id, 5);
        // The new connection goes on with the account's clock, so the bot's times stay in order.
        assert_eq!(connection(&fleet).1, clock);
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn a_jump_whose_server_cant_be_reached_joins_again() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let number = (fleet.state.lock().unwrap().live[&id].connection.as_ref())
            .unwrap()
            .number;

        fleet.game_ended(&id, number, Problem::ServerChange(13));
        let problem = until_some("the join to fail", || view(&fleet, &id).problem).await;
        let account = view(&fleet, &id);
        assert_eq!(account.status, AccountStatus::Connecting, "{problem}");
        assert!(account.running);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn a_dock_switch_and_a_stay_at_the_dock_go_on_after_a_map_change_or_reconnect() {
        use game::manual::ByHand;
        use game::world::DockSwitch;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let events = |fleet: &Fleet| {
            let state = fleet.state.lock().unwrap();
            let c = state.live[&id].connection.as_ref().unwrap();
            (c.number, Arc::clone(&c.events))
        };
        let (number, first) = events(&fleet);
        let now = first.now();
        let switch = DockSwitch {
            ship: 7,
            loot: "ship_vengeance".into(),
            since: now,
        };
        let stay = ByHand::Dock {
            asked: now,
            until: None,
        };
        {
            let mut world = first.world();
            world.dock_switch = Some(switch.clone());
            world.by_hand = Some(stay);
        }

        // Through a gate: another server, a new connection and world, the same asks.
        fleet.game_ended(&id, number, Problem::ServerChange(5));
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let (number, second) = events(&fleet);
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.world().dock_switch, Some(switch.clone()));
        assert_eq!(second.world().by_hand, Some(stay));

        // Lost in the middle: kept while joining again.
        fleet.game_ended(&id, number, Problem::Closed);
        {
            let state = fleet.state.lock().unwrap();
            let live = &state.live[&id];
            assert!(live.connection.is_none());
            assert_eq!(live.carried.dock_switch, Some(switch));
            assert_eq!(live.carried.dock_stay, Some(stay));
        }

        // The bot stopped: the switch goes with it; the stay (stopped bots dock too) stays.
        fleet.call(Call::StopAccount { id: id.clone() }).unwrap();
        {
            let state = fleet.state.lock().unwrap();
            let live = &state.live[&id];
            assert_eq!(live.carried.dock_switch, None);
            assert_eq!(live.carried.dock_stay, Some(stay));
        }
        fleet
            .call(Call::DisconnectAccount { id: id.clone() })
            .unwrap();
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn a_patch_changes_only_its_settings_and_a_stale_full_save_is_refused() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let named = |fleet: &Fleet| {
            let state = fleet.state.lock().unwrap();
            let p = (state.named_profiles().into_iter())
                .find(|p| p.name == DEFAULT_PROFILE)
                .unwrap();
            (p.profile, p.revision)
        };
        let (old, rev) = named(&fleet);
        // A patch (one setting, and an NPC row whose name has dots) leaves the rest.
        let set = |path: &[&str], value: serde_json::Value| crate::api::ProfileSet {
            path: path.iter().map(|s| s.to_string()).collect(),
            value,
        };
        fleet
            .call(Call::PatchProfile {
                name: DEFAULT_PROFILE.into(),
                set: vec![
                    set(&["autoCpu", "enabled"], serde_json::json!(true)),
                    set(
                        &["npcKiller", "npcs", "..::{ Boss Sibelon }::.."],
                        serde_json::to_value(crate::api::NpcRow {
                            radius: 570,
                            ..crate::api::NpcRow::default()
                        })
                        .unwrap(),
                    ),
                ],
            })
            .unwrap();
        let (now, after) = named(&fleet);
        assert!(now.auto_cpu.enabled && after > rev);
        assert_eq!(now.npc_killer.npcs["..::{ Boss Sibelon }::.."].radius, 570);
        assert_eq!(now.roaming, old.roaming);
        // A full save based on the old revision: refused, the patch kept.
        let stale = fleet.call(Call::UpdateProfile {
            name: DEFAULT_PROFILE.into(),
            profile: Box::new(old.clone()),
            revision: Some(rev),
        });
        assert!(stale.is_err_and(|e| e.message.contains("changed elsewhere")));
        assert!(named(&fleet).0.auto_cpu.enabled);
        // On the current one: saved. A setting that isn't there: refused.
        fleet
            .call(Call::UpdateProfile {
                name: DEFAULT_PROFILE.into(),
                profile: Box::new(old),
                revision: Some(after),
            })
            .unwrap();
        assert!(
            fleet
                .call(Call::PatchProfile {
                    name: DEFAULT_PROFILE.into(),
                    set: vec![set(&["noSuch", "thing"], serde_json::json!(1))],
                })
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_failed_login_says_why() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("wrong"), AccountOptions::default()));
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        let account = settled(&fleet, &id).await;
        assert_eq!(account.status, AccountStatus::Offline);
        assert!(account.problem.unwrap().contains("rejected"));
    }

    #[tokio::test]
    async fn a_bot_to_run_tries_on_when_its_first_sign_in_cant_reach_the_game() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("offline"), AccountOptions::default()));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        let account = until_some("the sign-in to fail", || {
            Some(view(&fleet, &id)).filter(|a| a.problem.is_some())
        })
        .await;
        assert_eq!(account.status, AccountStatus::Connecting);
        assert!(account.problem.unwrap().contains("dns error"));
        let live = &fleet.state.lock().unwrap().live[&id];
        assert!(live.running && live.task.is_some());
    }

    #[tokio::test]
    async fn the_session_is_kept_until_the_login_changes() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        settled(&fleet, &id).await;
        let session = |fleet: &Fleet| {
            fleet
                .state
                .lock()
                .unwrap()
                .find(&id)
                .unwrap()
                .session
                .clone()
        };
        assert!(session(&fleet).is_some_and(|s| s.dosid == "fresh"));

        // It survives a restart (closed at once: asked twice).
        for _ in 0..2 {
            fleet
                .call(Call::DisconnectAccount { id: id.clone() })
                .unwrap();
        }
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        assert!(session(&fleet).is_some());

        // Renaming keeps it; a new password drops it.
        let mut renamed = password(None, AccountOptions::default());
        renamed.name = "Renamed".into();
        fleet
            .call(Call::UpdateAccount {
                id: id.clone(),
                account: renamed,
            })
            .unwrap();
        assert!(session(&fleet).is_some());
        let new_password = password(Some("new"), AccountOptions::default());
        fleet
            .call(Call::UpdateAccount {
                id: id.clone(),
                account: new_password,
            })
            .unwrap();
        assert!(session(&fleet).is_none());
    }

    #[tokio::test]
    async fn an_expired_session_id_asks_for_a_new_one() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let account = AccountInput {
            name: "Alt".into(),
            server: Some(Server::De4),
            login: LoginInput::Sid {
                sid: Some("old".into()),
            },
            options: AccountOptions::default(),
            proxy: None,
            profile: DEFAULT_PROFILE.into(),
            group: None,
        };
        let id = create(&fleet, account);
        fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
        let account = settled(&fleet, &id).await;
        assert_eq!(
            account.problem.as_deref(),
            Some("The session id expired: paste a new one.")
        );
    }

    #[tokio::test]
    async fn launch_connects_and_starts_as_set() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let both = AccountOptions {
            connect_on_launch: true,
            start_on_connect: true,
            ..Default::default()
        };
        let auto = create(&fleet, password(Some("pw"), both));
        let manual = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet.launch();
        assert_eq!(settled(&fleet, &auto).await.status, AccountStatus::Running);
        assert_eq!(view(&fleet, &manual).status, AccountStatus::Offline);
    }

    #[tokio::test]
    async fn a_timed_logout_outlasts_a_restart() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let options = AccountOptions {
            connect_on_launch: true,
            ..Default::default()
        };
        let id = create(&fleet, password(Some("pw"), options));
        fleet.call(Call::StartAccount { id: id.clone() }).unwrap();
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        let connection = (fleet.state.lock().unwrap().live[&id].connection.as_ref())
            .map(|c| c.number)
            .unwrap();
        let log_out = game::bot::FleetAsk::LogOut {
            why: "pushed".into(),
            minutes: 30,
        };
        fleet.asked(&id, connection, log_out);
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Offline);
        drop(fleet);

        // Restarted: still out, connect on launch or not, until the 30 minutes are up.
        let fleet = fleet_at(&dir).await;
        fleet.launch();
        {
            let state = fleet.state.lock().unwrap();
            let hold = &state.holds[&id];
            assert!(matches!(hold.why, HoldWhy::AntiPush) && hold.resume);
            let left = hold.until.unwrap() - Instant::now();
            assert!(left > Duration::from_secs(29 * 60) && left <= Duration::from_secs(30 * 60));
        }
        assert_eq!(view(&fleet, &id).status, AccountStatus::Offline);
        drop(fleet);

        // Over while the app was off: back at launch, the bot running again.
        let data = DataDir::open(&dir).unwrap();
        let mut file: HoldsFile = data.read_json(HOLDS_FILE).unwrap().unwrap();
        file.accounts.get_mut(&id).unwrap().until_ms = unix_ms() - 1000;
        data.write_json(HOLDS_FILE, &file).unwrap();
        drop(data);
        let fleet = fleet_at(&dir).await;
        fleet.launch();
        until("the account back", || {
            view(&fleet, &id).status == AccountStatus::Running
        })
        .await;
        assert!(fleet.state.lock().unwrap().holds.is_empty());
        let data = &fleet.data;
        assert!(
            data.read_json::<HoldsFile>(HOLDS_FILE)
                .unwrap()
                .unwrap()
                .accounts
                .is_empty()
        );
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    #[tokio::test]
    async fn the_stats_outlast_a_restart_but_not_a_reset_or_removal() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let kept = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let removed = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let earned = orbiter_protocol::Message::LegacyModule(orbiter_protocol::LegacyModule {
            message: "0|LM|ST|CRE|200|1200".into(),
        });
        for id in [&kept, &removed] {
            let mut state = fleet.state.lock().unwrap();
            let mut stats = state.stats.entry(id.clone()).or_default().lock().unwrap();
            stats.apply(&game::world::World::default(), &earned, 0);
            stats.tick(1000);
            stats.tick(1500);
        }
        fleet.save_stats();
        drop(fleet);

        let stats = |fleet: &Fleet, id: &str| {
            let state = fleet.state.lock().unwrap();
            state.stats.get(id).map(|s| s.lock().unwrap().clone())
        };
        let fleet = fleet_at(&dir).await;
        let restored = stats(&fleet, &kept).unwrap();
        assert_eq!((restored.runtime, restored.credits.earned), (500, 200));
        assert_eq!(stats(&fleet, &removed).unwrap().runtime, 500);
        // The bot's first tick after the restart: the downtime isn't runtime, what follows is.
        {
            let state = fleet.state.lock().unwrap();
            let mut stats = state.stats[&kept].lock().unwrap();
            stats.tick(9_000_000);
            stats.tick(9_000_400);
            assert_eq!(stats.runtime, 900);
        }

        // Reset and removal are saved at once; an account gone from the accounts isn't restored.
        fleet.call(Call::ResetStats { id: kept.clone() }).unwrap();
        fleet
            .call(Call::DeleteAccount {
                id: removed.clone(),
            })
            .unwrap();
        let saved: StatsFile = fleet.data.read_json(STATS_FILE).unwrap().unwrap();
        assert_eq!(saved.accounts.keys().collect::<Vec<_>>(), [&kept]);
        assert_eq!(saved.accounts[&kept], game::stats::Stats::default());
        let mut file = saved;
        file.accounts.insert("gone".into(), restored);
        fleet.data.write_json(STATS_FILE, &file).unwrap();
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        assert_eq!(stats(&fleet, &kept), Some(game::stats::Stats::default()));
        assert_eq!(stats(&fleet, &removed), None);
        assert_eq!(stats(&fleet, "gone"), None);
    }

    #[tokio::test]
    async fn the_clan_read_outlasts_a_restart_but_not_leaving_or_removal() {
        use game::connection::Events as _;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let removed = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let events = |fleet: &Fleet, id: &str| {
            let state = fleet.state.lock().unwrap();
            Arc::clone(&state.live[id].connection.as_ref().unwrap().events)
        };
        let online = async |fleet: &Arc<Fleet>, id: &String| {
            fleet.call(Call::ConnectAccount { id: id.clone() }).unwrap();
            assert_eq!(settled(fleet, id).await.status, AccountStatus::Online);
        };
        let file = |id: &str| format!("clan/{id}.json");
        let record = Message::LoginInitClanCommand(orbiter_protocol::LoginInitClanCommand {
            clanAllInfoCommand: Some(Box::new(orbiter_protocol::ClanAllInfoCommand {
                clanInfoCommand: Some(Box::new(orbiter_protocol::ClanInfoCommand {
                    clanId: 77,
                    clanTag: "ORB".into(),
                    ..Default::default()
                })),
                ..Default::default()
            })),
        });
        // A record read is saved at once, read at a unix time.
        for id in [&id, &removed] {
            online(&fleet, id).await;
            events(&fleet, id).message(&record);
            let saved: game::clan::Saved = fleet.data.read_json(&file(id)).unwrap().unwrap();
            let at = saved.record.unwrap().at;
            assert!((unix_ms() - 1_000..=unix_ms()).contains(&at));
        }
        (fleet.call(Call::DisconnectAccount {
            id: removed.clone(),
        }))
        .unwrap();
        settled(&fleet, &removed).await;
        fleet
            .call(Call::DeleteAccount {
                id: removed.clone(),
            })
            .unwrap();
        assert!(
            fleet
                .data
                .read_json::<game::clan::Saved>(&file(&removed))
                .unwrap()
                .is_none()
        );
        // As if read an hour ago.
        let mut saved: game::clan::Saved = fleet.data.read_json(&file(&id)).unwrap().unwrap();
        saved.record.as_mut().unwrap().at = unix_ms() - 3_600_000;
        fleet.data.write_json(&file(&id), &saved).unwrap();
        drop(fleet);

        // Restarted: the first connection has it, an hour old.
        let fleet = fleet_at(&dir).await;
        online(&fleet, &id).await;
        let events = events(&fleet, &id);
        let (tag, age) = {
            let world = events.world();
            let r = world.clan.record.as_ref().unwrap();
            (r.tag.clone(), (events.now() as i64 - r.at) / 1000)
        };
        assert_eq!(tag, "ORB");
        assert!((3_599..=3_601).contains(&age), "{age}");
        // Leaving the clan: the file goes.
        events.message(&Message::LeaveClanCommand(
            orbiter_protocol::LeaveClanCommand {
                success: true,
                ..Default::default()
            },
        ));
        assert!(
            fleet
                .data
                .read_json::<game::clan::Saved>(&file(&id))
                .unwrap()
                .is_none()
        );
        fleet.call(Call::DisconnectAccount { id }).unwrap();
    }

    fn bulk(fleet: &Arc<Fleet>, ids: &[&String], action: BulkAction) -> String {
        let ids = ids.iter().map(|id| (*id).clone()).collect();
        match fleet.call(Call::Bulk { ids, action }).unwrap() {
            Reply::Bulk { report } => report,
            _ => unreachable!(),
        }
    }

    #[tokio::test]
    async fn a_fleet_group_is_formed_handed_on_and_only_kept_ones_outlast_the_app() {
        use crate::api::{GroupAction, PactMember};
        use crate::game::behaviours::group::PactRole;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let ids: Vec<String> = ["A", "B", "C"]
            .into_iter()
            .map(|name| {
                let mut account = password(Some("pw"), AccountOptions::default());
                account.name = name.into();
                create(&fleet, account)
            })
            .collect();
        let online = |fleet: &Fleet| {
            let mut state = fleet.state.lock().unwrap();
            for (user, id) in (10..).zip(&ids) {
                let live = state.live_mut(id);
                live.status = Status::Online;
                let session = GameSession {
                    instance_id: 0,
                    mini_client: true,
                    user_id: user.to_string(),
                    session_id: "s".into(),
                    map_id: 1,
                    map_server: String::new(),
                    hangars: Vec::new(),
                };
                live.session = Some(("de2".into(), session));
            }
        };
        online(&fleet);
        fleet.call(Call::FormGroup { ids: ids.clone() }).unwrap();
        let role = |fleet: &Fleet, id: &str| fleet.state.lock().unwrap().pact_role(id);
        let b_role = PactRole {
            leader: 10,
            members: vec![11, 12],
        };
        assert_eq!(role(&fleet, &ids[1]), Some(b_role));
        let pact = view(&fleet, &ids[0]).pact.unwrap();
        assert!(!pact.keep);
        assert_eq!(
            pact.members.iter().map(|m| m.id).collect::<Vec<_>>(),
            [11, 12]
        );
        // B leaves: out of it. The lead to C: the pact goes with it, A a member.
        let follow = |action: GroupAction, id: &str| {
            let mut state = fleet.state.lock().unwrap();
            fleet.pact_follows(&mut state, id, &action).unwrap();
        };
        follow(GroupAction::Leave, &ids[1]);
        assert_eq!(role(&fleet, &ids[1]), None);
        follow(GroupAction::Lead { member: 12 }, &ids[0]);
        assert_eq!(view(&fleet, &ids[0]).pact, None);
        let pact = view(&fleet, &ids[2]).pact.unwrap();
        assert_eq!(
            pact.members,
            [PactMember {
                id: 10,
                name: String::new()
            }]
        );
        // Formed once, it lapses; kept, it doesn't, and outlasts the app.
        {
            let mut state = fleet.state.lock().unwrap();
            let long_ago = Instant::now()
                .checked_sub(Duration::from_secs(121))
                .unwrap();
            state.pact_since.insert(ids[2].clone(), long_ago);
            fleet.settle_pact(&mut state, &ids[2]);
        }
        assert_eq!(view(&fleet, &ids[2]).pact, None);
        fleet
            .call(Call::AddToGroup {
                id: ids[0].clone(),
                account: ids[1].clone(),
            })
            .unwrap();
        fleet
            .call(Call::AddToGroup {
                id: ids[2].clone(),
                account: ids[1].clone(),
            })
            .unwrap();
        // In one group at a time.
        assert_eq!(view(&fleet, &ids[0]).pact, None);
        fleet
            .call(Call::KeepGroup {
                id: ids[2].clone(),
                keep: true,
            })
            .unwrap();
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        online(&fleet);
        assert_eq!(view(&fleet, &ids[0]).pact, None);
        let kept = view(&fleet, &ids[2]).pact.unwrap();
        assert!(kept.keep);
        assert_eq!(role(&fleet, &ids[1]).map(|r| r.leader), Some(12));
    }

    #[tokio::test]
    async fn groups_are_saved_and_a_deleted_one_ungroups_its_accounts() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let a = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let b = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let new = |name: &str| match fleet
            .call(Call::CreateAccountGroup {
                name: name.into(),
                colour: "#3fb97a".into(),
            })
            .unwrap()
        {
            Reply::CreateAccountGroup { id } => id,
            _ => unreachable!(),
        };
        let (farm, gates) = (new("Farm"), new("Gates"));
        fleet
            .call(Call::SetAccountGroup {
                ids: vec![a.clone(), b.clone()],
                group: Some(farm.clone()),
            })
            .unwrap();
        fleet
            .call(Call::ReorderAccountGroups {
                ids: vec![gates.clone(), farm.clone()],
            })
            .unwrap();
        fleet
            .call(Call::ReorderAccounts {
                ids: vec![b.clone(), a.clone()],
            })
            .unwrap();
        assert!(
            fleet
                .call(Call::SetAccountGroup {
                    ids: vec![a.clone()],
                    group: Some("gone".into()),
                })
                .is_err()
        );
        drop(fleet);
        let fleet = fleet_at(&dir).await;
        {
            let state = fleet.state.lock().unwrap();
            let names: Vec<_> = state.groups.iter().map(|g| g.name.as_str()).collect();
            assert_eq!(names, ["Gates", "Farm"]);
            let order: Vec<_> = state.accounts.iter().map(|a| &a.id).collect();
            assert_eq!(order, [&b, &a]);
        }
        assert_eq!(view(&fleet, &a).group.as_ref(), Some(&farm));
        fleet
            .call(Call::DeleteAccountGroup { id: farm.clone() })
            .unwrap();
        assert_eq!(view(&fleet, &a).group, None);
        assert_eq!(view(&fleet, &b).group, None);
    }

    #[tokio::test]
    async fn bulk_flags_and_profiles_change_each_account() {
        use crate::api::{BulkAction, BulkFlag};
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let plain = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let proxied = create(&fleet, with_proxy("Alt", "alt", "pw2", "ppw"));
        let both = [&plain, &proxied];
        let flag = |flag, on| BulkAction::Flag { flag, on };
        assert_eq!(
            bulk(&fleet, &both, flag(BulkFlag::AutoStart, true)),
            "2/2 Auto start: on"
        );
        assert!(view(&fleet, &plain).options.start_on_connect);
        assert_eq!(
            bulk(&fleet, &both, flag(BulkFlag::Proxy, false)),
            "1/2 Proxy: off - 1 refused (no proxy)"
        );
        // Off keeps the proxy, and its connections go without it.
        let off = view(&fleet, &proxied).proxy.unwrap();
        assert!(!off.enabled && off.has_password);
        assert!(saved(&fleet, "Alt").route().is_none());
        bulk(&fleet, &both, flag(BulkFlag::Proxy, true));
        assert!(saved(&fleet, "Alt").route().is_some());

        fleet
            .call(Call::CreateProfile {
                name: "gates".into(),
                from: None,
            })
            .unwrap();
        let to = BulkAction::SetProfile {
            profile: "gates".into(),
        };
        assert_eq!(bulk(&fleet, &both, to), "2/2 set to gates");
        assert_eq!(view(&fleet, &proxied).profile, "gates");
        let module = ModuleKind::NpcKiller;
        assert_eq!(
            bulk(&fleet, &[&plain], BulkAction::SetModule { module }),
            "1/1 set to NPC Killer"
        );
        assert_eq!(view(&fleet, &proxied).module, module);
        assert_eq!(
            bulk(&fleet, &both, BulkAction::Scheduler { on: true }),
            "0/2 schedulers started - 2 refused (no schedule or not loaded)"
        );
        assert_eq!(
            bulk(&fleet, &both, BulkAction::Stop {}),
            "0 stopped, 2 skipped: not connected"
        );
    }

    #[tokio::test]
    async fn every_account_on_a_profile_shows_its_new_module() {
        use crate::api::{BulkAction, ModuleKind};
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let a = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let b = create(&fleet, with_proxy("Alt", "alt", "pw2", "ppw"));
        let mut events = fleet.subscribe().events;
        let shown = |events: &mut broadcast::Receiver<Event>| {
            let mut modules = BTreeMap::new();
            while let Ok(event) = events.try_recv() {
                if let Event::Account(account) = event {
                    modules.insert(account.view.id.clone(), account.view.module);
                }
            }
            modules
        };
        let module = ModuleKind::NpcKiller;
        bulk(&fleet, &[&a], BulkAction::SetModule { module });
        assert_eq!(shown(&mut events).get(&b), Some(&module));
        let mut profile = fleet.state.lock().unwrap().profiles[DEFAULT_PROFILE].clone();
        profile.module = ModuleKind::Collect;
        fleet
            .call(Call::UpdateProfile {
                name: DEFAULT_PROFILE.into(),
                profile: Box::new(profile),
                revision: None,
            })
            .unwrap();
        let modules = shown(&mut events);
        assert_eq!(modules.get(&a), Some(&ModuleKind::Collect));
        assert_eq!(modules.get(&b), Some(&ModuleKind::Collect));
    }

    #[tokio::test]
    async fn a_bulk_scheduler_switch_applies_at_once() {
        use BulkAction;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        fleet
            .call(Call::SaveSchedule {
                name: "week".into(),
                schedule: Schedule::default(),
            })
            .unwrap();
        let mut profile = Profile::default();
        profile.scheduler.schedule = Some("week".into());
        profile.scheduler.logout_when_off = false;
        fleet
            .call(Call::UpdateProfile {
                name: DEFAULT_PROFILE.into(),
                profile: Box::new(profile),
                revision: None,
            })
            .unwrap();
        let scheduled = || fleet.state.lock().unwrap().scheduled.contains_key(&id);
        assert!(!scheduled());
        bulk(&fleet, &[&id], BulkAction::Scheduler { on: true });
        assert!(scheduled());
        bulk(&fleet, &[&id], BulkAction::Scheduler { on: false });
        assert!(!scheduled());
    }

    #[tokio::test]
    async fn a_renamed_profile_upserts_each_account_once() {
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        let other = create(&fleet, with_proxy("Alt", "alt", "pw2", "ppw"));
        {
            let mut state = fleet.state.lock().unwrap();
            for account in &mut state.accounts {
                account.rotation.farming.profile = Some(DEFAULT_PROFILE.into());
            }
        }
        let mut events = fleet.subscribe().events;
        fleet
            .call(Call::RenameProfile {
                name: DEFAULT_PROFILE.into(),
                to: "main".into(),
            })
            .unwrap();
        let mut upserted = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let Event::Account(account) = event {
                upserted.push(account.view.id.clone());
            }
        }
        upserted.sort();
        let mut both = vec![id, other];
        both.sort();
        assert_eq!(upserted, both);
    }

    #[tokio::test]
    async fn bulk_start_logs_in_and_disconnect_closes_at_once() {
        use BulkAction;
        let dir = TestDir::new();
        let fleet = fleet_at(&dir).await;
        let id = create(&fleet, password(Some("pw"), AccountOptions::default()));
        assert_eq!(
            bulk(&fleet, &[&id], BulkAction::Start { stagger: 10 }),
            "1 started"
        );
        assert_eq!(settled(&fleet, &id).await.status, AccountStatus::Running);
        assert_eq!(
            bulk(&fleet, &[&id], BulkAction::Disconnect {}),
            "1 disconnecting"
        );
        assert_eq!(view(&fleet, &id).status, AccountStatus::Offline);
    }
}

#[cfg(test)]
mod fleet_npc_tests {
    use orbiter_protocol::{Message, ShipCreateCommand, ShipInitializationCommand};

    use super::*;
    use crate::game::world::World;

    /// The view of a hero on `map` that sees the ships `(id, npc)`.
    fn seeing(map: i32, ships: &[(i32, bool)]) -> GameView {
        let mut world = World::default();
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                typeId: "ship".into(),
                mapId: map,
                ..Default::default()
            }),
            0,
        );
        for &(id, npc) in ships {
            world.apply(
                &Message::ShipCreateCommand(ShipCreateCommand {
                    userId: id,
                    userName: format!("s{id}"),
                    typeId: "ship".into(),
                    npc,
                    x: id * 10,
                    y: 5,
                    ..Default::default()
                }),
                0,
            );
        }
        world.view(0).unwrap()
    }

    #[test]
    fn shares_the_npcs_others_see_on_the_same_shared_map() {
        // 1-1 (map 1): b sees NPC 20 and player 21; c sees 20 again and 30; d is elsewhere.
        let mine = seeing(1, &[(10, true)]);
        let (b, c, d) = (
            seeing(1, &[(10, true), (20, true), (21, false)]),
            seeing(1, &[(20, true), (30, true)]),
            seeing(2, &[(40, true)]),
        );
        let others = [("b", &b), ("c", &c), ("d", &d)];
        let shared = fleet_npcs(&mine, others.into_iter());
        let got: Vec<_> = shared
            .values()
            .map(|n| (n.id, n.by.as_str(), n.x))
            .collect();
        assert_eq!(got, [(20, "b", 200), (30, "c", 300)]);
        assert_eq!(shared.values().next().unwrap().name, "s20");

        // A galaxy gate is everyone's own: nothing shared.
        let gate = seeing(51, &[]);
        let other = seeing(51, &[(20, true)]);
        assert!(fleet_npcs(&gate, [("b", &other)].into_iter()).is_empty());
    }

    #[test]
    fn shows_the_other_accounts_on_the_map_that_it_doesnt_see() {
        // Mine sees player s21 (account c's hero); b is out of sight, d on another map.
        let mine = seeing(1, &[(21, false)]);
        let named = |mut g: GameView, name: &str| {
            g.hero_name = name.into();
            g
        };
        let (b, c, d) = (
            named(seeing(1, &[]), "b"),
            named(seeing(1, &[]), "s21"),
            named(seeing(2, &[]), "d"),
        );
        let ships = fleet_ships(&mine, [&b, &c, &d].into_iter());
        let names: Vec<_> = ships.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["b"]);
        assert!(fleet_ships(&seeing(51, &[]), [&b].into_iter()).is_empty());
    }
}
