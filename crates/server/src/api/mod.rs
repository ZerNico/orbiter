//! Everything the UI and the server send each other. `cargo test` writes these types to
//! `apps/web/src/generated/` (ts-rs).
//!
//! Rules: struct variants only in tagged enums (no duplicate `type` keys), and every `u64`/`i64`
//! with `#[ts(type = "number")]` (ts-rs would make it `bigint`, which JSON can't carry). Each
//! `Call` variant has a `Reply` variant with the same name; the UI's client relies on it. Struct
//! fields are camelCase in JSON; a setting's unit is its suffix: `_ms`, `_s`, `_min`, `_percent`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

mod accounts;
mod loadouts;
mod rotation;
mod schedules;
mod settings;
mod views;
mod windows;

pub use accounts::*;
pub use loadouts::*;
pub use rotation::*;
pub use schedules::*;
pub use settings::*;
pub use views::*;
pub use windows::*;

/// Bumped on every breaking change to these types; the UI reloads when it differs.
pub const PROTOCOL: u32 = 14;

/// `GET /api/health`.
#[derive(Serialize, TS)]
#[ts(export)]
pub struct Health {
    pub version: String,
    pub authed: bool,
}

/// `POST /api/auth/login`: the operator password or a login code.
#[derive(Deserialize, TS)]
#[ts(export)]
pub struct LoginRequest {
    pub secret: String,
}

#[derive(Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ClientMsg {
    Call { id: u32, call: Call },
}

#[derive(Serialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ServerMsg {
    Hello {
        protocol: u32,
    },
    Reply {
        id: u32,
        reply: Reply,
    },
    Error {
        id: u32,
        error: ApiError,
    },
    Fleet {
        event: Box<FleetEvent>,
    },
    /// A topic the socket subscribed to: its value in full (`full`), then each change as a JSON
    /// Merge Patch (RFC 7386) of what this socket was last sent. A topic changes at most this
    /// often, the latest value going: `fleet` once a second, `game:<id>` 4 times a second,
    /// `details:<id>` once a second. `catalogue` ([`LoadoutCatalogue`]) never changes.
    Topic {
        topic: String,
        full: bool,
        #[ts(type = "unknown")]
        patch: serde_json::Value,
    },
}

/// The `fleet` topic: every account in summary, by id, and their order.
#[derive(Serialize, TS)]
#[ts(export)]
pub struct FleetView {
    pub ids: Vec<String>,
    pub accounts: std::collections::BTreeMap<String, AccountView>,
}

/// A `game:<id>` topic: the account's game and stats in full, while there are any.
#[derive(Serialize, TS)]
#[ts(export)]
pub struct LiveView {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub game: Option<GameView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stats: Option<StatsView>,
}

/// A `details:<id>` topic: what only the settings show of the account's game.
#[derive(Serialize, TS)]
#[ts(export)]
pub struct DetailsView {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub details: Option<GameDetails>,
}

