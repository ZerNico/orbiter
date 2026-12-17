//! The Events window and its event pages: what the
//! game last said about each event, as pages of stats and tables, and the requests its
//! Refresh buttons send.
//!
//! [`Kept`] holds the last copy of each event message the rest of the world doesn't keep whole;
//! [`pages`] builds the window's pages from it and the [`World`]; [`action`] is what a page's
//! button asks the game.

use std::collections::BTreeMap;

use orbiter_protocol::{AnyRewardContentModule, Message, WindowType};

use super::fmt::{ago_minutes, dash, dur, icon, item_name, thousands};
use super::world::{Ms, World, secs_left};
use crate::api::{
    Badge, EventAction, EventPage, EventRewardView, EventStats, EventTable, PanelState,
};

/// Spaceball goals kept (the newest).
const MAX_GOALS: usize = 50;

macro_rules! keep {
    ($($name:ident),* $(,)?) => {
        /// The last of each event message, and when it came.
        #[allow(non_snake_case)]
        #[derive(Debug, Clone, Default, PartialEq)]
        pub struct Last {
            $(pub $name: Option<(orbiter_protocol::$name, Ms)>,)*
        }

        impl Last {
            fn keep(&mut self, message: &Message, now: Ms) {
                match message {
                    $(Message::$name(m) => self.$name = Some((m.clone(), now)),)*
                    _ => {}
                }
            }
        }
    };
}

keep!(
    ApotheosisProgressCommand,
    EternalBlacklightBoosterInfoCommand,
    EternalBlacklightRankingEventInfoCommand,
    EternalBlacklightRankInfoCommand,
    ExpeditionInfoCommand,
    RogueLiteInfoCommand,
    RogueLiteCpuInfoCommand,
    RogueLiteScoreInfoCommand,
    RogueLiteInventoryCommand,
    RogueLiteSelectShipCommand,
    RogueLiteSelectRewardCommand,
    RogueLiteRankEventInfoCommand,
    StrikeAndExitInfoCommand,
    StrikeAndExitMapInfoCommand,
    TrinityTrialsPassCommand,
    TrinityTrialsDropLevelCommand,
    TrinityTrialsGateWindowCommand,
    VoyagersGateWindowCommand,
    VoyagersPassCommand,
    SeasonPassStatusCommand,
    SeasonPassRewardInfoCommand,
    SeasonPointsInfoCommand,
    RecallBattlePassViewCommand,
    RecallBattlePassMissionInfoCommand,
    MiniClientRewardInfoCommand,
    SpaceSearchInfoCommand,
    SpaceSearchSectorRewardsCommand,
    UpdateSpaceSearchKeyCommand,
    NpcEventInfoCommand,
    AgatusEventInfoCommand,
    ReturneeLoginRewardInfoCommand,
    DailyLoginRewardDayCommand,
    PayloadEscortInfoCommand,
    PayloadEscortScoreCommand,
    ChrominUpdateCommand,
    SpaceBallInitializeScoreCommand,
    InvasionEventInitCommand,
    Curcubitor2019Command,
    PVPSummerEventInfoCommand,
    PlutusInfoCommand,
    PlutusPointsUpdateCommand,
    WorldBossInfoCommand,
    WorldBossRankingInfoCommand,
    WorldBossRankingRewardsInfoCommand,
    PublicWorldBossInfoCommand,
    PublicWorldBossRaidCommand,
    FrozenLabyrinthRankInfoCommand,
    Birthday2025PointRewardCommand,
);

/// What the Events window reads that the world doesn't keep whole: each event message's last
/// copy, with what later messages change folded in (a new score, the days claimed); the season
/// missions (sent whole or in parts); the escort's place rewards asked for, by place; the
/// Spaceball's goals on this connection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub last: Last,
    pub season_missions: Vec<orbiter_protocol::SeasonPassMissionModule>,
    /// The season missions' rerolls: the free ones left and the next one's uridium, daily and
    /// weekly.
    pub season_rerolls: Option<orbiter_protocol::RefreshQuestInfo>,
    pub escort_rewards: BTreeMap<i32, (i32, Vec<String>)>,
    /// When, the faction, its score, the gate.
    pub goals: Vec<(Ms, i32, i32, i32)>,
}

impl Kept {
    /// Folds one message in.
    pub fn apply(&mut self, message: &Message, now: Ms) {
        self.last.keep(message, now);
        let last = &mut self.last;
        match message {
            // The Eternal Blacklight's whole info carries its boosters.
            Message::EternalBlacklightInfoCommand(info) => {
                if let Some(b) = &info.boosterInfoCommand {
                    last.EternalBlacklightBoosterInfoCommand = Some(((**b).clone(), now));
                }
            }
            Message::EternalBlacklightRankingEventInfoCommand(info) => {
                if let Some(r) = &info.rankInfoCommand {
                    last.EternalBlacklightRankInfoCommand = Some(((**r).clone(), now));
                }
            }
            Message::SeasonPassMissionInfoCommand(info) => {
                use orbiter_protocol::SeasonPassMissionInfoCommandMissionInfoType as T;
                if info.missionInfoType == T::REPLACE {
                    self.season_missions.clear();
                }
                if let Some(r) = &info.refreshInfo {
                    self.season_rerolls = Some((**r).clone());
                }
                for m in info.missionItems.iter().flatten() {
                    let id = m.questDefinitionModule.as_ref().map(|q| q.id);
                    match (self.season_missions.iter_mut())
                        .find(|k| k.questDefinitionModule.as_ref().map(|q| q.id) == id)
                    {
                        Some(known) => *known = (**m).clone(),
                        None => self.season_missions.push((**m).clone()),
                    }
                }
            }
            // A pass's mission the server says is done is done, whatever its conditions say (a
            // "do any of these" one keeps the others open).
            Message::QuestCompletedCommand(done) => {
                use orbiter_protocol::RecallBattlePassMissionStatusModuleMissionStatusType as R;
                use orbiter_protocol::SeasonPassMissionStatusModuleMissionStatusType as S;
                let id = Some(done.id);
                for m in &mut self.season_missions {
                    if m.questDefinitionModule.as_ref().map(|q| q.id) != id {
                        continue;
                    }
                    let status = m.missionStatus.get_or_insert_with(Default::default);
                    status.r#type = match status.r#type {
                        S::NORMAL_RUNNING => S::NORMAL_COMPLETED,
                        S::GOLD_RUNNING => S::GOLD_COMPLETED,
                        S::GOLD_LOCKED_INCOMPLETE => S::GOLD_LOCKED_COMPLETE,
                        done => done,
                    };
                }
                if let Some((info, _)) = &mut last.RecallBattlePassMissionInfoCommand {
                    for m in info.missionItems.iter_mut().flatten() {
                        if m.questDefinitionModule.as_ref().map(|q| q.id) != id {
                            continue;
                        }
                        let status = m.missionStatus.get_or_insert_with(Default::default);
                        status.r#type = match status.r#type {
                            R::NORMAL_RUNNING => R::NORMAL_COMPLETED,
                            R::VIP_RUNNING => R::VIP_COMPLETED,
                            R::VIP_LOCKED_INCOMPLETE => R::VIP_LOCKED_COMPLETE,
                            done => done,
                        };
                    }
                }
            }
            Message::SeasonPassRewardClaimCommand(c) if c.claimed => {
                if let Some((info, _)) = &mut last.SeasonPassRewardInfoCommand {
                    let track = if c.extGoldPass {
                        &mut info.extGoldPassRewardItems
                    } else if c.goldPass {
                        &mut info.goldPassRewardItems
                    } else {
                        &mut info.freeRewardItems
                    };
                    for r in track.iter_mut().flatten().filter(|r| r.level == c.level) {
                        r.claimed = true;
                    }
                }
            }
            Message::MiniClientRewardDayInfoCommand(day) => {
                if let Some((info, _)) = &mut last.MiniClientRewardInfoCommand {
                    info.daysClaimed = day.daysClaimed;
                    info.isClaimable = day.isClaimable;
                }
            }
            Message::ReturneeLoginRewardDayInfoCommand(day) => {
                if let Some((info, _)) = &mut last.ReturneeLoginRewardInfoCommand {
                    info.daysClaimed = day.daysClaimed;
                    info.isClaimable = day.isClaimable;
                }
            }
            Message::NpcEventTimeInfoCommand(t) => {
                if let Some((info, at)) = &mut last.NpcEventInfoCommand {
                    info.timeInfoCommand = Some(Box::new(t.clone()));
                    *at = now;
                }
            }
            Message::AgatusEventTimeInfoCommand(t) => {
                if let Some((info, at)) = &mut last.AgatusEventInfoCommand {
                    info.timeInfoCommand = Some(Box::new(t.clone()));
                    *at = now;
                }
            }
            Message::PayloadEscortKeyInfoCommand(k) => {
                if let Some((info, _)) = &mut last.PayloadEscortInfoCommand {
                    info.keyInfoCommand = Some(Box::new(k.clone()));
                }
            }
            Message::PayloadEscortTimeInfoCommand(t) => {
                if let Some((info, at)) = &mut last.PayloadEscortInfoCommand {
                    info.timeInfoCommand = Some(Box::new(t.clone()));
                    *at = now;
                }
            }
            Message::RankRewardCommand(r) => {
                use orbiter_protocol::RankRewardCommandRankType as T;
                if r.rankType == T::PAYLOAD_ESCORT
                    && let Some(range) = &r.rewardRange
                {
                    let items = reward_texts(&r.rewardContentModuleList);
                    self.escort_rewards.insert(range.from, (range.to, items));
                }
            }
            Message::SpaceBallUpdateScoreCommand(g) => {
                if let Some((init, _)) = &mut last.SpaceBallInitializeScoreCommand {
                    match g.factionId {
                        1 => init.scoreMars = g.score,
                        2 => init.scoreEarth = g.score,
                        3 => init.scoreVenus = g.score,
                        _ => {}
                    }
                }
                if self.goals.len() >= MAX_GOALS {
                    self.goals.remove(0);
                }
                self.goals.push((now, g.factionId, g.score, g.gateId));
            }
            Message::SpaceBallUpdateSpeedCommand(s) => {
                if let Some((init, _)) = &mut last.SpaceBallInitializeScoreCommand {
                    init.ownerFactionId = s.factionId;
                    init.speed = s.speed;
                }
            }
            Message::Curcubitor2019TimeUpdateCommand(t) => {
                if let Some((c, at)) = &mut last.Curcubitor2019Command {
                    c.timeToNext = t.timeToNext;
                    *at = now;
                }
            }
            Message::PlutusInfoCommand(info) => {
                last.PlutusPointsUpdateCommand = Some((
                    orbiter_protocol::PlutusPointsUpdateCommand {
                        scoreEntriesList: info.scoreEntriesList.clone(),
                        score: info.playerPoints,
                    },
                    now,
                ));
            }
            // The whole info carries the ranking; a new top ten keeps the hero's own place.
            Message::FrozenLabyrinthInfoCommand(info) => {
                if let Some(r) = &info.rankInfo {
                    last.FrozenLabyrinthRankInfoCommand = Some(((**r).clone(), now));
                }
            }
            Message::FrozenLabyrinthTopRankerInfoCommand(t) => {
                let (rank, at) = last.FrozenLabyrinthRankInfoCommand.get_or_insert_default();
                rank.topRankers.clone_from(&t.topRankers);
                *at = now;
            }
            _ => {}
        }
    }
}

/// A reward list's items: `MCB-50 ×1,000`, `Title: …`.
fn reward_texts(list: &[Option<Box<AnyRewardContentModule>>]) -> Vec<String> {
    (list.iter().flatten())
        .filter_map(|r| match r.as_ref() {
            AnyRewardContentModule::RewardModule(r) => Some(format!(
                "{} ×{}",
                item_name(&r.lootId),
                thousands(r.amount.into())
            )),
            AnyRewardContentModule::RewardTitleModule(t) => Some(format!("Title: {}", t.titleKey)),
            AnyRewardContentModule::RewardAchievementModule(a) => {
                Some(format!("Achievement: {}", a.achievementKey))
            }
            _ => None,
        })
        .collect()
}

/// Seconds said `at`, counted down to `now`, in words.
fn countdown(secs: i64, at: Ms, now: Ms) -> String {
    dur(secs_left(secs, at, now).max(0))
}

fn yes(b: bool) -> String {
    if b { "Yes" } else { "No" }.into()
}

fn yes_lower(b: bool) -> String {
    if b { "yes" } else { "no" }.into()
}

fn cell(label: &str, value: impl Into<String>) -> (String, String) {
    (label.into(), value.into())
}

fn stats(cells: Vec<(String, String)>) -> EventStats {
    EventStats { title: None, cells }
}

fn table(title: &str, columns: &[&str], rows: Vec<Vec<String>>, empty: &str) -> EventTable {
    EventTable {
        title: title.into(),
        columns: columns.iter().map(|c| (*c).into()).collect(),
        rows,
        empty: empty.into(),
        cards: false,
        icons: vec![],
    }
}

/// The table with each row's item icon, by its loot id.
fn with_icons(table: EventTable, loot: Vec<String>) -> EventTable {
    EventTable {
        icons: (loot.into_iter()).map(|l| Some(icon(&l))).collect(),
        ..table
    }
}

