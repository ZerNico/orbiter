//! Accounts as the UI sees and edits them: their view, groups, bulk actions, logins, proxies
//! and servers.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{
    AccountRotation, GameView, GateAvailability, GroupView, ModuleKind, Pact, Profile,
    RotationView, SessionView, ShipCommand, StatsView,
};

#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct NamedProfile {
    pub name: String,
    pub profile: Profile,
    /// Bumped on every change (since the server started): an UpdateProfile based on an older
    /// one is refused, so a stale copy doesn't undo newer changes.
    #[ts(type = "number")]
    pub revision: u64,
}

/// One setting of a profile changed by PatchProfile: its path (object keys, list indexes as
/// numbers in text) and its new value.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct ProfileSet {
    pub path: Vec<String>,
    #[ts(type = "unknown")]
    pub value: serde_json::Value,
}

/// An account as the UI sees it, in summary: the game and the stats only as the fleet's list
/// shows them; a UI watching it is sent those in full (`ServerMsg::Game`, `ServerMsg::Stats`).
/// Passwords and session ids never leave the server.
#[derive(Serialize, TS, Clone)]
#[ts(export)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    /// The server to fly on; `null` keeps the one the hero is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<Server>,
    pub login: LoginView,
    pub options: AccountOptions,
    /// Its proxy (Route via proxy), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub proxy: Option<ProxyView>,
    /// The profile its bot runs with.
    pub profile: String,
    pub status: AccountStatus,
    /// Why the last connect failed, until the next one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The game session, while connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<Box<SessionView>>,
    /// The hero in the game, once it is there.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub game: Option<GameSummary>,
    /// The bot runs, or will once in the game (rejoining after a jump to another server, say).
    pub running: bool,
    /// What the scheduler is doing, while the account's profile uses one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub scheduler: Option<String>,
    /// Its Auto Rotation, and what that does while the bot runs a plan.
    pub rotation: Box<AccountRotation>,
    #[serde(rename = "rotationStatus")]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rotation_status: Option<Box<RotationView>>,
    /// The !primetime / !farming last given, until it expires.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub command: Option<ShipCommand>,
    /// Its gates: the daily reset, and which are out until when.
    pub gates: Box<GateAvailability>,
    /// The session's stats, since it connected or they were reset.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stats: Option<StatsSummary>,
    /// NaNaClient is open on its session.
    pub watching: bool,
    /// Its account group's id; `null`: ungrouped.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub group: Option<String>,
    /// The module it runs now (its profile's, or what the hour, an event or a gate put instead).
    pub module: ModuleKind,
    /// The in-game group it forms or keeps together, leading it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pact: Option<Pact>,
}

/// Where the hero is and how it fares, of its [`GameView`].
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GameSummary {
    pub map_id: u32,
    pub map_name: String,
    #[ts(type = "number")]
    pub hitpoints: i64,
    #[ts(type = "number")]
    pub hitpoints_max: i64,
    pub shield: i32,
    pub shield_max: i32,
    pub cargo: i32,
    pub cargo_max: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub doing: Option<String>,
    /// The hero's in-game group, if it's in one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub group: Option<GroupView>,
}

impl From<&GameView> for GameSummary {
    fn from(game: &GameView) -> Self {
        Self {
            map_id: game.map_id,
            map_name: game.map_name.clone(),
            hitpoints: game.hitpoints,
            hitpoints_max: game.hitpoints_max,
            shield: game.shield,
            shield_max: game.shield_max,
            cargo: game.cargo,
            cargo_max: game.cargo_max,
            doing: game.doing.clone(),
            group: game.group.clone(),
        }
    }
}

/// The session's run time, rates and deaths, of its [`StatsView`].
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StatsSummary {
    #[ts(type = "number")]
    pub runtime: u64,
    #[ts(type = "number")]
    pub uridium_per_hour: i64,
    #[ts(type = "number")]
    pub honor_per_hour: i64,
    pub deaths: u32,
}

impl From<&StatsView> for StatsSummary {
    fn from(stats: &StatsView) -> Self {
        Self {
            runtime: stats.runtime,
            uridium_per_hour: stats.uridium.per_hour,
            honor_per_hour: stats.honor.per_hour,
            deaths: stats.deaths,
        }
    }
}

/// A named, coloured account group; the list's order is theirs.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct AccountGroup {
    pub id: String,
    pub name: String,
    /// Like `#3fb97a`.
    pub colour: String,
}

/// What a bulk action does to each account.
#[derive(Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
#[ts(export)]
pub enum BulkAction {
    /// Starts the bot, logging in first where needed: those logins `stagger` seconds apart,
    /// give or take half of it.
    Start {
        stagger: u32,
    },
    Stop {},
    /// Closes each connected account's connection and logs in again, staggered as Start.
    Reconnect {
        stagger: u32,
    },
    /// Flies to safety, logs out in the game, then ends the session (no reconnect).
    LogOut {},
    /// Closes each connection at once, wherever the ship is.
    Disconnect {},
    /// The module of the accounts' profiles.
    SetModule {
        module: ModuleKind,
    },
    SetProfile {
        profile: String,
    },
    /// Turns the scheduler of the accounts' profiles on or off.
    Scheduler {
        on: bool,
    },
    Flag {
        flag: BulkFlag,
        on: bool,
    },
}