#[derive(Deserialize, TS)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum Call {
    /// The topics this socket shows now (see `ServerMsg::Topic`), replacing those before: one
    /// new to it comes in full, one left out is no longer sent.
    Subscribe {
        topics: Vec<String>,
    },
    CreateAccount {
        account: AccountInput,
    },
    UpdateAccount {
        id: String,
        account: AccountInput,
    },
    DeleteAccount {
        id: String,
    },
    /// Logs in to the game; with `startOnConnect` the bot starts too.
    ConnectAccount {
        id: String,
    },
    DisconnectAccount {
        id: String,
    },
    /// Starts the bot, connecting first if needed.
    StartAccount {
        id: String,
    },
    /// Stops the bot; the account stays connected.
    StopAccount {
        id: String,
    },
    /// Starts the account's session stats over.
    ResetStats {
        id: String,
    },
    /// Clears the session's deaths, their count and list; the other stats stay.
    ResetDeaths {
        id: String,
    },
    /// The account's death replays.
    DeathReplays {
        id: String,
    },
    /// A condition written as text (Custom Events' "Condition as text"), read back.
    ParseCondition {
        text: String,
    },
    /// Something about the account's group, by hand.
    Group {
        id: String,
        action: GroupAction,
    },
    /// An in-game group of these accounts (one game server's), the first leading: it invites
    /// the others, and they take its invite.
    FormGroup {
        ids: Vec<String>,
    },
    /// The group the account leads kept together (formed again when one drops out), or not.
    KeepGroup {
        id: String,
        keep: bool,
    },
    /// Another of the fleet's accounts into the group `id` leads: invited, and it takes it.
    AddToGroup {
        id: String,
        account: String,
    },
    /// Everyone out of the group `id` leads: the others kicked, the fleet's accounts leaving.
    DisbandGroup {
        id: String,
    },
    /// A kept player's name looked up now: the fleet's accounts, the ships in view, then the
    /// website. The name stays as it was if none knows it.
    RefreshPlayerName {
        profile: String,
        player: u32,
    },
    /// Flies the hero to a place on its map.
    MoveHero {
        id: String,
        x: i32,
        y: i32,
    },
    /// One of the live map's menu actions.
    MapAction {
        id: String,
        action: MapAction,
    },
    /// What a template would put on the account's ship now (its last known fit and items).
    PreviewLoadout {
        id: String,
        template: LoadoutTemplate,
    },
    /// The flown ship's fit (configs 1 and 2) saved in the library as a template named after the
    /// ship (replacing one of that name), and the account's profile pointed at it.
    CaptureLoadout {
        id: String,
    },
    /// Flies to the home map's quest giver and opens it (the bot running).
    VisitQuestGiver {
        id: String,
    },
    /// Takes a quest on offer (at a quest giver): the urgent one, or one of the list.
    AcceptQuest {
        id: String,
        quest: i32,
        urgent: bool,
    },
    /// Gives up a running quest (`QuestCancelRequest`): its slot free again.
    CancelQuest {
        id: String,
        quest: i32,
    },
    /// Logs out, makes this hangar the active one and logs back in.
    SwitchHangar {
        id: String,
        hangar: i32,
    },
    /// Gives an account another profile; a running bot uses it from its next tick.
    SetAccountProfile {
        id: String,
        profile: String,
    },
    /// A new account group, last in the order.
    CreateAccountGroup {
        name: String,
        colour: String,
    },
    /// Renames a group or gives it another colour.
    UpdateAccountGroup {
        group: AccountGroup,
    },
    /// Deletes a group; its accounts become ungrouped.
    DeleteAccountGroup {
        id: String,
    },
    /// The groups in this order (every group's id).
    ReorderAccountGroups {
        ids: Vec<String>,
    },
    /// Puts accounts in a group, or (`null`) in none.
    SetAccountGroup {
        ids: Vec<String>,
        group: Option<String>,
    },
    /// The accounts in this order (every account's id), as dragged in the Fleet.
    ReorderAccounts {
        ids: Vec<String>,
    },
    /// A bulk action on these accounts; the reply says what was done.
    Bulk {
        ids: Vec<String>,
        action: BulkAction,
    },
    /// A new profile: a copy of `from`, or the defaults.
    CreateProfile {
        name: String,
        from: Option<String>,
    },
    /// Renames a profile; its accounts keep it.
    RenameProfile {
        name: String,
        to: String,
    },
    /// Deletes a profile no account uses; the last one stays.
    DeleteProfile {
        name: String,
    },
    /// Creates or replaces a schedule.
    SaveSchedule {
        name: String,
        schedule: Schedule,
    },
    RenameSchedule {
        name: String,
        to: String,
    },
    DeleteSchedule {
        name: String,
    },
    /// Creates or replaces an Auto Rotation plan.
    SaveRotationPlan {
        name: String,
        plan: RotationPlan,
    },
    /// Renames a plan; the accounts on it follow.
    RenameRotationPlan {
        name: String,
        to: String,
    },
    /// Deletes a plan; the accounts on it stop routing.
    DeleteRotationPlan {
        name: String,
    },
    /// The account's plan, its Start/Stop and its ships.
    SetAccountRotation {
        id: String,
        rotation: AccountRotation,
    },
    /// !primetime / !farming: that mode over the window and the rules for the plan's hold, the
    /// bot started if it's stopped and the account says so.
    ShipCommand {
        id: String,
        mode: RotationMode,
    },
    /// The hour the account's gates done for the day open again.
    SetDailyReset {
        id: String,
        reset: DailyReset,
    },
    /// Forgets the timer of a gate rule's gate for the account, so it's due again now.
    ResetGateTimer {
        id: String,
        kind: RuleKind,
    },
    /// Saves a profile's settings; running bots use them from their next tick. With `revision`,
    /// refused when the profile changed since (a stale copy).
    UpdateProfile {
        name: String,
        profile: Box<Profile>,
        #[serde(default)]
        #[ts(optional, type = "number")]
        revision: Option<u64>,
    },
    /// Changes only these settings of a profile, the rest as they are now.
    PatchProfile {
        name: String,
        set: Vec<ProfileSet>,
    },
    /// A new loadout template; its name not taken.
    CreateLoadout {
        template: LoadoutTemplate,
    },
    /// Replaces the template `name`; a new name renames it, the profiles on it following.
    UpdateLoadout {
        name: String,
        template: LoadoutTemplate,
    },
    /// Deletes a template; the profiles on it are left with the server-saved profile.
    DeleteLoadout {
        name: String,
    },
    /// The captcha solver's settings. Without `apiKey` the saved key stays. `apiUrl`: a
    /// YesCaptcha-compatible API instead of YesCaptcha's, empty for YesCaptcha.
    SaveCaptcha {
        enabled: bool,
        provider: CaptchaProvider,
        api_key: Option<String>,
        api_url: String,
    },
    /// A key's balance at YesCaptcha or `apiUrl` (Test key), the saved key's without `apiKey`.
    TestCaptchaKey {
        api_key: Option<String>,
        api_url: String,
    },
    /// Account backup's Save, as a file: every account with a saved password, with its proxy
    /// and group, sealed with `password`.
    ExportAccounts {
        password: String,
    },
    /// Account backup's Restore, first: the groups a backup file holds.
    ReadBackup {
        file: String,
        password: String,
    },
    /// Restore: the accounts of a backup file's `groups` (their keys). Missing accounts are
    /// added, those of the same name updated (login, proxy, settings, group; the session kept
    /// while the login is the same, the proxy when the file has none). Nothing is removed and
    /// accounts not offline are skipped. A group is matched by name, or added.
    ImportAccounts {
        file: String,
        password: String,
        groups: Vec<String>,
    },
    /// Redeems a voucher code on every account in the game, as each one's Vouchers window does.
    RedeemVoucherAll {
        code: String,
    },
    /// NaNaClient's settings; without `key` the saved key stays, an empty one removes it.
    SaveNana {
        path: String,
        key: Option<String>,
    },
    /// NaNaClient's download for the server's machine.
    NanaDownload {},
    /// Opens (or closes) NaNaClient on account `id`'s session; the bot plays on.
    WatchGame {
        id: String,
        open: bool,
    },
    /// Connects through a proxy to DarkOrbit (Test); without `password`, account `id`'s saved
    /// one.
    TestProxy {
        id: Option<String>,
        proxy: ProxyInput,
    },
    /// The Train Builder's Apply to clan: every account on the profile that's in the game
    /// searches for its "Clan name or tag" and applies to the exact match, at once.
    ApplyToClan {
        profile: String,
    },
    /// Asks the server for the clan record (the Clan Credit Sender's Refresh roster).
    RefreshClan {
        id: String,
    },
    /// An In-Game Window as the account's game last said it.
    GameWindow {
        id: String,
        window: GameWindow,
    },
    /// Does something in an In-Game Window, once.
    WindowAction {
        id: String,
        action: WindowAction,
    },
    /// The Events window's pages for an account in the game.
    EventPages {
        id: String,
    },
    /// An Events page's button (`refresh`, `query`, `ships`, `rewards`): asks the game.
    EventAction {
        id: String,
        event: String,
        action: String,
    },
}

