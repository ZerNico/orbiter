//! The clan as the game tells of it: the clan record (info, members, ranks, news, diplomacy,
//! applications; kick, payout, accept, remove, leave), the bases overview and their log, and the
//! search (find a clan, apply). All in-game packets; none of it is pushed, so each is asked for.
//!
//! The game client asks for the record (`LoginInitClanRequest`) each time its clan window's
//! info tab shows, and nothing else for it: the server answers with the whole record
//! (`LoginInitClanCommand`), or, out of a clan, with the applications sent
//! (`LoginInitMyApplyCommand`). Each map is a new connection, so the record, the bases and
//! their log are carried to the next one ([`Clan::carried`]) and read again from there. They're
//! saved too ([`Saved`]), so after a restart the pages show them at once, as the game client shows
//! its cached record, while the server takes its minute or two to answer.

use std::collections::BTreeMap;

use orbiter_protocol::Message;
use serde::{Deserialize, Serialize};

use super::world::Ms;

/// The clan right to let applicants in.
pub const HIRE: &str = "hiremember";
/// The clan right to remove a member.
pub const FIRE: &str = "firemember";
/// The clan right to pay out of the treasury.
pub const PAYOUT: &str = "payout";

/// How often each may be asked: the record (the whole clan, its size growing with it), the
/// bases overview, a page of the bases log. The game answers the bases at once, the record
/// a minute or two later (see `CLAN_NO_ANSWER`).
pub const RECORD_EVERY: Ms = 5_000;
pub const BASES_EVERY: Ms = 2_000;
pub const LOG_EVERY: Ms = 2_000;
/// An action unanswered this long is given up on, so another can go.
pub const ANSWER_WITHIN: Ms = 10_000;
/// How many clans a search lists.
const SEARCH_PAGE: i32 = 20;

/// When something was read, on the account's clock ([`Ms`]): below zero when read before the
/// clock started (restored after a restart, see [`Saved`]).
pub type Read = i64;

/// What the game said of the clan, and what was asked of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clan {
    pub record: Option<ClanRecord>,
    /// The server said this account is in no clan (`LoginInitMyApplyCommand`).
    pub clanless: bool,
    /// The answer to the last payout (`PayoutClanCommand`), for the Clan Credit Sender.
    pub payout: Option<PayoutAnswer>,
    pub bases: Option<Bases>,
    pub log: Option<BaseLog>,
    /// The last search sent: what was looked up, when.
    pub searched: Option<(String, Ms)>,
    /// Its answer (`ClanFilterSearchInfoCommand`): what was looked up, and the clans.
    pub found: Option<(String, Vec<Found>)>,
    /// The action awaiting its answer.
    pub asked: Option<(Ask, Ms)>,
    /// How the last action went: what, refused or not, when.
    pub last: Option<(String, bool, Ms)>,
    pub record_asked: Option<Ms>,
    pub bases_asked: Option<Ms>,
    pub log_asked: Option<Ms>,
}

/// An account's clan as saved (`clan/<id>.json`), so a restart shows it at once while it's
/// read again: what [`Clan::carried`] keeps, read at unix ms. Not kept out of a clan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub record: Option<ClanRecord>,
    pub bases: Option<Bases>,
    pub log: Option<BaseLog>,
}

impl Saved {
    /// Every time moved by `by` ms.
    fn shift(&mut self, by: i64) {
        let times = [
            self.record.as_mut().map(|r| &mut r.at),
            self.bases.as_mut().map(|b| &mut b.at),
            self.log.as_mut().map(|l| &mut l.at),
        ];
        for at in times.into_iter().flatten() {
            *at += by;
        }
    }
}

/// An action that waits for the server's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Kick(i32),
    /// This account leaving its clan.
    Leave,
    Payout(i32),
    Accept(i32),
    Decline(i32),
}

/// The clan record (`ClanAllInfoCommand`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClanRecord {
    /// When it was read, on the account's clock (see [`Read`]).
    pub at: Read,
    pub id: i32,
    pub name: String,
    pub tag: String,
    pub company: i32,
    pub leader: String,
    pub leader_id: i32,
    pub member_count: i32,
    pub ranking: i32,
    pub credits: i64,
    pub tax: i32,
    pub founded: String,
    pub teamspeak: String,
    pub description: String,
    pub members: Vec<ClanMember>,
    pub ranks: Vec<ClanRank>,
    pub news: Vec<News>,
    pub diplomacy: Vec<Diplomacy>,
    pub applications: Vec<Application>,
}

/// A member: their rank (`ranksId`, a [`ClanRank`]'s id), the most they can be paid out
/// (`maxPayout`), and where they were when the record was taken.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClanMember {
    pub user_id: i32,
    pub name: String,
    pub rank_id: i32,
    pub max_payout: i32,
    pub faction: i32,
    pub ep: i64,
    pub map: String,
    pub joined: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClanRank {
    pub id: i32,
    pub name: String,
    pub rights: Vec<String>,
}

/// What a news entry tells, by its `type` and `context` keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewsKind {
    MemberLeft,
    LeaderChanged,
    WarDeclared,
    WarEnded,
    Message,
    Other,
}