/// A table shown as cards: things that fill, a day or a level each.
fn cards(title: &str, columns: &[&str], rows: Vec<Vec<String>>, empty: &str) -> EventTable {
    EventTable {
        cards: true,
        ..table(title, columns, rows, empty)
    }
}

/// The list's badge for an event: what waits to be claimed, else while it's on its time left
/// (`running` when the game gave none).
fn badge(available: bool, claim: usize, left: Option<i64>) -> Option<Badge> {
    if claim > 0 {
        return Some(Badge {
            text: format!("{claim} to claim"),
            ready: true,
        });
    }
    available.then(|| Badge {
        text: left.filter(|s| *s > 0).map_or("running".into(), dur),
        ready: false,
    })
}

/// A Field / Value table; a row with an empty value is a section line.
fn fields(rows: Vec<(String, String)>) -> EventTable {
    let rows = (rows.into_iter())
        .map(|(k, v)| match v.as_str() {
            "" => vec![format!("── {k} ──"), String::new()],
            _ => vec![k, v],
        })
        .collect();
    table("", &["Field", "Value"], rows, "")
}

fn section(title: &str) -> (String, String) {
    (title.into(), String::new())
}

fn action(id: &str, label: &str) -> EventAction {
    EventAction {
        id: id.into(),
        label: label.into(),
    }
}

/// The page's word when the event's not on.
const NOT_RUNNING: &str = "Not running right now. This page fills in when the event starts.";

/// The ranking rewards confirmed this session for events named `names` (the Session panel's
/// Events view's "Ranking rewards earned").
fn earned(rewards: &[EventRewardView], names: &[&str], unix: i64) -> EventTable {
    let rows = (rewards.iter())
        .filter(|r| names.iter().any(|n| r.event.starts_with(n)))
        .map(|r| {
            let items = (r.items.iter())
                .map(|i| match (i.amount, i.level) {
                    (Some(amount), _) => format!("{} ×{amount}", i.name),
                    (_, Some(level)) => format!("{} ×Level {level}", i.name),
                    _ => i.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            vec![
                ago_minutes((unix - r.at).max(0) as u64),
                if r.rank > 0 {
                    format!("#{}", r.rank)
                } else {
                    "Unranked".into()
                },
                items,
            ]
        })
        .collect();
    table(
        "Ranking rewards earned",
        &["Received", "Rank", "Items"],
        rows,
        "None this session",
    )
}

/// The Events window's pages, in order, for the game the world holds at `now`; with
/// the event rewards confirmed this session, the quests' titles by id, and the wall clock
/// (`unix` ms).
pub fn pages(
    w: &World,
    rewards: &[EventRewardView],
    titles: &BTreeMap<i32, String>,
    now: Ms,
    unix: i64,
) -> Vec<EventPage> {
    let cx = Ctx {
        w,
        k: &w.event_pages,
        l: &w.event_pages.last,
        rewards,
        titles,
        now,
        unix,
    };
    let mut out = Vec::new();
    for page in [
        eternal_blacklight,
        apotheosis,
        deep_space_echoes,
        astral_ascension,
        vortex_of_greed,
        trinity_trials,
        voyagers_ascent,
        season_pass,
        return_battle_pass,
        bonus_calendar,
        galaxy_trek,
        npc_events,
        daily_login,
        mimesis_mutiny,
        chromin,
        spaceball,
        running_or_not,
        plutus,
        world_boss,
        frozen_lab,
        fiesta_gate,
    ] {
        page(&cx, &mut out);
    }
    // The rest show `running` while they're on.
    for p in &mut out {
        if p.badge.is_none() {
            p.badge = badge(p.available, 0, None);
        }
    }
    out
}

/// What every event page reads: the world, what the events window kept of it, the rewards
/// earned, the quests' titles, and the times.
#[derive(Clone, Copy)]
struct Ctx<'a> {
    w: &'a World,
    k: &'a Kept,
    l: &'a Last,
    rewards: &'a [EventRewardView],
    titles: &'a BTreeMap<i32, String>,
    now: Ms,
    unix: i64,
}

impl Ctx<'_> {
    fn feature(&self, id: &str) -> bool {
        self.w.features.get(id) == Some(&true)
    }

    fn page(&self, id: &str, title: &str, window: &str, available: bool) -> EventPage {
        EventPage {
            id: id.into(),
            title: title.into(),
            available: available || self.feature(window),
            panel: super::windows::panel_state(self.w, window),
            empty: None,
            stats: vec![],
            tables: vec![],
            tabbed: false,
            actions: vec![],
            badge: None,
        }
    }
}

/// The Eternal Blacklight page.
fn eternal_blacklight(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        w,
        l,
        rewards,
        unix,
        ..
    } = *cx;
    let mut p = cx.page("eternal", "Eternal Blacklight", "eternal_blacklight", false);
    let enabled = (l.EternalBlacklightRankingEventInfoCommand.as_ref())
        .is_some_and(|(e, _)| e.isEventEnabled)
        || cx.feature("eternal_blacklight");
    let e = &w.ebg;
    p.stats.push(stats(vec![
        cell("Event Enabled", yes(enabled)),
        cell("CPUs", thousands(e.cpus.unwrap_or(0).into())),
        cell("Current Wave", thousands(e.wave.into())),
        cell("Furthest Wave", thousands(e.furthest_wave.into())),
        cell("Booster Points", thousands(e.points.into())),
    ]));
    let boosters = (l.EternalBlacklightBoosterInfoCommand.as_ref())
        .map(|(b, _)| {
            (b.currentBooster.iter().flatten())
                .map(|b| vec![booster(b.boosterType), format!("{}%", b.value)])
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Active Boosters",
        &["Category", "Boost %"],
        boosters,
        "No active boosters right now",
    ));
    let ranks = (l.EternalBlacklightRankInfoCommand.as_ref())
        .map(|(r, _)| {
            (r.topRankers
                .iter()
                .flatten()
                .map(|b| &**b)
                .chain(r.myRank.as_deref()))
            .map(|r| {
                vec![
                    format!("#{}", r.rank),
                    r.name.clone(),
                    thousands(r.waves.into()),
                    r.lastUpdateTime.clone(),
                ]
            })
            .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Leaderboard",
        &["Rank", "Player", "Wave", "Updated"],
        ranks,
        "No leaderboard yet. It arrives when the event's window is opened in the game",
    ));
    p.tables
        .push(earned(rewards, &["Eternal Blacklight"], unix));
    out.push(p);
}

/// The Kristallon Apotheosis page.
fn apotheosis(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, unix, .. } = *cx;
    let a = l.ApotheosisProgressCommand.as_ref();
    let mut p = cx.page(
        "apotheosis",
        "Kristallon Apotheosis",
        "apotheosis",
        a.is_some(),
    );
    let phase = match a.map(|(a, _)| a.phase) {
        Some(orbiter_protocol::Phase::WAITING) => "WAITING",
        Some(orbiter_protocol::Phase::COLLECTING) => "COLLECTING",
        Some(orbiter_protocol::Phase::BOSS) => "BOSS",
        None => "UNKNOWN",
    };
    let reset = a.map_or("Unknown".into(), |(a, at)| {
        // A Unix time in seconds or milliseconds, or seconds to go.
        let reset = a.nextResetTime;
        if reset > 1_000_000_000_000 {
            dur((reset - unix) / 1000)
        } else if reset > 1_000_000_000 {
            dur(reset - unix / 1000)
        } else {
            countdown(reset, *at, now)
        }
    });
    p.stats.push(stats(vec![
        cell("Phase", phase),
        cell(
            "Server points",
            a.map_or("0 / 0".into(), |(a, _)| {
                format!(
                    "{} / {}",
                    thousands(a.currentPoints.into()),
                    thousands(a.totalPoints.into())
                )
            }),
        ),
        cell(
            "Time remaining",
            a.map_or("Unknown".into(), |(a, at)| {
                hms(secs_left(a.remainingSeconds, *at, now).max(0))
            }),
        ),
        cell(
            "Boss level",
            a.map_or("0".into(), |(a, _)| a.bossLevel.to_string()),
        ),
        cell(
            "Boss HP",
            dash(
                a.filter(|(a, _)| a.phase == orbiter_protocol::Phase::BOSS)
                    .map(|(a, _)| format!("{}%", a.hpPercent)),
            ),
        ),
        cell("Weekly reset", reset),
        cell(
            "Data",
            a.map_or("Awaiting refresh".into(), |(_, at)| {
                ago_minutes(now.saturating_sub(*at))
            }),
        ),
    ]));
    let ranking = a
        .map(|(a, _)| {
            (a.weeklyRanking.iter().flatten().enumerate())
                .map(|(i, r)| vec![format!("#{}", i + 1), r.name.clone(), thousands(r.damage)])
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Weekly damage ranking",
        &["Rank", "Pilot", "Damage"],
        ranking,
        "Nothing here yet",
    ));
    let (mut loot, mut ids) = (vec![], vec![]);
    if let Some((a, _)) = a {
        for (name, r) in [
            ("Participation", &a.participationReward),
            ("Last hit", &a.lastHitReward),
            ("Victory", &a.victoryReward),
        ] {
            let Some(r) = r else { continue };
            for item in r.rewards.iter().flatten() {
                ids.push(item.lootId.clone());
                loot.push(vec![
                    name.into(),
                    format!("{} / {}", r.claimedCount, r.weeklyLimit),
                    item_name(&item.lootId),
                    amount_range(item.minLootAmount, item.maxLootAmount),
                    format!("{:.1}", item.probabilityPercentage),
                ]);
            }
        }
    }
    p.tables.push(with_icons(
        table(
            "Rewards",
            &[
                "Category",
                "Claimed / limit",
                "Item",
                "Amount",
                "Chance (%)",
            ],
            loot,
            "Nothing here yet",
        ),
        ids,
    ));
    p.tabbed = true;
    p.actions.push(action("refresh", "Refresh"));
    p.badge = badge(
        p.available,
        0,
        a.map(|(a, at)| secs_left(a.remainingSeconds, *at, now).max(0)),
    );
    out.push(p);
}

/// The Deep Space Echoes page.
fn deep_space_echoes(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, now, .. } = *cx;
    let info = l.ExpeditionInfoCommand.as_ref().map(|(i, _)| i);
    let mut p = cx.page("expedition", "Deep Space Echoes", "expedition", false);
    let clear = info.and_then(|i| i.expeditionClearanceTimeCommand.as_deref());
    p.stats.push(stats(vec![
        cell("Current level", dash(info.map(|i| i.curLevel.to_string()))),
        cell("Highest level", dash(info.map(|i| i.maxLevel.to_string()))),
        cell(
            "Travel Permits",
            dash(info.map(|i| thousands(i.keyCount.into()))),
        ),
        cell(
            "My rank",
            dash(
                info.filter(|i| i.myRank > 0)
                    .map(|i| format!("#{}", i.myRank)),
            ),
        ),
        cell(
            "Best time",
            dash(
                clear
                    .filter(|c| c.seconds > 0)
                    .map(|c| mmss(c.seconds.into())),
            ),
        ),
        cell(
            "Level clock",
            (w.expedition.seconds_left(now)).map_or("none".into(), |s| mmss(s.into())),
        ),
        cell(
            "To win",
            dash(info.map(|i| dse_condition(&i.victoryCondition))),
        ),
        cell(
            "Fails if",
            dash(info.map(|i| dse_condition(&i.failureCondition))),
        ),
        cell(
            "Event ends",
            dash(
                info.filter(|i| !i.eventEndTime.is_empty())
                    .map(|i| i.eventEndTime.clone()),
            ),
        ),
    ]));
    let (level_rewards, ids) = info
        .map(|i| {
            let first = (i.firstRewards.iter().flatten()).map(|r| (r, "First clear"));
            let every = (i.normalRewards.iter().flatten()).map(|r| (r, "Every clear"));
            (first.chain(every))
                .map(|(r, f)| {
                    let row = vec![item_name(&r.lootId), thousands(r.amount.into()), f.into()];
                    (row, r.lootId.clone())
                })
                .unzip()
        })
        .unwrap_or_default();
    p.tables.push(with_icons(
        table(
            "This level's rewards",
            &["Reward", "Amount", "For"],
            level_rewards,
            "No level info from the server yet",
        ),
        ids,
    ));
    let ranks = info
        .map(|i| {
            (i.ranks.iter().flatten())
                .map(|r| {
                    vec![
                        format!("#{}", r.rank),
                        r.userName.clone(),
                        r.curLevel.to_string(),
                        mmss(r.clearanceTime.into()),
                    ]
                })
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Rank",
        &["Rank", "Pilot", "Level", "Time"],
        ranks,
        "No ranking from the server yet",
    ));
    let rank_rewards = info
        .map(|i| {
            (i.rankRewards.iter().flatten())
                .map(|r| {
                    let range = dash(r.rewardRange.as_deref().map(|r| {
                        if r.from == r.to {
                            format!("#{}", r.from)
                        } else {
                            format!("#{}–{}", r.from, r.to)
                        }
                    }));
                    let all = reward_texts(&r.rewardContentModuleList);
                    let (titles, items): (Vec<_>, Vec<_>) =
                        all.into_iter().partition(|r| r.starts_with("Title: "));
                    vec![
                        range,
                        items.join(", "),
                        titles.join(", ").replace("Title: ", ""),
                    ]
                })
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Rank rewards",
        &["Ranks", "Rewards", "Title"],
        rank_rewards,
        "No rank rewards from the server yet",
    ));
    let jumps = (w.expedition.jump_levels.iter())
        .map(|(level, uri)| vec![level.to_string(), thousands((*uri).into())])
        .collect();
    p.tables.push(table(
        "Restart levels",
        &["Level", "Uridium"],
        jumps,
        "offered after a reset",
    ));
    let (ships, ids) = (w.expedition.ships.iter())
        .map(|s| {
            let state = if s.destroyed {
                "destroyed"
            } else if w.expedition.selected_hangar == s.hangar {
                "flying"
            } else if w.expedition.selected.iter().any(|c| c.hangar == s.hangar) {
                "in roster"
            } else {
                "–"
            };
            let row = vec![
                item_name(&s.loot),
                format!(
                    "{} / {}",
                    thousands(s.hp.0.into()),
                    thousands(s.hp.1.into())
                ),
                "–".into(),
                state.into(),
            ];
            (row, s.loot.clone())
        })
        .unzip();
    p.tables.push(with_icons(
        table(
            "Ships",
            &["Ship", "Hull", "Shield", "State"],
            ships,
            "No ship list yet - Load ships",
        ),
        ids,
    ));
    p.tabbed = true;
    p.actions = vec![action("refresh", "Refresh"), action("ships", "Load ships")];
    out.push(p);
}