#[derive(Serialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum Reply {
    Subscribe {},
    CreateAccount {
        id: String,
    },
    UpdateAccount {},
    DeleteAccount {},
    ConnectAccount {},
    DisconnectAccount {},
    StartAccount {},
    StopAccount {},
    ResetStats {},
    ResetDeaths {},
    /// When each was saved, unix seconds, newest first; each is
    /// `/api/recordings/<id>-death-<seconds>.rec` (and `.log`).
    DeathReplays {
        #[ts(type = "number[]")]
        saved: Vec<u64>,
    },
    ParseCondition {
        parsed: ParsedCondition,
    },
    MoveHero {},
    MapAction {},
    Group {},
    FormGroup {},
    KeepGroup {},
    AddToGroup {},
    DisbandGroup {},
    RefreshPlayerName {
        name: String,
    },
    RefreshClan {},
    /// The template captured, by name.
    CaptureLoadout {
        name: String,
    },
    /// What the template would give the account now; none before its fit is known.
    PreviewLoadout {
        preview: Option<LoadoutPreview>,
    },
    VisitQuestGiver {},
    AcceptQuest {},
    CancelQuest {},
    SwitchHangar {},
    SetAccountProfile {},
    CreateAccountGroup {
        id: String,
    },
    UpdateAccountGroup {},
    DeleteAccountGroup {},
    ReorderAccountGroups {},
    SetAccountGroup {},
    ReorderAccounts {},
    /// A report, like `3 started` or `2/3 set to NPC Killer - 1 refused`.
    Bulk {
        report: String,
    },
    CreateProfile {},
    RenameProfile {},
    DeleteProfile {},
    UpdateProfile {},
    PatchProfile {},
    SaveSchedule {},
    RenameSchedule {},
    DeleteSchedule {},
    SaveRotationPlan {},
    RenameRotationPlan {},
    DeleteRotationPlan {},
    SetAccountRotation {},
    ShipCommand {},
    SetDailyReset {},
    ResetGateTimer {},
    CreateLoadout {},
    UpdateLoadout {},
    DeleteLoadout {},
    SaveCaptcha {},
    /// `null`: the key works, but no balance was reported.
    TestCaptchaKey {
        balance: Option<f64>,
    },
    /// The backup file's text, for the UI to download, and how many accounts it holds.
    ExportAccounts {
        file: String,
        accounts: u32,
    },
    ReadBackup {
        groups: Vec<BackupGroup>,
    },
    /// How many accounts were added and updated, and the names of those skipped (not offline).
    ImportAccounts {
        added: u32,
        updated: u32,
        skipped: Vec<String>,
    },
    /// Each account in the game and what the website answered.
    RedeemVoucherAll {
        outcomes: Vec<VoucherOutcome>,
    },
    SaveNana {},
    NanaDownload {
        version: String,
        url: String,
    },
    WatchGame {},
    /// The proxy works: the address DarkOrbit sees (`null` if the lookup failed) and how long
    /// the tunnel took to open.
    TestProxy {
        ip: Option<String>,
        ms: u32,
    },
    /// Each account on the profile and how its application went.
    ApplyToClan {
        outcomes: Vec<ClanOutcome>,
    },
    GameWindow {
        view: Box<WindowView>,
    },
    WindowAction {},
    EventPages {
        pages: Vec<EventPage>,
    },
    EventAction {},
}