/// The account flags a bulk action sets.
#[derive(Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[ts(export)]
pub enum BulkFlag {
    /// Connect on launch.
    AutoLogin,
    /// Start the bot on connect.
    AutoStart,
    /// Route via proxy (only where one is set up).
    Proxy,
}

#[derive(Serialize, TS, Clone)]
#[serde(tag = "type")]
#[ts(export)]
pub enum LoginView {
    Password { username: String },
    Sid {},
}

/// Offline, Connecting while it signs in, Online once it has a game session, Running while the
/// bot flies.
#[derive(Serialize, TS, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AccountStatus {
    Offline,
    Connecting,
    Online,
    Running,
    /// In the game, logging out: to a base if the map has one, then the countdown.
    LoggingOut,
}

/// An option missing from a request is off.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Default, PartialEq, Debug)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AccountOptions {
    /// Connect when Orbiter starts.
    pub connect_on_launch: bool,
    /// Start the bot as soon as the account is connected.
    pub start_on_connect: bool,
    /// Record whole sessions: each connection's server frames, for replays and tests.
    pub record: bool,
}

/// Creates or updates an account. A missing `password`/`sid` keeps the saved one on update.
#[derive(Deserialize, TS, Clone)]
#[ts(export)]
pub struct AccountInput {
    pub name: String,
    /// Required for a session id login, which belongs to one server.
    pub server: Option<Server>,
    pub login: LoginInput,
    pub options: AccountOptions,
    /// `null`: no proxy.
    pub proxy: Option<ProxyInput>,
    /// The profile its bot runs with.
    pub profile: String,
    /// Its account group's id; `null`: ungrouped.
    pub group: Option<String>,
}

/// A group in a backup file, as Restore lists it.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[ts(export)]
pub struct BackupGroup {
    /// What Restore names it by: the group's name, empty for ungrouped.
    pub key: String,
    pub name: String,
    /// `null`: ungrouped, or a group the file doesn't describe.
    pub colour: Option<String>,
    /// Its accounts' names.
    pub accounts: Vec<String>,
}

/// A proxy's protocol.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
#[ts(export)]
pub enum ProxyKind {
    Socks5,
    Http,
}

/// An account's proxy as the UI sees it: the password only as whether there is one.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProxyView {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    /// Empty: none.
    pub username: String,
    pub has_password: bool,
    /// Route via proxy is on; off keeps the proxy for later.
    pub enabled: bool,
}

/// An account's proxy. A missing `password` keeps the saved one; an empty one clears it.
#[derive(Deserialize, TS, Clone)]
#[ts(export)]
pub struct ProxyInput {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    #[ts(optional)]
    pub password: Option<String>,
    /// Route via proxy is on.
    pub enabled: bool,
}

#[derive(Deserialize, TS, Clone)]
#[serde(tag = "type")]
#[ts(export)]
pub enum LoginInput {
    Password {
        username: String,
        #[ts(optional)]
        password: Option<String>,
    },
    Sid {
        #[ts(optional)]
        sid: Option<String>,
    },
}

/// The DarkOrbit servers an account can fly on.
#[derive(Serialize, Deserialize, TS, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Server {
    Gbl1,
    Gbl2,
    Gbl3,
    Gbl4,
    Gbl5,
    Int1,
    Int2,
    Int5,
    Int6,
    Int7,
    Int11,
    Int14,
    Mx1,
    Us2,
    De2,
    De4,
    Es1,
    Fr1,
    Pl3,
    Ru1,
    Ru5,
    Tr3,
    Tr4,
    Tr5,
}

impl Server {
    /// The id DarkOrbit uses, like `de2`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Gbl1 => "gbl1",
            Self::Gbl2 => "gbl2",
            Self::Gbl3 => "gbl3",
            Self::Gbl4 => "gbl4",
            Self::Gbl5 => "gbl5",
            Self::Int1 => "int1",
            Self::Int2 => "int2",
            Self::Int5 => "int5",
            Self::Int6 => "int6",
            Self::Int7 => "int7",
            Self::Int11 => "int11",
            Self::Int14 => "int14",
            Self::Mx1 => "mx1",
            Self::Us2 => "us2",
            Self::De2 => "de2",
            Self::De4 => "de4",
            Self::Es1 => "es1",
            Self::Fr1 => "fr1",
            Self::Pl3 => "pl3",
            Self::Ru1 => "ru1",
            Self::Ru5 => "ru5",
            Self::Tr3 => "tr3",
            Self::Tr4 => "tr4",
            Self::Tr5 => "tr5",
        }
    }
}