/// The Astral Ascension page.
fn astral_ascension(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        l, rewards, unix, ..
    } = *cx;
    let info = l.RogueLiteInfoCommand.as_ref().map(|(i, _)| i);
    let enabled = (l.RogueLiteRankEventInfoCommand.as_ref()).is_some_and(|(e, _)| e.isEventEnabled);
    let mut p = cx.page("astral", "Astral Ascension", "rogue_lite", enabled);
    match info {
        None if cx.feature("rogue_lite") => {
            p.empty = Some("On the game's bar, but not open to this account yet.".into())
        }
        None => p.empty = Some(NOT_RUNNING.into()),
        Some(i) => {
            let cpu = (l.RogueLiteCpuInfoCommand.as_ref().map(|(c, _)| c.clone()))
                .or_else(|| i.cpuInfo.as_deref().cloned());
            let score = l.RogueLiteScoreInfoCommand.as_ref().map(|(s, _)| s);
            let inv = l.RogueLiteInventoryCommand.as_ref().map(|(v, _)| v);
            p.tables.push(fields(vec![
                cell("At Gate", yes(i.isAtGate)),
                cell(
                    "Score",
                    thousands(score.map_or(i.score, |s| s.score).into()),
                ),
                cell(
                    "Progress",
                    thousands(score.map_or(i.progress, |s| s.progress).into()),
                ),
                cell("Highscore", thousands(i.highscore.into())),
                cell(
                    "CPU Keys",
                    dash(cpu.as_ref().map(|c| thousands(c.keys.into()))),
                ),
                cell("Show CPU", dash(cpu.as_ref().map(|c| yes(c.showCpu)))),
                cell("Ship ID", i.shipId.to_string()),
                cell(
                    "Ship Options",
                    dash(
                        (l.RogueLiteSelectShipCommand.as_ref())
                            .map(|(s, _)| s.shipList.len().to_string()),
                    ),
                ),
                cell(
                    "Reward Options",
                    dash(
                        (l.RogueLiteSelectRewardCommand.as_ref())
                            .map(|(r, _)| (r.content.len() + r.module.len()).to_string()),
                    ),
                ),
                cell(
                    "Inventory Size",
                    dash(inv.map(|v| v.inventory.len().to_string())),
                ),
                cell(
                    "Unstable Modules",
                    dash(inv.map(|v| v.unstableModules.len().to_string())),
                ),
            ]));
        }
    }
    p.tables.push(earned(rewards, &["Astral Ascension"], unix));
    out.push(p);
}

/// The Vortex of Greed page.
fn vortex_of_greed(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, now, .. } = *cx;
    let info = l.StrikeAndExitInfoCommand.as_ref();
    let map = l.StrikeAndExitMapInfoCommand.as_ref();
    let mut p = cx.page(
        "vog",
        "Vortex of Greed",
        "strikeAndExit",
        info.is_some_and(|(i, _)| i.inSession),
    );
    if info.is_none() && map.is_none() {
        p.empty = Some(
            "No Vortex data yet. It arrives when the game shows the Vortex window or the event opens."
                .into(),
        );
    } else {
        let mut rows = vec![];
        if let Some((i, at)) = info {
            rows.extend([
                cell("In Session", yes(i.inSession)),
                cell("Next Open", countdown(i.nextOpenSeconds.into(), *at, now)),
                cell(
                    "Stellar Coins",
                    format!(
                        "{} / {}",
                        thousands(i.currentGetStellarCoin.into()),
                        thousands(i.StellarCoinLimit.into())
                    ),
                ),
                cell(
                    "Carried in the gate",
                    dash(w.vog_coins.map(|c| thousands(c.into()))),
                ),
                cell("Double Rewards", yes(i.inDouble)),
            ]);
        }
        if let Some((m, at)) = map {
            rows.extend([
                section("Map Info"),
                cell(
                    "Remaining Time",
                    countdown(m.remainingTime.into(), *at, now),
                ),
                cell("Next Spawn", countdown(m.nextSpawnSeconds.into(), *at, now)),
                cell(
                    "Next Boss Spawn",
                    countdown(m.nextSpawnBossSeconds.into(), *at, now),
                ),
                cell("Boss Alive", yes(m.bossAlive)),
                cell("Boss Type", m.bossType.to_string()),
                cell("Box Type", m.boxType.clone()),
                cell("Boxes Left", thousands(m.boxRemainingQuantity.into())),
                cell(
                    "Spotlight",
                    if m.spotLightUserName.is_empty() {
                        "–".into()
                    } else {
                        m.spotLightUserName.clone()
                    },
                ),
            ]);
        }
        p.tables.push(fields(rows));
    }
    p.actions.push(action("query", "Query Server"));
    out.push(p);
}

/// The Trinity Trials page.
fn trinity_trials(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, now, .. } = *cx;
    let pass = l.TrinityTrialsPassCommand.as_ref();
    let drop = l.TrinityTrialsDropLevelCommand.as_ref().map(|(d, _)| d);
    let gate = l.TrinityTrialsGateWindowCommand.as_ref().map(|(g, _)| g);
    let mut p = cx.page("trinity", "Trinity", "trinityTrials", false);
    let (free, vip) = w.trinity_pass;
    p.stats.push(stats(vec![
        cell(
            "Pass level",
            dash(pass.map(|(p, _)| p.currentLevel.to_string())),
        ),
        cell(
            "Pass points",
            dash(pass.map(|(p, _)| {
                format!(
                    "{} / {}",
                    thousands(p.currentExp.into()),
                    thousands(p.nextLevelExp.into())
                )
            })),
        ),
        cell("VIP", yes_lower(pass.is_some_and(|(p, _)| p.isVip))),
        cell(
            "Ends in",
            dash(pass.map(|(p, at)| countdown(p.remainSeconds.into(), *at, now))),
        ),
        cell(
            "Rewards to claim",
            match (free, vip) {
                (true, true) => "free + VIP",
                (true, false) => "free",
                (false, true) => "VIP",
                _ => "none",
            },
        ),
        cell("OS module", dash(drop.map(|d| d.currentLevel.to_string()))),
        cell(
            "Upgrade cost",
            dash(drop.map(|d| {
                if d.max {
                    "max level".into()
                } else {
                    format!(
                        "{} {}",
                        thousands(d.costLootAmount.into()),
                        item_name(&d.costLootId)
                    )
                }
            })),
        ),
        cell(
            "Today's gate",
            dash(gate.map(|g| trinity_attribute(g.attributeType))),
        ),
        cell(
            "Entry",
            dash(gate.map(|g| {
                if g.isFree {
                    "free run".into()
                } else {
                    format!(
                        "no free run · {} tickets",
                        thousands(g.curLootAmount.into())
                    )
                }
            })),
        ),
    ]));
    p.tables.push(pass_table(
        "Trinity Pass",
        pass.map(|(p, _)| [&p.normalItemList[..], &p.vipItemList[..]]),
        "No pass from the server yet",
    ));
    p.badge = badge(
        p.available || pass.is_some(),
        usize::from(free) + usize::from(vip),
        pass.map(|(p, at)| secs_left(p.remainSeconds.into(), *at, now).max(0)),
    );
    let quality = |list: &[Option<Box<orbiter_protocol::TupleTwoModule>>]| {
        (list.iter().flatten())
            .map(|t| (t.param0.clone(), t.param1.clone()))
            .collect::<Vec<_>>()
    };
    let os = drop
        .map(|d| {
            let now_q = quality(&d.currentLevelQualityRandomList);
            let next_q = quality(&d.nextLevelQualityRandomList);
            let mut rarities: Vec<String> = now_q.iter().map(|(r, _)| r.clone()).collect();
            for (r, _) in &next_q {
                if !rarities.contains(r) {
                    rarities.push(r.clone());
                }
            }
            let pct = |list: &[(String, String)], r: &str| {
                dash(list.iter().find(|(k, _)| k == r).map(|(_, v)| percent(v)))
            };
            (rarities.iter())
                .map(|r| vec![rarity(r), pct(&now_q, r), pct(&next_q, r)])
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Orbital Sweeper Module",
        &["Rarity", "Now", "Next level"],
        os,
        "No OS module data yet - Refresh",
    ));
    p.tabbed = true;
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// The Voyagers' Ascent page.
fn voyagers_ascent(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, .. } = *cx;
    let gate = l.VoyagersGateWindowCommand.as_ref().map(|(g, _)| g);
    let pass = l.VoyagersPassCommand.as_ref();
    let mut p = cx.page("voyagers", "Voyagers' Ascent", "voyagers", false);
    p.stats.push(EventStats {
        title: Some("Gate".into()),
        cells: vec![
            cell(
                "Max Difficulty",
                gate.map_or("No data (open Voyagers gate in-game)".into(), |g| {
                    g.maxOpenLevel.to_string()
                }),
            ),
            cell(
                "Free Attempts",
                dash(
                    gate.map(|g| {
                        format!("{} / {}", g.maxFreeNum - g.freeChallengedNum, g.maxFreeNum)
                    }),
                ),
            ),
            cell(
                "Currency",
                dash(gate.map(|g| {
                    format!(
                        "{} {}",
                        thousands(g.curLootAmount.into()),
                        item_name(&g.lootId)
                    )
                })),
            ),
            cell("★ 1 Star", dash(gate.map(|g| mmss(g.Star1Seconds.into())))),
            cell("★★ 2 Star", dash(gate.map(|g| mmss(g.Star2Seconds.into())))),
            cell(
                "★★★ 3 Star",
                dash(gate.map(|g| mmss(g.Star3Seconds.into()))),
            ),
        ],
    });
    p.stats.push(EventStats {
        title: Some("Pass".into()),
        cells: vec![
            cell(
                "Level",
                pass.map_or("No pass data".into(), |(p, _)| p.currentLevel.to_string()),
            ),
            cell(
                "EXP",
                dash(pass.map(|(p, _)| {
                    format!(
                        "{} / {}",
                        thousands(p.currentExp.into()),
                        thousands(p.nextLevelExp.into())
                    )
                })),
            ),
            cell("VIP", dash(pass.map(|(p, _)| yes(p.isVip)))),
            cell(
                "Time Left",
                dash(pass.map(|(p, at)| countdown(p.remainSeconds.into(), *at, now))),
            ),
        ],
    });
    let (stars, ids) = gate
        .and_then(|g| {
            g.starRewardLoots
                .iter()
                .flatten()
                .max_by_key(|s| s.instanceLevel)
        })
        .map(|s| {
            [
                ("★", &s.star1Loots),
                ("★★", &s.star2Loots),
                ("★★★", &s.star3Loots),
            ]
            .into_iter()
            .flat_map(|(star, loots)| {
                (loots.iter().flatten()).map(move |loot| {
                    let row = vec![
                        star.to_string(),
                        item_name(&loot.lootId),
                        amount_range(loot.minLootAmount, loot.maxLootAmount),
                    ];
                    (row, loot.lootId.clone())
                })
            })
            .unzip()
        })
        .unwrap_or_default();
    p.tables.push(with_icons(
        table(
            "Star Rewards (last level)",
            &["Star", "Loot", "Amount"],
            stars,
            "Complete a gate to see rewards",
        ),
        ids,
    ));
    let voyagers = pass_table(
        "Voyagers Pass",
        pass.map(|(p, _)| [&p.normalItemList[..], &p.vipItemList[..]]),
        "No pass data",
    );
    let claim = (voyagers.rows.iter().flatten())
        .filter(|c| *c == CLAIM)
        .count();
    p.tables.push(voyagers);
    p.badge = badge(
        p.available || pass.is_some(),
        claim,
        pass.map(|(p, at)| secs_left(p.remainSeconds.into(), *at, now).max(0)),
    );
    p.actions.push(action("query", "Query Server"));
    out.push(p);
}