#[derive(Serialize, TS, Debug, PartialEq)]
#[ts(export)]
pub struct ApiError {
    pub message: String,
}

impl ApiError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// The settings: a snapshot when the socket opens, then each change. The accounts are the
/// `fleet` topic's.
#[derive(Serialize, TS, Clone)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum FleetEvent {
    Snapshot {
        profiles: Vec<NamedProfile>,
        schedules: Vec<NamedSchedule>,
        rotation_plans: Vec<NamedRotationPlan>,
        /// The items Auto Upgrade knows the costs of.
        upgrade_targets: Vec<UpgradeTarget>,
        /// The quests seen (status and progress left out).
        quests: Vec<QuestView>,
        /// The loadout templates, shared by every account.
        loadouts: Vec<LoadoutTemplate>,
        captcha: CaptchaView,
        nana: NanaView,
        /// The account groups, in their order.
        groups: Vec<AccountGroup>,
    },
    /// The quests seen, whenever one is new or better known.
    Quests { quests: Vec<QuestView> },
    /// The account groups, whenever one changes.
    AccountGroups { groups: Vec<AccountGroup> },
    /// The profiles, whenever one changes.
    Profiles { profiles: Vec<NamedProfile> },
    /// The schedules, whenever one changes.
    Schedules { schedules: Vec<NamedSchedule> },
    /// The Auto Rotation plans, whenever one changes.
    RotationPlans { plans: Vec<NamedRotationPlan> },
    /// The loadout templates, whenever one changes.
    Loadouts { loadouts: Vec<LoadoutTemplate> },
    /// The captcha solver's settings, whenever they change.
    Captcha { captcha: CaptchaView },
    /// NaNaClient's settings, whenever they change.
    Nana { nana: NanaView },
}