impl NewsKind {
    /// A member's own news, else by its text key.
    fn of(kind: &str, context: &str) -> Self {
        if kind == "user" {
            return Self::Message;
        }
        match context {
            "success_clan_left" => Self::MemberLeft,
            "info_clan_changeLeader" => Self::LeaderChanged,
            "diplo_declare_war_info" | "diplo_declare_war_info2" => Self::WarDeclared,
            "diplo_stop_war_msg" | "diplo_stop_war_msg2" => Self::WarEnded,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct News {
    pub id: i32,
    pub kind: NewsKind,
    pub context: String,
    pub clan_name: String,
    pub user_name: String,
    pub date: String,
}

impl News {
    /// Who it's about: the server puts the player of a leave or a leader
    /// change in `clanName`, and the other clan of a war in `userName`.
    pub fn subject(&self) -> &str {
        match self.kind {
            NewsKind::MemberLeft | NewsKind::LeaderChanged => &self.clan_name,
            NewsKind::WarDeclared | NewsKind::WarEnded => &self.user_name,
            NewsKind::Message => "",
            NewsKind::Other if self.user_name.is_empty() => &self.clan_name,
            NewsKind::Other => &self.user_name,
        }
    }
}

/// A relation with another clan (`ClanDiploInfoCommand`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Diplomacy {
    pub id: i32,
    pub clan: String,
    pub kind: i32,
    pub description: String,
    pub since: String,
    pub days_left: i32,
}

impl Diplomacy {
    /// `Diplomacy.typeName`.
    pub fn type_name(&self) -> String {
        match self.kind {
            1 => "Ally".into(),
            2 => "NAP".into(),
            3 => "War".into(),
            k => k.to_string(),
        }
    }
}

/// A player asking to join (`ClanApplyInfoCommand`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Application {
    pub id: i32,
    pub name: String,
    pub company: i32,
    pub level: i32,
    pub ep: i64,
    pub message: String,
    pub date: String,
}

/// A payout's answer: paid or refused (with the server's reason), to whom and how much as the
/// tax log says, when.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PayoutAnswer {
    pub ok: bool,
    pub user_id: i32,
    pub credits: i64,
    pub error: String,
    pub at: Ms,
}

/// The clan's battle stations (`ClanBattleStationInfoCommand`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bases {
    pub at: Read,
    pub stations: i32,
    pub all: i32,
    pub most_at_once: i32,
    pub destroyed: i32,
    pub owned_longest: String,
    pub list: Vec<Station>,
}

/// One station (`BattleStationOverviewInfoCommand`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Station {
    pub id: i32,
    pub name: String,
    pub map: String,
    pub deflector_on: bool,
    pub deflector_s: i32,
    pub modules: i32,
    pub max_modules: i32,
    pub honour: f32,
    pub xp: f32,
    pub damage: f32,
}

impl Station {
    /// The map's owner by its number (`Station.faction`); border maps too.
    pub fn faction(&self) -> &'static str {
        (self.map.split('-').next())
            .and_then(|f| f.parse().ok())
            .and_then(super::company::name)
            .unwrap_or("–")
    }
}

/// The bases log loaded so far, newest first (`BattleStationHistoryListCommand`), of how many.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BaseLog {
    pub at: Read,
    pub total: i32,
    pub entries: Vec<LogEntry>,
}

impl BaseLog {
    pub fn more(&self) -> bool {
        (self.entries.len() as i32) < self.total
    }
}

/// One event of the log; `values` is the server's JSON object of details.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub kind: String,
    pub date: String,
    pub station: String,
    pub map: String,
    pub user: String,
    pub opponent: String,
    pub build_s: i32,
    pub values: BTreeMap<String, String>,
}