/// The Season Pass page.
fn season_pass(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { k, l, now, .. } = *cx;
    let status = l.SeasonPassStatusCommand.as_ref();
    let points = l
        .SeasonPointsInfoCommand
        .as_ref()
        .map_or(0, |(p, _)| p.points);
    let mut p = cx.page(
        "seasonPass",
        "Season Pass",
        "seasonPass",
        status.is_some_and(|(s, _)| s.timeToEventEnd > 0),
    );
    let available = p.available || cx.feature("battle_pass");
    p.available = available;
    let costs = status
        .map(|(s, _)| s.pointsCost.clone())
        .unwrap_or_default();
    let (level, into, need) = season_level(points, &costs);
    p.stats.push(stats(vec![
        cell(
            "Season",
            status.map_or("No active season".into(), |(s, _)| {
                season_label(&s.seasonName)
            }),
        ),
        cell(
            "Pass",
            status.map_or("–", |(s, _)| {
                if s.extGoldPass {
                    "Gold+"
                } else if s.goldPass {
                    "Gold"
                } else {
                    "Free"
                }
            }),
        ),
        cell("Level", level.to_string()),
        cell(
            "Points",
            if need > 0 {
                format!(
                    "{} / {} ({} total)",
                    thousands(into.into()),
                    thousands(need.into()),
                    thousands(points.into())
                )
            } else {
                format!("{} total", thousands(points.into()))
            },
        ),
        cell(
            "Time Left",
            dash(status.map(|(s, at)| countdown(s.timeToEventEnd / 1000, *at, now))),
        ),
        cell(
            "Free rerolls",
            dash(
                (k.season_rerolls.as_ref())
                    .map(|r| format!("daily {} · weekly {}", r.dailyLeft, r.weeklyLeft)),
            ),
        ),
    ]));
    let missions = (k.season_missions.iter())
        .map(|m| {
            let quest = m.questDefinitionModule.as_deref();
            let status = m.missionStatus.as_ref().map(|s| s.r#type as i32);
            (season_period(quest), quest, status)
        })
        .collect();
    p.tables.push(cards(
        "Missions",
        &["Mission", "Period", "Progress", "Status"],
        pass_missions(cx, missions, "Season", "Gold"),
        "No missions received yet",
    ));
    p.badge = badge(
        available,
        0,
        status.map(|(s, at)| secs_left(s.timeToEventEnd / 1000, *at, now).max(0)),
    );
    let season_rewards = l
        .SeasonPassRewardInfoCommand
        .as_ref()
        .map(|(r, _)| {
            [
                ("Free", &r.freeRewardItems),
                ("Gold", &r.goldPassRewardItems),
                ("Gold+", &r.extGoldPassRewardItems),
            ]
            .into_iter()
            .flat_map(|(tier, list)| {
                (list.iter().flatten()).map(move |r| {
                    (
                        r.level,
                        vec![
                            r.level.to_string(),
                            format!("{} ×{}", item_name(&r.lootId), thousands(r.amount.into())),
                            tier.to_string(),
                            yes(r.claimed),
                        ],
                    )
                })
            })
            .collect::<Vec<_>>()
        })
        .map(|mut rows| {
            rows.sort_by_key(|(level, _)| *level);
            rows.into_iter().map(|(_, r)| r).collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Rewards",
        &["Level", "Reward", "Tier", "Claimed"],
        season_rewards,
        "No rewards received yet",
    ));
    p.tabbed = true;
    out.push(p);
}

/// The Return Battle Pass page: its missions, sent only to an account holding the pass.
fn return_battle_pass(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, .. } = *cx;
    let info = l.RecallBattlePassMissionInfoCommand.as_ref();
    let view = l.RecallBattlePassViewCommand.as_ref();
    let mut p = cx.page(
        "recallBattlePass",
        "Return Battle Pass",
        "recallBattlePass",
        view.is_some_and(|(v, _)| v.timeToEventEnd > 0),
    );
    let items: Vec<_> = (info.into_iter())
        .flat_map(|(i, _)| i.missionItems.iter().flatten())
        .collect();
    match info {
        None => {
            p.empty = Some(
                "No missions received. The server sends them only to an account holding the pass."
                    .into(),
            );
        }
        Some((i, at)) => {
            let open = (items.iter())
                .filter(|m| (m.missionStatus.as_ref()).is_none_or(|s| (s.r#type as i32) < 2))
                .count();
            let r = i.refreshInfo.as_deref().cloned().unwrap_or_default();
            p.stats.push(stats(vec![
                cell("Missions", format!("{open} open of {}", items.len())),
                cell(
                    "Ends in",
                    dash(view.map(|(v, at)| countdown(v.timeToEventEnd, *at, now))),
                ),
                cell("Updated", ago_minutes(now.saturating_sub(*at))),
                cell(
                    "Daily rerolls",
                    rerolls(r.dailyLeft, r.dailyCount, r.nextDailyUridium),
                ),
                cell(
                    "Weekly rerolls",
                    rerolls(r.weeklyLeft, r.weeklyCount, r.nextWeeklyUridium),
                ),
            ]));
        }
    }
    let missions = (items.iter())
        .map(|m| {
            let status = m.missionStatus.as_ref().map(|s| s.r#type as i32);
            (
                m.period as usize,
                m.questDefinitionModule.as_deref(),
                status,
            )
        })
        .collect();
    p.tables.push(cards(
        "Missions",
        &["Mission", "Period", "Progress", "Status"],
        pass_missions(cx, missions, "One-off", "VIP"),
        "No missions received yet",
    ));
    p.available |= info.is_some();
    p.badge = badge(
        p.available,
        0,
        view.map(|(v, at)| secs_left(v.timeToEventEnd, *at, now).max(0)),
    );
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// Free rerolls: `2/3 left · next free`, `1/3 left · next 500 uridium`, `0/3 left`.
fn rerolls(left: i32, count: i32, next: i32) -> String {
    let next = match (left, next) {
        (..=0, _) => String::new(),
        (_, ..0) => " · next free".into(),
        (_, n) => format!(" · next {n} uridium"),
    };
    format!("{left}/{count} left{next}")
}

/// The Bonus Calendar page.
fn bonus_calendar(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, .. } = *cx;
    let info = l.MiniClientRewardInfoCommand.as_ref();
    let mut p = cx.page(
        "bonusCalendar",
        "Bonus Calendar",
        "miniclient_reward",
        info.is_some_and(|(i, _)| i.timeToEndEvent > 0),
    );
    let claimed = info.map_or(0, |(i, _)| i.daysClaimed as usize);
    let claimable = info.is_some_and(|(i, _)| i.isClaimable);
    let list: Vec<_> = info
        .map(|(i, _)| i.rewardList.iter().flatten().collect())
        .unwrap_or_default();
    let next = list.get(claimed);
    p.stats.push(stats(vec![
        cell(
            "Claimable now",
            info.map_or("not received yet".into(), |_| yes_lower(claimable)),
        ),
        cell("Days claimed", claimed.to_string()),
        cell(
            "Next reward",
            dash(next.map(|r| format!("{} ×{}", item_name(&r.lootId), thousands(r.amount.into())))),
        ),
        cell(
            "Time left",
            dash(info.map(|(i, at)| countdown(i.timeToEndEvent / 1000, *at, now))),
        ),
    ]));
    let (days, ids) = (list.iter().enumerate())
        .map(|(d, r)| {
            let state = if d < claimed {
                "claimed"
            } else if d == claimed && claimable {
                "claimable"
            } else {
                "locked"
            };
            let row = vec![
                format!("Day {}{}", d + 1, if r.special { " ★" } else { "" }),
                item_name(&r.lootId),
                thousands(r.amount.into()),
                state.into(),
            ];
            (row, r.lootId.clone())
        })
        .unzip();
    p.tables.push(with_icons(
        cards(
            "Days",
            &["Day", "Reward", "Amount", "State"],
            days,
            "No calendar from the server yet (it is sent at login)",
        ),
        ids,
    ));
    p.badge = badge(
        p.available,
        usize::from(claimable),
        info.map(|(i, at)| secs_left(i.timeToEndEvent / 1000, *at, now).max(0)),
    );
    out.push(p);
}

/// The Galaxy Trek page.
fn galaxy_trek(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, .. } = *cx;
    let info = l.SpaceSearchInfoCommand.as_ref().map(|(i, _)| i);
    let keys = (l
        .UpdateSpaceSearchKeyCommand
        .as_ref()
        .map(|(k, _)| k.quantity))
    .or(info.map(|i| i.quantity));
    let sectors: Vec<_> = (l.SpaceSearchSectorRewardsCommand.as_ref())
        .map(|(s, _)| s.rewards.iter().flatten().map(|r| (**r).clone()).collect())
        .unwrap_or_default();
    let mut p = cx.page("galaxyTrek", "Galaxy Trek", "space_search", false);
    let missions = w
        .trek
        .as_ref()
        .map(|(m, _)| m.as_slice())
        .unwrap_or_default();
    let to_claim = sectors.iter().filter(|s| s.unlock && !s.received).count();
    p.stats.push(stats(vec![
        cell("FTL Keys", thousands(keys.unwrap_or(0))),
        cell("Per exploration", dash(info.map(|i| thousands(i.cost)))),
        cell(
            "Planet",
            info.map_or("1 / 40 (0%)".into(), |i| {
                format!("{} / 40 ({}%)", i.planetIndex + 1, i.planetPct)
            }),
        ),
        cell(
            "Missions done",
            if missions.is_empty() {
                "–".into()
            } else {
                format!(
                    "{} / {}",
                    missions.iter().filter(|m| m.done).count(),
                    missions.len()
                )
            },
        ),
        cell("Rewards to claim", to_claim.to_string()),
    ]));
    let rows = (missions.iter())
        .map(|m| {
            let c = m.condition.as_ref();
            vec![
                dash(c.map(super::modules::quest::describe)),
                dash(c.map(|c| format!("{} / {}", thousands(c.progress), thousands(c.goal)))),
                thousands(m.keys.into()),
                if m.done { "Complete" } else { "In progress" }.into(),
            ]
        })
        .collect();
    p.tables.push(cards(
        "Missions",
        &["Mission", "Progress", "FTL Keys", "Status"],
        rows,
        "No missions from the server yet - Refresh",
    ));
    p.badge = badge(p.available, to_claim, None);
    let milestones = (sectors.iter())
        .map(|s| {
            vec![
                format!("planet {}", s.range),
                thousands(s.count.into()),
                if s.received {
                    "claimed"
                } else if s.unlock {
                    CLAIM
                } else {
                    "not reached"
                }
                .into(),
            ]
        })
        .collect();
    p.tables.push(table(
        "Rewards",
        &["Explore planets", "Rewards", "Status"],
        milestones,
        "No milestones from the server yet - Refresh",
    ));
    p.tabbed = true;
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// The NPC Event and Agatus pages.
fn npc_events(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, .. } = *cx;
    for (id, title, window) in [
        ("npcEvent", "NPC Event", "npc_event"),
        ("agatus", "Agatus", "agatus_event"),
    ] {
        let info = if id == "npcEvent" {
            (l.NpcEventInfoCommand.as_ref()).map(|(i, at)| {
                let t = i.timeInfoCommand.as_deref();
                let b = i.bossInfoCommand.as_deref();
                let times = t.map_or((0, 0), |t| (t.timeToEndSpawn, t.timeToNextSpawn));
                (
                    i.r#type,
                    i.textKey.clone(),
                    i.npcID,
                    b.map_or((0, 0), |b| (b.bossCount, b.leftToKill)),
                    times,
                    *at,
                )
            })
        } else {
            (l.AgatusEventInfoCommand.as_ref()).map(|(i, at)| {
                let t = i.timeInfoCommand.as_deref();
                let b = i.bossInfoCommand.as_deref();
                let times = t.map_or((0, 0), |t| (t.timeToEndSpawn, t.timeToNextSpawn));
                (
                    i.r#type,
                    i.textKey.clone(),
                    i.npcID,
                    b.map_or((0, 0), |b| (b.bossCount, b.leftToKill)),
                    times,
                    *at,
                )
            })
        };
        let on = info
            .as_ref()
            .is_some_and(|i| i.0 != WindowType::NO_WINDOW && i.4.0 > 0);
        let mut p = cx.page(id, title, window, on);
        if id == "npcEvent" {
            p.available = on || cx.feature("npc_event") || cx.feature("agatus_event");
        }
        match info {
            Some((kind, key, npc, (bosses, left_to_kill), (end, next), at)) if on => {
                // The times are in milliseconds.
                let secs = |ms: i64| secs_left(ms / 1000, at, now).max(0);
                p.tables.push(fields(vec![
                    cell("Window Type", format!("{kind:?}")),
                    cell("Text Key", key),
                    cell("NPC ID", npc.to_string()),
                    cell(
                        "Boss Progress",
                        format!("{} / {}", bosses - left_to_kill, bosses),
                    ),
                    cell("Left To Kill", left_to_kill.to_string()),
                    cell("End Spawn In", dur(secs(end))),
                    cell("Next Spawn In", dur(secs(next))),
                    cell("Last Update", ago_minutes(now.saturating_sub(at))),
                ]));
            }
            _ => p.empty = Some(NOT_RUNNING.into()),
        }
        p.actions.push(action("refresh", "Refresh"));
        out.push(p);
    }
}

/// The Daily Login page.
fn daily_login(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, now, .. } = *cx;
    let day = l.DailyLoginRewardDayCommand.as_ref();
    let returnee = l.ReturneeLoginRewardInfoCommand.as_ref();
    let mut p = cx.page("dailyLogin", "Daily Login", "returnee_login", false);
    p.panel = PanelState::None;
    if day.is_none() && returnee.is_none() {
        p.empty = Some(
            "No calendar from the server yet. It arrives once the game shows the daily-login window".into(),
        );
    } else {
        let mut rows = vec![];
        if let Some((d, at)) = day {
            rows.extend([
                cell("Month", d.month.to_string()),
                cell("Day", d.day.to_string()),
                cell("Claimable", yes(!d.claimed)),
                cell("Next Month", countdown(d.nextMonthSeconds.into(), *at, now)),
                cell("Event Ended", yes(d.end)),
            ]);
        }
        p.tables.push(fields(rows));
        if let Some((r, _)) = returnee {
            let claimed = r.daysClaimed as usize;
            let (days, ids) = (r.rewardList.iter().flatten().enumerate())
                .map(|(i, item)| {
                    let state = if i < claimed {
                        "claimed"
                    } else if i == claimed && r.isClaimable {
                        "claimable"
                    } else {
                        "locked"
                    };
                    let row = vec![
                        (i + 1).to_string(),
                        item_name(&item.lootId),
                        thousands(item.amount.into()),
                        state.into(),
                    ];
                    (row, item.lootId.clone())
                })
                .unzip();
            p.tables.push(with_icons(
                table(
                    "Returnee calendar",
                    &["Day", "Reward", "Amount", "State"],
                    days,
                    "",
                ),
                ids,
            ));
        }
    }
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// The Mimesis Mutiny page.
fn mimesis_mutiny(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        w,
        k,
        l,
        rewards,
        now,
        unix,
        ..
    } = *cx;
    let info = l.PayloadEscortInfoCommand.as_ref().map(|(i, _)| i);
    let score = l.PayloadEscortScoreCommand.as_ref().map(|(s, _)| s);
    let e = &w.escort;
    let mut p = cx.page("escort", "Mimesis Mutiny", "payload_escort", e.active(now));
    let state = if e.in_session {
        "In a session".to_string()
    } else if e.left(e.gate_close, now) > 0 {
        format!("Entry open · closes in {}", dur(e.left(e.gate_close, now)))
    } else if e.left(e.next_spawn, now) > 0 {
        format!("Next freighter in {}", dur(e.left(e.next_spawn, now)))
    } else {
        NOT_RUNNING.into()
    };
    p.stats.push(EventStats {
        title: Some("Overview".into()),
        cells: vec![
            cell("Escort", state),
            cell(
                "Your score",
                dash(
                    (score.map(|s| s.totalScore).or(info.map(|i| i.totalScore)))
                        .map(|s| thousands(s.into())),
                ),
            ),
            cell(
                "This run",
                dash(score.map(|s| thousands(s.runScore.into()))),
            ),
            cell(
                "Escort Keys",
                if info.is_some() {
                    if e.keys > 0 {
                        thousands(e.keys.into())
                    } else {
                        "0  (none: farm Mimesis squads for keys)".into()
                    }
                } else {
                    "–".into()
                },
            ),
        ],
    });
    let places = (k.escort_rewards.iter())
        .map(|(from, (to, items))| {
            let place = if from == to {
                format!("#{from}")
            } else {
                format!("#{from}–{to}")
            };
            vec![place, items.join(", ")]
        })
        .collect();
    p.tables.push(table(
        "Rewards",
        &["Place", "Rewards"],
        places,
        "Press Load rewards",
    ));
    p.tables.push(earned(rewards, &["Mimesis Mutiny"], unix));
    p.actions = vec![
        action("refresh", "Refresh"),
        action("rewards", "Load rewards"),
    ];
    out.push(p);
}

/// The Chromin Event page.
fn chromin(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { l, .. } = *cx;
    let c = l.ChrominUpdateCommand.as_ref();
    let mut p = cx.page("chromin", "Chromin Event", "chrominEvent", false);
    p.tables.push(fields(vec![
        cell("Active", yes(cx.feature("chrominEvent"))),
        cell(
            "Progress",
            c.map_or("No ChrominUpdateCommand received yet".into(), |(c, _)| {
                format!("{} / {}", thousands(c.currentAmt), thousands(c.maxAmt))
            }),
        ),
    ]));
    out.push(p);
}

/// The Spaceball page.
fn spaceball(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, k, l, now, .. } = *cx;
    let s = l.SpaceBallInitializeScoreCommand.as_ref().map(|(s, _)| s);
    let mut p = cx.page("spaceball", "Spaceball", "spaceball", false);
    let faction = w.hero.as_ref().map(|h| h.faction);
    let name = |f: i32| {
        let Some(n) = super::company::name(f) else {
            return "nobody".to_string();
        };
        if faction == Some(f) {
            format!("{n} (you)")
        } else {
            n.into()
        }
    };
    let leading = s.map(|s| {
        let scores = [(1, s.scoreMars), (2, s.scoreEarth), (3, s.scoreVenus)];
        let top = scores.iter().map(|x| x.1).max().unwrap_or(0);
        let leaders: Vec<_> = scores.iter().filter(|x| x.1 == top).collect();
        if leaders.len() > 1 {
            "tied".into()
        } else {
            name(leaders[0].0)
        }
    });
    p.stats.push(stats(vec![
        cell("MMO", dash(s.map(|s| thousands(s.scoreMars.into())))),
        cell("EIC", dash(s.map(|s| thousands(s.scoreEarth.into())))),
        cell("VRU", dash(s.map(|s| thousands(s.scoreVenus.into())))),
        cell("Leading", dash(leading)),
        cell("Pushed by", dash(s.map(|s| name(s.ownerFactionId)))),
        cell("Ball speed", dash(s.map(|s| s.speed.to_string()))),
        cell(
            "Ball on this map",
            yes_lower(w.ships.values().any(|ship| {
                ship.ship_type.to_lowercase().contains("spaceball")
                    || ship.name.to_lowercase().contains("spaceball")
            })),
        ),
    ]));
    let goals = (k.goals.iter().rev())
        .map(|(at, f, score, gate)| {
            vec![
                ago_minutes(now.saturating_sub(*at)),
                name(*f),
                thousands((*score).into()),
                gate.to_string(),
            ]
        })
        .collect();
    p.tables.push(table(
        "Goals",
        &["Time", "Faction", "Score", "Gate"],
        goals,
        "No goal yet on this connection",
    ));
    out.push(p);
}

/// The events shown only as running or not, with what the game said of them.
fn running_or_not(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        l,
        rewards,
        now,
        unix,
        ..
    } = *cx;
    let invasion = l.InvasionEventInitCommand.as_ref().map(|(i, _)| {
        vec![
            cell("MMO", thousands(i.score_MMO)),
            cell("EIC", thousands(i.score_EIC)),
            cell("VRU", thousands(i.score_VRU)),
            cell("Waves", thousands(i.waveCount.into())),
        ]
    });
    let curcubitor = l.Curcubitor2019Command.as_ref().map(|(c, at)| {
        vec![
            cell("Bosses", thousands(c.bossCount.into())),
            cell("Left To Kill", thousands(c.curcubitorLeftToKill.into())),
            cell("Next In", countdown(c.timeToNext / 1000, *at, now)),
        ]
    });
    let strife = l.PVPSummerEventInfoCommand.as_ref().map(|(s, at)| {
        vec![
            cell(
                "Fever Ends In",
                countdown(s.timeToEndFever / 1000, *at, now),
            ),
            cell(
                "Next Fever In",
                countdown(s.timeToNextFever / 1000, *at, now),
            ),
        ]
    });
    for (id, title, window, data, earned_as) in [
        ("invasion", "Invasion", "invasion", invasion, None),
        ("halloween", "Halloween", "curcubitor", None, None),
        (
            "galacticStrife",
            "Galactic Strife",
            "pvp_summer",
            strife,
            Some("Galactic Strife"),
        ),
        (
            "curcubitor2019",
            "Curcubitor 2019",
            "curcubitor2019",
            curcubitor,
            None,
        ),
    ] {
        let mut p = cx.page(id, title, window, false);
        match data {
            Some(rows) if p.available => p.tables.push(fields(rows)),
            _ if p.available => {
                p.empty = Some("Running now. Open it in the game for details".into())
            }
            _ => p.empty = Some(NOT_RUNNING.into()),
        }
        if let Some(name) = earned_as {
            p.tables.push(earned(rewards, &[name], unix));
        }
        p.actions.push(action("refresh", "Refresh"));
        out.push(p);
    }
}