/// NaNaClient's settings, for every account.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NanaView {
    /// The client's executable.
    pub path: String,
    /// A licence key is saved (it's never sent back).
    pub has_key: bool,
    /// The server runs on the user's computer (the desktop app), where the client's window can
    /// open; elsewhere (headless, Docker) NaNaClient isn't offered.
    pub available: bool,
}

/// Who solves the captcha a login may meet.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[ts(export)]
pub enum CaptchaProvider {
    YesCaptcha,
    /// A window on this PC, for someone to solve.
    #[default]
    Manual,
}

impl CaptchaProvider {
    /// The solver's name, as shown.
    pub fn name(self) -> &'static str {
        match self {
            Self::YesCaptcha => "YesCaptcha",
            Self::Manual => "Manual (your browser)",
        }
    }
}

/// The captcha solver's settings, for every account.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CaptchaView {
    /// Solve captchas during login.
    pub enabled: bool,
    pub provider: CaptchaProvider,
    /// An API key is saved (it's never sent back).
    pub has_key: bool,
    /// A YesCaptcha-compatible API used instead of YesCaptcha. Empty for YesCaptcha.
    pub api_url: String,
    /// Manual is available: the desktop app, which can open a window.
    pub manual: bool,
}

/// A `_percent` setting as a share of 1.
pub fn fraction(percent: u32) -> f64 {
    f64::from(percent) / 100.0
}