impl LogEntry {
    fn value(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    fn seconds(&self, key: &str, default: i64) -> i64 {
        self.values
            .get(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }

    /// `DEFLECTOR_OFF` as `Deflector Off`.
    pub fn label(&self) -> String {
        words(&self.kind)
    }

    /// The date without the fraction of a second.
    pub fn when(&self) -> &str {
        match self.date.rfind('.') {
            Some(i) if i > 0 => &self.date[..i],
            _ => &self.date,
        }
    }

    /// The details per event type; one not known shows its raw values.
    pub fn details(&self) -> String {
        match self.kind.as_str() {
            "DEFLECTOR_OFF" => format!("Down {}", hours(self.seconds("downTimeSeconds", 0))),
            "BUILD_START" => format!(
                "Build {}",
                hours(self.seconds("buildSeconds", i64::from(self.build_s)))
            ),
            "DESTROYED" => {
                if !self.opponent.is_empty() {
                    format!("by {}", self.opponent)
                } else if self.value("clan").is_empty() {
                    String::new()
                } else {
                    format!("by clan #{}", self.value("clan"))
                }
            }
            "MODULE_REPLACED" => {
                let mut parts = Vec::new();
                if let Some(slot) = self.slot() {
                    parts.push(slot);
                }
                let old = module(self.value("oldModuleType"), self.value("oldModuleLevel"));
                let new = module(self.value("newModuleType"), self.value("newModuleLevel"));
                match (old.is_empty(), new.is_empty()) {
                    (false, false) => parts.push(format!("{old} → {new}")),
                    (true, false) => parts.push(new),
                    (false, true) => parts.push(old),
                    (true, true) => {}
                }
                if !self.value("oldOwner").is_empty() {
                    parts.push(format!("Old Owner ID {}", self.value("oldOwner")));
                }
                parts.join(" · ")
            }
            "EMERGENCY_REPAIR" => self.slot().unwrap_or_default(),
            _ => (self.values.iter())
                .filter(|(k, _)| *k != "newItemId" && *k != "oldItemId")
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(" · "),
        }
    }

    fn slot(&self) -> Option<String> {
        let slot = self.seconds("slot", -1);
        (slot >= 0).then(|| format!("Slot {slot}"))
    }
}

/// `DEFLECTOR_OFF` as `Deflector Off`.
fn words(key: &str) -> String {
    (key.to_lowercase().split('_'))
        .filter(|w| !w.is_empty())
        .map(super::fmt::capital)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `module_hull` at level 4 as `Hull Lv4`.
fn module(kind: &str, level: &str) -> String {
    let kind = words(kind.strip_prefix("module_").unwrap_or(kind));
    match (kind.is_empty(), level.is_empty()) {
        (true, _) => String::new(),
        (false, true) => kind,
        (false, false) => format!("{kind} Lv{level}"),
    }
}

/// `2h 05m`, `41m`, `0m`.
fn hours(s: i64) -> String {
    if s <= 0 {
        return "0m".into();
    }
    let (h, m) = (s / 3600, s % 3600 / 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

/// A clan a search found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub id: i32,
    pub tag: String,
    pub name: String,
    pub leader: String,
    pub members: i32,
}

impl ClanRecord {
    pub fn member(&self, user_id: i32) -> Option<&ClanMember> {
        self.members.iter().find(|m| m.user_id == user_id)
    }

    pub fn rank(&self, id: i32) -> Option<&ClanRank> {
        self.ranks.iter().find(|r| r.id == id)
    }

    /// A member's rank's name, or `-`.
    pub fn rank_name(&self, rank_id: i32) -> &str {
        self.rank(rank_id).map_or("–", |r| &r.name)
    }

    /// Whether a member holds a right: the leader holds every one.
    pub fn has_right(&self, user_id: i32, right: &str) -> bool {
        user_id == self.leader_id
            || (self.member(user_id))
                .and_then(|m| self.rank(m.rank_id))
                .is_some_and(|r| r.rights.iter().any(|x| x == right))
    }

    pub fn can_payout(&self, user_id: i32) -> bool {
        self.has_right(user_id, PAYOUT)
    }

    /// The news of these kinds, as listed.
    pub fn news_of(&self, kinds: &[NewsKind]) -> impl Iterator<Item = &News> {
        self.news.iter().filter(|n| kinds.contains(&n.kind))
    }

    pub fn read(all: &orbiter_protocol::ClanAllInfoCommand, now: Ms) -> Self {
        let info = all.clanInfoCommand.as_deref();
        let text = |f: fn(&orbiter_protocol::ClanInfoCommand) -> &String| {
            info.map_or_else(String::new, |i| f(i).clone())
        };
        let apply = all.clanApplyInfoListCommand.as_deref();
        Self {
            at: now as Read,
            id: info.map_or(0, |i| i.clanId),
            name: text(|i| &i.clanName),
            tag: text(|i| &i.clanTag),
            company: info.map_or(0, |i| i.company),
            leader: text(|i| &i.clanLeaderName),
            leader_id: info.map_or(0, |i| i.clanLeaderId),
            member_count: info.map_or(0, |i| i.memberCount),
            ranking: info.map_or(0, |i| i.ranking),
            credits: info.map_or(0, |i| i.clanCredits),
            tax: info.map_or(0, |i| i.taxRate),
            founded: text(|i| &i.insertDate),
            teamspeak: text(|i| &i.teamspeakAdd),
            description: text(|i| &i.clanDesc),
            members: members(&all.clanMemberInfoCommandList),
            ranks: (all.clanRankInfoCommands.iter().flatten())
                .map(|r| ClanRank {
                    id: r.rankId,
                    name: r.rankName.clone(),
                    rights: r.rights.clone(),
                })
                .collect(),
            news: (all.clanNewsInfoCommands.iter().flatten())
                .map(|n| News {
                    id: n.clanNewsId,
                    kind: NewsKind::of(&n.r#type, &n.context),
                    context: n.context.clone(),
                    clan_name: n.clanName.clone(),
                    user_name: n.userName.clone(),
                    date: n.insertDate.clone(),
                })
                .collect(),
            diplomacy: (all.clanDiploInfoCommands.iter().flatten())
                .map(|d| Diplomacy {
                    id: d.cdiId,
                    clan: d.clanName.clone(),
                    kind: d.diploType,
                    description: d.desc.clone(),
                    since: d.insertDate.clone(),
                    days_left: d.daysLeft,
                })
                .collect(),
            applications: (apply.iter().flat_map(|a| a.applyClanInfoCommandList.iter()))
                .flatten()
                .map(|a| Application {
                    id: a.clanApplyId,
                    name: a.userName.clone(),
                    company: a.company,
                    level: a.level,
                    ep: a.EP,
                    message: a.applyDesc.clone(),
                    date: a.insertDate.clone(),
                })
                .collect(),
        }
    }
}

fn members<T: std::ops::Deref<Target = orbiter_protocol::ClanMemberInfoCommand>>(
    list: &[Option<T>],
) -> Vec<ClanMember> {
    (list.iter().flatten())
        .map(|m| ClanMember {
            user_id: m.userId,
            name: m.name.clone(),
            rank_id: m.ranksId,
            max_payout: m.maxPayout,
            faction: m.faction,
            ep: m.ep,
            map: m.mapName.clone(),
            joined: m.insertDate.clone(),
        })
        .collect()
}

/// How [`Clan::last`] starts when the server refused to let this account leave.
pub const LEAVE_REFUSED: &str = "refused: leaving the clan";

/// The server's reason for a refusal, as its text key.
fn reason(error: Option<&orbiter_protocol::BaseStackCommand>) -> String {
    error.map_or_else(String::new, |e| e.stringBasekey.clone())
}

impl Clan {
    /// What the next connection starts with: what was read, not what was asked.
    pub fn carried(&self) -> Self {
        Self {
            record: self.record.clone(),
            clanless: self.clanless,
            bases: self.bases.clone(),
            log: self.log.clone(),
            ..Self::default()
        }
    }

    /// When what's worth saving was last read, and whether out of a clan: a change is saved.
    pub fn read_stamp(&self) -> (Option<Read>, Option<Read>, Option<Read>, bool) {
        (
            self.record.as_ref().map(|r| r.at),
            self.bases.as_ref().map(|b| b.at),
            self.log.as_ref().map(|l| l.at),
            self.clanless,
        )
    }

    /// What's saved of it, its times as unix ms (`wall_zero`: the clock's start in unix ms);
    /// none out of a clan or with nothing read.
    pub fn saved(&self, wall_zero: i64) -> Option<Saved> {
        if self.clanless || (self.record.is_none() && self.bases.is_none() && self.log.is_none()) {
            return None;
        }
        let mut saved = Saved {
            record: self.record.clone(),
            bases: self.bases.clone(),
            log: self.log.clone(),
        };
        saved.shift(wall_zero);
        Some(saved)
    }

    /// A clan as saved, its times on a clock that started at `wall_zero` (unix ms).
    pub fn restored(mut saved: Saved, wall_zero: i64) -> Self {
        saved.shift(-wall_zero);
        Self {
            record: saved.record,
            bases: saved.bases,
            log: saved.log,
            ..Self::default()
        }
    }

    /// The whole record read (`ClanAllInfoCommand`).
    fn read_all(&mut self, all: &orbiter_protocol::ClanAllInfoCommand, now: Ms) {
        let mut record = ClanRecord::read(all, now);
        // The server answers in pairs, one without the news (seen live): that one
        // keeps the news already read.
        if record.news.is_empty()
            && let Some(old) = &self.record
        {
            record.news.clone_from(&old.news);
        }
        self.record = Some(record);
        self.clanless = false;
    }

    /// The action awaiting its answer, if asked within [`ANSWER_WITHIN`].
    pub fn awaiting(&self, now: Ms) -> Option<Ask> {
        (self.asked)
            .filter(|(_, at)| now < at + ANSWER_WITHIN)
            .map(|(a, _)| a)
    }

    fn answered(&mut self, text: String, ok: bool, now: Ms) {
        self.asked = None;
        self.last = Some((text, ok, now));
    }

    fn member_name(&self, user_id: i32) -> String {
        (self.record.as_ref())
            .and_then(|r| r.member(user_id))
            .map_or_else(|| format!("#{user_id}"), |m| m.name.clone())
    }

    fn applicant(&self, apply_id: i32) -> String {
        (self.record.as_ref())
            .and_then(|r| r.applications.iter().find(|a| a.id == apply_id))
            .map_or_else(|| format!("#{apply_id}"), |a| a.name.clone())
    }

    pub fn apply(&mut self, message: &Message, now: Ms) {
        match message {
            Message::LoginInitClanCommand(c) => {
                if let Some(all) = &c.clanAllInfoCommand {
                    self.read_all(all, now);
                }
            }
            // Accepted into a clan: its record comes along.
            Message::JoinClanCommand(c) => {
                if let Some(all) = &c.clanAllInfoCommand {
                    self.read_all(all, now);
                }
            }
            Message::LoginInitMyApplyCommand(_) => {
                self.record = None;
                self.bases = None;
                self.log = None;
                self.clanless = true;
            }
            Message::ClanMemberListCommand(list) => {
                if let Some(r) = &mut self.record {
                    r.members = members(&list.memberList);
                }
            }
            Message::PayoutClanCommand(c) => {
                let log = c.clanTaxLogCommand.as_deref();
                let answer = PayoutAnswer {
                    ok: c.success,
                    user_id: log.map_or(0, |l| l.balanceUserId),
                    credits: log.map_or(0, |l| l.credits),
                    error: reason(c.errorMsg.as_deref()),
                    at: now,
                };
                if let (Some(r), Some(info)) = (&mut self.record, &c.clanInfoCommand) {
                    r.credits = info.clanCredits;
                }
                // Ours, from the Members page; the Clan Credit Sender reads `payout`.
                if let Some(Ask::Payout(user)) = self.awaiting(now) {
                    let who = self.member_name(user);
                    let text = if answer.ok {
                        format!("paid {} to {who}", super::fmt::thousands(answer.credits))
                    } else {
                        format!("refused: paying {who} {}", answer.error)
                    };
                    self.answered(text.trim_end().into(), answer.ok, now);
                }
                self.payout = Some(answer);
            }
            Message::DeleteClanMemberCommand(c) => {
                let who = self.member_name(c.removeUserID);
                if c.success {
                    if let Some(r) = &mut self.record {
                        r.members.retain(|m| m.user_id != c.removeUserID);
                        r.member_count = r.members.len() as i32;
                    }
                    self.answered(format!("removed {who}"), true, now);
                } else {
                    let why = reason(c.errorMsg.as_deref());
                    self.answered(format!("refused: removing {who} {why}"), false, now);
                }
            }
            // Out of the clan: the server says so again with `LoginInitMyApplyCommand` (seen on
            // OpenOrbit), and joining another is blocked for 48 hours (`clan_user_2dayblock`).
            Message::LeaveClanCommand(c) => {
                if c.success {
                    self.record = None;
                    self.bases = None;
                    self.log = None;
                    self.clanless = true;
                    self.answered("left the clan".into(), true, now);
                } else {
                    let why = reason(c.errorMsg.as_deref());
                    self.answered(
                        format!("{LEAVE_REFUSED} {why}").trim_end().into(),
                        false,
                        now,
                    );
                }
            }
            Message::ApplyAcceptCommand(c) => {
                let who = self.applicant(c.applyId);
                if c.success {
                    if let Some(r) = &mut self.record {
                        r.applications.retain(|a| a.id != c.applyId);
                        if let Some(list) = &c.command {
                            r.members = members(&list.memberList);
                            r.member_count = r.members.len() as i32;
                        }
                    }
                    self.answered(format!("accepted {who}"), true, now);
                } else {
                    let why = reason(c.errorMsg.as_deref());
                    self.answered(format!("refused: accepting {who} {why}"), false, now);
                }
            }
            Message::ApplyDeclineCommand(c) => {
                let who = self.applicant(c.applyId);
                if c.success {
                    if let Some(r) = &mut self.record {
                        r.applications.retain(|a| a.id != c.applyId);
                    }
                    self.answered(format!("removed {who}'s application"), true, now);
                } else {
                    let why = reason(c.errorMsg.as_deref());
                    self.answered(format!("refused: removing {who} {why}"), false, now);
                }
            }
            Message::ClanBattleStationInfoCommand(c) => {
                self.bases = Some(Bases {
                    at: now as Read,
                    stations: c.stations,
                    all: c.allStations,
                    most_at_once: c.maxStationAtOnce,
                    destroyed: c.destroyedStations,
                    owned_longest: c.stationOwnedLongestTime.clone(),
                    list: (c.battleStationOverviewInfoCommands.iter().flatten())
                        .map(|s| Station {
                            id: s.stationId,
                            name: s.stationName.clone(),
                            map: s.mapName.clone(),
                            deflector_on: s.deflectorIsActive,
                            deflector_s: s.deflectorTime,
                            modules: s.allModuleCount,
                            max_modules: s.maxAmountOfModule,
                            honour: s.honourBonus,
                            xp: s.xpBonus,
                            damage: s.damageBonus,
                        })
                        .collect(),
                });
            }
            Message::BattleStationHistoryListCommand(c) => {
                let page: Vec<LogEntry> = (c.commandList.iter().flatten())
                    .map(|e| LogEntry {
                        kind: e.r#type.clone(),
                        date: e.date.clone(),
                        station: e.stationName.clone(),
                        map: e.mapName.clone(),
                        user: e.userName.clone(),
                        opponent: e.opponentClanName.clone(),
                        build_s: e.buildSeconds,
                        values: values(&e.values),
                    })
                    .collect();
                // The newest page replaces what's loaded; a later one goes on after it.
                let log = self.log.get_or_insert_with(BaseLog::default);
                if c.startIndex <= 0 {
                    log.entries = page;
                } else {
                    log.entries.truncate(c.startIndex as usize);
                    log.entries.extend(page);
                }
                log.total = c.total;
                log.at = now as Read;
            }
            Message::ClanFilterSearchInfoCommand(c) => {
                let clans = (c.list.iter().flatten())
                    .map(|i| Found {
                        id: i.clanId,
                        tag: i.clanTag.clone(),
                        name: i.clanName.clone(),
                        leader: i.clanLeaderName.clone(),
                        members: i.memberCount,
                    })
                    .collect();
                let lookup = self.searched.as_ref().map(|(l, _)| l.clone());
                self.found = Some((lookup.unwrap_or_default(), clans));
            }
            _ => {}
        }
    }
}

/// The log entry's details: a JSON object, each value
/// as its text; anything else is none.
fn values(json: &str) -> BTreeMap<String, String> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str(json) else {
        return BTreeMap::new();
    };
    (map.into_iter())
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| {
            let text = match v {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            };
            (k, text)
        })
        .collect()
}

pub fn record() -> Message {
    Message::LoginInitClanRequest(orbiter_protocol::LoginInitClanRequest {})
}

pub fn kick(user_id: i32) -> Message {
    Message::DeleteClanMemberRequest(orbiter_protocol::DeleteClanMemberRequest {
        removeUserID: user_id,
    })
}

pub fn leave() -> Message {
    Message::LeaveClanRequest(orbiter_protocol::LeaveClanRequest {})
}

pub fn payout(user_id: i32, amount: i32, reason: String) -> Message {
    Message::PayoutClanRequest(orbiter_protocol::PayoutClanRequest {
        payoutUserId: user_id,
        amount,
        reason,
    })
}

pub fn accept(apply_id: i32) -> Message {
    Message::ApplyAcceptRequest(orbiter_protocol::ApplyAcceptRequest { applyId: apply_id })
}

pub fn decline(apply_id: i32) -> Message {
    Message::ApplyDeclineRequest(orbiter_protocol::ApplyDeclineRequest { applyId: apply_id })
}

pub fn bases() -> Message {
    Message::ClanBattleStationInfoRequest(orbiter_protocol::ClanBattleStationInfoRequest {})
}

/// A page of the bases log from `start` (0: the newest).
pub fn log(start: i32) -> Message {
    Message::BattleStationHistoryListRequest(orbiter_protocol::BattleStationHistoryListRequest {
        startIndex: start,
    })
}

/// A search: any faction, recruiting or not, by name or tag, the
/// first page.
pub fn search(lookup: String) -> Message {
    Message::ClanFilterSearchRequest(orbiter_protocol::ClanFilterSearchRequest {
        factionType: 0,
        recruitionType: 0,
        orderType: 0,
        lookup,
        start: 0,
        memberType: 0,
        desc: true,
        range: SEARCH_PAGE,
        rankType: 0,
    })
}

/// An application, with no message.
pub fn apply_to(clan_id: i32) -> Message {
    Message::ApplyClanRequest(orbiter_protocol::ApplyClanRequest {
        message: String::new(),
        clanId: clan_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::{
        BaseStackCommand, BattleStationHistoryInfoCommand, BattleStationHistoryListCommand,
        ClanAllInfoCommand, ClanApplyInfoCommand, ClanApplyInfoListCommand, ClanDiploInfoCommand,
        ClanInfoCommand, ClanMemberInfoCommand, ClanNewsInfoCommand, ClanRankInfoCommand,
    };

    fn member(id: i32, name: &str, rank: i32) -> Option<Box<ClanMemberInfoCommand>> {
        Some(Box::new(ClanMemberInfoCommand {
            userId: id,
            name: name.into(),
            ranksId: rank,
            maxPayout: 1_000_000,
            ep: 42,
            mapName: "1-5".into(),
            ..Default::default()
        }))
    }

    fn news(kind: &str, context: &str, clan: &str, user: &str) -> Option<Box<ClanNewsInfoCommand>> {
        Some(Box::new(ClanNewsInfoCommand {
            r#type: kind.into(),
            context: context.into(),
            clanName: clan.into(),
            userName: user.into(),
            insertDate: "2026-12-01".into(),
            ..Default::default()
        }))
    }

    fn init() -> Message {
        Message::LoginInitClanCommand(orbiter_protocol::LoginInitClanCommand {
            clanAllInfoCommand: Some(Box::new(ClanAllInfoCommand {
                clanInfoCommand: Some(Box::new(ClanInfoCommand {
                    clanId: 77,
                    clanName: "Orbit".into(),
                    clanTag: "ORB".into(),
                    clanLeaderId: 1,
                    clanLeaderName: "Ann".into(),
                    clanCredits: 5_000_000,
                    memberCount: 2,
                    ..Default::default()
                })),
                clanMemberInfoCommandList: vec![member(1, "Ann", 10), member(2, "Bob", 11)],
                clanRankInfoCommands: vec![Some(Box::new(ClanRankInfoCommand {
                    rankId: 11,
                    rankName: "Officer".into(),
                    rights: vec![HIRE.into()],
                    ..Default::default()
                }))],
                clanNewsInfoCommands: vec![
                    news("system", "success_clan_left", "Cid", ""),
                    news("system", "diplo_declare_war_info2", "", "Foes"),
                    news("user", "hello all", "", "Ann"),
                    news("system", "something_new", "", ""),
                ],
                clanDiploInfoCommands: vec![Some(Box::new(ClanDiploInfoCommand {
                    clanName: "Foes".into(),
                    diploType: 3,
                    daysLeft: 4,
                    ..Default::default()
                }))],
                clanApplyInfoListCommand: Some(Box::new(ClanApplyInfoListCommand {
                    applyClanInfoCommandList: vec![Some(Box::new(ClanApplyInfoCommand {
                        clanApplyId: 900,
                        userName: "Dee".into(),
                        level: 12,
                        company: 2,
                        applyDesc: "let me in".into(),
                        ..Default::default()
                    }))],
                })),
                ..Default::default()
            })),
        })
    }

    #[test]
    fn the_record_is_read_whole() {
        let mut clan = Clan::default();
        clan.apply(&init(), 5);
        let r = clan.record.as_ref().unwrap();
        assert_eq!(
            (r.id, r.tag.as_str(), r.leader.as_str()),
            (77, "ORB", "Ann")
        );
        assert_eq!(r.members.len(), 2);
        assert_eq!(r.rank_name(11), "Officer");
        assert_eq!(r.rank_name(10), "–");
        // The leader holds every right; others by their rank.
        assert!(r.has_right(1, FIRE));
        assert!(r.has_right(2, HIRE));
        assert!(!r.has_right(2, FIRE));
        let kinds: Vec<_> = r.news.iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                NewsKind::MemberLeft,
                NewsKind::WarDeclared,
                NewsKind::Message,
                NewsKind::Other
            ]
        );
        assert_eq!(r.news[0].subject(), "Cid");
        assert_eq!(r.news[1].subject(), "Foes");
        assert_eq!(r.diplomacy[0].type_name(), "War");
        assert_eq!(r.applications[0].name, "Dee");
    }

    #[test]
    fn an_answer_without_news_keeps_the_news() {
        let mut clan = Clan::default();
        clan.apply(&init(), 5);
        // The server's second answer of a pair carries the record without the news.
        let Message::LoginInitClanCommand(mut bare) = init() else {
            unreachable!()
        };
        if let Some(all) = bare.clanAllInfoCommand.as_mut() {
            all.clanNewsInfoCommands.clear();
            all.clanMemberInfoCommandList.truncate(1);
        }
        clan.apply(&Message::LoginInitClanCommand(bare), 9);
        let r = clan.record.as_ref().unwrap();
        assert_eq!((r.members.len(), r.news.len(), r.at), (1, 4, 9));
    }

    #[test]
    fn what_is_saved_comes_back_on_another_clock_as_old_as_it_was() {
        let mut clan = Clan::default();
        clan.apply(&init(), 5_000);
        clan.apply(&page(0, 3, &["DESTROYED"]), 6_000);
        clan.asked = Some((Ask::Kick(2), 7_000));
        // Read on a clock that started at unix 1_000_000: saved at unix times.
        let saved = clan.saved(1_000_000).unwrap();
        assert_eq!(
            (
                saved.record.as_ref().map(|r| r.at),
                saved.log.as_ref().map(|l| l.at)
            ),
            (Some(1_005_000), Some(1_006_000))
        );
        let json = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&json).unwrap();
        assert_eq!(back, saved);
        // A clock started an hour later: read before it, what was read and nothing asked.
        let restored = Clan::restored(back, 4_600_000);
        assert_eq!(restored.record.as_ref().map(|r| r.at), Some(-3_595_000));
        assert_eq!(restored.log.as_ref().map(|l| l.at), Some(-3_594_000));
        let mut read = clan.carried();
        read.record.as_mut().unwrap().at = -3_595_000;
        read.log.as_mut().unwrap().at = -3_594_000;
        assert_eq!(restored, read);
        // Out of a clan, or nothing read: nothing to save.
        assert_eq!(Clan::default().saved(0), None);
        clan.apply(
            &Message::LeaveClanCommand(orbiter_protocol::LeaveClanCommand {
                success: true,
                ..Default::default()
            }),
            8_000,
        );
        assert_eq!(clan.saved(1_000_000), None);
    }

    #[test]
    fn a_clanless_answer_and_a_join_say_where_the_account_stands() {
        let mut clan = Clan::default();
        clan.apply(&init(), 5);
        // Out of a clan, the server answers the record's ask with the applications sent.
        let mine = orbiter_protocol::LoginInitMyApplyCommand::default();
        clan.apply(&Message::LoginInitMyApplyCommand(mine), 6);
        assert!(clan.clanless && clan.record.is_none());
        // Accepted: the clan's record comes with it.
        let Message::LoginInitClanCommand(c) = init() else {
            unreachable!()
        };
        let joined = orbiter_protocol::JoinClanCommand {
            clanAllInfoCommand: c.clanAllInfoCommand,
        };
        clan.apply(&Message::JoinClanCommand(joined), 7);
        assert!(!clan.clanless);
        assert_eq!(
            clan.record.as_ref().map(|r| (r.tag.as_str(), r.at)),
            Some(("ORB", 7))
        );
    }

    #[test]
    fn what_was_read_goes_on_to_the_next_connection_not_what_was_asked() {
        let mut clan = Clan::default();
        clan.apply(&init(), 5);
        clan.apply(&page(0, 3, &["DESTROYED"]), 6);
        clan.asked = Some((Ask::Kick(2), 7));
        clan.record_asked = Some(7);
        clan.last = Some(("removed Bob".into(), true, 7));
        let next = clan.carried();
        assert_eq!((&next.record, &next.log), (&clan.record, &clan.log));
        assert_eq!(
            (next.asked, next.record_asked, next.last),
            (None, None, None)
        );
        // Through the world, as a map change does.
        let old = crate::game::world::World {
            clan,
            ..Default::default()
        };
        let mut new = crate::game::world::World::default();
        new.carry_on(old.carried());
        assert_eq!(new.clan.record.as_ref().map(|r| r.at), Some(5));
        assert_eq!(new.clan.record_asked, None);
    }

    #[test]
    fn answers_change_the_record() {
        let mut clan = Clan::default();
        clan.apply(&init(), 0);
        clan.asked = Some((Ask::Kick(2), 0));
        let kicked = Message::DeleteClanMemberCommand(orbiter_protocol::DeleteClanMemberCommand {
            removeUserID: 2,
            success: true,
            errorMsg: None,
        });
        clan.apply(&kicked, 100);
        let r = clan.record.as_ref().unwrap();
        assert_eq!(r.members.len(), 1);
        assert_eq!(clan.last, Some(("removed Bob".into(), true, 100)));
        assert_eq!(clan.awaiting(100), None);

        let refused = Message::ApplyAcceptCommand(orbiter_protocol::ApplyAcceptCommand {
            applyId: 900,
            success: false,
            errorMsg: Some(Box::new(BaseStackCommand {
                stringBasekey: "clan_full".into(),
                ..Default::default()
            })),
            command: None,
        });
        clan.apply(&refused, 200);
        assert_eq!(clan.record.as_ref().unwrap().applications.len(), 1);
        assert_eq!(
            clan.last,
            Some(("refused: accepting Dee clan_full".into(), false, 200))
        );

        let declined = Message::ApplyDeclineCommand(orbiter_protocol::ApplyDeclineCommand {
            applyId: 900,
            success: true,
            errorMsg: None,
        });
        clan.apply(&declined, 300);
        assert!(clan.record.as_ref().unwrap().applications.is_empty());
    }

    #[test]
    fn a_manual_payout_is_reported_and_kept_for_the_sender() {
        let mut clan = Clan::default();
        clan.apply(&init(), 0);
        clan.asked = Some((Ask::Payout(2), 0));
        let paid = Message::PayoutClanCommand(orbiter_protocol::PayoutClanCommand {
            success: true,
            clanTaxLogCommand: Some(Box::new(orbiter_protocol::ClanTaxLogCommand {
                balanceUserId: 2,
                credits: 25_000,
                ..Default::default()
            })),
            clanInfoCommand: Some(Box::new(ClanInfoCommand {
                clanCredits: 4_975_000,
                ..Default::default()
            })),
            errorMsg: None,
        });
        clan.apply(&paid, 50);
        assert_eq!(clan.last, Some(("paid 25,000 to Bob".into(), true, 50)));
        assert_eq!(clan.record.as_ref().unwrap().credits, 4_975_000);
        assert_eq!(clan.payout.as_ref().map(|p| p.credits), Some(25_000));
    }

    fn page(start: i32, total: i32, kinds: &[&str]) -> Message {
        Message::BattleStationHistoryListCommand(BattleStationHistoryListCommand {
            startIndex: start,
            total,
            commandList: (kinds.iter())
                .map(|k| {
                    Some(Box::new(BattleStationHistoryInfoCommand {
                        r#type: (*k).into(),
                        values: r#"{"downTimeSeconds":7500,"slot":3}"#.into(),
                        ..Default::default()
                    }))
                })
                .collect(),
        })
    }

    #[test]
    fn the_log_is_paged() {
        let mut clan = Clan::default();
        clan.apply(&page(0, 3, &["DEFLECTOR_OFF", "BUILD_START"]), 1);
        let log = clan.log.as_ref().unwrap();
        assert!(log.more());
        assert_eq!(log.entries[0].values["downTimeSeconds"], "7500");
        clan.apply(&page(2, 3, &["DESTROYED"]), 2);
        let log = clan.log.as_ref().unwrap();
        assert_eq!(log.entries.len(), 3);
        assert!(!log.more());
        // The newest page again replaces them all.
        clan.apply(&page(0, 3, &["DESTROYED"]), 3);
        assert_eq!(clan.log.as_ref().unwrap().entries.len(), 1);
    }

    fn entry(kind: &str, values: &str) -> LogEntry {
        LogEntry {
            kind: kind.into(),
            values: super::values(values),
            ..Default::default()
        }
    }

    #[test]
    fn log_entries_are_worded() {
        let down = entry("DEFLECTOR_OFF", r#"{"downTimeSeconds":7500}"#);
        assert_eq!(down.label(), "Deflector Off");
        assert_eq!(down.details(), "Down 2h 05m");
        let build = LogEntry {
            build_s: 2460,
            ..entry("BUILD_START", "")
        };
        assert_eq!(build.details(), "Build 41m");
        let lost = LogEntry {
            opponent: "Foes".into(),
            ..entry("DESTROYED", "{}")
        };
        assert_eq!(lost.details(), "by Foes");
        assert_eq!(
            entry("DESTROYED", r#"{"clan":123}"#).details(),
            "by clan #123"
        );
        let swap = entry(
            "MODULE_REPLACED",
            r#"{"slot":4,"oldModuleType":"module_hull","oldModuleLevel":"3",
                "newModuleType":"module_laser_hm","newModuleLevel":"5","oldOwner":"55"}"#,
        );
        assert_eq!(
            swap.details(),
            "Slot 4 · Hull Lv3 → Laser Hm Lv5 · Old Owner ID 55"
        );
        assert_eq!(
            entry("EMERGENCY_REPAIR", r#"{"slot":0}"#).details(),
            "Slot 0"
        );
        assert_eq!(
            entry("NEW_THING", r#"{"a":1,"newItemId":9,"b":"x"}"#).details(),
            "a 1 · b x"
        );
        assert!(entry("X", "not json").values.is_empty());
        let dated = LogEntry {
            date: "2026-12-01 10:00:00.123".into(),
            ..LogEntry::default()
        };
        assert_eq!(dated.when(), "2026-12-01 10:00:00");
    }

    #[test]
    fn requests_are_built() {
        let Message::ClanFilterSearchRequest(s) = search("ORB".into()) else {
            panic!("not a search");
        };
        assert_eq!(
            (s.lookup.as_str(), s.start, s.range, s.desc, s.factionType),
            ("ORB", 0, 20, true, 0)
        );
        let Message::PayoutClanRequest(p) = payout(2, 500, "fuel".into()) else {
            panic!("not a payout");
        };
        assert_eq!(
            (p.payoutUserId, p.amount, p.reason.as_str()),
            (2, 500, "fuel")
        );
        assert!(matches!(kick(2), Message::DeleteClanMemberRequest(k) if k.removeUserID == 2));
        assert!(matches!(leave(), Message::LeaveClanRequest(_)));
        assert!(matches!(accept(9), Message::ApplyAcceptRequest(a) if a.applyId == 9));
        assert!(matches!(decline(9), Message::ApplyDeclineRequest(a) if a.applyId == 9));
        assert!(
            matches!(log(50), Message::BattleStationHistoryListRequest(l) if l.startIndex == 50)
        );
        assert!(
            matches!(apply_to(77), Message::ApplyClanRequest(a) if a.clanId == 77 && a.message.is_empty())
        );
    }

    #[test]
    fn stations_take_the_maps_faction() {
        let s = |map: &str| Station {
            map: map.into(),
            ..Station::default()
        };
        assert_eq!(s("1-BL").faction(), "MMO");
        assert_eq!(s("3-5").faction(), "VRU");
        assert_eq!(s("").faction(), "–");
    }
}