/// The Gauntlet of Plutus page.
fn plutus(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        w,
        l,
        rewards,
        unix,
        ..
    } = *cx;
    let info = l.PlutusInfoCommand.as_ref().map(|(i, _)| i);
    let points = l.PlutusPointsUpdateCommand.as_ref().map(|(p, _)| p);
    let mut p = cx.page("plutus", "Gauntlet of Plutus", "plutus", false);
    p.available = p.available || cx.feature("gauntletofplutus");
    let status = w.plutus.as_ref().map(|s| match s.mode {
        0 | 1 => "Completed for today",
        2 => "Available (gate open)",
        3 => "Inside gate",
        _ => "Event ended",
    });
    p.stats.push(EventStats {
        title: Some("Overview".into()),
        cells: vec![
            cell(
                "Status",
                status.map_or("No data (open Plutus window in-game)".into(), str::to_owned),
            ),
            cell(
                "Lives",
                dash(w.plutus.as_ref().map(|s| s.lives.to_string())),
            ),
            cell(
                "Time",
                dash(w.plutus.as_ref().map(|s| dur(s.time_left / 1000))),
            ),
            cell("Points", dash(points.map(|p| thousands(p.score.into())))),
        ],
    });
    let records = points
        .map(|p| {
            (p.scoreEntriesList.iter().flatten().enumerate())
                .map(|(i, e)| {
                    vec![
                        (i + 1).to_string(),
                        thousands(e.score.into()),
                        mmss(e.timeInSeconds.into()),
                    ]
                })
                .collect()
        })
        .unwrap_or_default();
    p.tables.push(table(
        "Records",
        &["#", "Score", "Time"],
        records,
        "No records",
    ));
    let tiers = info
        .map(|i| {
            (i.playerRanges.iter().flatten())
                .map(|r| vec![r.from.to_string(), r.to.to_string()])
                .collect()
        })
        .unwrap_or_default();
    p.tables
        .push(table("Reward Tiers", &["Rank From", "Rank To"], tiers, "–"));
    p.tables
        .push(earned(rewards, &["Gauntlet of Plutus"], unix));
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// The World Boss page.
fn world_boss(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx {
        w,
        l,
        rewards,
        now,
        unix,
        ..
    } = *cx;
    let info = l.WorldBossInfoCommand.as_ref();
    let ranking = l.WorldBossRankingInfoCommand.as_ref().map(|(r, _)| r);
    let public = l.PublicWorldBossInfoCommand.as_ref();
    let mut p = cx.page("worldBoss", "World Boss", "worldBoss", w.boss_on(now));
    p.available = p.available || cx.feature("publicWorldBoss");
    if info.is_none() && public.is_none() && !p.available {
        p.empty = Some(NOT_RUNNING.into());
    } else {
        let mut rows = vec![];
        if let Some((i, at)) = info {
            let me = ranking.and_then(|r| r.myRank.as_deref());
            rows.extend([
                cell("Boss Name", i.worldBossName.clone()),
                cell("Title", dash(ranking.map(|r| r.titleStr.clone()))),
                cell(
                    "Health",
                    format!("{} / {}", thousands(i.currHealth), thousands(i.maxHealth)),
                ),
                cell(
                    "Attempts",
                    format!("{} / {}", i.currAttempts, i.maxAttempts),
                ),
                cell("My Rank", dash(me.map(|m| format!("#{}", m.rank)))),
                cell("My Score", dash(me.map(|m| thousands(m.score.into())))),
                cell("Time To End", countdown(i.timeToEventEnd, *at, now)),
            ]);
        }
        if let Some((r, at)) = public {
            let raid = l.PublicWorldBossRaidCommand.as_ref().map(|(r, _)| r);
            let damage = raid.map(|r| {
                r.raidlist
                    .iter()
                    .flatten()
                    .map(|i| i.currDamage)
                    .max()
                    .unwrap_or(0)
            });
            rows.extend([
                section("Raid"),
                cell("Raiding", yes(r.raiding)),
                cell(
                    "Raid Health",
                    format!("{} / {}", thousands(r.currHealth), thousands(r.maxHealth)),
                ),
                cell("Raid Tier", r.currTier.to_string()),
                cell("My Damage", dash(damage.map(thousands))),
                cell("Next Raid", countdown(r.timeToNextRaidSeconds, *at, now)),
                cell(
                    "Raid Event End",
                    countdown(r.timeToEventEndSeconds, *at, now),
                ),
            ]);
        }
        if let Some((r, _)) = l.WorldBossRankingRewardsInfoCommand.as_ref() {
            let ranges = |list: &[Option<Box<orbiter_protocol::RankRewardRangeModule>>]| {
                (list.iter().flatten())
                    .map(|r| format!("{}–{}", r.from, r.to))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            rows.extend([
                section("Ranking Rewards"),
                cell("Event", ranges(&r.rankRewards)),
                cell("Daily", ranges(&r.dailyRankRewards)),
            ]);
        }
        if rows.is_empty() {
            p.empty = Some("Running now. Open it in the game for details".into());
        } else {
            p.tables.push(fields(rows));
        }
    }
    p.tables.push(earned(rewards, &["World Boss"], unix));
    p.actions.push(action("refresh", "Refresh"));
    p.badge = badge(
        p.available,
        0,
        info.map(|(i, at)| secs_left(i.timeToEventEnd, *at, now).max(0)),
    );
    out.push(p);
}

/// The Frozen Lab page: open or closed and for how long, the keys, where the Synk is, the hero's
/// Synk kills and the top ten.
fn frozen_lab(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, now, .. } = *cx;
    let lab = &w.labyrinth;
    let rank = l.FrozenLabyrinthRankInfoCommand.as_ref().map(|(r, _)| r);
    let top: Vec<_> = rank.map_or(vec![], |r| r.topRankers.iter().flatten().collect());
    let (closes, opens) = (lab.closes_in(now), lab.opens_in(now));
    let gate = lab.synk.as_ref().is_some_and(|s| s.gate_active);
    let ended = !gate && closes == 0 && opens == 0;
    let mut p = cx.page(
        "frozenLab",
        "Frozen Lab",
        "frozen_labyrinth",
        lab.known() && !(ended && top.is_empty()),
    );
    if !p.available {
        p.empty = Some(NOT_RUNNING.into());
    } else {
        let state = if closes > 0 {
            format!("Open, closes in {}", dur(closes))
        } else if gate {
            "Open".into()
        } else if opens > 0 {
            format!("Closed, opens in {}", dur(opens))
        } else {
            "Over".into()
        };
        let keys = lab.keys.unwrap_or(0);
        let keys = if keys > 0 {
            thousands(keys.into())
        } else {
            "0 (Frozen aliens inside drop them)".into()
        };
        let synk = match &lab.synk {
            Some(s) if !s.map.is_empty() && (1..=4).contains(&s.zone) => {
                let sides = ["top left", "top right", "bottom left", "bottom right"];
                let side = sides[(s.zone - 1) as usize];
                format!("At large: {} {} ({side})", s.map, s.zone)
            }
            Some(s) if s.respawn_left(now) > 0 => {
                format!("Killed, back in {}", dur(s.respawn_left(now)))
            }
            _ => "–".into(),
        };
        let me = rank.and_then(|r| r.myRank.as_deref());
        let kills = me.map_or("0".into(), |m| match m.rank {
            r if r > 0 => format!("{} (rank #{r})", thousands(m.kills.into())),
            _ => thousands(m.kills.into()),
        });
        p.tables.push(fields(vec![
            cell("Labyrinth", state),
            cell("Labyrinth Keys", keys),
            cell("Synk", synk),
            cell("Your Synk kills", kills),
        ]));
        let rows = (top.iter())
            .map(|r| {
                vec![
                    r.rank.to_string(),
                    r.name.clone(),
                    r.lastKillTime.clone(),
                    thousands(r.kills.into()),
                ]
            })
            .collect();
        p.tables.push(table(
            "Synk kills",
            &["Rank", "Name", "Last kill", "Kills"],
            rows,
            "Nobody has killed the Synk yet",
        ));
    }
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// The Fiesta Gate page.
fn fiesta_gate(cx: &Ctx, out: &mut Vec<EventPage>) {
    let Ctx { w, l, .. } = *cx;
    let window = w.fiesta.as_ref();
    let points = w.fiesta_points.as_ref();
    let raw = l.Birthday2025PointRewardCommand.as_ref().map(|(r, _)| r);
    let mut p = cx.page("fiesta", "Fiesta Gate", "birthday_2025", false);
    p.available = p.available || cx.feature("birthday2025");
    let tier = |t: i32| {
        ["Tranquil", "Moderate", "Challenging", "Intense", "Mythic"]
            .get((t - 1) as usize)
            .copied()
            .unwrap_or("–")
    };
    p.tables.push(fields(vec![
        cell("Event Active", yes(p.available)),
        section("Gate"),
        cell("Window Ready", yes(window.is_some())),
        cell(
            "Highest Unlocked",
            tier(window.map_or(1, |w| w.max_open_tier())),
        ),
        cell(
            "Galaxy Coupons",
            thousands(window.map_or(0, |w| w.coupons).into()),
        ),
        section("Activity"),
        cell(
            "Level",
            thousands(points.map_or(0, |p| p.reward_level).into()),
        ),
        cell(
            "Points",
            format!(
                "{} / {}",
                thousands(raw.map_or(0, |r| r.curPoints).into()),
                thousands(raw.map_or(0, |r| r.curLevelPoints).into())
            ),
        ),
        cell("Claimable", yes(points.is_some_and(|p| p.claimable()))),
        cell(
            "Claimed Levels",
            match points.map(|p| &p.claimed) {
                Some(c) if !c.is_empty() => {
                    c.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")
                }
                _ => "–".into(),
            },
        ),
    ]));
    p.actions.push(action("refresh", "Refresh"));
    out.push(p);
}

/// A reward the game lets claim now.
const CLAIM: &str = "● claim";

/// What a page's button asks the game (`event`'s `action`).
pub fn action_messages(w: &World, event: &str, action: &str) -> Result<Vec<Message>, String> {
    use orbiter_protocol as p;
    Ok(match (event, action) {
        ("apotheosis", "refresh") => vec![Message::ApotheosisProgressRequest(
            p::ApotheosisProgressRequest {},
        )],
        ("expedition", "refresh") => {
            vec![Message::ExpeditionInfoRequest(p::ExpeditionInfoRequest {})]
        }
        ("expedition", "ships") => vec![Message::ExpeditionShipListRequest(
            p::ExpeditionShipListRequest {},
        )],
        ("vog", "query") => vec![Message::StrikeAndExitInfoRequest(
            p::StrikeAndExitInfoRequest {},
        )],
        ("trinity", "refresh") => {
            vec![Message::TrinityTrialsUIRequest(p::TrinityTrialsUIRequest {
                optionalType: p::OptionalType::INIT,
            })]
        }
        ("voyagers", "query") => vec![Message::VoyagersUIRequest(p::VoyagersUIRequest {})],
        ("galaxyTrek", "refresh") => {
            use p::SpaceSearchRequestAction as A;
            [A::ssAtlas, A::ssMissionList, A::ssSectorRewardsList]
                .into_iter()
                .map(|action| {
                    Message::SpaceSearchRequest(p::SpaceSearchRequest {
                        count: 0,
                        action,
                        id: 0,
                    })
                })
                .collect()
        }
        ("recallBattlePass", "refresh") => vec![recall_missions_request(w)],
        ("dailyLogin", "refresh") => vec![Message::DailyLoginRewardDayRequest(
            p::DailyLoginRewardDayRequest {},
        )],
        ("escort", "rewards") => {
            let ranges = (w.event_pages.last.PayloadEscortInfoCommand.as_ref())
                .map(|(i, _)| {
                    i.playerRankRanges
                        .iter()
                        .flatten()
                        .map(|r| r.from)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if ranges.is_empty() {
                return Err("No reward places from the server yet".into());
            }
            (ranges.into_iter())
                .map(|from| {
                    Message::RankRewardRequest(p::RankRewardRequest {
                        ranking: from,
                        rankType: p::RankRewardRequestRankType::PAYLOAD_ESCORT,
                    })
                })
                .collect()
        }
        // The rest have no info request: the page re-reads what the game last said.
        (_, "refresh") => vec![],
        _ => return Err(format!("No such action: {event} {action}")),
    })
}

/// `1:02:03`, the Apotheosis countdown.
fn hms(s: i64) -> String {
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// `02:05`.
fn mmss(s: i64) -> String {
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn amount_range(min: i32, max: i32) -> String {
    if min == max {
        thousands(min.into())
    } else {
        format!("{}–{}", thousands(min.into()), thousands(max.into()))
    }
}

fn booster(kind: orbiter_protocol::EternalBlacklightBoosterCommandBoosterType) -> String {
    use orbiter_protocol::EternalBlacklightBoosterCommandBoosterType as B;
    match kind {
        B::ABILITY_COOLDOWN_TIME => "Ability cooldown",
        B::DAMAGE => "Damage",
        B::DMG_LASER => "Laser damage",
        B::DMG_ROCKET => "Rocket damage",
        B::HITCHANCE_LASER => "Laser hit chance",
        B::HITPOINTS => "Hit points",
        B::SHIELD => "Shield",
        B::SPEED => "Speed",
    }
    .into()
}

/// The Deep Space Echoes' condition text keys, as the client words them.
fn dse_condition(key: &str) -> String {
    match key {
        "window_dse_vic_con1" => "Destroy all enemies.",
        "window_dse_vic_con2" => "Destroy %VALUE%.",
        "window_dse_vic_con3" => "Protect allied NPC from being destroyed.",
        "window_dse_vic_con4" => "Protect allied NPC to the destination.",
        "window_dse_fail_con1" => "Your ship is destroyed.",
        "window_dse_fail_con2" => "Allied NPC or your ship is destroyed.",
        "" => "–",
        other => other,
    }
    .into()
}

/// The Trinity Trials' attribute (Hellfire Arena…) by its number.
fn trinity_attribute(kind: i32) -> String {
    match kind {
        1 => "Hellfire Arena".into(),
        k => format!("Gate {k}"),
    }
}

/// A Trinity OS module rarity by its number (`Common`…).
fn rarity(r: &str) -> String {
    const R: [&str; 7] = [
        "Common",
        "Uncommon",
        "Rare",
        "Epic",
        "Masterpiece",
        "Legendary",
        "Ultimate",
    ];
    (r.parse::<usize>().ok())
        .and_then(|i| R.get(i.wrapping_sub(1)).or(R.get(i)))
        .map_or_else(|| r.to_owned(), |r| (*r).to_owned())
}

/// `12.5%` from a share sent as text (a fraction, or out of 100 or 10,000).
fn percent(v: &str) -> String {
    match v.parse::<f64>() {
        Ok(x) if x <= 1.0 => format!("{:.1}%", x * 100.0),
        Ok(x) if x > 100.0 => format!("{:.1}%", x / 100.0),
        Ok(x) => format!("{x:.1}%"),
        Err(_) => v.to_owned(),
    }
}

/// A pass's rewards (Trinity, Voyagers), level by level: free and VIP, each with its state.
type PassItems<'a> = [&'a [Option<Box<orbiter_protocol::PassItemModule>>]; 2];

fn pass_table(title: &str, pass: Option<PassItems>, empty: &str) -> EventTable {
    use orbiter_protocol::PassItemStatusType as S;
    let state = |s: S| match s {
        S::LOCK => "locked (VIP)",
        S::CLAIMED => "claimed",
        S::CLAIMABLE => CLAIM,
        S::BELOW_LEVEL => "not reached",
    };
    let mut levels: BTreeMap<i32, [Option<(String, &str)>; 2]> = BTreeMap::new();
    if let Some(lists) = pass {
        for (i, list) in lists.into_iter().enumerate() {
            for item in list.iter().flatten() {
                levels.entry(item.level).or_default()[i] = Some((
                    format!(
                        "{} ×{}",
                        item_name(&item.lootId),
                        thousands(item.amount.into())
                    ),
                    state(item.statusType),
                ));
            }
        }
    }
    let rows = (levels.into_iter())
        .map(|(level, [free, vip])| {
            let split = |x: Option<(String, &str)>| {
                x.map_or(("–".into(), "–".into()), |(a, b)| (a, b.to_owned()))
            };
            let (fr, fs) = split(free);
            let (vr, vs) = split(vip);
            vec![format!("Level {level}"), fr, fs, vr, vs]
        })
        .collect();
    cards(
        title,
        &["Level", "Free reward", "Free", "VIP reward", "VIP"],
        rows,
        empty,
    )
}

/// `Season 3` for `sp_season-name_3`.
fn season_label(name: &str) -> String {
    match name
        .strip_prefix("sp_season-name_")
        .and_then(|n| n.parse::<u32>().ok())
    {
        Some(n) => format!("Season {n}"),
        None => name.to_owned(),
    }
}

/// The season level reached with `points`, the points into the next and what it needs:
/// each level costs its entry of `costs`.
fn season_level(points: i32, costs: &[i32]) -> (i32, i32, i32) {
    let mut left = points;
    for (level, &cost) in costs.iter().enumerate() {
        if cost <= 0 || left < cost {
            return (level as i32, left, cost.max(0));
        }
        left -= cost;
    }
    (costs.len() as i32, left, 0)
}

/// A season mission's period by its quest's type: 0 daily, 1 weekly, 2 the season's.
fn season_period(q: Option<&orbiter_protocol::QuestDefinitionModule>) -> usize {
    use orbiter_protocol::QuestType as T;
    match (q.into_iter().flat_map(|q| q.types.iter().flatten())).next() {
        Some(t) if t.r#type == T::DAILY => 0,
        Some(t) if t.r#type == T::WEEKLY => 1,
        _ => 2,
    }
}

/// A pass mission: its period (0 daily, 1 weekly, 2 the rest), its quest, its status
/// (`…MissionStatusType`).
type PassMission<'a> = (
    usize,
    Option<&'a orbiter_protocol::QuestDefinitionModule>,
    Option<i32>,
);

/// A pass's mission rows, daily first, then weekly, then the rest (`last`: their period's
/// name); each by its quest's title, its progress, its status (`tier`: the paid pass's name).
fn pass_missions(
    cx: &Ctx,
    mut missions: Vec<PassMission>,
    last: &str,
    tier: &str,
) -> Vec<Vec<String>> {
    missions.sort_by_key(|(period, ..)| *period);
    (missions.into_iter().enumerate())
        .map(|(i, (period, quest, status))| {
            let title = quest.and_then(|q| cx.titles.get(&q.id)).cloned();
            vec![
                title.unwrap_or_else(|| format!("Mission {}", i + 1)),
                ["Daily", "Weekly", last][period.min(2)].into(),
                quest.map_or("–".into(), |q| pass_progress(cx.w, q, done(status))),
                pass_status(status, tier),
            ]
        })
        .collect()
}

/// A pass mission's status done: completed, the paid pass's or not.
fn done(status: Option<i32>) -> bool {
    matches!(status, Some(3..=5))
}

/// A pass mission's progress: each mandatory condition counting past 1, as far as the game last
/// said (`12 / 30 · 1 / 5`); else `done` or `–`.
fn pass_progress(w: &World, q: &orbiter_protocol::QuestDefinitionModule, done: bool) -> String {
    use orbiter_protocol::{QuestCaseModule, QuestConditionModule};
    fn condition<'q>(c: &'q QuestConditionModule, out: &mut Vec<&'q QuestConditionModule>) {
        out.push(c);
        for sub in c.subConditions.iter().flatten() {
            condition(sub, out);
        }
    }
    fn case<'q>(c: &'q QuestCaseModule, out: &mut Vec<&'q QuestConditionModule>) {
        for e in c.modifier.iter().flatten() {
            if let Some(c) = &e.condition {
                condition(c, out);
            }
            if let Some(c) = &e.questCase {
                case(c, out);
            }
        }
    }
    let mut conditions = Vec::new();
    if let Some(root) = &q.rootCase {
        case(root, &mut conditions);
    }
    let parts: Vec<String> = (conditions.into_iter())
        .filter(|c| c.mandatory && c.targetValue > 1)
        .map(|c| {
            let said = c.state.as_deref().map_or(0, |s| s.currentValue);
            let now = w.condition_states.get(&c.id).map_or(said, |s| s.0);
            format!(
                "{} / {}",
                thousands(now.min(c.targetValue)),
                thousands(c.targetValue)
            )
        })
        .collect();
    match parts.is_empty() {
        false => parts.join(" · "),
        true if done => "done".into(),
        true => "–".into(),
    }
}

/// A pass mission's status (`…MissionStatusType`), `tier` naming the paid pass.
fn pass_status(status: Option<i32>, tier: &str) -> String {
    match status {
        None => "–".into(),
        Some(0) => "Running".into(),
        Some(1) => format!("{tier} running"),
        Some(2) => format!("{tier} locked"),
        Some(3) => "Completed".into(),
        Some(4) => format!("{tier} completed"),
        Some(5) => format!("{tier} locked (done)"),
        Some(n) => format!("Unknown ({n})"),
    }
}

/// The Return Battle Pass's id, once the game said it (its missions, or its view).
pub fn recall_special_id(w: &World) -> Option<i32> {
    let l = &w.event_pages.last;
    let info = l
        .RecallBattlePassMissionInfoCommand
        .as_ref()
        .map(|(i, _)| i.specialId);
    let view = l
        .RecallBattlePassViewCommand
        .as_ref()
        .map(|(v, _)| v.specialId);
    info.into_iter().chain(view).find(|&id| id > 0)
}

/// The next Return Battle Pass request number: past the highest the game answered.
pub fn recall_request_id(w: &World) -> i32 {
    let l = &w.event_pages.last;
    let info = l
        .RecallBattlePassMissionInfoCommand
        .as_ref()
        .map(|(i, _)| i.requestId);
    let view = l
        .RecallBattlePassViewCommand
        .as_ref()
        .map(|(v, _)| v.requestId);
    info.into_iter().chain(view).max().unwrap_or(0) + 1
}

/// The Return Battle Pass's missions asked for: by the pass's id once the game said it, else
/// its view (which says it); with the next request number.
fn recall_missions_request(w: &World) -> Message {
    recall_missions_message(w, recall_request_id(w))
}

/// [`recall_missions_request`], as request number `request`.
pub fn recall_missions_message(w: &World, request: i32) -> Message {
    use orbiter_protocol as p;
    let special = recall_special_id(w);
    match special {
        Some(special_id) => {
            Message::RecallBattlePassMissionRequest(p::RecallBattlePassMissionRequest {
                requestId: request,
                specialId: special_id,
            })
        }
        None => Message::RecallBattlePassActionRequest(p::RecallBattlePassActionRequest {
            action: p::RecallBattlePassActionRequestAction::VIEW,
            requestId: request,
            specialId: 0,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol as p;

    fn page<'a>(pages: &'a [EventPage], id: &str) -> &'a EventPage {
        pages.iter().find(|p| p.id == id).unwrap()
    }

    fn stat<'a>(page: &'a EventPage, label: &str) -> &'a str {
        (page.stats.iter().flat_map(|s| &s.cells))
            .find(|(l, _)| l == label)
            .map(|(_, v)| v.as_str())
            .unwrap()
    }

    fn field<'a>(page: &'a EventPage, label: &str) -> &'a str {
        (page.tables.iter().flat_map(|t| &t.rows))
            .find(|r| r[0] == label)
            .map(|r| r[1].as_str())
            .unwrap()
    }

    fn mission(
        id: i32,
        kind: p::SeasonPassMissionStatusModuleMissionStatusType,
    ) -> p::SeasonPassMissionModule {
        p::SeasonPassMissionModule {
            questDefinitionModule: Some(Box::new(p::QuestDefinitionModule {
                id,
                ..Default::default()
            })),
            missionStatus: Some(Box::new(p::SeasonPassMissionStatusModule { r#type: kind })),
        }
    }

    #[test]
    fn words_numbers_and_times() {
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(-1000), "-1,000");
        assert_eq!(thousands(999), "999");
        assert_eq!(dur(54 * 86_400 + 5 * 3600 + 120), "54d 5h 2m");
        assert_eq!(dur(3725), "1h 2m");
        assert_eq!(dur(125), "2m 5s");
        assert_eq!(dur(0), "–");
        assert_eq!(season_label("sp_season-name_3"), "Season 3");
        assert_eq!(season_level(250, &[100, 100, 100]), (2, 50, 100));
        assert_eq!(season_level(0, &[]), (0, 0, 0));
    }

    #[test]
    fn season_missions_are_replaced_or_appended() {
        use p::SeasonPassMissionStatusModuleMissionStatusType as T;
        let mut k = Kept::default();
        let info = |kind, items| {
            Message::SeasonPassMissionInfoCommand(p::SeasonPassMissionInfoCommand {
                missionItems: items,
                missionInfoType: kind,
                ..Default::default()
            })
        };
        use p::SeasonPassMissionInfoCommandMissionInfoType as I;
        k.apply(
            &info(
                I::REPLACE,
                vec![
                    Some(Box::new(mission(1, T::NORMAL_RUNNING))),
                    Some(Box::new(mission(2, T::GOLD_LOCKED_INCOMPLETE))),
                ],
            ),
            0,
        );
        k.apply(
            &info(
                I::APPEND,
                vec![
                    Some(Box::new(mission(2, T::NORMAL_COMPLETED))),
                    Some(Box::new(mission(3, T::NORMAL_RUNNING))),
                ],
            ),
            0,
        );
        assert_eq!(k.season_missions.len(), 3);
        assert_eq!(
            (k.season_missions[1].missionStatus.as_ref()).map(|s| s.r#type),
            Some(T::NORMAL_COMPLETED)
        );
        // Replaced: a season mission done, a daily one counting, the rerolls left.
        let mut daily = mission(9, T::GOLD_RUNNING);
        let q = daily.questDefinitionModule.as_mut().unwrap();
        q.types = vec![Some(Box::new(p::QuestTypeModule {
            r#type: p::QuestType::DAILY,
        }))];
        q.rootCase = Some(Box::new(counting(77, 30, 12)));
        k.apply(
            &Message::SeasonPassMissionInfoCommand(p::SeasonPassMissionInfoCommand {
                missionItems: vec![
                    Some(Box::new(mission(4, T::NORMAL_COMPLETED))),
                    Some(Box::new(daily)),
                ],
                refreshInfo: Some(Box::new(p::RefreshQuestInfo {
                    dailyLeft: 1,
                    weeklyLeft: 2,
                    ..Default::default()
                })),
                missionInfoType: I::REPLACE,
            }),
            0,
        );
        assert_eq!(k.season_missions.len(), 2);

        let mut w = World {
            event_pages: k,
            ..Default::default()
        };
        // The condition's progress since, as the quest updates say it.
        w.condition_states.insert(77, (15, true, false));
        let titles = BTreeMap::from([(9, "Daily Hunt".to_owned())]);
        let pages = pages(&w, &[], &titles, 0, 0);
        let season = page(&pages, "seasonPass");
        assert_eq!(stat(season, "Free rerolls"), "daily 1 · weekly 2");
        assert_eq!(
            season.tables[0].rows,
            vec![
                vec!["Daily Hunt", "Daily", "15 / 30", "Gold running"],
                vec!["Mission 2", "Season", "done", "Completed"],
            ]
        );
    }

    /// A quest case with one mandatory condition: its id, goal and progress.
    fn counting(id: i32, goal: i64, now: i64) -> p::QuestCaseModule {
        p::QuestCaseModule {
            modifier: vec![Some(Box::new(p::QuestElementModule {
                condition: Some(Box::new(p::QuestConditionModule {
                    id,
                    targetValue: goal,
                    mandatory: true,
                    state: Some(Box::new(p::QuestConditionStateModule {
                        currentValue: now,
                        ..Default::default()
                    })),
                    ..Default::default()
                })),
                ..Default::default()
            }))],
            ..Default::default()
        }
    }

    #[test]
    fn the_return_battle_pass_shows_its_missions_and_asks_for_them() {
        use p::RecallBattlePassMissionStatusModuleMissionStatusType as T;
        let mut w = World::default();
        // Nothing yet: the view asked for.
        let asked = action_messages(&w, "recallBattlePass", "refresh").unwrap();
        assert!(matches!(
            &asked[..],
            [Message::RecallBattlePassActionRequest(r)] if r.requestId == 1 && r.specialId == 0
        ));
        let none = pages(&w, &[], &BTreeMap::new(), 0, 0);
        let pass = page(&none, "recallBattlePass");
        assert!(!pass.available && pass.empty.is_some());
        let mission = |period, kind, quest: i32| {
            Some(Box::new(p::RecallBattlePassMissionModule {
                missionStatus: Some(Box::new(p::RecallBattlePassMissionStatusModule {
                    r#type: kind,
                })),
                period,
                questDefinitionModule: Some(Box::new(p::QuestDefinitionModule {
                    id: quest,
                    rootCase: Some(Box::new(counting(quest, 5, 2))),
                    ..Default::default()
                })),
                ..Default::default()
            }))
        };
        w.apply(
            &Message::RecallBattlePassViewCommand(p::RecallBattlePassViewCommand {
                specialId: 7,
                requestId: 1,
                timeToEventEnd: 3600,
                ..Default::default()
            }),
            0,
        );
        w.apply(
            &Message::RecallBattlePassMissionInfoCommand(p::RecallBattlePassMissionInfoCommand {
                specialId: 7,
                requestId: 2,
                refreshInfo: Some(Box::new(p::RecallBattlePassMissionRefreshInfo {
                    dailyLeft: 1,
                    dailyCount: 2,
                    nextDailyUridium: -1,
                    weeklyCount: 1,
                    nextWeeklyUridium: 500,
                    ..Default::default()
                })),
                missionItems: vec![
                    mission(p::Period::SEASON, T::VIP_LOCKED_INCOMPLETE, 3),
                    mission(p::Period::DAILY, T::NORMAL_RUNNING, 1),
                    mission(p::Period::WEEKLY, T::NORMAL_COMPLETED, 2),
                ],
                ..Default::default()
            }),
            0,
        );
        let shown = pages(&w, &[], &BTreeMap::new(), 120_000, 0);
        let pass = page(&shown, "recallBattlePass");
        assert!(pass.available);
        assert_eq!(stat(pass, "Missions"), "1 open of 3");
        assert_eq!(stat(pass, "Ends in"), "58m 0s");
        assert_eq!(stat(pass, "Updated"), "2m ago");
        assert_eq!(stat(pass, "Daily rerolls"), "1/2 left · next free");
        assert_eq!(stat(pass, "Weekly rerolls"), "0/1 left");
        let rows: Vec<_> = (pass.tables[0].rows.iter())
            .map(|r| (r[1].as_str(), r[3].as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Daily", "Running"),
                ("Weekly", "Completed"),
                ("One-off", "VIP locked")
            ]
        );
        assert_eq!(pass.tables[0].rows[0][2], "2 / 5");
        // The pass's id known: its missions asked for, the next request number.
        let asked = action_messages(&w, "recallBattlePass", "refresh").unwrap();
        assert!(matches!(
            &asked[..],
            [Message::RecallBattlePassMissionRequest(r)] if r.requestId == 3 && r.specialId == 7
        ));
    }

    #[test]
    fn the_list_badges_claims_then_time_left_then_running() {
        assert_eq!(badge(false, 0, Some(60)), None);
        let b = |text: &str, ready| {
            Some(Badge {
                text: text.into(),
                ready,
            })
        };
        assert_eq!(badge(true, 0, None), b("running", false));
        assert_eq!(badge(true, 0, Some(0)), b("running", false));
        assert_eq!(badge(true, 0, Some(3725)), b("1h 2m", false));
        assert_eq!(badge(false, 2, Some(3725)), b("2 to claim", true));

        // The bonus calendar: a day to claim, then its time left once claimed.
        let mut w = World::default();
        let calendar = |claimable| {
            Message::MiniClientRewardInfoCommand(p::MiniClientRewardInfoCommand {
                isClaimable: claimable,
                timeToEndEvent: 7_200_000,
                ..Default::default()
            })
        };
        w.event_pages.apply(&calendar(true), 0);
        let pages = pages(&w, &[], &BTreeMap::new(), 0, 0);
        let bonus = page(&pages, "bonusCalendar");
        assert_eq!(bonus.badge, b("1 to claim", true));
        assert!(bonus.tables[0].cards);
        w.event_pages.apply(&calendar(false), 0);
        let pages = super::pages(&w, &[], &BTreeMap::new(), 60_000, 0);
        assert_eq!(page(&pages, "bonusCalendar").badge, b("1h 59m", false));
        // An event that isn't on has none.
        assert_eq!(page(&pages, "spaceball").badge, None);
    }

    #[test]
    fn spaceball_goals_keep_the_score() {
        let mut w = World::default();
        w.event_pages.apply(
            &Message::SpaceBallInitializeScoreCommand(p::SpaceBallInitializeScoreCommand {
                scoreMars: 1,
                scoreEarth: 2,
                scoreVenus: 0,
                ownerFactionId: 0,
                speed: 3,
            }),
            0,
        );
        w.event_pages.apply(
            &Message::SpaceBallUpdateScoreCommand(p::SpaceBallUpdateScoreCommand {
                factionId: 1,
                score: 3,
                gateId: 7,
            }),
            5_000,
        );
        let pages = pages(&w, &[], &BTreeMap::new(), 65_000, 0);
        let ball = page(&pages, "spaceball");
        assert_eq!(stat(ball, "MMO"), "3");
        assert_eq!(stat(ball, "Leading"), "MMO");
        assert_eq!(ball.tables[0].rows, vec![vec!["1m ago", "MMO", "3", "7"]]);
    }

    #[test]
    fn the_panel_pill_reads_the_layout() {
        let item = |id: &str, visible, maximized| {
            Some(Box::new(p::AnyItemCommand::WindowItemCommand(Box::new(
                p::WindowItemCommand {
                    itemId: id.into(),
                    visible,
                    maximized,
                    width: 400,
                    height: 300,
                    ..Default::default()
                },
            ))))
        };
        let mut w = World::default();
        let layout = Message::UIFeatureBarCommand(p::UIFeatureBarCommand {
            featureBarItems: vec![
                item("apotheosis", true, true),
                item("eternal_blacklight", true, false),
            ],
            ..Default::default()
        });
        w.apply(&layout, 0);
        w.features.insert("eternal_blacklight".into(), true);
        let pages = pages(&w, &[], &BTreeMap::new(), 0, 0);
        assert_eq!(page(&pages, "apotheosis").panel, PanelState::Open);
        assert_eq!(page(&pages, "eternal").panel, PanelState::Closed);
        assert!(page(&pages, "eternal").available);
        assert_eq!(page(&pages, "galaxyTrek").panel, PanelState::Unlisted);
        assert!(!page(&pages, "galaxyTrek").available);
        // Orbiter opened it (`show_window`).
        w.seen.open.insert("space_search");
        let pages = super::pages(&w, &[], &BTreeMap::new(), 0, 0);
        assert_eq!(page(&pages, "galaxyTrek").panel, PanelState::Open);
    }

    #[test]
    fn eternal_blacklight_reads_its_ranking_and_boosters() {
        use p::EternalBlacklightBoosterCommandBoosterType as B;
        let mut w = World::default();
        w.ebg.cpus = Some(4);
        w.ebg.wave = 12;
        w.event_pages.apply(
            &Message::EternalBlacklightRankingEventInfoCommand(
                p::EternalBlacklightRankingEventInfoCommand {
                    isEventEnabled: true,
                    rankInfoCommand: Some(Box::new(p::EternalBlacklightRankInfoCommand {
                        topRankers: vec![Some(Box::new(p::EternalBlacklightRankModule {
                            lastUpdateTime: "12:00".into(),
                            waves: 80,
                            rank: 1,
                            name: "Ace".into(),
                        }))],
                        myRank: None,
                    })),
                    playerRankRanges: vec![],
                },
            ),
            0,
        );
        w.event_pages.apply(
            &Message::EternalBlacklightInfoCommand(p::EternalBlacklightInfoCommand {
                boosterInfoCommand: Some(Box::new(p::EternalBlacklightBoosterInfoCommand {
                    currentBooster: vec![Some(Box::new(p::EternalBlacklightBoosterCommand {
                        boosterType: B::SHIELD,
                        value: 15,
                    }))],
                    ..Default::default()
                })),
                ..Default::default()
            }),
            0,
        );
        let reward = EventRewardView {
            at: 0,
            event: "Eternal Blacklight".into(),
            rank: 3,
            items: vec![crate::api::EventRewardItem {
                name: "UCB-100".into(),
                amount: Some(1000),
                level: None,
                icon: None,
            }],
        };
        let pages = pages(&w, &[reward], &BTreeMap::new(), 0, 120_000);
        let ebg = page(&pages, "eternal");
        assert_eq!(stat(ebg, "Event Enabled"), "Yes");
        assert_eq!(stat(ebg, "CPUs"), "4");
        assert_eq!(stat(ebg, "Current Wave"), "12");
        assert_eq!(ebg.tables[0].rows, vec![vec!["Shield", "15%"]]);
        assert_eq!(ebg.tables[1].rows, vec![vec!["#1", "Ace", "80", "12:00"]]);
        assert_eq!(
            ebg.tables[2].rows,
            vec![vec!["2m ago", "#3", "UCB-100 ×1000"]]
        );
    }

    #[test]
    fn npc_event_counts_down_from_the_time_info() {
        let mut w = World::default();
        let pages_at = |w: &World, now| pages(w, &[], &BTreeMap::new(), now, 0);
        assert_eq!(
            page(&pages_at(&w, 0), "npcEvent").empty.as_deref(),
            Some(NOT_RUNNING)
        );
        w.event_pages.apply(
            &Message::NpcEventInfoCommand(p::NpcEventInfoCommand {
                r#type: WindowType::STANDARD,
                textKey: "npc_event_x".into(),
                npcID: 90,
                bossInfoCommand: Some(Box::new(p::NpcEventBossInfoCommand {
                    bossCount: 5,
                    leftToKill: 2,
                })),
                ..Default::default()
            }),
            0,
        );
        w.event_pages.apply(
            &Message::NpcEventTimeInfoCommand(p::NpcEventTimeInfoCommand {
                timeToEndSpawn: 600_000,
                timeToNextSpawn: 0,
            }),
            1_000,
        );
        let pages = pages_at(&w, 61_000);
        let npc = page(&pages, "npcEvent");
        assert!(npc.available);
        assert_eq!(field(npc, "Boss Progress"), "3 / 5");
        assert_eq!(field(npc, "End Spawn In"), "9m 0s");
    }

    #[test]
    fn escort_place_rewards_are_asked_per_range_and_kept() {
        let mut w = World::default();
        assert!(action_messages(&w, "escort", "rewards").is_err());
        w.event_pages.apply(
            &Message::PayloadEscortInfoCommand(p::PayloadEscortInfoCommand {
                playerRankRanges: vec![
                    Some(Box::new(p::RankRewardRangeModule { from: 1, to: 1 })),
                    Some(Box::new(p::RankRewardRangeModule { from: 2, to: 10 })),
                ],
                ..Default::default()
            }),
            0,
        );
        let asked = action_messages(&w, "escort", "rewards").unwrap();
        assert_eq!(asked.len(), 2);
        assert!(matches!(&asked[1], Message::RankRewardRequest(r)
            if r.ranking == 2 && r.rankType == p::RankRewardRequestRankType::PAYLOAD_ESCORT));
        w.event_pages.apply(
            &Message::RankRewardCommand(p::RankRewardCommand {
                rankType: p::RankRewardCommandRankType::PAYLOAD_ESCORT,
                rewardRange: Some(Box::new(p::RankRewardRangeModule { from: 2, to: 10 })),
                rewardContentModuleList: vec![Some(Box::new(
                    AnyRewardContentModule::RewardModule(Box::new(p::RewardModule {
                        lootId: "ammunition_laser_ucb-100".into(),
                        amount: 5000,
                    })),
                ))],
            }),
            0,
        );
        let pages = pages(&w, &[], &BTreeMap::new(), 0, 0);
        assert_eq!(
            page(&pages, "escort").tables[0].rows,
            vec![vec!["#2–10", "UCB-100 ×5,000"]]
        );
    }

    #[test]
    fn refresh_sends_each_events_info_request() {
        let w = World::default();
        assert!(matches!(
            action_messages(&w, "trinity", "refresh").unwrap()[..],
            [Message::TrinityTrialsUIRequest(p::TrinityTrialsUIRequest {
                optionalType: p::OptionalType::INIT
            })]
        ));
        assert_eq!(
            action_messages(&w, "galaxyTrek", "refresh").unwrap().len(),
            3
        );
        assert!(
            action_messages(&w, "eternal", "refresh")
                .unwrap()
                .is_empty()
        );
        assert!(action_messages(&w, "eternal", "nope").is_err());
        // Every page's buttons are known.
        for page in pages(&w, &[], &BTreeMap::new(), 0, 0) {
            for a in &page.actions {
                if !(page.id == "escort" && a.id == "rewards") {
                    assert!(
                        action_messages(&w, &page.id, &a.id).is_ok(),
                        "{} {}",
                        page.id,
                        a.id
                    );
                }
            }
        }
    }

    #[test]
    fn frozen_lab_says_where_the_synk_is_and_who_killed_it() {
        let rank = |rank: i32, name: &str, kills: i32| {
            Some(Box::new(p::FrozenLabyrinthRankModule {
                rank,
                lastKillTime: "17/12 11:38".into(),
                name: name.into(),
                kills,
            }))
        };
        let mut w = World::default();
        let pages = pages(&w, &[], &BTreeMap::new(), 0, 0);
        assert!(page(&pages, "frozenLab").empty.is_some());
        w.apply(
            &Message::FrozenLabyrinthInfoCommand(p::FrozenLabyrinthInfoCommand {
                timeInfo: Some(Box::new(p::FrozenLabyrinthTimeInfoCommand {
                    timeToNextLabyrinth: 0,
                    timeToEndLabyrinth: 3600,
                })),
                rankInfo: Some(Box::new(p::FrozenLabyrinthRankInfoCommand {
                    topRankers: vec![],
                    myRank: rank(3, "me", 2),
                })),
                labyrinthKeys: 0,
            }),
            0,
        );
        w.apply(
            &Message::FrozenLabyrinthSynkInfoCommand(p::FrozenLabyrinthSynkInfoCommand {
                isGateActive: true,
                respawnInSeconds: -1797504429,
                mapName: "Orion".into(),
                zone: 4,
            }),
            0,
        );
        w.apply(
            &Message::FrozenLabyrinthTopRankerInfoCommand(p::FrozenLabyrinthTopRankerInfoCommand {
                topRankers: vec![rank(1, "Wilfried44", 7)],
            }),
            0,
        );
        let pages = super::pages(&w, &[], &BTreeMap::new(), 60_000, 0);
        let lab = page(&pages, "frozenLab");
        assert!(lab.available);
        assert_eq!(field(lab, "Labyrinth"), "Open, closes in 59m 0s");
        assert_eq!(field(lab, "Synk"), "At large: Orion 4 (bottom right)");
        assert_eq!(field(lab, "Your Synk kills"), "2 (rank #3)");
        assert_eq!(
            field(lab, "Labyrinth Keys"),
            "0 (Frozen aliens inside drop them)"
        );
        assert_eq!(
            lab.tables[1].rows,
            [["1", "Wilfried44", "17/12 11:38", "7"]]
        );
        // Killed: back in a while.
        w.apply(
            &Message::FrozenLabyrinthSynkInfoCommand(p::FrozenLabyrinthSynkInfoCommand {
                isGateActive: true,
                respawnInSeconds: 180,
                mapName: String::new(),
                zone: 0,
            }),
            60_000,
        );
        let pages = super::pages(&w, &[], &BTreeMap::new(), 60_000, 0);
        assert_eq!(
            field(page(&pages, "frozenLab"), "Synk"),
            "Killed, back in 3m 0s"
        );
    }
}