/// A profile name that's set: none for an empty or blank one.
pub fn named(profile: &Option<String>) -> Option<&str> {
    profile.as_deref().filter(|p| !p.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_labels() {
        let labels: Vec<&str> = RuleKind::ALL.iter().map(|k| k.label()).collect();
        assert_eq!(
            labels,
            [
                "Urgent quest",
                "Vortex of Terrors",
                "Trinity Trials",
                "Voyager's Ascent",
                "Gauntlet of Plutus",
                "Galaxy Trek Dailies",
                "Curcubitors",
                "NPC event (any)",
                "Agatus event",
                "World boss",
                "Kristallon Apotheosis",
                "Mimesis Mutiny",
                "Deep Space Echoes",
                "Galaxy Gates",
                "Vortex of Greed",
                "Daily Quests",
                "Fiesta Gate",
            ]
        );
    }

    /// `all` has `count` values, each once.
    fn each_once<T: PartialEq + std::fmt::Debug>(all: &[T], count: usize) {
        assert_eq!(all.len(), count, "{all:?}");
        for (i, a) in all.iter().enumerate() {
            assert!(!all[..i].contains(a), "{a:?} twice");
        }
    }

    #[test]
    fn every_all_list_holds_each_variant_once() {
        // Each match names every variant: a new one doesn't compile here until it's counted,
        // and then its `ALL` is short.
        each_once(
            &TrekQuest::ALL,
            match TrekQuest::Login {
                TrekQuest::Login
                | TrekQuest::TravelDistance
                | TrekQuest::Endurance
                | TrekQuest::NpcDamage
                | TrekQuest::Rockets
                | TrekQuest::CargoBoxes
                | TrekQuest::LaserAmmo
                | TrekQuest::Mines
                | TrekQuest::Assembly
                | TrekQuest::PermitPlus
                | TrekQuest::Permits
                | TrekQuest::Ggeu
                | TrekQuest::DseDamage
                | TrekQuest::VogDamage
                | TrekQuest::AbgGates
                | TrekQuest::DzkGates => 16,
            },
        );
        each_once(
            &Formation::ALL,
            match Formation::Standard {
                Formation::Standard
                | Formation::Turtle
                | Formation::Arrow
                | Formation::Lance
                | Formation::Star
                | Formation::Pincer
                | Formation::DoubleArrow
                | Formation::Diamond
                | Formation::Chevron
                | Formation::Moth
                | Formation::Crab
                | Formation::Heart
                | Formation::Barrage
                | Formation::Bat
                | Formation::Ring
                | Formation::Drill
                | Formation::Veteran
                | Formation::Dome
                | Formation::Wheel
                | Formation::X
                | Formation::Wavy => 21,
            },
        );
        each_once(
            &SellOre::ALL,
            match SellOre::Prometium {
                SellOre::Prometium
                | SellOre::Endurium
                | SellOre::Terbium
                | SellOre::Prometid
                | SellOre::Duranium
                | SellOre::Promerium
                | SellOre::Seprom
                | SellOre::Osmium => 8,
            },
        );
        each_once(
            &SkylabModule::ALL,
            match SkylabModule::PrometiumCollector {
                SkylabModule::PrometiumCollector
                | SkylabModule::EnduriumCollector
                | SkylabModule::TerbiumCollector
                | SkylabModule::StorageModule
                | SkylabModule::SolarModule
                | SkylabModule::BaseModule
                | SkylabModule::PrometidRefinery
                | SkylabModule::DuraniumRefinery
                | SkylabModule::PromeriumRefinery
                | SkylabModule::XenoModule
                | SkylabModule::SepromRefinery => 11,
            },
        );
        // All but the tests' own gate.
        each_once(
            &RuleKind::ALL,
            match RuleKind::UrgentQuest {
                RuleKind::UrgentQuest
                | RuleKind::VortexOfTerror
                | RuleKind::TrinityTrials
                | RuleKind::VoyagersAscent
                | RuleKind::GauntletOfPlutus
                | RuleKind::GalaxyTrek
                | RuleKind::Curcubitors
                | RuleKind::NpcEvent
                | RuleKind::AgatusEvent
                | RuleKind::WorldBoss
                | RuleKind::KristallonApotheosis
                | RuleKind::MimesisMutiny
                | RuleKind::DeepSpaceEchoes
                | RuleKind::GalaxyGates
                | RuleKind::VortexOfGreed
                | RuleKind::DailyQuests
                | RuleKind::FiestaGate
                | RuleKind::TestGate => 17,
            },
        );
    }

    #[test]
    fn quest_progress_crosses_as_a_number() {
        let decl = QuestConditionView::decl(&ts_rs::Config::default());
        assert!(decl.contains("progress: number, goal: number"), "{decl}");
    }

    #[test]
    fn a_profile_with_zones_comes_through_a_call() {
        // As the UI sends it: zones keyed by map id, which JSON makes a string.
        let mut profile = Profile::default();
        profile.preferred.insert(7, ZoneGrid::default());
        let json =
            serde_json::json!({ "type": "UpdateProfile", "name": "default", "profile": profile });
        assert!(json.to_string().contains("\"7\""));
        let Call::UpdateProfile { profile: back, .. } = serde_json::from_value(json).unwrap()
        else {
            panic!("not an UpdateProfile");
        };
        assert_eq!(*back, profile);
    }
}
